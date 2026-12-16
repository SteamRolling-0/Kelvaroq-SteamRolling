// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use kelvaroq_game::settings::TakesEffect;
use serde_json::{Map, Value};

use super::graphics_live::{Key, Tally};
use super::{Opt, Pick, State, editor, lang, parse};

pub fn select_console(command_line: Option<kelvaroq_gpu::device::console::Console>) {
    use kelvaroq_gpu::device::console::{self, Console};
    super::lang::publish();
    super::editor::CONSOLE_FIXED.store(command_line.is_some(), std::sync::atomic::Ordering::Relaxed);
    let console = command_line.unwrap_or_else(|| {
        let fields = read_fields();
        match fields.as_ref().and_then(|f| f.get("console_request")).and_then(Value::as_str) {
            Some("series-s") => Console::SeriesS,
            _ => Console::SeriesX,
        }
    });
    console::set(console);
}

pub fn configure_display() {
    kelvaroq_gpu::presentation::display::on_switch(display_switched);
    let Some(mut fields) = read_fields() else {
        kelvaroq_gpu::presentation::display::configure(display(Map::new()));
        return;
    };
    match fields.remove("display") {
        Some(Value::Object(d)) => kelvaroq_gpu::presentation::display::configure(display(d)),
        Some(v) => {
            skipped("display", &v);
            kelvaroq_gpu::presentation::display::configure(display(Map::new()));
        }
        None => kelvaroq_gpu::presentation::display::configure(display(Map::new())),
    }
}

pub(super) fn display(mut d: Map<String, Value>) -> kelvaroq_gpu::presentation::display::Config {
    use kelvaroq_gpu::presentation::display::{Aspect, Config, Mode};
    let mut config = Config::default();
    if let Some(v) = d.remove("mode") {
        match v.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("borderless") => config.mode = Mode::Borderless,
            Some("fullscreen") => {
                config.mode = Mode::Borderless;
                tracing::info!(
                    "graphics: display.mode=fullscreen uses a borderless window and keeps the desktop mode"
                );
            }
            Some("windowed") => config.mode = Mode::Windowed,
            _ => skipped("display.mode", &v),
        }
    }
    if let Some(v) = d.remove("monitor") {
        match v.as_str().map(str::trim) {
            Some(name) if !name.is_empty() => config.monitor = Some(name.to_owned()),
            _ => skipped("display.monitor", &v),
        }
    }
    let mut side = |key: &str| -> Option<u32> {
        let v = d.remove(key)?;
        let n = v.as_u64().filter(|n| (320..=16384).contains(n)).map(|n| n as u32);
        if n.is_none() {
            skipped(&format!("display.{key}"), &v);
        }
        n
    };
    match (side("width"), side("height")) {
        (Some(w), Some(h)) => config.size = Some([w, h]),
        (None, None) => {}
        _ => tracing::warn!("graphics: display.width and display.height go together; the window's own size is used"),
    }
    if let Some(v) = d.remove("tearing") {
        match v.as_bool() {
            Some(allowed) => config.tearing = Some(allowed),
            None => skipped("display.tearing", &v),
        }
    }
    if let Some(v) = d.remove("refresh") {
        match v.as_f64().filter(|hz| (1.0..=1000.0).contains(hz)) {
            Some(hz) => config.refresh = Some(hz.round() as u32),
            None => skipped("display.refresh", &v),
        }
    }
    if let Some(v) = d.remove("lines").filter(|v| !v.is_null()) {
        match v.as_u64().filter(|n| (720..=2160).contains(n)) {
            Some(n) => config.lines = Some(n as u32),
            None => skipped("display.lines", &v),
        }
    }
    if let Some(v) = d.remove("wide_ui").filter(|v| !v.is_null()) {
        match v
            .as_str()
            .and_then(kelvaroq_gpu::presentation::display::WideUi::of_word)
        {
            Some(choice) => config.wide_ui = Some(choice),
            None => skipped("display.wide_ui", &v),
        }
    }
    if let Some(v) = d.remove("shape") {
        match v.as_str().and_then(kelvaroq_gpu::presentation::display::Shape::of_word) {
            Some(shape) => config.shape = Some(shape),
            None => skipped("display.shape", &v),
        }
    }
    if let Some(v) = d.remove("hdr") {
        match v.as_str().and_then(hdr_mode) {
            Some(mode) => config.hdr = Some(mode),
            None => skipped("display.hdr", &v),
        }
    }
    if let Some(v) = d.remove("hdr_peak") {
        let nits = v.as_u64().and_then(|n| u32::try_from(n).ok());
        match nits.filter(|n| kelvaroq_gpu::presentation::hdr::PEAKS.contains(n)) {
            Some(nits) => config.hdr_peak = Some(nits),
            None => skipped("display.hdr_peak", &v),
        }
    }
    if let Some(v) = d.remove("hdr_paper_white") {
        let nits = v.as_u64().and_then(|n| u32::try_from(n).ok());
        match nits.filter(|n| kelvaroq_gpu::presentation::hdr::PAPER_WHITES.contains(n)) {
            Some(nits) => config.hdr_paper_white = Some(nits),
            None => skipped("display.hdr_paper_white", &v),
        }
    }
    if let Some(v) = d.remove("hdr_black") {
        let units = v.as_u64().and_then(|n| u32::try_from(n).ok());
        match units.filter(|n| kelvaroq_gpu::presentation::hdr::BLACKS.contains(n)) {
            Some(units) => config.hdr_black = Some(units),
            None => skipped("display.hdr_black", &v),
        }
    }
    match d.remove("aspect") {
        Some(v) => match v.as_str().and_then(Aspect::of_word) {
            Some(aspect) => config.aspect = aspect,
            None => skipped("display.aspect", &v),
        },
        None if config.mode == Mode::Borderless => config.aspect = Aspect::Screen,
        None => {}
    }
    for (key, v) in d {
        skipped(&format!("display.{key}"), &v);
    }
    config
}

