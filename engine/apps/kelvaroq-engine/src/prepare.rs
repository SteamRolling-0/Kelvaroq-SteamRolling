// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod progress;
mod route;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::ValueEnum;
use kelvaroq_hle::modules::graphics::d3d12x::{manifest, prepare};
use progress::{Phase, Progress};

use crate::engine_process::{self, Child};

const CHILD: &str = "KELVAROQ_PREPARE_CHILD";
const BEGAN: &str = "KELVAROQ_PREPARE_BEGAN";
const CAPABILITIES: &str = "KELVAROQ_PREPARE_CAPABILITIES";
const CAP: Duration = Duration::from_secs(15 * 60);
const WORLD_RECORDS: u64 = 70_000;
const QUIET: Duration = Duration::from_secs(20);
const QUIET_SHOWN: Duration = Duration::from_secs(5);
const MENU_QUIET: Duration = Duration::from_secs(10);
const MENU_LEAST: u64 = 1_000;
pub(crate) const CAPPED: i32 = 7;
pub(crate) const NOT_SAVED: i32 = 8;
const FOLDER_PREFIX: &str = "kelvaroq-prepare-";

/// How the run handles the guest's pipelines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Mode {
    /// Recorded, none made but compute pipelines at their first dispatch.
    RecordOnly,
    /// Made as a normal start makes them (the fallback).
    Normal,
}

/// When the run ends ([`Args::stop`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Stop {
    /// Once the world batch's creations go quiet ([`QUIET`]).
    World,
    /// Once the title's first batch is created ([`menu_stop`]).
    Menu,
}

pub(crate) struct Args {
    pub(crate) route: Option<PathBuf>,
    pub(crate) manifest: Option<PathBuf>,
    pub(crate) mode: Mode,
    pub(crate) stop: Stop,
    pub(crate) follow_stdin: bool,
}

fn menu_stop(created: u64, quiet: Duration, world: bool) -> Option<&'static str> {
    if world {
        return Some("past the title's first batch (its world batch began)");
    }
    (created >= MENU_LEAST && quiet >= MENU_QUIET).then_some("the title's first batch is created (no new pipeline for 10 s)")
}

pub(crate) fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

pub(crate) fn player_capabilities() -> Option<PathBuf> {
    std::env::var_os(CAPABILITIES).filter(|p| !p.is_empty()).map(PathBuf::from)
}

pub(crate) fn start_log() {
    match kelvaroq_core::logging::init_prepare(true) {
        Ok(path) => tracing::info!("prepare: log {}", path.display()),
        Err(e) => tracing::warn!("prepare: no log of its own ({e}), it logs to stderr alone"),
    }
    let mut set: Vec<String> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            let value = value.to_string_lossy();
            let value = if value.contains(['\\', '/', ':']) { "<path>".into() } else { value };
            name.starts_with("KELVAROQ_").then(|| format!("{name}={value}"))
        })
        .collect();
    set.sort();
    tracing::info!(
        "prepare: kelvaroq {} {}, variables set: {}",
        env!("CARGO_PKG_VERSION"),
        env!("KELVAROQ_COMMIT"),
        if set.is_empty() { "none".to_owned() } else { set.join(" ") }
    );
}

pub(crate) fn run(args: &Args) -> Result<()> {
    let ran = command(args);
    if let Err(e) = &ran {
        tracing::error!("prepare: ended with an error: {e:#}");
    }
    ran
}

