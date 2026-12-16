// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use kelvaroq_game::settings::PlayerOption;

pub(super) const KEY: &str = "global_illumination_quality";

const VAR: &str = "KELVAROQ_FFX_GI";

const HIGH: f64 = 2.0;

const ULTRA: f64 = 3.0;

pub fn fixed_ultra_gi() -> bool {
    let guard = super::state();
    let Some(s) = guard.as_ref() else {
        return false;
    };
    s.manager.is_some()
        && !s.applied
        && s.opts.iter().any(|o| {
            o.def.key == KEY
                && o.written() == Some(ULTRA)
                && matches!(o.when(s.live), super::TakesEffect::Start(_))
        })
}

static GIVEN: AtomicU8 = AtomicU8::new(0);

pub(super) fn parse(text: Option<&str>) -> Option<f64> {
    match text.map(str::trim) {
        Some(t) if t.eq_ignore_ascii_case("high") => Some(HIGH),
        Some(t) if t.eq_ignore_ascii_case("ultra") => Some(ULTRA),
        _ => None,
    }
}

fn enabled() -> Option<f64> {
    static LEVEL: OnceLock<Option<f64>> = OnceLock::new();
    *LEVEL.get_or_init(|| parse(std::env::var(VAR).ok().as_deref()))
}

fn word(level: f64) -> &'static str {
    if level >= ULTRA { "ultra" } else { "high" }
}

pub(super) fn given(level: Option<f64>, path_taken: bool, player: Option<f64>, console: f64) -> Option<f64> {
    level.filter(|&l| path_taken && player.is_none() && l > console)
}

pub(super) fn decide(level: Option<f64>, path_taken: bool, player: Option<f64>, console: f64) -> f64 {
    match player {
        Some(v) => v,
        None => given(level, path_taken, None, console).unwrap_or(console),
    }
}

pub(super) fn settle(def: &PlayerOption, player: Option<f64>, console: f64) -> f64 {
    if def.key != KEY {
        return console;
    }
    static INITIAL: OnceLock<bool> = OnceLock::new();
    let path = selected_path(
        &INITIAL,
        super::quality_held(KEY),
        kelvaroq_gpu::presentation::upscale::dlss::answers(),
    );
    settle_with(enabled(), path, player, console)
}

fn selected_path(initial: &OnceLock<bool>, defer: bool, active: bool) -> bool {
    if defer { *initial.get_or_init(|| active) } else { active }
}

fn settle_with(level: Option<f64>, path_taken: bool, player: Option<f64>, console: f64) -> f64 {
    let now = given(level, path_taken, player, console);
    let code = now.map_or(0, |l| l as u8);
    if GIVEN.swap(code, Ordering::Relaxed) != code
        && let Some(l) = now
    {
        tracing::info!(
            "graphics: global illumination at {} while DLSS/FSR/XeSS replace the title's temporal anti-aliasing \
             ({VAR}={})",
            word(l),
            word(l)
        );
    }
    decide(level, path_taken, player, console)
}

pub(super) fn console_value(def: &PlayerOption, was: f64, kept: Option<f64>) -> f64 {
    let given = GIVEN.load(Ordering::Relaxed);
    if def.key == KEY && given != 0 && was == f64::from(given) {
        kept.unwrap_or(was)
    } else {
        was
    }
}

pub(super) fn active() -> Option<&'static str> {
    match GIVEN.load(Ordering::Relaxed) {
        0 => None,
        l => Some(word(f64::from(l))),
    }
}