fn hdr_mode(word: &str) -> Option<kelvaroq_gpu::presentation::hdr::Mode> {
    kelvaroq_gpu::presentation::hdr::Mode::ALL.into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim()))
}

fn display_switched(mode: kelvaroq_gpu::presentation::display::Mode) {
    let spawned = std::thread::Builder::new().name("kelvaroq-display-mode".into()).spawn(move || {
        let guard = super::state();
        let opts = guard.as_ref().map_or(&[][..], |s| &s.opts[..]);
        if let Err(e) = super::editor::display_field(opts, "mode", Value::from(mode.word())) {
            tracing::warn!("settings: {} not written: {e}", super::editor::path().display());
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("settings: the window's mode not written ({e})");
    }
}

pub fn read_route_setting() {
    let on = read_fields().and_then(|mut fields| fields.remove("dlss_fg_rtx2030")).and_then(|v| v.as_bool());
    kelvaroq_gpu::presentation::framegen::unlocker::set_route_setting(on);
}

pub fn read_start_settings() {
    let l = read_fields().map(|fields| editor::launch_of(&fields)).unwrap_or_default();
    use crate::modules::system::{lifecycle::awake, placement};
    use kelvaroq_gpu::platform::processors::{self, Background};
    let mode = placement::PlacementMode::ALL.get(l.placement).copied().unwrap_or_default();
    let ecores = Background::ALL.get(l.ecores).copied().unwrap_or_default();
    let workers = editor::WORKERS.get(l.workers).copied().unwrap_or(0) as usize;
    placement::set_setting(mode);
    processors::set_background_setting(ecores);
    kelvaroq_gpu::pipeline::set_worker_setting(workers);
    awake::set_setting(!l.keep_awake_off);
    if super::effects::effects_live() {
        kelvaroq_gpu::pipeline::screen_effects::allow_live();
    }
    kelvaroq_gpu::presentation::low_latency::set_requested(l.vendor_latency);
    tracing::info!(
        cpu_placement = mode.word(),
        efficient_cores = ecores.word(),
        pipeline_workers = workers,
        keep_awake = !l.keep_awake_off,
        vendor_latency = l.vendor_latency,
        "graphics: the performance switches taken at the start"
    );
}

fn read_fields() -> Option<Map<String, Value>> {
    let explicit = std::env::var_os("KELVAROQ_GRAPHICS_FILE").filter(|p| !p.is_empty());
    let path = super::editor::path();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if (explicit.is_none() || super::editor::fell_back()) && e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("graphics: {} not applied: {e}", path.display());
            return None;
        }
    };
    let fields =
        match serde_json::from_str::<Map<String, Value>>(text.trim_start_matches('\u{feff}')) {
            Ok(fields)
                if fields.get("format").and_then(Value::as_str) == Some("kelvaroq-graphics") =>
            {
                fields
            }
            Ok(_) => {
                tracing::warn!(
                    "graphics: {} not applied: expected kelvaroq-graphics",
                    path.display()
                );
                return None;
            }
            Err(e) => {
                tracing::warn!("graphics: {} not applied: {e}", path.display());
                return None;
            }
        };
    Some(fields)
}

static BASE: OnceLock<Vec<Pick>> = OnceLock::new();

pub(super) fn load(opts: &mut [Opt]) {
    let _ = BASE.set(opts.iter().map(|o| o.wanted).collect());
    let time = editor::stamp();
    let fields = read_fields();
    editor::shared().started(Instant::now(), time, fields.as_ref().map(editor::flat));
    if let Some(fields) = fields {
        editor::observe(&fields);
        read_into(opts, fields, true);
    }
    kelvaroq_gpu::raytracing::absent::configure_light(!editor::startup().light_off);
}

pub(super) fn reread(s: &mut State, at_once: bool) {
    let Some(before) = editor::shared().look(Instant::now(), at_once, editor::stamp) else {
        return;
    };
    let fresh = match read_again() {
        Ok(fields) => Some(fields),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "graphics: {} changed but not read ({e}): the settings in force are kept, and it is read again at the next look",
                    editor::path().display()
                );
            }
            None
        }
    };
    let changed = editor::shared().reread(before, fresh.as_ref().map(editor::flat));
    let (Some(fields), Some(changed)) = (fresh, changed) else { return };
    if changed.is_empty() {
        return;
    }
    SAYING.set(Some(changed.clone()));
    let tally = changes(s, &fields, &changed);
    SAYING.set(None);
    if let Some(line) = tally.line() {
        tracing::info!("{line}");
    }
}