fn command(args: &Args) -> Result<()> {
    let began = progress::now_unix_ms();
    let cfg = kelvaroq_core::Config::load()?;
    sweep();
    let steps = args.route.as_deref().map(route::read).transpose()?;
    anyhow::ensure!(
        args.stop != Stop::Menu || steps.is_none(),
        "prepare: --stop menu presses no key: a route is refused"
    );
    let expected = match &args.manifest {
        Some(path) => manifest::read(path)?.records.len() as u64,
        None => 0,
    };
    let folder = Throwaway::make()?;
    let progress_path = progress::path_for(&cfg.cache_dir);
    let mut progress = Progress::new(progress_path.clone(), std::process::id(), began);
    progress.counts(0, expected, 0);
    progress.phase(Phase::Start);
    tracing::info!(
        mode = ?args.mode,
        route_steps = steps.as_ref().map_or(0, Vec::len),
        manifest_records = expected,
        "prepare: the title runs hidden in a copy of the engine, with a throwaway profile and the player's cache"
    );
    if steps.is_none() && args.stop == Stop::World {
        tracing::warn!("prepare: no route: no key is pressed, the title stays at its first screen");
    }
    if args.follow_stdin {
        follow_stdin();
    }
    line(0, expected, Phase::Start);
    let mut command = Command::new(std::env::current_exe().context("finding the engine's executable")?);
    command
        .args(std::env::args_os().skip(1))
        .env(CHILD, std::process::id().to_string())
        .env(BEGAN, began.to_string())
        .env("KELVAROQ_DATA_DIR", &folder.data)
        .env("KELVAROQ_GRAPHICS_FILE", &folder.graphics)
        .env("KELVAROQ_SETTINGS", &folder.overlay)
        .env("KELVAROQ_KEYS_FILE", &folder.keys)
        .env("KELVAROQ_INPUT_SCRIPT_ONLY", "1")
        .env("KELVAROQ_SPLASH", "0")
        .env("KELVAROQ_NOTICES", "0")
        .env("KELVAROQ_WORLD_CURTAIN", "0")
        .env("KELVAROQ_SHADER_BADGE", "0")
        .env("KELVAROQ_AUDIO_SILENT", "1")
        .env(progress::VARIABLE, progress_path.map_or_else(|| "0".into(), PathBuf::into_os_string))
        .env(CAPABILITIES, kelvaroq_hle::settings::capabilities_path());
    for name in ["KELVAROQ_KEYS", "KELVAROQ_INPUT_SCRIPT", "KELVAROQ_CLEAN_SHUTDOWN", "KELVAROQ_EXIT_AFTER_SECONDS"] {
        command.env_remove(name);
    }
    let spawned = std::fs::File::open("NUL").and_then(|input| {
        engine_process::spawn(&mut command, [&input, &std::io::stdout(), &std::io::stderr()], 0)
    });
    let code = match spawned {
        Ok(mut child) => {
            tracing::info!(pid = child.id(), "prepare: the run of the title is started");
            wait_for(&mut child, began)
        }
        Err(e) => {
            tracing::error!("prepare: the run of the title could not start: {e}");
            1
        }
    };
    folder.delete();
    progress.take_counts_from_file();
    progress.end(code);
    tracing::info!(
        "prepare: summary: the run of the title ended with exit code {code} ({}) after {:.1} s",
        match code {
            0 => "done",
            CAPPED => "the cap was reached before the world batch",
            CANCELLED => "the launcher cancelled the pass",
            NOT_SAVED => "the records could not be saved",
            _ => "failed",
        },
        progress::now_unix_ms().saturating_sub(began) as f64 / 1e3
    );
    if code != 0 {
        let _ = std::io::stdout().flush();
        std::process::exit(code);
    }
    Ok(())
}

pub(crate) const CANCELLED: i32 = 9;

fn follow_stdin() {
    let spawned = std::thread::Builder::new().name("kelvaroq-prepare-stdin".into()).spawn(|| {
        let mut sink = [0u8; 256];
        let mut stdin = std::io::stdin().lock();
        while matches!(std::io::Read::read(&mut stdin, &mut sink), Ok(n) if n > 0) {}
        tracing::info!("prepare: the command's input ended (the launcher cancelled the pass): the run saves and ends");
        let _ = std::io::stdout().flush();
        std::process::exit(CANCELLED);
    });
    if let Err(e) = spawned {
        tracing::warn!("prepare: the command's input is not followed: {e}");
    }
}

fn wait_for(child: &mut Child, began_unix_ms: u64) -> i32 {
    let deadline = CAP + Duration::from_secs(120);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code().unwrap_or(1),
            Ok(None) => {}
            Err(e) => tracing::warn!("prepare: the run of the title is not followed: {e}"),
        }
        let elapsed = Duration::from_millis(progress::now_unix_ms().saturating_sub(began_unix_ms));
        if elapsed >= deadline {
            tracing::warn!("prepare: the run of the title outlived the pass's cap by two minutes: it is ended");
            let _ = child.kill();
            let _ = child.wait();
            return CAPPED;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

struct Throwaway {
    root: PathBuf,
    data: PathBuf,
    graphics: PathBuf,
    overlay: PathBuf,
    keys: PathBuf,
}

impl Throwaway {
    fn make() -> Result<Throwaway> {
        let root = std::env::temp_dir().join(format!("{FOLDER_PREFIX}{}", std::process::id()));
        kelvaroq_core::ensure_outside_repo(&root)?;
        if root.exists() {
            std::fs::remove_dir_all(&root).with_context(|| format!("deleting {}", root.display()))?;
        }
        let data = root.join("data");
        let settings = root.join("settings");
        for dir in [&data, &settings] {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let graphics = settings.join("graphics.json");
        match player_graphics() {
            Some(source) if source.is_file() => {
                let bytes = std::fs::read(&source).with_context(|| format!("reading {}", source.display()))?;
                std::fs::write(&graphics, bytes).with_context(|| format!("writing {}", graphics.display()))?;
                tracing::info!("prepare: the player's graphics file is copied into the throwaway folder");
            }
            _ => tracing::info!("prepare: the player has no graphics file: the run takes the defaults"),
        }
        let keys = root.join("keys.txt");
        std::fs::File::create(&keys).with_context(|| format!("creating {}", keys.display()))?;
        tracing::info!("prepare: throwaway folder {}", root.display());
        Ok(Throwaway { overlay: settings.join("overlay.toml"), root, data, graphics, keys })
    }

    fn delete(self) {
        let mut result = Ok(());
        for _ in 0..20 {
            result = std::fs::remove_dir_all(&self.root);
            match &result {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(250)),
                _ => break,
            }
        }
        match result {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("prepare: the throwaway folder is not deleted ({e}); the next pass deletes it")
            }
            _ => tracing::info!("prepare: the throwaway folder is deleted"),
        }
    }
}

