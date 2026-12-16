// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    bindings::{self, Action, Bindings},
    editor, padmap,
    profile_text::{self, Watch},
};
pub use super::profile_text::{Profile, SECTIONS, SIMPLE_BACKGROUND, opacity_percent, panel_key_refused};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Instant, SystemTime};

#[cfg(all(test, feature = "menu-captures"))]
pub(super) static CAPTURE_PROFILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn path() -> &'static std::path::Path {
    #[cfg(all(test, feature = "menu-captures"))]
    if let Some(file) = CAPTURE_PROFILE.get() {
        return file;
    }
    static FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    static FELL_BACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    FILE.get_or_init(|| {
        let asked = std::env::var_os("KELVAROQ_SETTINGS")
            .filter(|p| !p.is_empty())
            .map_or_else(|| editor::path().with_file_name("overlay.toml"), PathBuf::from);
        editor::usable_or_fallback(asked, "overlay.toml", &FELL_BACK)
    })
}

fn read() -> io::Result<String> {
    match std::fs::read_to_string(path()) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        read => read,
    }
}

fn load() -> Profile {
    let time = stamp();
    let text = read().unwrap_or_else(|e| {
        tracing::warn!("settings: {} not read ({e}): the panel's and the keys' defaults", path().display());
        String::new()
    });
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).noted(Instant::now(), time);
    let profile = parsed(&text);
    kelvaroq_gpu::overlay::perf::set_translator(|key| {
        use super::{lang, locale};
        let spoken = lang::current();
        match key {
            "comma" => (if spoken.comma() { "," } else { "." }).to_owned(),
            "cycle_key" => match current().cycle_key {
                0x2d => locale::text(spoken, "panel.insert").to_owned(),
                vk => bindings::key_label(vk),
            },
            _ => locale::get(spoken, key).or_else(|| locale::get(lang::Lang::En, key)).unwrap_or(key).to_owned(),
        }
    });
    apply(&profile);
    profile
}

fn parsed(text: &str) -> Profile {
    let profile = profile_text::parse_with(text, |button, value, why| {
        tracing::warn!(line = format_args!("{button} = {value}"), "settings: [pad] line skipped: {why}");
    });
    if !profile.pad.is_identity() {
        let moved: Vec<String> = padmap::Button::ALL
            .into_iter()
            .filter(|&b| profile.pad.target(b) != b)
            .map(|b| format!("{} plays {}", b.name(), profile.pad.target(b).name()))
            .collect();
        tracing::info!("settings: the controller's buttons rearranged ([pad]): {}", moved.join(", "));
    }
    profile
}

fn apply(p: &Profile) {
    let opens = p.opens_wide(kelvaroq_gpu::overlay::bench_runs());
    kelvaroq_gpu::overlay::perf::configure(opens, p.hidden);
    kelvaroq_gpu::overlay::perf::opens_on(opens);
    kelvaroq_gpu::overlay::set_simple_close(p.simple_close);
    kelvaroq_gpu::overlay::set_corner(p.corner);
    kelvaroq_gpu::overlay::set_simple_top_center(
        profile_text::band_enabled() && p.simple_top_center,
    );
    kelvaroq_gpu::overlay::set_bench_place(p.bench_place);
    kelvaroq_gpu::overlay::set_panel_scale(p.scale);
    kelvaroq_gpu::overlay::set_background(p.opacity, p.simple_background);
    kelvaroq_gpu::overlay::badge::set_enabled(p.shader_badge);
    kelvaroq_gpu::overlay::set_prep_fullscreen(p.prep_fullscreen);
}

fn apply_edit(before: &Profile, after: &Profile) {
    if before.prep_fullscreen != after.prep_fullscreen
        && *after == (Profile { prep_fullscreen: after.prep_fullscreen, ..*before })
    {
        kelvaroq_gpu::overlay::set_prep_fullscreen(after.prep_fullscreen);
    } else if before.simple_top_center != after.simple_top_center
        && *after
            == (Profile {
                simple_top_center: after.simple_top_center,
                ..*before
            })
    {
        kelvaroq_gpu::overlay::set_simple_top_center(
            profile_text::band_enabled() && after.simple_top_center,
        );
    } else {
        apply(after);
    }
}

static PROFILE: LazyLock<Mutex<Profile>> = LazyLock::new(|| Mutex::new(load()));
static SEEN: Mutex<Watch> = Mutex::new(Watch::new());

fn stamp() -> Option<SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

fn refresh() {
    let now = Instant::now();
    let Some(before) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).look(now, stamp) else {
        return;
    };
    match read() {
        Ok(text) => {
            let fresh = parsed(&text);
            let previous = {
                let mut active = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *active, fresh)
            };
            apply_edit(&previous, &fresh);
            let defaults = Bindings::default();
            tracing::info!(
                "settings: {} changed by another program, read again: the panel's keys {} (cycling) and {} (advanced), {} actions of the stand-in pad bound otherwise than by default",
                path().display(),
                bindings::key_name(fresh.cycle_key),
                bindings::key_name(fresh.hotkey),
                Action::ALL.iter().filter(|&&a| fresh.keys.keys(a) != defaults.keys(a)).count()
            );
        }
        Err(e) => {
            SEEN.lock().unwrap_or_else(|e| e.into_inner()).unread(before);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "settings: {} changed but not read ({e}): the settings in force are kept, and it is read again at the next look",
                    path().display()
                );
            }
        }
    }
}
pub static KEYS_FIXED: LazyLock<bool> =
    LazyLock::new(|| std::env::var("KELVAROQ_KEY_BINDINGS").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off")));
pub static PAD_FIXED: LazyLock<bool> =
    LazyLock::new(|| std::env::var("KELVAROQ_PAD_MAP").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off")));
pub fn current() -> Profile {
    LazyLock::force(&PROFILE);
    refresh();
    *PROFILE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn edit(change: impl FnOnce(&mut Profile)) -> io::Result<()> {
    let mut active = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    let path = path();
    let _lock = super::write_lock::hold(path);
    let old = match std::fs::read_to_string(path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let (p, text) = profile_text::edit(old.as_deref(), &active, change);
    editor::replace(path, &text)?;
    apply_edit(&active, &p);
    *active = p;
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).noted(Instant::now(), stamp());
    Ok(())
}