fn read_again() -> Result<Map<String, Value>, String> {
    let text = std::fs::read_to_string(editor::path()).map_err(|e| e.to_string())?;
    let fields = serde_json::from_str::<Map<String, Value>>(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if fields.get("format").and_then(Value::as_str) != Some(editor::FORMAT) {
        return Err("expected kelvaroq-graphics".into());
    }
    Ok(fields)
}

fn changes(s: &mut State, fields: &Map<String, Value>, changed: &[String]) -> Tally {
    use crate::modules::media::{audio, audio_endpoint, session};
    use kelvaroq_gpu::presentation::display::{self as screen, Mode};
    let has = |key: &str| changed.iter().any(|k| k == key);
    let mut later: Vec<&str> = Vec::new();

    let mut picks = s.opts.clone();
    if let Some(base) = BASE.get() {
        for (o, &b) in picks.iter_mut().zip(base) {
            o.wanted = b;
        }
    }
    read_into(&mut picks, fields.clone(), false);
    for (i, pick) in picks.into_iter().map(|o| o.wanted).enumerate() {
        if pick != s.opts[i].wanted {
            super::menu::apply(s, i, pick);
        }
    }

    if has("language")
        && let Some(c) = lang::Choice::of_file(fields.get("language").and_then(Value::as_str))
        && c != lang::choice()
    {
        lang::adopt(c);
    }

    if has(editor::ANTI_LAG) {
        anti_lag(fields.get(editor::ANTI_LAG));
    }
    if has("process_priority") {
        use crate::modules::system::priority::{self, Priority};
        let chosen = Priority::ALL[editor::priority_of(fields)];
        if chosen != priority::setting() {
            priority::set(chosen);
        }
    }
    if has(editor::CAP_FRAMES)
        && let Some(displayed) = cap_frames_of(fields.get(editor::CAP_FRAMES))
    {
        kelvaroq_gpu::submission::frame::set_cap_frames(displayed);
    }
    if has(editor::FG_AUTO)
        && let Some(on) = fg_auto_of(fields.get(editor::FG_AUTO))
    {
        kelvaroq_gpu::presentation::framegen::automatic::set_setting(on);
    }
    if has(editor::FSR_RR)
        && let Some(on) = fsr_rr_of(fields.get(editor::FSR_RR))
    {
        kelvaroq_gpu::presentation::upscale::regeneration::set_setting(on);
    }
    if has(editor::DLSS_RR)
        && let Some(on) = dlss_rr_of(fields.get(editor::DLSS_RR))
    {
        kelvaroq_gpu::presentation::upscale::rr::set_setting(on);
    }
    if has(editor::FRAME_WARP) {
        crate::framewarp::set_setting(frame_warp_of(fields.get(editor::FRAME_WARP)));
    }
    if has(editor::FRAME_WARP_REACH) {
        crate::framewarp::set_reach(frame_warp_reach_of(fields.get(editor::FRAME_WARP_REACH)));
    }
    if has(editor::FRAME_WARP_EDGES) {
        crate::framewarp::set_edges(frame_warp_edges_of(fields.get(editor::FRAME_WARP_EDGES)));
    }
    if has(editor::ANISOTROPY) {
        kelvaroq_gpu::textures::anisotropy::set(anisotropy_of(fields.get(editor::ANISOTROPY)));
    }
    if has(editor::DLSS_SHARPENER) {
        kelvaroq_gpu::presentation::upscale::sharpen::set(dlss_sharpener_of(
            fields.get(editor::DLSS_SHARPENER),
        ));
    }

    if has("console_request")
        || has("dlss_preset")
        || has("vram_limit_mb")
        || has("alias_share")
        || has("texture_budget")
        || has("dlss_fg_rtx2030")
        || has("xefg_mfg")
        || has("ray_tracing_mode")
        || has("rt_off_light")
        || editor::SCREEN_EFFECTS.iter().any(|&(key, _)| has(key))
        || has("mfg_unlocker")
        || has("cpu_placement")
        || has("efficient_cores")
        || has("pipeline_workers")
        || has("keep_awake")
        || has(editor::VENDOR_LATENCY)
    {
        super::menu::update_launch(s, editor::launch_of(fields));
    }
    for (at, &(key, _)) in editor::SCREEN_EFFECTS.iter().enumerate() {
        if has(key) && !super::effects::live_row(at) {
            later.push(key);
        }
    }

    if changed.iter().any(|k| k.starts_with("audio.")) {
        let a = match fields.get("audio") {
            Some(Value::Object(a)) => audio_choices(a.clone()),
            _ => audio_choices(Map::new()),
        };
        if has("audio.device") || has("audio.device_name") {
            audio_endpoint::set_device(a.device.as_deref().map(|id| (id, a.device_name.as_deref().unwrap_or(id))));
        }
        if has("audio.channels") {
            audio_endpoint::set_channels(a.channels);
        }
        if has("audio.volume") {
            match a.volume {
                Some(v) => session::set_volume(v),
                None => session::clear_volume(),
            }
        }
        if has("audio.mute_unfocused") {
            session::set_mute_unfocused(a.mute_unfocused);
        }
        if has("audio.latency") {
            audio::set_latency(a.latency);
        }
    }

    if has("display.shape") {
        let shape = match fields.get("display") {
            Some(Value::Object(d)) => display(d.clone()),
            _ => display(Map::new()),
        };
        screen::set_next_shape(kelvaroq_gpu::presentation::display::Shape::of_config(&shape));
    }
    if has("display.tearing") {
        let config = display(
            fields
                .get("display")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        );
        screen::tearing::set_next(config.tearing.unwrap_or(true));
    }
    if has("display.wide_ui") {
        let config = match fields.get("display") {
            Some(Value::Object(d)) => display(d.clone()),
            _ => display(Map::new()),
        };
        kelvaroq_gpu::presentation::display::set_next_wide_ui(config.wide_ui.unwrap_or_default());
    }
    if has("display.hdr")
        || has("display.hdr_peak")
        || has("display.hdr_paper_white")
        || has("display.hdr_black")
    {
        use kelvaroq_gpu::presentation::hdr;
        let config = match fields.get("display") {
            Some(Value::Object(d)) => display(d.clone()),
            _ => display(Map::new()),
        };
        hdr::set_next_mode(config.hdr.unwrap_or(hdr::DEFAULT_MODE));
        hdr::set_next_peak(config.hdr_peak.unwrap_or(0));
        hdr::set_next_paper(config.hdr_paper_white.unwrap_or(hdr::DEFAULT_PAPER));
        hdr::set_next_black(config.hdr_black.unwrap_or(0));
    }
    if has("display.mode") || has("display.aspect") {
        let d = match fields.get("display") {
            Some(Value::Object(d)) => d.clone(),
            _ => Map::new(),
        };
        let config = display(d);
        if has("display.aspect") && config.aspect != screen::aspect() {
            screen::set_aspect(config.aspect);
        }
        let switch = has("display.mode") && (config.mode == Mode::Borderless) != screen::fullscreen();
        if switch {
            tracing::info!(mode = ?config.mode, "display: the mode switched by graphics.json read again");
        }
        if switch && let Err(e) = screen::toggle_fullscreen() {
            tracing::warn!("settings: display mode not changed: {e}");
            later.push("display.mode");
        }
    }

    let option = |name: &str, title: bool| {
        s.opts
            .iter()
            .find(|o| o.def.key == name && (!title || o.def.target.writes_guest_block()))
            .map(|o| !matches!(o.when(s.live), TakesEffect::Start(_)))
    };
    let mut tally = Tally::default();
    for k in changed {
        let live = match super::graphics_live::key(k) {
            Key::Meta => continue,
            Key::Live => Some(!later.contains(&k.as_str())),
            Key::NextStart => Some(false),
            Key::Layer(name) => option(name, false),
            Key::Title(name) => option(name, true),
            Key::Unknown => None,
        };
        match live {
            Some(true) => tally.live.push(k.clone()),
            Some(false) => tally.next_start.push(k.clone()),
            None => tally.unused.push(k.clone()),
        }
    }
    tally
}

pub(super) fn recommended(opts: &[Opt]) -> Option<(Map<String, Value>, Vec<super::Pick>)> {
    let mut fields = read_fields()?;
    let Some(Value::Object(mut block)) = fields.remove("recommended") else {
        return None;
    };
    block.remove("tier");
    over(&mut fields, &block);
    let mut copy = opts.to_vec();
    read_into(&mut copy, fields, false);
    Some((block, copy.into_iter().map(|o| o.wanted).collect()))
}

pub(super) fn over(fields: &mut Map<String, Value>, block: &Map<String, Value>) {
    for (key, value) in block {
        match (fields.get_mut(key), value) {
            (Some(Value::Object(mine)), Value::Object(theirs)) if key == "title_settings" => {
                for (k, v) in theirs {
                    mine.insert(k.clone(), v.clone());
                }
            }
            _ => {
                fields.insert(key.clone(), value.clone());
            }
        }
    }
}

pub(super) fn read_into(opts: &mut [Opt], mut fields: Map<String, Value>, launch: bool) {
    let mut defaults = Vec::new();
    for (field, key) in [
        ("upscaler", "upscaler"),
        ("dlss_mode", "upscaler_mode"),
        ("render_scale", "render_scale"),
        ("reflex", "reflex"),
        ("frame_generation", "frame_generation"),
        ("sharpen", "upscaler_sharpening"),
        ("frame_rate_cap", "frame_rate"),
        ("frame_generator", "frame_generator"),
        ("texture_detail", "texture_detail"),
        ("draw_distance", "draw_distance"),
        ("crowd_density", "crowd_density"),
        ("traffic_density", "traffic_density"),
    ] {
        if fields.get(field) == Some(&Value::Null) {
            if field == "frame_rate_cap" {
                fields.insert(field.to_owned(), Value::from(0));
                continue;
            }
            fields.remove(field);
            defaults.push(key);
        }
    }
    apply(opts, fields, launch);
    for o in opts.iter_mut().filter(|o| defaults.contains(&o.def.key)) {
        o.wanted = None;
    }
}

const WORLD: [&str; 3] = ["draw_distance", "crowd_density", "traffic_density"];

struct Audio {
    device: Option<String>,
    device_name: Option<String>,
    channels: crate::modules::media::audio_endpoint::Channels,
    volume: Option<u8>,
    mute_unfocused: bool,
    latency: crate::modules::media::audio::Latency,
}

fn audio(a: Map<String, Value>) {
    use crate::modules::media::{audio, audio_endpoint, session};
    let a = audio_choices(a);
    audio_endpoint::configure(a.device.as_deref(), a.device_name.as_deref(), a.channels);
    session::configure(a.volume, a.mute_unfocused);
    audio::set_latency(a.latency);
}

fn audio_choices(mut a: Map<String, Value>) -> Audio {
    use crate::modules::media::{audio, audio_endpoint};
    let device = match a.remove("device") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() || s.trim().eq_ignore_ascii_case("default") => None,
        Some(Value::String(s)) => Some(s.trim().to_owned()),
        Some(v) => {
            skipped("audio.device", &v);
            None
        }
    };
    let channels = match a.remove("channels") {
        None | Some(Value::Null) => audio_endpoint::Channels::Auto,
        Some(v) => v.as_str().and_then(audio_endpoint::Channels::of_word).unwrap_or_else(|| {
            skipped("audio.channels", &v);
            audio_endpoint::Channels::Auto
        }),
    };
    let device_name = match a.remove("device_name") {
        Some(Value::String(s)) => Some(s),
        _ => None,
    };
    let volume = match a.remove("volume") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64().filter(|n| *n <= 100) {
            Some(n) => Some(n as u8),
            None => {
                skipped("audio.volume", &v);
                None
            }
        },
    };
    let mute_unfocused = match a.remove("mute_unfocused") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(v) => {
            skipped("audio.mute_unfocused", &v);
            false
        }
    };
    let latency = match a.remove("latency") {
        None | Some(Value::Null) => audio::Latency::Auto,
        Some(v) => v.as_str().and_then(audio::Latency::of_word).unwrap_or_else(|| {
            skipped("audio.latency", &v);
            audio::Latency::Auto
        }),
    };
    for (key, v) in a {
        skipped(&format!("audio.{key}"), &v);
    }
    Audio { device, device_name, channels, volume, mute_unfocused, latency }
}

