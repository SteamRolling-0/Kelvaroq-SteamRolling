// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

use kelvaroq_game::hooks::MapCursorStage;
use kelvaroq_game::output;
use kelvaroq_gpu::device::console::{self, Console};

use super::{LIVE_MAP_HANDLER, MAP_HELPERS_OK, layout, menus};
use crate::display;
use crate::modules::input::gameinput::prompts::{self, Hands};

static LAST: OnceLock<Mutex<Option<Transition>>> = OnceLock::new();

fn requested(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub(super) fn init(hash: &str) {
    let requested = requested(
        std::env::var("KELVAROQ_MAP_VISIBILITY_DIAG")
            .ok()
            .as_deref(),
    );
    if requested
        && MAP_HELPERS_OK.load(Ordering::Acquire)
        && kelvaroq_game::hooks::find_build_hooks(hash)
            .and_then(|h| h.map_stage)
            .is_some()
    {
        LAST.get_or_init(|| Mutex::new(None));
    }
    tracing::info!(
        requested,
        enabled = LAST.get().is_some(),
        "mouse: KELVAROQ_MAP_VISIBILITY_DIAG (requires the map camera and cursor helpers)"
    );
}

pub(super) fn reset() {
    if let Some(last) = LAST.get() {
        *last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Geometry {
    client: [u32; 2],
    output: [u32; 2],
    canvas: [u32; 2],
    picture: [u32; 4],
    interface: [u32; 4],
}

impl Geometry {
    fn new(
        client: [u32; 2],
        output: [u32; 2],
        stage: Option<[u32; 2]>,
        picture: [f32; 4],
        interface: [f32; 4],
    ) -> Self {
        let pixels = |shares: [f32; 4]| {
            std::array::from_fn(|i| (shares[i] * client[i % 2] as f32).round() as u32)
        };
        Self {
            client,
            output,
            canvas: stage.unwrap_or(output),
            picture: pixels(picture),
            interface: pixels(interface),
        }
    }

    fn current() -> Option<Self> {
        let series_s = console::current() == Console::SeriesS;
        let output = display::title_output().unwrap_or_else(|| output::console_output(series_s));
        let stage = display::title_stage()
            .or_else(|| output::legacy_ui(series_s, output).then_some(output::LEGACY_UI_SIZE));
        Some(Self::new(
            display::window_size()?,
            output,
            stage,
            display::picture_in_window(),
            display::interface_in_window(),
        ))
    }

    fn aim(self, norm: [f32; 2]) -> Aim {
        if !norm.iter().all(|v| v.is_finite()) {
            return Aim::Unknown;
        }
        let mut centre = true;
        let mut edge = false;
        for (i, n) in norm.into_iter().enumerate() {
            let at = self.picture[i] as f32 + n * self.picture[i + 2] as f32;
            let start = self.interface[i] as f32;
            let end = start + self.interface[i + 2] as f32;
            if at < start || at >= end {
                return Aim::Outside;
            }
            edge |= at.round() == start || at.round() >= end - 1.0;
            centre &= (n - 0.5).abs() * self.output[i] as f32 <= 1.0;
        }
        if centre {
            Aim::Centre
        } else if edge {
            Aim::Edge
        } else {
            Aim::Inside
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Aim {
    Centre,
    Edge,
    Inside,
    Outside,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Transition {
    geometry: Geometry,
    fullscreen: bool,
    aspect: display::Aspect,
    centred: bool,
    last_input: Hands,
    follow_mouse: bool,
    arrow: Option<bool>,
    reticle_requested: bool,
    aim: Aim,
}

impl Transition {
    fn changed(self, last: &mut Option<Self>) -> bool {
        last.replace(self) != Some(self)
    }
}

unsafe fn cursor(handler: u64) -> ([f32; 2], bool) {
    unsafe {
        (
            ((handler + MapCursorStage::NORM_AT) as *const [f32; 2]).read_unaligned(),
            ((handler + layout::HANDLER_CURSOR_ON) as *const u8).read() != 0,
        )
    }
}

/// # Safety
/// Called on the map thread for the handler checked at the start of this update.
pub(super) unsafe fn observe(handler: u64, follow_mouse: bool) {
    let Some(last) = LAST.get() else { return };
    if LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64 != handler {
        return;
    }
    let (norm, reticle_requested) = unsafe { cursor(handler) };
    let Some(geometry) = Geometry::current() else {
        return;
    };
    #[cfg(windows)]
    let arrow = super::super::host::cursor_shown();
    #[cfg(not(windows))]
    let arrow = None;

    let state = Transition {
        geometry,
        fullscreen: display::fullscreen(),
        aspect: display::aspect(),
        centred: display::interface_centred(),
        last_input: prompts::hands(),
        follow_mouse,
        arrow,
        reticle_requested,
        aim: geometry.aim(norm),
    };
    if !state.changed(&mut last.lock().unwrap_or_else(|e| e.into_inner())) {
        return;
    }
    tracing::info!(
        client = ?geometry.client,
        output = ?geometry.output,
        canvas = ?geometry.canvas,
        picture = ?&geometry.picture[2..],
        clip = ?&geometry.interface[2..],
        fullscreen = state.fullscreen,
        aspect = ?state.aspect,
        wide_ui = ?display::wide_ui(),
        centred = state.centred,
        last_input = ?state.last_input,
        follow_mouse,
        system_cursor = ?arrow,
        reticle_requested,
        aim_in_interface = ?state.aim,
        norm = ?norm,
        mouse_norm = ?follow_mouse.then(menus::cursor_norm),
        "mouse: map visibility"
    );
}