fn player_graphics() -> Option<PathBuf> {
    std::env::var_os("KELVAROQ_GRAPHICS_FILE")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Kelvaroq").join("graphics.json")))
}

fn sweep() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(FOLDER_PREFIX)).and_then(|p| p.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == std::process::id() || alive(pid) {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => tracing::info!("prepare: a throwaway folder an earlier pass left is deleted"),
            Err(e) => tracing::warn!("prepare: a throwaway folder an earlier pass left is not deleted: {e}"),
        }
    }
}

fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        return false;
    }
    let running = unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT;
    unsafe { CloseHandle(process) };
    running
}

static TITLE_ENDED: AtomicBool = AtomicBool::new(false);

pub(crate) fn child(args: Args, start: impl FnOnce() -> Result<()>) -> Result<()> {
    let began = std::env::var(BEGAN).ok().and_then(|v| v.parse().ok()).unwrap_or_else(progress::now_unix_ms);
    let parent = std::env::var(CHILD).ok().and_then(|v| v.parse::<u32>().ok());
    prepare::record_only(args.mode == Mode::RecordOnly);
    kelvaroq_hle::modules::system::lifecycle::keep_window_hidden();
    let steps = args.route.as_deref().map(route::read).transpose()?;
    let manifest = args.manifest.as_deref().map(manifest::read).transpose()?;
    let cache = kelvaroq_core::Config::load()?.cache_dir;
    let stop = if steps.is_some() { Stop::World } else { args.stop };
    let progress = Progress::new(progress::path_for(&cache), parent.unwrap_or_else(std::process::id), began);
    tracing::info!(
        mode = ?args.mode,
        route_steps = steps.as_ref().map_or(0, Vec::len),
        manifest_records = manifest.as_ref().map_or(0, |m| m.records.len()),
        "prepare: the run of the title starts"
    );
    Watch::start(parent, manifest, progress, began, stop)?;
    if let Some(steps) = steps {
        match std::env::var_os("KELVAROQ_KEYS_FILE").filter(|v| !v.is_empty()) {
            Some(keys) => route::play(steps, PathBuf::from(keys))?,
            None => tracing::warn!("prepare: no keys file: the route is not played"),
        }
    }
    start()?;
    TITLE_ENDED.store(true, Ordering::Release);
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

struct Watch {
    parent: Option<Process>,
    manifest: Option<manifest::Manifest>,
    expected: u64,
    progress: Progress,
    began_unix_ms: u64,
    shown: Option<(u64, u64, Phase)>,
    world: bool,
    stop: Stop,
}

struct Process(windows_sys::Win32::Foundation::HANDLE);

unsafe impl Send for Process {}

impl Process {
    fn open(pid: u32) -> Option<Process> {
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        (!handle.is_null()).then_some(Process(handle))
    }

    fn ended(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

impl Watch {
    fn start(
        parent: Option<u32>,
        manifest: Option<manifest::Manifest>,
        progress: Progress,
        began: u64,
        stop: Stop,
    ) -> Result<()> {
        let parent = parent.and_then(|pid| {
            let process = Process::open(pid);
            if process.is_none() {
                tracing::warn!(pid, "prepare: the pass's command is not followed");
            }
            process
        });
        let expected = manifest.as_ref().map_or(0, |m| m.records.len() as u64);
        let mut watch =
            Watch { parent, manifest, expected, progress, began_unix_ms: began, shown: None, world: false, stop };
        std::thread::Builder::new()
            .name("kelvaroq-prepare-watch".into())
            .spawn(move || watch.run())
            .context("starting the pass's watch")?;
        Ok(())
    }

    fn run(&mut self) {
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let s = prepare::signals();
            if s.created > 0
                && let Some(m) = self.manifest.take()
            {
                self.expected = watch_manifest(&m);
            }
            let seen = if self.expected > 0 { prepare::signals().seen } else { s.created };
            if !self.world && s.created > WORLD_RECORDS {
                self.world = true;
                tracing::info!(created = s.created, "prepare: the title's world batch has begun");
            }
            let quiet = s.since_creation.unwrap_or_default();
            let phase = if !self.world {
                Phase::Start
            } else if quiet >= QUIET_SHOWN {
                Phase::Quiet
            } else {
                Phase::World
            };
            self.show(seen, phase, s.created);
            let elapsed = Duration::from_millis(progress::now_unix_ms().saturating_sub(self.began_unix_ms));
            let capped = if self.world { 0 } else { CAPPED };
            if self.parent.as_ref().is_some_and(Process::ended) {
                self.stop("the pass's command ended", 0, seen);
            }
            if self.expected > 0 && seen * 1000 >= self.expected * 999 {
                self.stop("99.9 % of the manifest's records are created", 0, seen);
            }
            if self.stop == Stop::Menu
                && let Some(why) = menu_stop(s.created, quiet, self.world)
            {
                self.stop(why, 0, seen);
            }
            if self.world && quiet >= QUIET {
                self.stop("no new pipeline for 20 s after the world batch began", 0, seen);
            }
            if TITLE_ENDED.load(Ordering::Acquire) {
                self.stop("the title ended by itself", capped, seen);
            }
            if elapsed >= CAP {
                self.stop(
                    if self.world { "the cap, after the world batch began" } else { "the cap, before the world batch" },
                    capped,
                    seen,
                );
            }
        }
    }

    fn show(&mut self, seen: u64, phase: Phase, created: u64) {
        if self.shown != Some((seen, self.expected, phase)) {
            line(seen, self.expected, phase);
            if self.shown.is_none_or(|(_, _, before)| before != phase) {
                tracing::info!(seen, expected = self.expected, created, "prepare: phase {}", phase.name());
                self.progress.counts(seen, self.expected, created);
                self.progress.phase(phase);
            }
            self.shown = Some((seen, self.expected, phase));
        }
        self.progress.counts(seen, self.expected, created);
    }

    fn stop(&mut self, why: &str, code: i32, seen: u64) -> ! {
        let s = prepare::signals();
        tracing::info!(
            created = s.created,
            seen,
            expected = self.expected,
            "prepare: the pass ends: {why}"
        );
        self.show(seen, Phase::Saving, s.created);
        let began = Instant::now();
        let code = match prepare::save() {
            Ok((new, listed)) => {
                tracing::info!(
                    new,
                    listed,
                    ms = began.elapsed().as_millis() as u64,
                    "prepare: the records and shader containers are saved"
                );
                code
            }
            Err(e) => {
                tracing::error!("prepare: the records could not be saved: {e}");
                NOT_SAVED
            }
        };
        self.progress.end(code);
        tracing::info!(
            "prepare: summary: {} pipelines created, {seen} of {} expected, {:.1} s; exit code {code}",
            s.created,
            self.expected,
            progress::now_unix_ms().saturating_sub(self.began_unix_ms) as f64 / 1e3
        );
        kelvaroq_hle::settings::driver_cache_last_check();
        let _ = std::io::stdout().flush();
        end_process(code)
    }
}

fn line(seen: u64, expected: u64, phase: Phase) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "prepare {seen} {expected} {}", phase.name());
    let _ = out.flush();
}

fn watch_manifest(m: &manifest::Manifest) -> u64 {
    use kelvaroq_hle::device::console::{self, Console};
    let ours = match console::current() {
        Console::SeriesS => manifest::Console::SeriesS,
        _ => manifest::Console::SeriesX,
    };
    if m.console != ours {
        tracing::warn!(
            "prepare: the manifest is of {}, the run of {}: its records are not counted",
            m.console.name(),
            ours.name()
        );
        return 0;
    }
    let began = Instant::now();
    match prepare::watch(m) {
        Some(keys) => {
            tracing::info!(
                records = m.records.len(),
                keys,
                ms = began.elapsed().as_millis() as u64,
                "prepare: the manifest's records are counted as the title creates them"
            );
            keys as u64
        }
        None => 0,
    }
}

fn end_process(code: i32) -> ! {
    kelvaroq_hle::modules::system::lifecycle::exit_clean(kelvaroq_hle::modules::system::lifecycle::Quit::Prepare(code as u32))
}