thread_local! {
    static SAYING: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

fn said(key: &str) -> bool {
    SAYING.with_borrow(|only| only.as_ref().is_none_or(|keys| keys.iter().any(|k| k == key)))
}

fn skipped(key: &str, value: &Value) {
    #[cfg(test)]
    super::contract::REFUSED.with_borrow_mut(|refused| refused.push(key.to_owned()));
    if said(key) {
        tracing::warn!("graphics: {key}={value} not applied");
    }
}

fn unapplied(key: &str, value: &Value, mode_given: bool) {
    if !asks_nothing(key, value, mode_given) {
        skipped(key, value);
    } else if said(key) {
        tracing::debug!("graphics: {key}={value} not applied (it asks for nothing)");
    }
}

fn asks_nothing(key: &str, value: &Value, mode_given: bool) -> bool {
    let word = value.as_str().map(str::trim);
    match key {
        "shadows" | "ray_tracing" | "reflections" | "volumetrics" | "ambient_occlusion" => word == Some("console"),
        "lod_bias" | "skip_intro" => word == Some("off"),
        "quality" => mode_given || word == Some("quality"),
        _ => false,
    }
}

fn set(opt: &mut Opt, text: &str, source: &str) -> bool {
    let Some(pick) = parse(opt.def, text) else {
        return false;
    };
    opt.wanted = pick;
    if let Some((_, fixed)) = &opt.env
        && pick.map(|i| opt.def.choices[i].value) != Some(*fixed)
        && said(source)
    {
        tracing::warn!(
            "graphics: {source} not applied: overridden by {}",
            opt.def.env.unwrap_or_default()
        );
    }
    true
}

fn word<'a>(
    fields: &mut Map<String, Value>,
    key: &str,
    choices: &[&'a str],
    default: &'a str,
) -> &'a str {
    let Some(v) = fields.remove(key) else {
        return default;
    };
    if let Some(word) = v.as_str()
        && let Some(choice) = choices.iter().find(|c| c.eq_ignore_ascii_case(word.trim()))
    {
        return choice;
    }
    skipped(key, &v);
    default
}

