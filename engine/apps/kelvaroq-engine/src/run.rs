// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod loader_lock;

use std::path::Path;
use std::sync::PoisonError;

use anyhow::{Context, Result};
use kelvaroq_hle::diag::exit_origin::{self, Event};
use kelvaroq_loader::LoadedImage;

use crate::{Console, Unimplemented};
use loader_lock::LoaderLock;

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Option<Console>,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: &[String],
) -> Result<()> {
    kelvaroq_hle::memory::ballast::refuse_gone().map_err(anyhow::Error::msg)?;
    use std::sync::Arc;
    use kelvaroq_hle::{HleResolver, HostPolicy};
    use kelvaroq_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    let cfg = kelvaroq_core::Config::load()?;
    redact_title(exe, cfg.game_dir.as_deref(), None);
    tracing::info!(
        "game save: KELVAROQ_SAVE_FAILURE_DIAG={}",
        u8::from(kelvaroq_hle::modules::storage::xgamesave::failure_diagnostics())
    );
    if let Some(console) = console {
        kelvaroq_loader::report::set_console(matches!(console, Console::SeriesS));
    }
    kelvaroq_hle::modules::system::lifecycle::wait_for_previous();
    if execute {
        kelvaroq_hle::modules::system::xmem::hold_low_memory_before_device();
        crate::mfg_unlocker::before_device();
        crate::preflight::check(crate::preflight::For::Run);
    }
    for (name, reason) in [
        ("KELVAROQ_DESKTOP_LOG", "the desktop launcher owns the log window"),
        ("KELVAROQ_LAUNCHER_UI", "the desktop launcher owns the interface"),
        ("KELVAROQ_LAUNCHER_DARK", "the desktop launcher selects its theme"),
    ] {
        if std::env::var_os(name).is_some() {
            tracing::info!("launcher: {name} ignored by the engine ({reason})");
        }
    }
    if execute {
        kelvaroq_hle::modules::system::lifecycle::start_window(exe)?;
    }
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let prepared = kelvaroq_loader::prepare(&original)?;
    let hash = prepared.original_hash.to_hex();
    match kelvaroq_game::identify_build(&hash) {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    let images = cfg.cache_subdir("images")?;
    kelvaroq_hle::modules::graphics::d3d12x::use_shader_cache(cfg.store_subdir(kelvaroq_core::store::TRANSLATIONS)?);
    kelvaroq_hle::modules::graphics::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    kelvaroq_hle::textures::mips::init_stream_diagnostics();
    kelvaroq_hle::modules::storage::dstorage::use_cache(cfg.cache_subdir("dstorage")?);
    let image = kelvaroq_loader::load(&prepared, &images)?;
    if let Some(heartbeat) = kelvaroq_loader::watchdog_heartbeat(image.base(), &prepared.original_hash) {
        kelvaroq_hle::modules::graphics::d3d12x::feed_watchdog_at(heartbeat);
    }
    drop(prepared);
    drop(original);
    kelvaroq_hle::runtime::set_main_image(image.base());
    kelvaroq_hle::runtime::set_image_path(image.base(), exe);
    kelvaroq_hle::modules::system::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    let package_dir = cfg.game_dir.as_deref().unwrap_or(title_dir);
    let manifest =
        std::fs::read_to_string(package_dir.join("MicrosoftGame.config")).unwrap_or_default();
    redact_title(exe, cfg.game_dir.as_deref(), Some(&manifest));
    let title = kelvaroq_hle::runtime::Title::from_manifest(&manifest);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    kelvaroq_hle::modules::storage::files::mount_at('G', package_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    kelvaroq_hle::modules::storage::files::mount_at('T', &temp);
    kelvaroq_hle::runtime::set_title(kelvaroq_hle::runtime::Title { storage, ..title });
    kelvaroq_hle::settings::select_console(console.map(|console| match console {
        Console::SeriesX => kelvaroq_hle::device::console::Console::SeriesX,
        Console::SeriesS => kelvaroq_hle::device::console::Console::SeriesS,
    }));
    println!("console        {}", kelvaroq_hle::device::console::current().name());
    kelvaroq_loader::report::set_console(matches!(
        kelvaroq_hle::device::console::current(),
        kelvaroq_hle::device::console::Console::SeriesS
    ));
    let pipelines = match kelvaroq_hle::device::console::current() {
        kelvaroq_hle::device::console::Console::SeriesS => Console::SeriesS,
        _ => Console::SeriesX,
    };
    let pipelines = cfg.cache_subdir(pipelines.pipeline_subdir())?;
    if let Some(shared) = cfg.shared_dir() {
        kelvaroq_core::ensure_outside_repo(&shared)?;
        crate::shared_store::migrate(&cfg.cache_dir, &pipelines, &shared, false);
        kelvaroq_hle::modules::graphics::d3d12x::use_shared_store(shared);
    }
    kelvaroq_hle::modules::graphics::d3d12x::use_pipeline_cache(pipelines);
    crate::precompile::manifest_for_play(match kelvaroq_hle::device::console::current() {
        kelvaroq_hle::device::console::Console::SeriesS => Console::SeriesS,
        _ => Console::SeriesX,
    });
    kelvaroq_hle::memory::card_budget::ask(card_budget.map(|mb| mb << 20));
    let dlls = kelvaroq_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        kelvaroq_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
            kelvaroq_hle::platform::note_missing_import(&m.dll, &m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    for (_, dll) in &dlls {
        kelvaroq_hle::memory::census::title_image(dll.base());
    }
    kelvaroq_hle::memory::census::title_image(image.base());
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    kelvaroq_hle::modules::system::xmem::hold_low_memory();
    kelvaroq_hle::settings::read_start_settings();
    kelvaroq_hle::modules::system::placement::start();
    kelvaroq_hle::settings::load(kelvaroq_hle::runtime::title().settings_file());
    kelvaroq_loader::report_crashes();
    kelvaroq_loader::report::at_crash(|| {
        kelvaroq_hle::modules::input::gameinput::release_pads();
    });
    kelvaroq_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    kelvaroq_hle::modules::system::kernel::report_host_aborts();
    kelvaroq_hle::modules::graphics::d3d12x::report_failures();
    kelvaroq_hle::modules::graphics::d3d12x::frame_file();
    kelvaroq_hle::runtime::use_console_timers();
    kelvaroq_hle::modules::graphics::d3d12x::stacks_at_stall(kelvaroq_loader::stacks_report);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    crate::hooks::subrender::recording_threads(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::hooks::capacities(&hash, image.base());
    let wide = crate::hooks::screen::screen_output(&hash, image.base());
    if !wide {
        crate::hooks::screen::native_output(&hash, image.base());
    }
    crate::hooks::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::hooks::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    crate::hooks::fence_wait::install(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    dlss(&hash, &image)?;
    if kelvaroq_hle::dlss::guard_native_resets()
        && let Some(mode) = kelvaroq_game::hooks::find_build_hooks(&hash).and_then(|h| h.upscaler_mode)
    {
        crate::hooks::renderer_reset(image.base(), &mode, false);
    }
    crate::hooks::teleport_source(&hash, image.base());
    kelvaroq_hle::dlss::report_start();
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    crate::hooks::settings(&hash, image.base());
    crate::hooks::reflections::install(&hash, image.base());
    crate::hooks::exposure::install(&hash, &image);
    crate::hooks::density::install(&hash, image.base());
    crate::hooks::rain_height_range(&hash, image.base());
    crate::hooks::weather::install(&hash, image.base());
    crate::hooks::weather::sky_clock(&hash, image.base());
    crate::hooks::copy_back::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    #[cfg(feature = "diagnostics")]
    crate::hooks::mip_counts(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::hooks::heap_events::heap_events(&hash, image.base());
    crate::hooks::view_entry::install(&hash, image.base());
    crate::hooks::pool_walk::install(&hash, image.base());
    crate::hooks::title_release::install(&hash, image.base());
    kelvaroq_hle::modules::input::gameinput::mouse::install(&hash, image.base());
    crate::hooks::map_stage::install(&hash, image.base());
    crate::hooks::wide_ui::install(
        &hash,
        image.base(),
        wide && !kelvaroq_hle::display::interface_centred(),
    );
    kelvaroq_hle::modules::input::gameinput::pad_effects::install(&hash, image.base());
    {
        use kelvaroq_hle::modules::input::gameinput::prompts;
        crate::hooks::prompts::install(&hash, image.base(), prompts::pictures, prompts::keycaps, prompts::glyphs);
    }
    kelvaroq_hle::modules::input::gameinput::driving::install(&hash, image.base());
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    kelvaroq_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    crate::mods::load();
    crate::host_dlls::load(&image, exe);
    kelvaroq_hle::modules::system::lifecycle::loading();
    crate::crash_test::arm();
    let main = unsafe { Arc::new(image).spawn_main(dlls, title_thread)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    exit_origin::record(Event::TitleReturn(code));
    kelvaroq_hle::modules::graphics::d3d12x::save_pipeline_cache();
    kelvaroq_hle::modules::system::lifecycle::shutdown::wait_if_requested();
    println!("title exited with {code}");
    if execute && kelvaroq_hle::modules::system::lifecycle::shutdown::clean() {
        kelvaroq_hle::modules::system::lifecycle::exit_clean(kelvaroq_hle::modules::system::lifecycle::Quit::Title(code));
    }
    Ok(())
}

fn title_thread() {
    use kelvaroq_hle::platform::processors::power;

    exit_origin::record(Event::ThreadStarted);
    kelvaroq_hle::modules::system::placement::title_thread();
    power::record(power::Phase::Execution);
}

fn bvh_builder(image: &kelvaroq_loader::LoadedImage, hash: &str) -> Result<()> {
    use kelvaroq_hle::bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

fn dlss(hash: &str, image: &kelvaroq_loader::LoadedImage) -> Result<()> {
    use kelvaroq_hle::dlss;
    let mode = kelvaroq_game::hooks::find_build_hooks(hash).and_then(|h| h.upscaler_mode);
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if !dlss::wanted() {
        dlss::not_used("the native upscaler was requested at startup");
        return series_s_fallback(image, mode.as_ref(), &imports);
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
    };
    let Some(mode) = mode else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(FFX_DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }
    crate::mfg_unlocker::load();
    let mut ready = false;
    let super_resolution = dlss::prepare();
    let super_resolution = match crate::mfg_unlocker::super_resolution_checked(&super_resolution) {
        Err(why) if super_resolution.is_ok() => Err(why),
        _ => super_resolution,
    };
    let prepared = [
        (dlss::DLSS, "DLSS", super_resolution),
        (dlss::FSR, "FSR", kelvaroq_hle::fsr::prepare()),
        (dlss::XESS, "XeSS", kelvaroq_hle::xess::prepare()),
    ];
    for (upscaler, name, prepared) in prepared {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        not_used("neither DLSS, FSR nor XeSS is there");
        return series_s_fallback(image, Some(&mode), &imports);
    }
    if dlss::launcher_backend_missing() {
        not_used("the requested upscaler is unavailable");
        return series_s_fallback(image, Some(&mode), &imports);
    }
    for (symbol, entry) in imports {
        image.hook_import(FFX_DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (KELVAROQ_UPSCALER)");
    }
    if crate::hooks::upscaler_mode(image.base(), &mode) {
        crate::hooks::camera_source(hash, image.base());
        for line in kelvaroq_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
        let warp = kelvaroq_hle::framewarp::prepare();
        println!("frame warp     {warp}");
        tracing::info!("{warp}");
    }
    Ok(())
}

const FFX_DLL: &str = "amd_fidelityfx_loader_xbox";

fn series_s_fallback(
    image: &kelvaroq_loader::LoadedImage,
    mode: Option<&kelvaroq_game::hooks::UpscalerChoice>,
    imports: &[(&str, usize)],
) -> Result<()> {
    use kelvaroq_hle::dlss::{self, SeriesSFallback};
    if !matches!(kelvaroq_hle::device::console::current(), kelvaroq_hle::device::console::Console::SeriesS) {
        return Ok(());
    }
    match dlss::series_s_fallback() {
        SeriesSFallback::Console => {
            println!("dlss           Series S fallback: none, the console's FidelityFX upscaler runs (KELVAROQ_S_FALLBACK=console)");
        }
        SeriesSFallback::Taau => match mode {
            Some(mode) if crate::hooks::upscaler_fallback(image.base(), mode) => {
                println!("dlss           Series S fallback: the title's own temporal upscaler (KELVAROQ_S_FALLBACK=taau)");
            }
            Some(_) => println!("dlss           Series S fallback: none, the title's upscaler pick is not detoured"),
            None => println!("dlss           Series S fallback: none, no hooks for this build (the upscaler's pick)"),
        },
        SeriesSFallback::Spatial => {
            if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(FFX_DLL, symbol).is_none()) {
                println!("dlss           Series S fallback: none, no import {missing}");
                return Ok(());
            }
            dlss::answer_with_spatial();
            for &(symbol, entry) in imports {
                image.hook_import(FFX_DLL, symbol, entry)?;
                tracing::debug!("hook: {symbol} (Series S fallback: NVIDIA Image Scaling)");
            }
            println!("dlss           Series S fallback: NVIDIA Image Scaling (KELVAROQ_S_FALLBACK=nis)");
        }
    }
    Ok(())
}

#[cfg(feature = "diagnostics")]
fn diagnostics() {
    kelvaroq_loader::dump_stacks_on_schedule();
    kelvaroq_hle::modules::media::audio::timing_probe();
}

fn redact_title(exe: &Path, game_dir: Option<&Path>, manifest: Option<&str>) {
    use kelvaroq_core::privacy::redact;
    for dir in [exe.parent(), game_dir].into_iter().flatten().filter(|d| !d.as_os_str().is_empty()) {
        redact(&dir.to_string_lossy(), "<game folder>", false);
        if let Ok(full) = std::path::absolute(dir) {
            redact(&full.to_string_lossy(), "<game folder>", false);
        }
    }
    if let Some(stem) = exe.file_stem() {
        redact(&stem.to_string_lossy(), "<title>", true);
    }
    for name in manifest.map(manifest_names).unwrap_or_default() {
        redact(&name, "<title>", true);
    }
}

fn manifest_names(manifest: &str) -> Vec<String> {
    let mut names = Vec::new();
    for (element, attribute) in [("<Identity", "Name"), ("<ShellVisuals", "DefaultDisplayName"), ("<Executable", "Name")] {
        let mut rest = manifest;
        while let Some(at) = rest.find(element) {
            let tag = &rest[at..];
            let end = tag.find('>').unwrap_or(tag.len());
            if let Some(value) = attribute_value(&tag[..end], attribute).filter(|v| !v.starts_with("ms-resource:")) {
                let value = value.strip_suffix(".exe").unwrap_or(value);
                names.push(value.to_owned());
                if element == "<Identity" {
                    names.extend(value.split('.').map(str::to_owned));
                }
            }
            rest = &tag[end..];
        }
    }
    names
}

fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let after = &rest[at + name.len()..];
        let word = rest[..at].ends_with(char::is_whitespace);
        if word && let Some(value) = after.trim_start().strip_prefix('=') {
            let value = value.trim_start();
            let quote = value.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            let value = &value[1..];
            return value.find(quote).map(|end| &value[..end]);
        }
        rest = after;
    }
    None
}

fn title_dll(host: &kelvaroq_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !kelvaroq_hle::registry().iter().any(|m| m.serves(dll))
}

struct LateDlls {
    host: kelvaroq_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: kelvaroq_loader::UnimplementedPolicy,
    mapped: std::sync::Mutex<Vec<(String, kelvaroq_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, kelvaroq_loader::BindReport),
    ) -> Result<Option<usize>> {
        self.lock.hold(|| {
            if let Some(base) = kelvaroq_hle::runtime::image_named(file) {
                return Ok(Some(base));
            }
            let fresh = self.map(file, &show)?;
            match attach_in_order(&fresh) {
                None => Ok(fresh.last().map(|(_, dll)| dll.base())),
                Some((refused, error)) => {
                    self.unmap(fresh, refused);
                    Err(error)
                }
            }
        })
    }

    fn map(
        &self,
        file: &str,
        show: &dyn Fn(&str, kelvaroq_loader::BindReport),
    ) -> Result<Vec<(String, LoadedImage)>> {
        use kelvaroq_hle::runtime::{image_named, set_image_path};
        use kelvaroq_loader::WithTitleDlls;

        let mut mapped = self.mapped.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
        let fresh =
            kelvaroq_loader::load_title_dll(file, &self.title_dir, &self.cache_dir, &wanted)?;
        let engine = kelvaroq_hle::HleResolver::new(self.host.clone());
        let earlier = WithTitleDlls {
            inner: &engine,
            dlls: mapped.as_slice(),
        };
        let resolver = WithTitleDlls {
            inner: &earlier,
            dlls: &fresh,
        };
        for (name, dll) in &fresh {
            println!(
                "title dll      {name} at {:#x} (loaded by the title)",
                dll.base()
            );
            show(name, dll.bind_imports(&resolver, self.policy)?);
            set_image_path(dll.base(), &self.title_dir.join(name));
        }
        mapped.extend(fresh.iter().cloned());
        Ok(fresh)
    }

    fn unmap(&self, fresh: Vec<(String, LoadedImage)>, refused: usize) {
        let bases: Vec<usize> = fresh.iter().map(|(_, dll)| dll.base()).collect();
        let mut mapped = self.mapped.lock().unwrap_or_else(PoisonError::into_inner);
        mapped.retain(|(_, dll)| !bases.contains(&dll.base()));
        drop(mapped);
        for (_, dll) in fresh[..=refused].iter().rev() {
            unsafe { dll.detach() };
        }
        for (_, dll) in fresh {
            kelvaroq_hle::runtime::forget_image(dll.base());
            unsafe { dll.unload() };
        }
    }
}

fn attach_in_order(fresh: &[(String, LoadedImage)]) -> Option<(usize, anyhow::Error)> {
    for (at, (name, dll)) in fresh.iter().enumerate() {
        if let Err(error) = unsafe { dll.attach() } {
            return Some((at, error.context(format!("attaching {name}"))));
        }
    }
    None
}
