// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{PadState, kbm_ignore};
use crate::settings::bindings::{Action, MOUSE_BUTTONS};
use crate::settings::profile_text::MouseSettings;

mod cursor;
#[cfg(any(windows, test))]
mod focus;
pub mod gestures;
#[cfg(any(windows, test))]
mod lean;
pub mod menus;
mod motion;
mod raw;
pub mod title;
pub(crate) mod turn;
pub(crate) mod zoom;

use cursor::{Cursor, client_cursor};
use motion::AtomicPair;

pub use title::install;

fn forced() -> Option<bool> {
    static F: LazyLock<Option<bool>> = LazyLock::new(|| {
        let v = std::env::var("KELVAROQ_MOUSE").ok()?;
        match v.trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" => Some(true),
            "0" | "off" | "false" => Some(false),
            _ => None,
        }
    });
    if cfg!(test) { None } else { *F }
}

pub(crate) fn forced_by_switch() -> bool {
    forced().is_some()
}

pub fn enabled() -> bool {
    !super::harness::real_input_kept() && forced().unwrap_or_else(|| crate::settings::profile::current().mouse.enabled)
}

fn off(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

static FOCUS_RESTORE: LazyLock<bool> = LazyLock::new(|| !off("KELVAROQ_FOCUS_RESTORE"));

fn effective(s: MouseSettings) -> MouseSettings {
    static F: LazyLock<(Option<u16>, Option<bool>)> = LazyLock::new(|| {
        let mut probe = MouseSettings::default();
        let sens = std::env::var("KELVAROQ_MOUSE_SENS").ok().map(|v| {
            probe.read_line("sensitivity", &v);
            probe.sensitivity
        });
        let invert = std::env::var("KELVAROQ_MOUSE_INVERT_Y").ok().and_then(|v| match v.trim() {
            "1" | "on" | "true" => Some(true),
            "0" | "off" | "false" => Some(false),
            _ => None,
        });
        (sens, invert)
    });
    let (sens, invert) = if cfg!(test) { (None, None) } else { *F };
    MouseSettings { sensitivity: sens.unwrap_or(s.sensitivity), invert_y: invert.unwrap_or(s.invert_y), ..s }
}

static LIVE_SENSITIVITY: AtomicU32 = AtomicU32::new(0x3f80_0000);
static LIVE_INVERT: AtomicBool = AtomicBool::new(false);

fn live() -> MouseSettings {
    MouseSettings {
        sensitivity: (f32::from_bits(LIVE_SENSITIVITY.load(Ordering::Relaxed)) * 100.0).round() as u16,
        invert_y: LIVE_INVERT.load(Ordering::Relaxed),
        enabled: true,
        ..crate::settings::profile::current().mouse
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiMode {
    #[default]
    World,
    Menu,
    Map,
}

pub const MIN_PRESS: Duration = Duration::from_millis(70);

#[derive(Clone, Debug, Default)]
pub struct Latch {
    down: u32,
    since: [Option<Instant>; 8],
}

impl Latch {
    pub fn note(&mut self, vk: u8, down: bool, now: Instant) {
        let Some(since) = self.since.get_mut(usize::from(vk)) else { return };
        if down {
            self.down |= 1 << vk;
            *since = Some(now);
        } else {
            self.down &= !(1 << vk);
        }
    }

    pub fn down(&self) -> u32 {
        self.down
    }

    pub fn held(&self, now: Instant) -> u32 {
        self.since.iter().enumerate().fold(self.down, |bits, (vk, since)| {
            if since.is_some_and(|t| now.saturating_duration_since(t) < MIN_PRESS) { bits | 1 << vk } else { bits }
        })
    }

    pub fn swallow(&mut self, bits: u32) {
        for (vk, since) in self.since.iter_mut().enumerate() {
            if bits & 1 << vk != 0 {
                *since = None;
            }
        }
    }

    pub fn forget(&mut self) {
        *self = Latch::default();
    }
}

pub fn button_of(msg: u32, wparam: usize) -> Option<(u8, bool)> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    Some(match msg {
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => (0x01, true),
        wm::WM_LBUTTONUP => (0x01, false),
        wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => (0x02, true),
        wm::WM_RBUTTONUP => (0x02, false),
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONDBLCLK => (0x04, true),
        wm::WM_MBUTTONUP => (0x04, false),
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP | wm::WM_XBUTTONDBLCLK => {
            let which = (wparam >> 16) & 0xffff;
            (if which == 2 { 0x06 } else { 0x05 }, msg != wm::WM_XBUTTONUP)
        }
        _ => return None,
    })
}

pub fn buttons_of(bits: u32) -> impl Iterator<Item = u8> {
    MOUSE_BUTTONS.into_iter().filter(move |&vk| bits & 1 << vk != 0)
}

pub fn default_action(vk: u8) -> Option<Action> {
    match vk {
        0x01 => Some(Action::RightTrigger),
        0x02 => Some(Action::LeftTrigger),
        0x04 => Some(Action::RightStickClick),
        _ => None,
    }
}

pub use crate::settings::bindings::{WHEEL_DOWN, WHEEL_UP};

const WHEEL_DELTA: i32 = 120;
pub const WHEEL_PULSE_MS: u64 = 70;
pub const WHEEL_GAP_MS: u64 = 40;
pub const WHEEL_QUEUE_MAX: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct Wheel {
    rest: i32,
    queue: VecDeque<u8>,
    now: Option<(u8, u64)>,
    free_at: u64,
}

impl Wheel {
    pub fn scroll(&mut self, delta: i32) {
        if delta != 0 && self.rest != 0 && (delta < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest = self.rest.saturating_add(delta);
        let key = if self.rest > 0 { WHEEL_UP } else { WHEEL_DOWN };
        let n = (self.rest / WHEEL_DELTA).unsigned_abs() as usize;
        self.rest %= WHEEL_DELTA;
        for _ in 0..n {
            if self.queue.len() < WHEEL_QUEUE_MAX {
                self.queue.push_back(key);
            }
        }
    }

    pub fn poll(&mut self, ms: u64) -> Option<u8> {
        if let Some((key, until)) = self.now {
            if ms < until {
                return Some(key);
            }
            self.now = None;
            self.free_at = until + WHEEL_GAP_MS;
        }
        if ms >= self.free_at
            && let Some(key) = self.queue.pop_front()
        {
            self.now = Some((key, ms + WHEEL_PULSE_MS));
            return Some(key);
        }
        None
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}

pub const STICK_PER_PIXEL: f32 = 0.135;
const LOOK_RELEASE: Duration = Duration::from_millis(40);

#[derive(Clone, Debug, Default)]
pub struct Look {
    velocity: [f32; 2],
    stick: [f32; 2],
    last_motion: Option<Instant>,
}

impl Look {
    pub fn update(&mut self, delta: [i32; 2], now: Instant, elapsed: Duration, per_pixel: f32, invert_y: bool) -> [f32; 2] {
        if delta != [0, 0] {
            self.last_motion = Some(now);
        }
        if self.last_motion.is_none_or(|t| now.saturating_duration_since(t) >= LOOK_RELEASE) {
            *self = Look { last_motion: self.last_motion, ..Look::default() };
            return self.stick;
        }
        let seconds = elapsed.as_secs_f32().max(0.001);
        let weight = 1.0 - (-seconds / 0.020).exp();
        let up = if invert_y { delta[1] as f32 } else { -(delta[1] as f32) };
        for (v, d) in self.velocity.iter_mut().zip([delta[0] as f32, up]) {
            let target = d * per_pixel * 0.008 / seconds;
            *v += weight * (target - *v);
        }
        let length = self.velocity[0].hypot(self.velocity[1]);
        self.stick = if length <= 0.001 {
            [0.0; 2]
        } else {
            let gain = (0.24 + 0.76 * length.min(1.0)) / length;
            self.velocity.map(|v| v * gain)
        };
        self.stick
    }
}

pub const CAMERA_RADIANS_PER_COUNT: f32 = 0.0015;

pub fn camera_turn(dx: i32, dy: i32, zoom: [f32; 2], settings: MouseSettings) -> (f32, f32) {
    let scale = |z: f32| if z.is_finite() && (0.02..=2.0).contains(&z) { z } else { 1.0 };
    let per_count = CAMERA_RADIANS_PER_COUNT * settings.factor();
    let heading = -(dx as f32) * per_count * scale(zoom[0]);
    let pitch = if settings.invert_y { dy as f32 } else { -(dy as f32) } * per_count * scale(zoom[1]);
    (heading, pitch)
}

pub fn camera_turn_now(dx: i32, dy: i32, zoom: [f32; 2]) -> (f32, f32) {
    camera_turn(dx, dy, zoom, live())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraGate {
    Live,
    Menu,
    Wheel,
    Gesture,
}

const CAMERA_STALE_US: u64 = 100_000;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64
}

static STICK_MOTION: AtomicPair = AtomicPair::new();
static CAMERA_MOTION: AtomicPair = AtomicPair::new();
static CAMERA_TOOK_US: AtomicU64 = AtomicU64::new(0);

fn take(motion: &AtomicPair) -> (i32, i32) {
    motion.take()
}

static MOVED_US: AtomicU64 = AtomicU64::new(0);

pub fn moved_within(us: u64) -> bool {
    let at = MOVED_US.load(Ordering::Relaxed);
    at != 0 && now_us().saturating_sub(at) < us
}

static REST: cursor::Rest = cursor::Rest::new();

pub(super) fn pad_played() {
    if cursor::autohide() {
        REST.pad_pressed(now_us());
    }
}

fn add_motion(dx: i32, dy: i32) {
    add_travel([dx, dy], [dx.unsigned_abs(), dy.unsigned_abs()]);
}

fn add_travel([dx, dy]: [i32; 2], travel: [u32; 2]) {
    if kbm_ignore::blocked() {
        return;
    }
    if travel != [0, 0] {
        MOVED_US.store(now_us().max(1), Ordering::Relaxed);
        let counts = |c: u32| i32::try_from(c).unwrap_or(i32::MAX);
        super::prompts::mouse_moved(counts(travel[0]), counts(travel[1]));
    }
    if super::native::pressure::takes_motion(dx, dy) {
        return;
    }
    for motion in [&STICK_MOTION, &CAMERA_MOTION] {
        motion.add(dx, dy);
    }
}

#[cfg(windows)]
static POINTER: AtomicU64 = AtomicU64::new(u64::MAX);

#[cfg(windows)]
fn pointer_moved(lparam: isize) {
    let (x, y) = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let before = POINTER.swap(u64::from(x as u32) << 32 | u64::from(y as u32), Ordering::Relaxed);
    if before != u64::MAX {
        let (was_x, was_y) = ((before >> 32) as u32 as i32, before as u32 as i32);
        super::prompts::mouse_moved(x - was_x, y - was_y);
    }
}

fn drop_motion() {
    take(&STICK_MOTION);
    take(&CAMERA_MOTION);
    *motion::BLEND.lock().unwrap_or_else(|error| error.into_inner()) = motion::Blend::default();
}

pub(super) fn reset_input() {
    reset_world_input();
    menus::reset();
}

fn reset_world_input() {
    set_capture(false);
    drop_motion();
    *state() = State::default();
    *PAD.lock().unwrap_or_else(|e| e.into_inner()) = PadState::default();
    POINTER.store(u64::MAX, Ordering::Relaxed);
    MOVED_US.store(0, Ordering::Relaxed);
    MODE.store(0, Ordering::Relaxed);
    turn::active(false);
}

pub(super) fn refresh_cursor() {
    host::refresh_cursor();
}

pub fn camera_motion(block: usize, gate: CameraGate, engine_ms: u32) -> (i32, i32) {
    let live = !kbm_ignore::blocked() && captured() && gate == CameraGate::Live;
    WARP_LIVE.store(live, Ordering::Relaxed);
    if !live {
        return (0, 0);
    }
    let now = now_us();
    CAMERA_TOOK_US.store(now, Ordering::Relaxed);
    let mut blend = motion::BLEND.lock().unwrap_or_else(|e| e.into_inner());
    blend.take(block, now, engine_ms, || {
        let (dx, dy) = take(&CAMERA_MOTION);
        WARP_TAKEN[0].fetch_add(i64::from(dx), Ordering::Relaxed);
        WARP_TAKEN[1].fetch_add(i64::from(dy), Ordering::Relaxed);
        (dx, dy)
    })
}

static WARP_TAKEN: [std::sync::atomic::AtomicI64; 2] = [const { std::sync::atomic::AtomicI64::new(0) }; 2];
static WARP_PER_COUNT: AtomicU64 = AtomicU64::new(0);
static WARP_LIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn warp_turn_scale(zoom: [f32; 2]) {
    if !kelvaroq_gpu::presentation::framewarp::input::wanted() {
        return;
    }
    let (heading, _) = camera_turn_now(1, 0, zoom);
    let (_, pitch) = camera_turn_now(0, 1, zoom);
    WARP_PER_COUNT.store(u64::from(heading.to_bits()) | u64::from(pitch.to_bits()) << 32, Ordering::Relaxed);
}

pub(super) fn warp_mouse() -> Option<kelvaroq_gpu::presentation::framewarp::input::Mouse> {
    if !captured() {
        return None;
    }
    let fresh = now_us().saturating_sub(CAMERA_TOOK_US.load(Ordering::Relaxed)) <= CAMERA_STALE_US;
    let (x, y) = CAMERA_MOTION.peek();
    let scale = WARP_PER_COUNT.load(Ordering::Relaxed);
    Some(kelvaroq_gpu::presentation::framewarp::input::Mouse {
        pending: [x, y],
        taken: [WARP_TAKEN[0].load(Ordering::Relaxed), WARP_TAKEN[1].load(Ordering::Relaxed)],
        per_count: [f32::from_bits(scale as u32), f32::from_bits((scale >> 32) as u32)],
        live: WARP_LIVE.load(Ordering::Relaxed) && fresh && scale != 0,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickMotion {
    None,
    Velocity,
    Held,
}

pub fn stick_motion(camera_hook: bool, gate: CameraGate) -> StickMotion {
    match gate {
        CameraGate::Gesture => StickMotion::Held,
        CameraGate::Wheel => StickMotion::Velocity,
        _ if !camera_hook => StickMotion::Velocity,
        _ => StickMotion::None,
    }
}

pub fn should_capture(enabled: bool, focused: bool, our_menu: bool, moving: bool, mode: UiMode) -> bool {
    enabled && focused && !our_menu && !moving && mode == UiMode::World
}

pub fn swallow_on_capture(held: u32) -> u32 {
    held
}

const LEFT_RIGHT: u32 = (1 << 0x01) | (1 << 0x02);

pub fn logical_buttons(physical: u32, swapped: bool) -> u32 {
    if !swapped {
        return physical;
    }
    let left = (physical >> 0x01) & 1;
    let right = (physical >> 0x02) & 1;
    (physical & !LEFT_RIGHT) | (right << 0x01) | (left << 0x02)
}

pub fn front_change(msg: u32, wparam: usize) -> Option<bool> {
    front_event(msg, wparam, *FOCUS_RESTORE)
}

fn front_event(msg: u32, wparam: usize, restore: bool) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    match msg {
        wm::WM_ACTIVATEAPP => Some(wparam != 0),
        wm::WM_ACTIVATE => Some((wparam & 0xFFFF) as u32 != wm::WA_INACTIVE),
        wm::WM_KILLFOCUS => Some(false),
        wm::WM_SETFOCUS if restore => Some(true),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontActions {
    pub capture: bool,
    pub release_mouse: bool,
    pub loosen_raw: bool,
}

pub fn front_actions(front: bool) -> FrontActions {
    FrontActions { capture: front, release_mouse: !front, loosen_raw: !front }
}

const RAW_HOLDS: u32 = 0x0100 | 0x0200 | 0x0400 | 0x1000;
const RAW_NOLEGACY: u32 = 0x30;

pub fn raw_flags(front: bool, usage_page: u16, usage: u16, flags: u32) -> u32 {
    if front || usage_page != 0x01 || !matches!(usage, 0x02 | 0x06) {
        return flags;
    }
    let flags = flags & !RAW_HOLDS;
    if flags & RAW_NOLEGACY == RAW_NOLEGACY { flags & !RAW_NOLEGACY } else { flags }
}

pub type ScreenRect = [i32; 4];

pub const CLIP_CHECK: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipCue {
    Poll,
    Resized,
    Placed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipStep {
    Leave,
    Check,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClipWatch {
    last: Option<Instant>,
}

impl ClipWatch {
    pub fn step(&mut self, cue: ClipCue, now: Instant, captured: bool, focused: bool) -> ClipStep {
        if !captured || !focused {
            return ClipStep::Leave;
        }
        if cue == ClipCue::Poll && self.last.is_some_and(|t| now.saturating_duration_since(t) < CLIP_CHECK) {
            return ClipStep::Leave;
        }
        self.last = Some(now);
        ClipStep::Check
    }
}

pub fn clip_to_restore(client: Option<ScreenRect>, screen: ScreenRect, current: Option<ScreenRect>) -> Option<ScreenRect> {
    let [left, top, right, bottom] = client?;
    let kept = [left.max(screen[0]), top.max(screen[1]), right.min(screen[2]), bottom.min(screen[3])];
    if kept[2] <= kept[0] || kept[3] <= kept[1] {
        return None;
    }
    (current != Some(kept)).then_some([left, top, right, bottom])
}

static CAPTURED: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU32 = AtomicU32::new(0);
static MOVING: AtomicBool = AtomicBool::new(false);
static ENABLED_NOW: AtomicBool = AtomicBool::new(false);
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);
static ARROW_SAID: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static RAISED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

fn mode_now() -> UiMode {
    match MODE.load(Ordering::Relaxed) {
        1 => UiMode::Menu,
        2 => UiMode::Map,
        _ => UiMode::World,
    }
}

#[derive(Default)]
struct State {
    latch: Latch,
    swallowed: u32,
    wheel: zoom::Notches,
    look: Look,
    held: gestures::Held,
    last_poll: Option<Instant>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(windows)]
mod host {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    pub(super) fn game() -> HWND {
        kelvaroq_gpu::presentation::window::game_window().map_or(std::ptr::null_mut(), |h| h as HWND)
    }

    pub(super) fn focused() -> bool {
        let game = game();
        !game.is_null() && unsafe { wm::GetForegroundWindow() } == game
    }

    pub(super) fn client_on_screen(hwnd: HWND, inset: bool) -> Option<RECT> {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe {
            if wm::GetClientRect(hwnd, &mut r) == 0 {
                return None;
            }
            let mut tl = POINT { x: r.left, y: r.top };
            let mut br = POINT { x: r.right, y: r.bottom };
            if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 {
                return None;
            }
            if inset && br.x - tl.x > 4 && br.y - tl.y > 4 {
                tl.x += 1;
                tl.y += 1;
                br.x -= 1;
                br.y -= 1;
            }
            Some(RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y })
        }
    }

    pub(super) fn clip(on: bool) {
        let game = game();
        let rect = if on && !game.is_null() {
            client_on_screen(game, true).map(held_in)
        } else {
            None
        };
        unsafe { wm::ClipCursor(rect.as_ref().map_or(std::ptr::null(), |r| r as *const RECT)) };
    }

    fn held_in(client: RECT) -> RECT {
        let client = [client.left, client.top, client.right, client.bottom];
        let [left, top, right, bottom] =
            super::lean::capture_clip(client, desktop(), super::lean::on());
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    pub(super) fn cursor_shown() -> Option<bool> {
        let mut info = wm::CURSORINFO {
            cbSize: size_of::<wm::CURSORINFO>() as u32,
            flags: 0,
            hCursor: std::ptr::null_mut(),
            ptScreenPos: POINT { x: 0, y: 0 },
        };
        (unsafe { wm::GetCursorInfo(&mut info) } != 0).then_some(info.flags & wm::CURSOR_SHOWING != 0)
    }

    pub(super) fn pointer() -> Option<[i32; 2]> {
        let mut at = POINT { x: 0, y: 0 };
        (unsafe { wm::GetCursorPos(&mut at) } != 0).then_some([at.x, at.y])
    }

    pub(super) fn pointer_over_client() -> bool {
        let game = game();
        let Some([x, y]) = pointer() else {
            return false;
        };
        if game.is_null() {
            return false;
        }
        let under = unsafe { wm::WindowFromPoint(POINT { x, y }) };
        if under != game && unsafe { wm::IsChild(game, under) } == 0 {
            return false;
        }
        client_on_screen(game, false)
            .is_some_and(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y))
    }

    pub(super) fn refresh_cursor() {
        let game = game();
        if !game.is_null() {
            let lparam = wm::HTCLIENT as isize | ((wm::WM_MOUSEMOVE as isize) << 16);
            unsafe { wm::PostMessageW(game, wm::WM_SETCURSOR, game as usize, lparam) };
        }
    }

    pub(super) fn desktop() -> super::ScreenRect {
        unsafe {
            let (x, y) = (wm::GetSystemMetrics(wm::SM_XVIRTUALSCREEN), wm::GetSystemMetrics(wm::SM_YVIRTUALSCREEN));
            let (w, h) = (wm::GetSystemMetrics(wm::SM_CXVIRTUALSCREEN), wm::GetSystemMetrics(wm::SM_CYVIRTUALSCREEN));
            [x, y, x.saturating_add(w), y.saturating_add(h)]
        }
    }

    pub(super) fn restore_clip() -> bool {
        let game = game();
        if game.is_null() {
            return false;
        }
        let corners = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let mut clip = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let current = (unsafe { wm::GetClipCursor(&mut clip) } != 0).then_some(corners(clip));
        let client = client_on_screen(game, true).map(held_in).map(corners);
        let Some([left, top, right, bottom]) = super::clip_to_restore(client, desktop(), current) else {
            return false;
        };
        unsafe { wm::ClipCursor(&RECT { left, top, right, bottom }) };
        true
    }

    pub(super) fn async_buttons() -> u32 {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let physical = super::MOUSE_BUTTONS
            .into_iter()
            .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
            .fold(0, |bits, vk| bits | 1 << vk);
        let swapped = unsafe { wm::GetSystemMetrics(wm::SM_SWAPBUTTON) } != 0;
        super::logical_buttons(physical, swapped)
    }

    pub(super) fn release_mouse(hwnd: HWND) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};
        unsafe {
            if !hwnd.is_null() && GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
    }

    static LOOSENED: std::sync::Mutex<Vec<(u16, u16, u32, usize)>> = std::sync::Mutex::new(Vec::new());

    fn register(usage_page: u16, usage: u16, flags: u32, hwnd: HWND) -> bool {
        use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
        let rid = RAWINPUTDEVICE { usUsagePage: usage_page, usUsage: usage, dwFlags: flags, hwndTarget: hwnd };
        let taken = unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } != 0;
        if !taken {
            tracing::warn!(usage_page, usage, flags, error = %std::io::Error::last_os_error(), "mouse: a raw input registration not changed with the front");
        }
        taken
    }

    pub(super) fn raw_follow_front(front: bool) -> usize {
        use windows_sys::Win32::UI::Input::{GetRegisteredRawInputDevices, RAWINPUTDEVICE};
        let _route = super::raw::route_lock();
        let empty = RAWINPUTDEVICE { usUsagePage: 0, usUsage: 0, dwFlags: 0, hwndTarget: std::ptr::null_mut() };
        let mut list = [empty; 32];
        let mut room = list.len() as u32;
        let count = unsafe { GetRegisteredRawInputDevices(list.as_mut_ptr(), &mut room, size_of::<RAWINPUTDEVICE>() as u32) };
        let Some(now) = list.get(..count as usize) else { return 0 };
        let mut loosened = LOOSENED.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = 0;
        if front {
            for (page, usage, flags, window) in loosened.drain(..) {
                let behind = super::raw_flags(false, page, usage, flags);
                let unchanged = now.iter().any(|d| {
                    d.usUsagePage == page && d.usUsage == usage && d.dwFlags == behind && d.hwndTarget as usize == window
                });
                if unchanged && register(page, usage, flags, window as HWND) {
                    changed += 1;
                }
            }
        } else {
            for d in now {
                let behind = super::raw_flags(false, d.usUsagePage, d.usUsage, d.dwFlags);
                if behind != d.dwFlags && register(d.usUsagePage, d.usUsage, behind, d.hwndTarget) {
                    loosened.push((d.usUsagePage, d.usUsage, d.dwFlags, d.hwndTarget as usize));
                    changed += 1;
                }
            }
        }
        changed
    }

    pub(super) fn register_raw(hwnd: HWND) {
        use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
        let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: 0, hwndTarget: hwnd };
        if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mouse: raw input not registered: no motion");
        } else {
            tracing::info!("mouse: raw input registered on the game's window");
        }
    }

    pub(super) fn raw_motion(lparam: isize) -> Option<(i32, i32)> {
        use windows_sys::Win32::UI::Input::{GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE};
        let mut buf = [0u64; 8];
        let mut size = size_of_val(&buf) as u32;
        let read = unsafe { GetRawInputData(lparam as HRAWINPUT, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32) };
        if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
            return None;
        }
        let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
        if raw.header.dwType != RIM_TYPEMOUSE {
            return None;
        }
        let mouse = unsafe { &raw.data.mouse };
        (mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0).then_some((mouse.lLastX, mouse.lLastY))
    }
}

#[cfg(windows)]
fn set_capture(want: bool) -> bool {
    if CAPTURED.swap(want, Ordering::AcqRel) == want {
        return want;
    }
    drop_motion();
    {
        let mut st = state();
        st.look = Look::default();
        st.held = gestures::Held::default();
        st.wheel = zoom::Notches::default();
        if want {
            let held = st.latch.down() | host::async_buttons();
            st.swallowed = swallow_on_capture(held);
            let swallowed = st.swallowed;
            st.latch.swallow(swallowed);
        } else {
            st.swallowed = 0;
        }
    }
    host::clip(want);
    if want && *FOCUS_RESTORE && (!focus::FOCUS.ready() || !host::focused() || !captured()) {
        CAPTURED.store(false, Ordering::Release);
        host::clip(false);
        host::refresh_cursor();
        return false;
    }
    host::refresh_cursor();
    tracing::info!(captured = want, "mouse: capture");
    want
}

#[cfg(windows)]
static CLIP_WATCH: Mutex<ClipWatch> = Mutex::new(ClipWatch { last: None });
#[cfg(windows)]
static CLIPS_PUT_BACK: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
fn keep_clipped(cue: ClipCue, captured: bool, focused: bool) {
    let step = CLIP_WATCH.lock().unwrap_or_else(|e| e.into_inner()).step(cue, Instant::now(), captured, focused);
    let clipped = match step {
        ClipStep::Leave => false,
        ClipStep::Check => {
            let put_back = host::restore_clip();
            if put_back {
                let n = CLIPS_PUT_BACK.fetch_add(1, Ordering::Relaxed) + 1;
                if n <= 8 {
                    tracing::info!(?cue, n, "mouse: the cursor's clip put back");
                } else {
                    tracing::debug!(?cue, n, "mouse: the cursor's clip put back");
                }
            }
            put_back
        }
    };
    if clipped && (!self::captured() || !host::focused()) {
        host::clip(false);
    }
}

#[cfg(windows)]
fn follow_front(hwnd: *mut std::ffi::c_void, front: bool) {
    if *FOCUS_RESTORE && ENABLED_NOW.load(Ordering::Relaxed) {
        focus::FOCUS.change(front);
        if !front {
            POINTER.store(u64::MAX, Ordering::Relaxed);
            *state() = State::default();
            menus::forget();
        }
    }
    let actions = front_actions(front);
    let let_go = !actions.capture && captured();
    if let_go {
        set_capture(false);
    }
    if actions.release_mouse {
        host::release_mouse(hwnd);
    }
    let raw = host::raw_follow_front(!actions.loosen_raw);
    if let_go || raw != 0 {
        tracing::info!(front, capture_let_go = let_go, raw_registrations = raw, "mouse: the game's window's front changed");
    }
}

#[cfg(windows)]
fn pad_last() -> bool {
    super::remap::any_pad() && super::prompts::hands() == super::prompts::Hands::Pad
}

#[cfg(windows)]
fn rest(base: Cursor, msg: u32, lparam: isize, client: bool) -> Cursor {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let on = cursor::autohide();
    if !on {
        return base;
    }
    let asked = if client {
        ((lparam >> 16) & 0xFFFF) as u32
    } else {
        msg
    };
    let press = button_of(asked, 0).is_some_and(|(_, down)| down);
    if (client || msg == wm::WM_MOUSEMOVE || press)
        && let Some(at) = host::pointer()
    {
        REST.seen(at, press, now_us());
    }
    if !client {
        return base;
    }
    let ask = cursor::Ask {
        on,
        client,
        captured: captured(),
        front: host::focused(),
        pad_last: pad_last(),
        still: REST.still(now_us()),
    };
    let shown = cursor::shown(base, ask, host::pointer_over_client);
    if shown != Cursor::Resting
        && let Some(before) = REST.ended()
    {
        unsafe {
            if base == Cursor::Title && !ask.captured && before != 0 && wm::GetCursor().is_null() {
                wm::SetCursor(before as wm::HCURSOR);
            }
        }
    }
    shown
}

#[cfg(windows)]
fn rest_watch() {
    if !cursor::autohide() {
        return;
    }
    let due = REST.still(now_us()) && host::focused() && pad_last();
    if REST.flipped(due) && host::pointer_over_client() {
        host::refresh_cursor();
    }
}

#[cfg(windows)]
pub fn window_message(hwnd: *mut std::ffi::c_void, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let game = hwnd == host::game();
    let blocked = game && kbm_ignore::blocked();
    let client = game && msg == wm::WM_SETCURSOR && (lparam & 0xFFFF) as u32 == wm::HTCLIENT;
    let cursor = if client {
        client_cursor(kelvaroq_gpu::overlay::menu_visible(), blocked)
    } else {
        Cursor::Title
    };
    let cursor = if game {
        rest(cursor, msg, lparam, client)
    } else {
        cursor
    };
    if cursor == Cursor::Menu {
        let before = unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
        let shown_before = host::cursor_shown();
        let mut raised = 0;
        if shown_before == Some(false) {
            while raised < 64 && unsafe { wm::ShowCursor(1) } < 0 {
                raised += 1;
            }
            raised += 1;
            RAISED.fetch_add(raised, Ordering::Relaxed);
        }
        if !ARROW_SAID.swap(true, Ordering::Relaxed) {
            let shown = host::cursor_shown();
            tracing::info!(
                hidden_before = before.is_null(),
                shown_before = ?shown_before,
                raised,
                shown = ?shown,
                "mouse: the arrow over the layer's menu"
            );
        }
        return Some(1);
    }
    if game && RAISED.load(Ordering::Relaxed) > 0 && !kelvaroq_gpu::overlay::menu_visible() {
        let n = RAISED.swap(0, Ordering::Relaxed);
        for _ in 0..n {
            unsafe { wm::ShowCursor(0) };
        }
        tracing::info!(n, "mouse: the cursor's display count lowered back after the layer's menu");
    }
    if game && let Some(front) = front_change(msg, wparam) {
        follow_front(hwnd, front);
    }
    if cursor == Cursor::Resting {
        let before = unsafe { wm::SetCursor(std::ptr::null_mut()) };
        REST.hid(before as usize);
        return Some(1);
    }
    if blocked {
        if msg == wm::WM_EXITSIZEMOVE {
            MOVING.store(false, Ordering::Release);
        }
        if cursor == Cursor::Hidden {
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return Some(1);
        }
        return None;
    }
    if !ENABLED_NOW.load(Ordering::Relaxed) || !game {
        return None;
    }
    raw::register_fallback(hwnd);
    let mode = mode_now();
    let menu = kelvaroq_gpu::overlay::menu_visible();
    if *FOCUS_RESTORE || (!menu && mode == UiMode::World) {
        match msg {
            wm::WM_ENTERSIZEMOVE => {
                MOVING.store(true, Ordering::Release);
                set_capture(false);
            }
            wm::WM_EXITSIZEMOVE => MOVING.store(false, Ordering::Release),
            _ => {}
        }
    }
    if menu || (*FOCUS_RESTORE && !focus::FOCUS.ready()) {
        return None;
    }
    if mode != UiMode::World {
        return match msg {
            wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
                unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
                Some(1)
            }
            wm::WM_KILLFOCUS => {
                state().latch.forget();
                POINTER.store(u64::MAX, Ordering::Relaxed);
                None
            }
            _ => {
                if msg == wm::WM_MOUSEMOVE {
                    pointer_moved(lparam);
                }
                menus::window_message(mode, hwnd, msg, wparam, lparam);
                None
            }
        };
    }
    POINTER.store(u64::MAX, Ordering::Relaxed);
    let now = Instant::now();
    if let Some((vk, down)) = button_of(msg, wparam) {
        if down {
            turn::active(true);
        }
        state().latch.note(vk, down, now);
        return None;
    }
    match msg {
        wm::WM_INPUT => {
            if !raw::active()
                && captured()
                && let Some((dx, dy)) = host::raw_motion(lparam)
            {
                add_motion(dx, dy);
            }
            None
        }
        wm::WM_MOUSEWHEEL => {
            if captured() {
                let delta = i32::from((wparam >> 16) as u16 as i16);
                let delta = if crate::settings::profile::current().mouse.wheel_invert { -delta } else { delta };
                state().wheel.scroll(delta);
            }
            None
        }
        wm::WM_SETCURSOR if captured() && (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            Some(1)
        }
        wm::WM_KILLFOCUS => {
            state().latch.forget();
            None
        }
        wm::WM_ACTIVATEAPP if wparam == 0 => {
            state().latch.forget();
            None
        }
        wm::WM_SIZE | wm::WM_MOVE | wm::WM_DPICHANGED => {
            keep_clipped(ClipCue::Resized, captured(), host::focused());
            None
        }
        wm::WM_WINDOWPOSCHANGED | wm::WM_DISPLAYCHANGE => {
            keep_clipped(ClipCue::Placed, captured(), host::focused());
            None
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sample {
    pub owned: bool,
    pub keys: Vec<u8>,
    pub pad: PadState,
}

#[cfg(windows)]
pub(super) fn sample() -> Sample {
    static MENU_SHOWN: AtomicBool = AtomicBool::new(false);
    let menu = kelvaroq_gpu::overlay::menu_visible();
    if MENU_SHOWN.swap(menu, Ordering::Relaxed) != menu {
        ARROW_SAID.store(false, Ordering::Relaxed);
        host::refresh_cursor();
    }
    rest_watch();
    let on = !kbm_ignore::blocked() && enabled();
    ENABLED_NOW.store(on, Ordering::Relaxed);
    if !on {
        if *FOCUS_RESTORE && !focus::FOCUS.ready() {
            focus::FOCUS.reset();
        }
        turn::active(false);
        if captured() {
            set_capture(false);
        }
        MODE.store(0, Ordering::Relaxed);
        return Sample::default();
    }
    let settings = effective(crate::settings::profile::current().mouse);
    LIVE_SENSITIVITY.store(settings.factor().to_bits(), Ordering::Relaxed);
    LIVE_INVERT.store(settings.invert_y, Ordering::Relaxed);
    let focused = host::focused();
    let our_menu = kelvaroq_gpu::overlay::menu_visible();
    gestures::poll(Instant::now());
    let zoom_live = zoom::poll(Instant::now());
    let gate = title::gate();
    let mode = if our_menu { UiMode::World } else { title::ui_mode() };
    MODE.store(match mode {
        UiMode::World => 0,
        UiMode::Menu => 1,
        UiMode::Map => 2,
    }, Ordering::Relaxed);
    let moving = MOVING.load(Ordering::Acquire);
    let focused = focus::sample(focused, our_menu || moving, mode);
    let captured = set_capture(should_capture(true, focused, our_menu, moving, mode));
    keep_clipped(ClipCue::Poll, captured, focused);
    let now = Instant::now();
    let now_us = now_us();
    if now_us.saturating_sub(CAMERA_TOOK_US.load(Ordering::Relaxed)) > CAMERA_STALE_US {
        take(&CAMERA_MOTION);
    }
    let (dx, dy) = take(&STICK_MOTION);
    let motion = [dx, dy];
    let physical = host::async_buttons();
    if mode != UiMode::World && focused && !our_menu {
        let mut st = state();
        st.look = Look::default();
        st.held = gestures::Held::default();
        st.wheel = zoom::Notches::default();
        st.swallowed = physical;
        return Sample { owned: true, keys: Vec::new(), pad: menus::pad(mode, physical) };
    }
    menus::pad(UiMode::World, physical);
    let mut st = state();
    let elapsed = st.last_poll.map_or(Duration::from_millis(8), |t| now.saturating_duration_since(t));
    st.last_poll = Some(now);
    st.swallowed &= physical | st.latch.down();
    let held = st.latch.held(now) & !st.swallowed;
    static START_MS: LazyLock<Instant> = LazyLock::new(Instant::now);
    let (wheel, zoom_y) = st.wheel.poll(zoom_live, START_MS.elapsed().as_millis() as u64);
    if !captured {
        st.look = Look::default();
        st.held = gestures::Held::default();
        st.wheel = zoom::Notches::default();
        return Sample::default();
    }
    let (factor, invert_y) = (settings.factor(), settings.invert_y);
    let stick = match stick_motion(title::camera_hooked(), gate) {
        StickMotion::Held => {
            st.look = Look::default();
            st.held.update(motion, factor, invert_y)
        }
        StickMotion::Velocity => {
            st.held = gestures::Held::default();
            let per_pixel = STICK_PER_PIXEL * factor;
            st.look.update(motion, now, elapsed, per_pixel, invert_y)
        }
        StickMotion::None => {
            st.look = Look::default();
            st.held = gestures::Held::default();
            [0.0; 2]
        }
    };
    let mut keys: Vec<u8> = buttons_of(held).collect();
    keys.extend(wheel);
    let pad = PadState { left_y: zoom_y, right_x: stick[0], right_y: stick[1], ..PadState::default() };
    Sample { owned: true, keys, pad }
}

static PAD: Mutex<PadState> = Mutex::new(PadState {
    buttons: 0,
    left_trigger: 0.0,
    right_trigger: 0.0,
    left_x: 0.0,
    left_y: 0.0,
    right_x: 0.0,
    right_y: 0.0,
});

#[cfg(windows)]
pub(super) fn with_mouse(held: Vec<u8>) -> Vec<u8> {
    let s = sample();
    *PAD.lock().unwrap_or_else(|e| e.into_inner()) = s.pad;
    with_sample(held, s)
}

pub(super) fn with_sample(mut held: Vec<u8>, s: Sample) -> Vec<u8> {
    if s.owned {
        held.retain(|vk| !MOUSE_BUTTONS.contains(vk));
        for vk in s.keys {
            if !held.contains(&vk) {
                held.push(vk);
            }
        }
    }
    held
}

pub(super) fn pad_now() -> PadState {
    *PAD.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn merge(keys: PadState, mouse: &PadState) -> PadState {
    let or = |key: f32, mouse: f32| if key != 0.0 { key } else { mouse };
    PadState {
        buttons: keys.buttons | mouse.buttons,
        left_trigger: keys.left_trigger.max(mouse.left_trigger),
        right_trigger: keys.right_trigger.max(mouse.right_trigger),
        left_x: keys.left_x,
        left_y: or(keys.left_y, mouse.left_y),
        right_x: or(keys.right_x, mouse.right_x),
        right_y: or(keys.right_y, mouse.right_y),
    }
}