fn text_of(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.trim().to_owned()).or_else(|| v.as_u64().map(|n| n.to_string()))
}

fn number(fields: &mut Map<String, Value>, key: &str, choices: &[u64], default: u64) -> u64 {
    let Some(v) = fields.remove(key) else {
        return default;
    };
    if let Some(n) = v.as_u64().filter(|n| choices.contains(n)) {
        return n;
    }
    skipped(key, &v);
    default
}

fn frame_cap_values(offered: bool) -> &'static [u64] {
    if offered { &[0, 20, 30, 40, 60, 120] } else { &[0, 30, 40, 60, 120] }
}

fn anti_lag(v: Option<&Value>) {
    if let Some(on) = anti_lag_of(v) {
        kelvaroq_gpu::presentation::antilag::set(on);
    }
}

pub(super) fn anti_lag_of(v: Option<&Value>) -> Option<bool> {
    let on = v.and_then(Value::as_bool);
    if on.is_none() {
        skipped(super::editor::ANTI_LAG, v.unwrap_or(&Value::Null));
    }
    on
}

pub(super) fn cap_frames_of(v: Option<&Value>) -> Option<bool> {
    match v {
        None | Some(Value::Null) => Some(true),
        Some(Value::String(w)) if w == editor::CAP_FRAMES_WORDS[0] => Some(true),
        Some(Value::String(w)) if w == editor::CAP_FRAMES_WORDS[1] => Some(false),
        Some(v) => {
            skipped(editor::CAP_FRAMES, v);
            None
        }
    }
}

