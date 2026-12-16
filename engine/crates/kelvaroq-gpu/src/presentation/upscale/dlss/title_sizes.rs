// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Console, OWN, TAKEN, UPSCALER_SHIFT, most_scale_for};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

pub(super) const TRACKED: u32 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Off,
    Trace,
    Native,
}

fn parse(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("1") => Mode::Native,
        Some("trace") => Mode::Trace,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| parse(std::env::var("KELVAROQ_X_TITLE_AA_NATIVE").ok().as_deref()))
}

fn native_requested() -> bool {
    static REQUESTED: OnceLock<bool> = OnceLock::new();
    *REQUESTED.get_or_init(|| {
        std::env::var_os("KELVAROQ_NATIVE_TITLE_SIZES").is_some_and(|v| v == "1")
            && std::env::var("KELVAROQ_UPSCALER")
                .is_ok_and(|v| v.trim().eq_ignore_ascii_case("off"))
    })
}

fn native_allowed(requested: bool, console: Console, taau: bool, generating: bool) -> bool {
    requested && !generating && (console == Console::SeriesX || taau)
}

pub(super) fn enabled() -> bool {
    choice() == TRACKED
}

pub fn enabled_for_reset(live: bool, taau: bool) -> bool {
    if live {
        enabled()
    } else {
        native_allowed(
            native_requested(),
            crate::device::console::current(),
            taau,
            super::generating(),
        )
    }
}

pub(super) fn choice() -> u32 {
    choice_for(mode(), crate::device::console::current())
}

fn choice_for(mode: Mode, console: Console) -> u32 {
    if mode != Mode::Off && console == Console::SeriesX {
        TRACKED
    } else {
        OWN
    }
}

fn tracked(taken: u64) -> bool {
    (taken >> UPSCALER_SHIFT) as u32 == TRACKED
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sizes {
    output: [i32; 2],
    render: [i32; 2],
    post: [i32; 2],
}

impl Sizes {
    fn observed_render(self, output: [u32; 2]) -> Option<[u32; 2]> {
        (self.output.map(|n| n as u32) == output && self.render.iter().all(|&n| n > 0))
            .then(|| self.render.map(|n| n as u32))
    }

    fn settled(self, mode: Mode, limit: f32) -> Self {
        self.settled_for(mode, limit, Console::SeriesX)
    }

    fn settled_for(self, mode: Mode, limit: f32, console: Console) -> Self {
        let [w, h] = self.output;
        if mode != Mode::Native
            || limit != 1.0
            || !(1..=2560).contains(&w)
            || !(1..=1440).contains(&h)
        {
            return self;
        }
        let stock = self.output.map(|side| (side as f32 * (2.0 / 3.0)) as i32);
        let full_post = console == Console::SeriesS && self.post == self.output;
        if self.render != stock || (self.post != stock && !full_post) || stock.contains(&0) {
            return self;
        }
        Self {
            render: self.output,
            post: self.output,
            ..self
        }
    }
}

static LAST: Mutex<Option<Sizes>> = Mutex::new(None);

pub fn resolve(output: [i32; 2], render: [i32; 2], post: [i32; 2]) -> Option<[[i32; 2]; 2]> {
    let sizes = Sizes {
        output,
        render,
        post,
    };
    let limit = most_scale_for(output[0], output[1]);
    let applied = if tracked(TAKEN.load(Relaxed)) {
        sizes.settled(mode(), limit)
    } else if native_requested() && super::guard_native_resets() {
        let mode = if super::title_own_scale() == 1.0 && !super::generating() {
            Mode::Native
        } else {
            Mode::Trace
        };
        sizes.settled_for(mode, limit, crate::device::console::current())
    } else {
        return None;
    };
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(applied);
    tracing::info!(
        ?output, ?render, ?post, native = applied != sizes,
        scene = ?applied.render, display = ?applied.post,
        "upscaler: title AA sizes"
    );
    (applied != sizes).then_some([applied.render, applied.post])
}

pub fn render(output: Option<[u32; 2]>) -> Option<[u32; 2]> {
    if !(tracked(TAKEN.load(Relaxed)) || native_requested() && super::guard_native_resets()) {
        return None;
    }
    let sizes = (*LAST.lock().unwrap_or_else(|e| e.into_inner()))?;
    sizes.observed_render(output?)
}
