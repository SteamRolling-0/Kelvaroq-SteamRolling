// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::panel::pacing::HISTORY;

pub fn unified_metrics() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("KELVAROQ_OVERLAY_METRICS").is_some_and(|v| v == "1")
    });
    *ON
}

pub fn panel_rates() -> Option<String> {
    if !unified_metrics() || !visible() {
        return None;
    }
    let sample = super::panel::system::latest()?;
    let (rendered, ms, displayed) = with_frames(|f| (f.fps, f.frame_ms, f.displayed))?;
    super::panel::ui::rate_text(&sample, rendered, ms, displayed)
}

static ADVANCED: AtomicBool = AtomicBool::new(false);
static OPENS_ADVANCED: AtomicBool = AtomicBool::new(false);
static HIDDEN: AtomicU8 = AtomicU8::new(0);

pub fn configure(advanced: bool, hidden: u8) {
    ADVANCED.store(advanced, Ordering::Relaxed);
    HIDDEN.store(hidden, Ordering::Relaxed);
}

pub fn advanced() -> bool {
    ADVANCED.load(Ordering::Relaxed)
}

pub fn opens_on(advanced: bool) {
    OPENS_ADVANCED.store(advanced, Ordering::Relaxed);
}

pub(crate) fn opens_advanced() -> bool {
    OPENS_ADVANCED.load(Ordering::Relaxed)
}

pub(crate) fn hidden() -> u8 {
    HIDDEN.load(Ordering::Relaxed)
}

static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

fn shows(toggles: u32) -> bool {
    !toggles.is_multiple_of(2)
}

fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let on = std::env::var("KELVAROQ_PERF_OVERLAY").is_ok_and(|v| !matches!(v.trim(), "" | "0"));
    let _ = TOGGLES.compare_exchange(UNREAD, u32::from(on), Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

pub fn visible() -> bool {
    shows(toggles())
}

pub fn toggle() {
    toggles();
    let _frames = lock();
    if !shows(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1)) {
        super::hide_corner();
        super::panel::system::want(0);
    } else {
        super::show_corner();
    }
}

static SECOND: [AtomicU32; 3] = [const { AtomicU32::new(0x7fc0_0000) }; 3];

pub(crate) fn second(cpu_ms: f64, gpu_ms: f64, busy_percent: f64) {
    for (slot, v) in SECOND.iter().zip([cpu_ms, gpu_ms, busy_percent]) {
        slot.store((v as f32).to_bits(), Ordering::Relaxed);
    }
    super::presents::second();
}

pub(crate) fn per_second() -> [Option<f32>; 3] {
    SECOND.each_ref().map(|v| Some(f32::from_bits(v.load(Ordering::Relaxed))).filter(|v| v.is_finite()))
}

static CARD: [AtomicU32; 2] = [const { AtomicU32::new(0x7fc0_0000) }; 2];

pub(crate) fn card(mean: Option<[f32; 2]>) {
    super::limiter::load::card(mean.map(|v| v[0]));
    for (slot, v) in CARD.iter().zip(mean.unwrap_or([f32::NAN; 2])) {
        slot.store(v.to_bits(), Ordering::Relaxed);
    }
}

pub(crate) fn card_time() -> [Option<f32>; 2] {
    CARD.each_ref().map(|v| Some(f32::from_bits(v.load(Ordering::Relaxed))).filter(|v| v.is_finite()))
}

pub(crate) struct Frames {
    toggles: u32,
    pub times: VecDeque<f32>,
    last: Option<Instant>,
    timed: Option<u64>,
    window: (Instant, u32, u64),
    pub fps: f32,
    pub frame_ms: f32,
    pub displayed: f32,
    pub revision: u64,
}

