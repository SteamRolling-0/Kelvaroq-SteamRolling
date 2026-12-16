// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::super::{A, B, DOWN, LEFT_SHOULDER, PadState, RIGHT_SHOULDER, UP, X};
use super::UiMode;

const DRAG_THRESHOLD_SQ: i32 = 16;
const PULSE: Duration = Duration::from_millis(80);
const WHEEL_PULSE: Duration = Duration::from_millis(70);
const WHEEL_GAP: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragStep {
    pub prev_norm: [f32; 2],
    pub cur_norm: [f32; 2],
    pub dx_px: i32,
    pub dy_px: i32,
}

static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static HOVER_SEQ: AtomicU64 = AtomicU64::new(0);
static HOVER_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static ZOOM_WHEEL: AtomicI32 = AtomicI32::new(0);
static DRAG: Mutex<Option<DragStep>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn cursor_norm() -> [f32; 2] {
    [f32::from_bits(CURSOR_X.load(Ordering::Relaxed)), f32::from_bits(CURSOR_Y.load(Ordering::Relaxed))]
}

pub fn take_hover_if_moved() -> Option<[f32; 2]> {
    let seq = HOVER_SEQ.load(Ordering::Acquire);
    (HOVER_TAKEN.swap(seq, Ordering::AcqRel) != seq).then(cursor_norm)
}