pub(super) fn fg_auto_of(v: Option<&Value>) -> Option<bool> {
    match v {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(on)) => Some(*on),
        Some(v) => {
            skipped(editor::FG_AUTO, v);
            None
        }
    }
}

pub(super) fn fsr_rr_of(v: Option<&Value>) -> Option<bool> {
    match v {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(on)) => Some(*on),
        Some(v) => {
            skipped(editor::FSR_RR, v);
            None
        }
    }
}

pub(super) fn dlss_rr_of(v: Option<&Value>) -> Option<bool> {
    match v {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(on)) => Some(*on),
        Some(v) => {
            skipped(editor::DLSS_RR, v);
            None
        }
    }
}

pub(super) fn frame_warp_of(v: Option<&Value>) -> bool {
    match v {
        None => false,
        Some(Value::Bool(on)) => *on,
        Some(v) => {
            skipped(editor::FRAME_WARP, v);
            false
        }
    }
}

pub(super) fn frame_warp_reach_of(v: Option<&Value>) -> u32 {
    use crate::framewarp::{REACH_DEFAULT, REACHES};
    let Some(v) = v else { return REACH_DEFAULT };
    match v
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| REACHES.contains(n))
    {
        Some(tenths) => tenths,
        None => {
            skipped(editor::FRAME_WARP_REACH, v);
            REACH_DEFAULT
        }
    }
}

pub(super) fn frame_warp_edges_of(v: Option<&Value>) -> crate::framewarp::Edges {
    use crate::framewarp::Edges;
    let Some(v) = v else { return Edges::default() };
    match v.as_str().and_then(Edges::of_word) {
        Some(edges) => edges,
        None => {
            skipped(editor::FRAME_WARP_EDGES, v);
            Edges::default()
        }
    }
}

pub(super) fn anisotropy_of(v: Option<&Value>) -> kelvaroq_gpu::textures::anisotropy::Level {
    use kelvaroq_gpu::textures::anisotropy::Level;
    let Some(v) = v else { return Level::Auto };
    match v.as_str().and_then(Level::of_word) {
        Some(level) => level,
        None => {
            skipped(editor::ANISOTROPY, v);
            Level::Auto
        }
    }
}

pub(super) fn dlss_sharpener_of(
    v: Option<&Value>,
) -> kelvaroq_gpu::presentation::upscale::sharpen::Sharpener {
    use kelvaroq_gpu::presentation::upscale::sharpen::Sharpener;
    let Some(v) = v else {
        return Sharpener::default();
    };
    match v.as_str().and_then(Sharpener::of_word) {
        Some(sharpener) => sharpener,
        None => {
            skipped(editor::DLSS_SHARPENER, v);
            Sharpener::default()
        }
    }
}

pub(super) fn flag(key: &str, v: Value) -> Option<Option<bool>> {
    match v {
        Value::Bool(on) => Some(Some(on)),
        Value::Null => Some(None),
        v => {
            skipped(key, &v);
            None
        }
    }
}

fn performance(fields: &mut Map<String, Value>, launch: bool) {
    use crate::modules::system::priority::{self, Priority};
    let named = fields.get("process_priority").and_then(Value::as_str).and_then(Priority::of_word);
    word(fields, "process_priority", &editor::PRIORITIES, editor::PRIORITIES[0]);
    if launch {
        priority::start(named);
    }
    word(fields, "cpu_placement", &editor::PLACEMENTS, editor::PLACEMENTS[0]);
    word(fields, "efficient_cores", &editor::ECORES, editor::ECORES[0]);
    number(fields, "pipeline_workers", &editor::WORKERS, 0);
    if let Some(v) = fields.remove("keep_awake")
        && !v.is_boolean()
    {
        skipped("keep_awake", &v);
    }
}

fn frame_generation(fields: &mut Map<String, Value>) -> String {
    let multiplier = fields.remove("frame_generation_multiplier");
    let Some(v) = fields.remove("frame_generation") else { return "off".into() };
    let Some(word) = v.as_str().map(|s| s.trim().to_ascii_lowercase()) else {
        skipped("frame_generation", &v);
        return "off".into();
    };
    match word.as_str() {
        "off" | "2x" | "3x" | "4x" | "5x" | "6x" | "8x" | "dynamic" => word,
        "on" => match multiplier.as_ref().map(|m| (m, m.as_u64())) {
            None => "2x".into(),
            Some((_, Some(n @ (2 | 3 | 4 | 5 | 6 | 8)))) => format!("{n}x"),
            Some((m, _)) => {
                skipped("frame_generation_multiplier", m);
                "2x".into()
            }
        },
        _ => {
            skipped("frame_generation", &v);
            "off".into()
        }
    }
}

