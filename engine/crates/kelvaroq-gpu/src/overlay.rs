// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod adapter;
pub mod badge;
pub(crate) mod bench;
pub(crate) mod curtain;
pub use curtain::{prep_override, set_prep_fullscreen};
pub(crate) mod design;
pub mod gauge;
pub(crate) mod keep_sign;
mod kit;
pub mod limiter;
pub mod menu;
pub mod notice;
pub(crate) mod panel;
pub mod perf;
pub(crate) mod presents;
pub(crate) mod upscaling;
pub use crate::presentation::display::{fullscreen, toggle_fullscreen};
pub use crate::host::menu_pointer;

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

static WHEEL: AtomicI32 = AtomicI32::new(0);

pub fn menu_visible() -> bool {
    SHOWN[Place::Middle as usize].load(Ordering::Acquire)
}

pub fn menu_wheel() -> i32 {
    let delta = WHEEL.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| Some(v % 120)).unwrap_or_default();
    delta / 120
}

pub(crate) fn wheel(delta: i32) -> bool {
    if !menu_visible() {
        return false;
    }
    WHEEL.fetch_add(delta, Ordering::Relaxed);
    true
}

static SIMPLE_CLOSE: AtomicBool = AtomicBool::new(false);

pub fn set_simple_close(enabled: bool) {
    SIMPLE_CLOSE.store(enabled, Ordering::Relaxed);
}

pub fn panel_cycle(now: Option<bool>, first: bool, simple_close: bool) -> Option<bool> {
    match now {
        None => Some(first),
        Some(view) if view == first && (first || !simple_close) => Some(!first),
        Some(_) => None,
    }
}

static SIMPLE_OPACITY: AtomicU8 = AtomicU8::new(88);
static OPACITY: AtomicU8 = AtomicU8::new(88);
static BLENDING: AtomicBool = AtomicBool::new(true);

fn background_levels(percent: u8, simple_background: bool) -> (u8, u8) {
    let simple = if simple_background {
        percent.min(100)
    } else {
        0
    };
    (simple, percent.clamp(40, 100))
}

pub fn set_background(percent: u8, simple_background: bool) {
    let (simple, other) = background_levels(percent, simple_background);
    SIMPLE_OPACITY.store(simple, Ordering::Relaxed);
    OPACITY.store(other, Ordering::Relaxed);
}

pub fn blends() -> bool {
    BLENDING.load(Ordering::Relaxed)
}

static CORNER: AtomicUsize = AtomicUsize::new(0);

pub fn set_corner(corner: usize) {
    CORNER.store(corner.min(3), Ordering::Relaxed);
}

static SIMPLE_TOP_CENTER: AtomicBool = AtomicBool::new(false);

pub fn set_simple_top_center(enabled: bool) {
    SIMPLE_TOP_CENTER.store(enabled, Ordering::Relaxed);
}

static BENCH_PLACE: AtomicUsize = AtomicUsize::new(0);

pub fn set_bench_place(place: usize) {
    BENCH_PLACE.store(place.min(5), Ordering::Relaxed);
}

static PANEL_SCALE: AtomicU8 = AtomicU8::new(100);

pub fn set_panel_scale(percent: u8) {
    PANEL_SCALE.store(percent.clamp(50, 200), Ordering::Relaxed);
}

fn panel_scale() -> f32 {
    f32::from(PANEL_SCALE.load(Ordering::Relaxed)) / 100.0
}

pub fn bench_runs() -> bool {
    bench::enabled()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Curtain = 2,
    Toast = 3,
    Badge = 4,
    Bench = 5,
    Gauge = 6,
}

static SHOWN: [AtomicBool; 7] = [const { AtomicBool::new(false) }; 7];
static ANY: AtomicBool = AtomicBool::new(false);
static CHANGING: Mutex<()> = Mutex::new(());

fn set_shown(place: Place, on: bool) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SHOWN[place as usize].store(on, Ordering::Release);
    ANY.store(SHOWN.iter().any(|s| s.load(Ordering::Acquire)), Ordering::Release);
}

static SHEET: Mutex<Option<(u64, menu::Sheet)>> = Mutex::new(None);
static NUMBER: AtomicU64 = AtomicU64::new(0);

pub fn show_menu(sheet: menu::Sheet) {
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *SHEET.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, sheet));
    set_shown(Place::Middle, true);
}

pub fn hide() {
    set_shown(Place::Middle, false);
}

pub(crate) fn show_corner() {
    set_shown(Place::Corner, true);
}

pub(crate) fn hide_corner() {
    set_shown(Place::Corner, false);
}

pub(crate) fn corner_shown() -> bool {
    SHOWN[Place::Corner as usize].load(Ordering::Acquire)
}

pub(crate) fn shown() -> bool {
    ANY.load(Ordering::Acquire)
}

pub(crate) struct Kept {
    _buffers: Vec<Arc<panel::gpu::Buffer>>,
}

struct Cost {
    since: Option<std::time::Instant>,
    presents: u32,
    total_ns: u64,
    most_ns: u64,
    places: u8,
}

static COST: Mutex<Cost> = Mutex::new(Cost { since: None, presents: 0, total_ns: 0, most_ns: 0, places: 0 });
const COST_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

fn cost(ns: u64, places: u8) {
    let mut c = COST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let since = *c.since.get_or_insert(now);
    c.presents += 1;
    c.total_ns += ns;
    c.most_ns = c.most_ns.max(ns);
    c.places |= places;
    if now.duration_since(since) >= COST_EVERY {
        let names = ["menu", "panel", "curtain", "toast", "badge", "bench"];
        let shown: Vec<&str> = names.iter().enumerate().filter(|(i, _)| c.places & (1 << i) != 0).map(|(_, n)| *n).collect();
        tracing::info!(
            presents = c.presents,
            shown = %shown.join("+"),
            "overlay: the layer's drawing took {:.1} us of the presenting thread a present on average, {:.1} us at most, over {:.0} s",
            c.total_ns as f64 / 1000.0 / f64::from(c.presents.max(1)),
            c.most_ns as f64 / 1000.0,
            now.duration_since(since).as_secs_f64()
        );
        *c = Cost { since: Some(now), presents: 0, total_ns: 0, most_ns: 0, places: 0 };
    }
}

pub(crate) fn record(
    host: &crate::host::Host,
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    back: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<Kept> {
    let began = std::time::Instant::now();
    let places = SHOWN.iter().enumerate().fold(0u8, |m, (i, s)| if s.load(Ordering::Acquire) { m | (1 << i) } else { m });
    crate::diag::card_time::split_engine_list_timing(list, "layer: the overlay");
    let kept = drawn(host, list, back, format, width, height);
    cost(began.elapsed().as_nanos() as u64, places);
    kept
}

fn drawn(
    host: &crate::host::Host,
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    back: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<Kept> {
    let mut kept = Vec::new();
    if curtain::drawn() {
        kept.extend(curtain::record_curtain(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if SHOWN[Place::Toast as usize].load(Ordering::Acquire) {
        kept.extend(notice::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if SHOWN[Place::Badge as usize].load(Ordering::Acquire) {
        kept.extend(badge::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if SHOWN[Place::Gauge as usize].load(Ordering::Acquire) {
        kept.extend(gauge::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if corner_shown() {
        kept.extend(panel::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if SHOWN[Place::Bench as usize].load(Ordering::Acquire) {
        kept.extend(bench::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    if menu_visible() {
        kept.extend(menu::record(host, list, back, format, [width, height]).unwrap_or_default());
    }
    (!kept.is_empty()).then_some(Kept { _buffers: kept })
}