pub fn map_cursor_active() -> bool {
    MAP_CURSOR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_map_cursor_active(on: bool) {
    MAP_CURSOR_ACTIVE.store(on, Ordering::Relaxed);
}

pub fn take_zoom_wheel() -> i32 {
    ZOOM_WHEEL.swap(0, Ordering::AcqRel)
}

pub fn take_drag() -> Option<DragStep> {
    lock(&DRAG).take()
}

fn clear_map_inputs() {
    ZOOM_WHEEL.store(0, Ordering::Relaxed);
    *lock(&DRAG) = None;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Held {
    down: bool,
    origin: (i32, i32),
    last: (i32, i32),
    origin_norm: [f32; 2],
    last_norm: [f32; 2],
    dragged: bool,
}

impl Held {
    pub(super) fn press(&mut self, at: (i32, i32), norm: [f32; 2]) {
        *self = Held { down: true, origin: at, last: at, origin_norm: norm, last_norm: norm, dragged: false };
    }

    pub(super) fn moved(&mut self, at: (i32, i32), norm: [f32; 2]) -> Option<((i32, i32), [f32; 2])> {
        if !self.down {
            return None;
        }
        let from = if self.dragged {
            (self.last, self.last_norm)
        } else {
            let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
            if dx * dx + dy * dy < DRAG_THRESHOLD_SQ {
                return None;
            }
            self.dragged = true;
            (self.origin, self.origin_norm)
        };
        self.last = at;
        self.last_norm = norm;
        Some(((at.0 - from.0.0, at.1 - from.0.1), from.1))
    }
}

#[derive(Debug, Default)]
struct Ui {
    mode: UiMode,
    lmb: Held,
    mmb: Held,
    rmb: bool,
    xb1: bool,
    xb2: bool,
    pulses: Vec<(u32, Instant)>,
    wheel_steps: i32,
    wheel_rest: i32,
    wheel_now: Option<(bool, Instant)>,
    wheel_free_at: Option<Instant>,
}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

pub(super) fn reset() {
    let mut ui = lock(&UI);
    *ui = None;
    clear_map_inputs();
    set_map_cursor_active(false);
    HOVER_TAKEN.store(HOVER_SEQ.load(Ordering::Acquire), Ordering::Release);
}

#[cfg(any(windows, test))]
pub(super) fn forget() {
    reset();
}

#[cfg(any(windows, test))]
fn place(norm: [f32; 2]) {
    let moved = cursor_norm() != norm;
    CURSOR_X.store(norm[0].to_bits(), Ordering::Relaxed);
    CURSOR_Y.store(norm[1].to_bits(), Ordering::Relaxed);
    if moved {
        HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(any(windows, test))]
pub(super) fn recenter(mode: UiMode, norm: [f32; 2]) {
    let mut ui = lock(&UI);
    ui.get_or_insert_with(Ui::default).sync(mode);
    place(norm);
    set_map_cursor_active(mode == UiMode::Map);
    if mode != UiMode::Menu {
        HOVER_TAKEN.store(HOVER_SEQ.load(Ordering::Acquire), Ordering::Release);
    }
}

impl Ui {
    fn pulse(&mut self, button: u32) {
        self.pulses.retain(|(b, _)| *b != button);
        self.pulses.push((button, Instant::now()));
    }

    fn sync(&mut self, mode: UiMode) {
        if self.mode != mode {
            *self = Ui { mode, ..Default::default() };
            clear_map_inputs();
            if mode != UiMode::Map {
                set_map_cursor_active(false);
            }
        }
    }
}

pub(super) fn norm_at(x: i32, y: i32, size: (i32, i32), picture: [f32; 4]) -> [f32; 2] {
    let [left, top, width, height] = picture;
    let share = |at: i32, of: i32, from: f32, span: f32| {
        let s = at as f32 / of as f32;
        let s = if span > 0.0 && span.is_finite() && from.is_finite() { (s - from) / span } else { s };
        s.clamp(0.0, 1.0)
    };
    [share(x, size.0, left, width), share(y, size.1, top, height)]
}

#[cfg(windows)]
fn client(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    (unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

#[cfg(windows)]
pub(super) fn window_message(mode: UiMode, hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let mut guard = lock(&UI);
    if super::kbm_ignore::blocked() {
        return false;
    }
    let ui = guard.get_or_insert_with(Ui::default);
    ui.sync(mode);
    if mode == UiMode::World {
        return false;
    }
    let at = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let size = client(hwnd);
    let picture = crate::display::interface_in_window();
    let norm = size.map_or_else(cursor_norm, |s| norm_at(at.0, at.1, s, picture));
    let map = mode == UiMode::Map;
    match message {
        wm::WM_MOUSEMOVE => {
            if size.is_some() {
                place(norm);
            }
            if map {
                set_map_cursor_active(true);
                let step = ui.lmb.moved(at, norm).or_else(|| ui.mmb.moved(at, norm));
                if let Some(((dx, dy), prev)) = step {
                    let mut drag = lock(&DRAG);
                    match drag.as_mut() {
                        Some(s) => {
                            s.cur_norm = norm;
                            s.dx_px = s.dx_px.saturating_add(dx);
                            s.dy_px = s.dy_px.saturating_add(dy);
                        }
                        None => *drag = Some(DragStep { prev_norm: prev, cur_norm: norm, dx_px: dx, dy_px: dy }),
                    }
                }
            }
        }
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => {
            place(norm);
            ui.lmb.press(at, norm);
            if map {
                set_map_cursor_active(true);
            } else {
                ui.pulse(A);
            }
        }
        wm::WM_LBUTTONUP => {
            let was = std::mem::take(&mut ui.lmb);
            if map && was.down && !was.dragged {
                ui.pulse(A);
            }
        }
        wm::WM_MBUTTONDOWN if map => {
            place(norm);
            set_map_cursor_active(true);
            ui.mmb.press(at, norm);
        }
        wm::WM_MBUTTONUP if map => {
            let was = std::mem::take(&mut ui.mmb);
            if was.down && !was.dragged {
                ui.pulse(X);
            }
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => {
            if map {
                set_map_cursor_active(true);
            }
            ui.rmb = true;
            ui.pulse(B);
        }
        wm::WM_RBUTTONUP => ui.rmb = false,
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            let (held, button) = if (wparam >> 16) & 0xffff == 2 { (&mut ui.xb2, RIGHT_SHOULDER) } else { (&mut ui.xb1, LEFT_SHOULDER) };
            *held = down;
            if down {
                ui.pulse(button);
            }
        }
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if map && super::title::map_zoom_hooked() {
                set_map_cursor_active(true);
                ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
            } else {
                ui.wheel_rest += delta;
                let notches = ui.wheel_rest / 120;
                ui.wheel_rest %= 120;
                ui.wheel_steps = (ui.wheel_steps + notches).clamp(-16, 16);
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn pad(mode: UiMode, buttons_held: u32) -> PadState {
    let mut guard = lock(&UI);
    let ui = guard.get_or_insert_with(Ui::default);
    ui.sync(mode);
    if mode == UiMode::World {
        return PadState::default();
    }
    let held = |vk: u32| buttons_held & (1 << vk) != 0;
    if !held(1) {
        ui.lmb = Held::default();
    }
    if !held(2) {
        ui.rmb = false;
    }
    if !held(4) {
        ui.mmb = Held::default();
    }
    if !held(5) {
        ui.xb1 = false;
    }
    if !held(6) {
        ui.xb2 = false;
    }
    let now = Instant::now();
    ui.pulses.retain(|(_, at)| now.duration_since(*at) < PULSE);
    let mut buttons = ui.pulses.iter().fold(0, |v, (b, _)| v | b);
    if mode == UiMode::Menu && ui.lmb.down {
        buttons |= A;
    }
    if ui.rmb {
        buttons |= B;
    }
    if ui.xb1 {
        buttons |= LEFT_SHOULDER;
    }
    if ui.xb2 {
        buttons |= RIGHT_SHOULDER;
    }
    if let Some((_, since)) = ui.wheel_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.wheel_now = None;
        ui.wheel_free_at = Some(now + WHEEL_GAP);
    }
    if ui.wheel_now.is_none() && ui.wheel_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let up = ui.wheel_steps > 0;
        ui.wheel_steps -= if up { 1 } else { -1 };
        ui.wheel_now = Some((up, now));
    }
    let mut pad = PadState { buttons, ..Default::default() };
    if let Some((up, _)) = ui.wheel_now {
        match mode {
            UiMode::Menu => pad.buttons |= if up { UP } else { DOWN },
            _ => {
                if up {
                    pad.right_trigger = 1.0;
                } else {
                    pad.left_trigger = 1.0;
                }
            }
        }
    }
    pad
}
