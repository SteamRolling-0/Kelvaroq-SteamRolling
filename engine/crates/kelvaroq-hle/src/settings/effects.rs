// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::editor;
use kelvaroq_game::hooks::CameraVignette;
use kelvaroq_gpu::pipeline::screen_effects::Effect as Shader;
use kelvaroq_loader::DetourError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    Program(Shader),
    Camera(CameraVignette),
}

impl Effect {
    pub(super) const fn key(self) -> &'static str {
        match self {
            Self::Program(shader) => shader.key(),
            Self::Camera(CameraVignette::Aim) => "aim_vignette",
            Self::Camera(CameraVignette::Speed) => "speed_vignette",
        }
    }

    pub(super) fn switch_name(self) -> &'static str {
        match self {
            Self::Program(shader) => shader.switch_name(),
            Self::Camera(CameraVignette::Aim) => "KELVAROQ_AIM_VIGNETTE",
            Self::Camera(CameraVignette::Speed) => "KELVAROQ_SPEED_VIGNETTE",
        }
    }

    const fn row(self) -> (&'static str, Self) {
        (self.key(), self)
    }
}

pub(super) const SCREEN_EFFECTS: [(&str, Effect); 6] = [
    Effect::Program(Shader::Vignette).row(),
    Effect::Program(Shader::DepthOfField).row(),
    Effect::Program(Shader::HeatHaze).row(),
    Effect::Program(Shader::DarkEdges).row(),
    Effect::Camera(CameraVignette::Aim).row(),
    Effect::Camera(CameraVignette::Speed).row(),
];

impl editor::Launch {
    pub(super) fn set_effect(&mut self, row: usize, kept: bool) -> Option<&'static str> {
        let off = !kept;
        if self.effects_off[row] == off {
            return None;
        }
        self.effects_off[row] = off;
        Some(SCREEN_EFFECTS[row].0)
    }
}

pub fn effects_live() -> bool {
    static LIVE: OnceLock<bool> = OnceLock::new();
    *LIVE.get_or_init(|| live_of(std::env::var("KELVAROQ_EFFECTS_LIVE").ok().as_deref()))
}

fn live_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Site {
    at: usize,
    rel: u8,
}

struct Guards {
    sites: [OnceLock<Site>; 2],
    refused: [AtomicBool; 2],
}

impl Guards {
    const fn new() -> Guards {
        Guards {
            sites: [const { OnceLock::new() }; 2],
            refused: [const { AtomicBool::new(false) }; 2],
        }
    }

    fn live(&self, state: CameraVignette) -> Option<Site> {
        let at = slot(state);
        let site = *self.sites[at].get()?;
        (!self.refused[at].load(Relaxed)).then_some(site)
    }

    fn switch(&self, state: CameraVignette, site: Site, off: bool) -> Result<bool, DetourError> {
        let done = unsafe { kelvaroq_loader::set_short_jump(site.at, site.rel, off) };
        if let Err(error) = &done
            && !self.refused[slot(state)].swap(true, Relaxed)
        {
            tracing::warn!(?state, %error, "camera vignette: the guard no longer switches, the choice waits for the next start");
        }
        done
    }

    fn follow(&self, next: editor::Launch, env: impl Fn(&str) -> Option<String>) {
        for state in [CameraVignette::Aim, CameraVignette::Speed] {
            let Some(site) = self.live(state) else {
                continue;
            };
            let off = camera_off(
                state,
                next,
                env(Effect::Camera(state).switch_name()).as_deref(),
            );
            if let Ok(true) = self.switch(state, site, off) {
                tracing::info!(
                    ?state,
                    off,
                    "camera vignette and metering shift switched while the title runs"
                );
            }
        }
    }
}

static GUARDS: Guards = Guards::new();

const fn slot(state: CameraVignette) -> usize {
    match state {
        CameraVignette::Aim => 0,
        CameraVignette::Speed => 1,
    }
}

/// # Safety
/// `at` is the title's `JNE rel8` of `state`'s guard and `rel` its displacement, whose target lies
/// in the same executable section (`CameraGuard::instructions`); the image stays mapped for the
/// process.
pub unsafe fn arm_camera_vignette(
    state: CameraVignette,
    at: usize,
    rel: u8,
) -> Result<bool, DetourError> {
    let off = camera_vignette_off(state);
    unsafe { kelvaroq_loader::set_short_jump(at, rel, off) }?;
    let _ = GUARDS.sites[slot(state)].set(Site { at, rel });
    Ok(off)
}

pub(super) fn follow(next: editor::Launch) {
    GUARDS.follow(next, |name| std::env::var(name).ok());
    for (&(_, effect), off) in SCREEN_EFFECTS.iter().zip(next.effects_off) {
        if let Effect::Program(shader) = effect {
            kelvaroq_gpu::pipeline::screen_effects::follow(shader, !off);
        }
    }
}

#[cfg(test)]
thread_local! {
    static TEST_LIVE: std::cell::Cell<Option<[bool; 2]>> = const { std::cell::Cell::new(None) };
    static TEST_PROGRAMS_LIVE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn with_live_rows<R>(rows: [bool; 2], f: impl FnOnce() -> R) -> R {
    let was = TEST_LIVE.replace(Some(rows));
    let out = f();
    TEST_LIVE.set(was);
    out
}

#[cfg(test)]
pub(super) fn with_live_programs<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = TEST_PROGRAMS_LIVE.replace(Some(on));
    let out = f();
    TEST_PROGRAMS_LIVE.set(was);
    out
}

pub(super) fn live_row(at: usize) -> bool {
    match SCREEN_EFFECTS.get(at) {
        Some((_, Effect::Camera(state))) => {
            #[cfg(test)]
            if let Some(rows) = TEST_LIVE.get() {
                return rows[slot(*state)];
            }
            GUARDS.live(*state).is_some()
        }
        Some((_, Effect::Program(_))) => {
            #[cfg(test)]
            if let Some(on) = TEST_PROGRAMS_LIVE.get() {
                return on;
            }
            kelvaroq_gpu::pipeline::screen_effects::live()
        }
        None => false,
    }
}

pub fn camera_vignette_off(state: CameraVignette) -> bool {
    let name = Effect::Camera(state).switch_name();
    camera_off(
        state,
        editor::startup(),
        std::env::var(name).ok().as_deref(),
    )
}

fn camera_off(state: CameraVignette, launch: editor::Launch, value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some("0") => true,
        Some("1") => false,
        _ => SCREEN_EFFECTS
            .iter()
            .zip(launch.effects_off)
            .any(|((_, e), off)| *e == Effect::Camera(state) && off),
    }
}

pub(super) fn motion_blur_value(text: &str) -> Option<f64> {
    match text.trim() {
        "0" => Some(0.0),
        "1" => Some(1.0),
        _ => None,
    }
}