static FRAMES: Mutex<Option<Frames>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Frames>> {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(feature = "menu-captures")]
pub(in crate::overlay) fn capture_frames() {
    *lock() = Some(Frames {
        toggles: 0,
        times: (0..160).map(|i| 16.0 + (i % 5) as f32 * 0.3).collect(),
        last: None,
        timed: None,
        window: (Instant::now(), 0, 0),
        fps: 60.0,
        frame_ms: 16.67,
        displayed: 60.0,
        revision: 1,
    });
    second(5.2, 0.0, 70.0);
    card(Some([10.4, 12.0]));
}

#[cfg(test)]
pub(crate) fn frames_for_tests(times: &[f32]) {
    let now = Instant::now();
    *lock() = Some(Frames {
        toggles: 1,
        times: times.iter().copied().collect(),
        last: Some(now),
        timed: None,
        window: (now, 0, 0),
        fps: 0.0,
        frame_ms: 0.0,
        displayed: 0.0,
        revision: 1,
    });
}

pub(crate) fn with_frames<R>(f: impl FnOnce(&Frames) -> R) -> Option<R> {
    lock().as_ref().map(f)
}

pub(crate) fn window(out: &mut Vec<f32>) -> Option<(Instant, Option<u64>)> {
    match lock().as_ref() {
        Some(f) => {
            super::panel::pacing::window(&f.times, out);
            f.last.map(|last| (last, f.timed))
        }
        None => {
            out.clear();
            None
        }
    }
}

fn interval_count(previous: Option<Instant>, unified: bool) -> u32 {
    u32::from(previous.is_some() || !unified)
}

#[test]
fn overlay_metrics_count_complete_intervals_after_opening() {
    assert_eq!(interval_count(None, true), 0);
    assert_eq!(interval_count(Some(Instant::now()), true), 1);
    assert_eq!(interval_count(None, false), 1);
}

pub(crate) fn frame(timed: Option<u64>) {
    super::presents::title_frame();
    super::limiter::tick();
    if !shows(toggles()) {
        return;
    }
    let mut held = lock();
    let t = TOGGLES.load(Ordering::Acquire);
    if !shows(t) {
        return;
    }
    let now = Instant::now();
    let f = held.get_or_insert_with(|| Frames {
        toggles: t,
        times: VecDeque::with_capacity(HISTORY),
        last: None,
        timed: None,
        window: (now, 0, super::presents::shown()),
        fps: 0.0,
        frame_ms: 0.0,
        displayed: 0.0,
        revision: 0,
    });
    if f.toggles != t {
        f.toggles = t;
        f.times.clear();
        f.last = None;
        f.window = (now, 0, super::presents::shown());
        (f.fps, f.frame_ms, f.displayed) = (0.0, 0.0, 0.0);
        f.revision += 1;
    }
    f.timed = timed;
    let previous = f.last.replace(now);
    if let Some(last) = previous {
        if f.times.len() == HISTORY {
            f.times.pop_front();
        }
        f.times.push_back(now.duration_since(last).as_secs_f32() * 1000.0);
    }
    let (since, frames, presents_then) = &mut f.window;
    *frames += interval_count(previous, unified_metrics());
    let elapsed = now.duration_since(*since);
    if elapsed >= Duration::from_millis(500) {
        let presents_now = super::presents::shown();
        f.fps = *frames as f32 / elapsed.as_secs_f32();
        f.frame_ms = elapsed.as_secs_f32() * 1000.0 / *frames as f32;
        f.displayed = presents_now.saturating_sub(*presents_then) as f32 / elapsed.as_secs_f32();
        (*since, *frames, *presents_then) = (now, 0, presents_now);
        f.revision += 1;
    }
    if !super::corner_shown() {
        super::show_corner();
    }
    drop(held);
    super::panel::system::want(if advanced() || super::bench_runs() { 2 } else { 1 });
}

static TRANSLATE: std::sync::OnceLock<fn(&str) -> String> = std::sync::OnceLock::new();

pub fn set_translator(f: fn(&str) -> String) {
    let _ = TRANSLATE.set(f);
}

pub(crate) fn translated(key: &str) -> String {
    TRANSLATE.get().map_or_else(|| key.to_owned(), |f| f(key))
}