fn apply(opts: &mut [Opt], mut fields: Map<String, Value>, launch: bool) {
    let mode_given = fields.contains_key("dlss_mode");
    let mut choice = |key: &str, source: &str, text: &str| {
        let opt = opts
            .iter_mut()
            .find(|o| o.def.key == key)
            .expect("layer setting");
        set(opt, text, source);
    };
    let upscaler = word(
        &mut fields,
        "upscaler",
        &["auto", "dlss", "fsr", "xess", "native", "off"],
        "off",
    );
    choice(
        "upscaler",
        "upscaler",
        match upscaler {
            "auto" => "default",
            "native" => "off",
            s => s,
        },
    );
    if upscaler == "dlss" || fields.contains_key("dlss_mode") {
        let mode = word(
            &mut fields,
            "dlss_mode",
            &[
                "dlaa",
                "quality",
                "balanced",
                "performance",
                "ultra_performance",
                "custom",
            ],
            "quality",
        );
        choice(
            "upscaler_mode",
            "dlss_mode",
            if mode == "ultra_performance" {
                "ultra performance"
            } else {
                mode
            },
        );
    }
    if let Some(v) = fields.remove("render_scale") {
        match v.as_u64().filter(|n| (33..=100).contains(n)) {
            Some(n) => choice("render_scale", "render_scale", &format!("{n}%")),
            None => skipped("render_scale", &v),
        }
    }
    choice("frame_generation", "frame_generation", &frame_generation(&mut fields));
    fields.remove("frame_generation_unlock");
    fields.remove("frame_generation_pause");
    if let Some(displayed) = cap_frames_of(fields.remove(editor::CAP_FRAMES).as_ref())
        && launch
    {
        kelvaroq_gpu::submission::frame::set_cap_frames(displayed);
    }
    if let Some(on) = fg_auto_of(fields.remove(editor::FG_AUTO).as_ref())
        && launch
    {
        kelvaroq_gpu::presentation::framegen::automatic::set_setting(on);
    }
    if let Some(on) = fsr_rr_of(fields.remove(editor::FSR_RR).as_ref())
        && launch
    {
        kelvaroq_gpu::presentation::upscale::regeneration::set_setting(on);
    }
    if let Some(on) = dlss_rr_of(fields.remove(editor::DLSS_RR).as_ref())
        && launch
    {
        kelvaroq_gpu::presentation::upscale::rr::set_setting(on);
    }
    choice(
        "reflex",
        "reflex",
        word(&mut fields, "reflex", &["off", "on", "boost"], "off"),
    );
    let explicit_cap = fields.contains_key("frame_rate_cap");
    let cap_n = number(&mut fields, "frame_rate_cap", frame_cap_values(super::frame_rate_20_offered()), 0);
    let cap_forces = explicit_cap && cap_n != 30;
    super::measured::set_player_cap(cap_forces.then_some(cap_n as u32));
    let cap = if cap_n == 0 { "unlocked".into() } else { cap_n.to_string() };
    if explicit_cap {
        choice("frame_rate", "frame_rate_cap", if cap_forces { &cap } else { "default" });
    }

    if let Some(v) = fields.remove("sharpen") {
        let strength = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok());
        if let Some(n) = strength.filter(|n| (0.0..=1.0).contains(n)) {
            choice(
                "upscaler_sharpening",
                "sharpen",
                &format!("{:.1}", (n * 10.0).round() / 10.0),
            );
        } else {
            skipped("sharpen", &v);
        }
    }
    let preset = fields.contains_key("dlss_preset").then(|| {
        match word(
            &mut fields,
            "dlss_preset",
            &["default", "recommended", "j", "k", "l", "m"],
            "default",
        ) {
            "recommended" => kelvaroq_gpu::presentation::upscale::dlss::PRESET_RECOMMENDED,
            "j" => 10,
            "k" => 11,
            "l" => 12,
            "m" => 13,
            _ => 0,
        }
    });
    if launch {
        kelvaroq_gpu::presentation::upscale::dlss::configure_launcher(preset);
    }
    if let Some(v) = fields.remove(editor::ANTI_LAG)
        && let Some(on) = anti_lag_of(Some(&v))
        && launch
    {
        kelvaroq_gpu::presentation::antilag::set(on);
    }
    let warp = frame_warp_of(fields.remove(editor::FRAME_WARP).as_ref());
    let reach = frame_warp_reach_of(fields.remove(editor::FRAME_WARP_REACH).as_ref());
    let edges = frame_warp_edges_of(fields.remove(editor::FRAME_WARP_EDGES).as_ref());
    if launch {
        crate::framewarp::set_setting(warp);
        crate::framewarp::set_reach(reach);
        crate::framewarp::set_edges(edges);
    }
    let anisotropy = anisotropy_of(fields.remove(editor::ANISOTROPY).as_ref());
    if launch {
        kelvaroq_gpu::textures::anisotropy::set(anisotropy);
    }
    let sharpener = dlss_sharpener_of(fields.remove(editor::DLSS_SHARPENER).as_ref());
    if launch {
        kelvaroq_gpu::presentation::upscale::sharpen::set(sharpener);
    }
    for upscaler in editor::SHARPENED {
        let key = editor::kept_sharpen_key(upscaler);
        if let Some(v) = fields.remove(&key)
            && !v.is_null()
            && v.as_f64().is_none_or(|n| !(0.0..=1.0).contains(&n))
        {
            skipped(&key, &v);
        }
    }
    if fields.contains_key("ray_tracing_mode") {
        let on = word(&mut fields, "ray_tracing_mode", &["dxr", "off", "console"], "dxr") != "off";
        if launch {
            kelvaroq_gpu::raytracing::structures::configure(on);
        }
    }
    word(
        &mut fields,
        "rt_off_light",
        &editor::RT_OFF_LIGHTS,
        "uniform",
    );
    if fields.contains_key("alias_share") {
        let share = match word(&mut fields, "alias_share", &["auto", "on", "off"], "auto") {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        if launch {
            kelvaroq_gpu::memory::card_budget::set_share_setting(share);
        }
    }
    {
        use kelvaroq_gpu::memory::pager::texture_budget::{self, Mode};
        let explicit = fields.contains_key("texture_budget");
        let mode = word(&mut fields, "texture_budget", &texture_budget::WORDS, Mode::Game.word());
        if launch && explicit {
            texture_budget::set_startup(Mode::parse(mode));
        }
    }
    if let Some(value) = fields.remove("vram_limit_mb") {
        let mb = super::editor::limit_mib(&value).unwrap_or_else(|| {
            skipped("vram_limit_mb", &value);
            0
        });
        if launch {
            kelvaroq_gpu::memory::card_budget::set_file_limit(mb);
        }
    }
    for key in WORLD {
        if let Some(v) = fields.remove(key) {
            let taken = v.as_u64().is_some_and(|n| {
                let opt = opts.iter_mut().find(|o| o.def.key == key).expect("a world option");
                opt.def.choices.iter().any(|c| (c.value * 100.0).round() as u64 == n) && set(opt, &format!("{n}%"), key)
            });
            if !taken && !v.is_null() {
                skipped(key, &v);
            }
        }
    }
    if let Some(v) = fields.remove("mfg_unlocker") {
        let on = flag("mfg_unlocker", v).flatten();
        if launch {
            kelvaroq_gpu::presentation::framegen::unlocker::set_setting(on);
        }
    }
    if let Some(v) = fields.remove("dlss_fg_rtx2030") {
        let on = flag("dlss_fg_rtx2030", v).flatten();
        if launch {
            kelvaroq_gpu::presentation::framegen::unlocker::set_route_setting(on);
        }
    }
    if let Some(v) = fields.remove("xefg_mfg") {
        let on = flag("xefg_mfg", v).flatten();
        if launch {
            kelvaroq_gpu::presentation::framegen::xefg_mfg::set_setting(on);
        }
    }
    if let Some(v) = fields.remove(editor::VENDOR_LATENCY) {
        let on = flag(editor::VENDOR_LATENCY, v).flatten();
        if launch {
            kelvaroq_gpu::presentation::low_latency::set_requested(on == Some(true));
        }
    }
    for (key, effect) in editor::SCREEN_EFFECTS {
        if let Some(v) = fields.remove(key) {
            let kept = flag(key, v).flatten();
            if launch
                && let super::effects::Effect::Program(shader) = effect
            {
                kelvaroq_gpu::pipeline::screen_effects::set_setting(shader, kept);
            }
        }
    }
    performance(&mut fields, launch);
    for (key, v) in fields {
        match (key.as_str(), v) {
            ("format" | "version" | "updated_at" | "updated_by" | "language" | "console_request" | "recommended", _) => {}
            ("display", _) => {}
            ("audio", Value::Object(a)) => {
                if launch {
                    audio(a);
                }
            }
            ("frame_generator" | "texture_detail", v) => {
                if !opts
                    .iter_mut()
                    .find(|o| o.def.key == key)
                    .is_some_and(|o| text_of(&v).is_some_and(|s| set(o, &s, &key)))
                {
                    skipped(&key, &v);
                }
            }
            ("title_settings", Value::Object(picks)) => {
                for (field, pick) in picks {
                    let source = format!("title_settings.{field}");
                    if field == "frame_rate" && cap_forces {
                        if text_of(&pick).as_deref() != Some(cap.as_str()) {
                            skipped(&source, &pick);
                        }
                        continue;
                    }
                    let opt = opts
                        .iter_mut()
                        .find(|o| o.def.key == field && o.def.target.writes_guest_block());
                    if !opt.is_some_and(|o| text_of(&pick).is_some_and(|s| set(o, &s, &source))) {
                        skipped(&source, &pick);
                    }
                }
            }
            (_, v) => unapplied(&key, &v, mode_given),
        }
    }
}
