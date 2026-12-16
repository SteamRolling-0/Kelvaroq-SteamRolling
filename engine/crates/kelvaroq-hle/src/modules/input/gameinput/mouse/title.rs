// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use kelvaroq_game::hooks::{GuestFunction, MouseHooks, MouseHud};
use kelvaroq_loader::callhook::{self, Regs};

use super::menus::{self, DragStep};
use super::{CameraGate, UiMode};

mod visibility;

struct Placed {
    base: usize,
    hooks: MouseHooks,
}

static PLACED: OnceLock<Placed> = OnceLock::new();
static LOOK_AFTER: AtomicUsize = AtomicUsize::new(0);
static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static CAMERA_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_ZOOM_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HELPERS_OK: AtomicBool = AtomicBool::new(false);
static MAP_RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static MENUS_ON: AtomicBool = AtomicBool::new(false);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static LOGGED_MAP: AtomicBool = AtomicBool::new(false);
const MAP_UPDATE_STALE_US: u64 = 250_000;
const MAP_DRAG_SENS: f32 = 2.5;

thread_local! {
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

fn now_us() -> u64 {
    super::now_us().max(1)
}

pub fn camera_hooked() -> bool {
    CAMERA_HOOKED.load(Ordering::Acquire)
}

pub fn map_zoom_hooked() -> bool {
    MAP_ZOOM_HOOKED.load(Ordering::Relaxed)
}

fn same(base: usize, f: &GuestFunction) -> bool {
    unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry }
}

pub fn install(blake3_hex: &str, base: usize) {
    install_hooks(blake3_hex, base);
    visibility::init(blake3_hex);
}

fn install_hooks(blake3_hex: &str, base: usize) {
    if !super::enabled() {
        tracing::info!("mouse: off (the settings' [mouse] enabled, or KELVAROQ_MOUSE=1): no hook in the title");
        return;
    }
    super::raw::start();
    let Some(hooks) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.mouse) else {
        tracing::info!("mouse: on; no hooks for this build: its motion is the stand-in pad's right stick, no pointer on the menus");
        return;
    };
    if PLACED.set(Placed { base, hooks }).is_err() {
        return;
    }
    super::gestures::install(base, hooks.gestures);
    super::zoom::install(base, hooks.gestures, hooks.zoom);
    super::turn::install(base, hooks.turn_limit);
    if super::off("KELVAROQ_MOUSE_CAMERA") {
        tracing::info!("mouse: no camera hook (KELVAROQ_MOUSE_CAMERA=0): its motion is the stand-in pad's right stick");
    } else {
        unsafe { install_camera(base, &hooks) };
    }
    if super::off("KELVAROQ_MOUSE_MENUS") {
        tracing::info!("mouse: no map or menus hooks (KELVAROQ_MOUSE_MENUS=0)");
    } else {
        unsafe { install_menus(base, &hooks) };
    }
}

unsafe fn install_camera(base: usize, hooks: &MouseHooks) {
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("mouse: no camera hook, its return stub was not made: {e}");
            return;
        }
    };
    LOOK_AFTER.store(stub, Ordering::Release);
    let f = hooks.look.look_pull;
    match unsafe { callhook::hook_entry(base + f.rva, f.entry, look_entered) } {
        Ok(()) => {
            CAMERA_HOOKED.store(true, Ordering::Release);
            kelvaroq_gpu::presentation::framewarp::input::set_mouse_source(super::warp_mouse);
            tracing::info!(at = format_args!("title+{:#x}", f.rva), "mouse: the camera turned one to one by the captured mouse");
        }
        Err(e) => tracing::warn!("mouse: no camera hook (its entry is not the code expected: {e}); its motion is the stick"),
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    let after = LOOK_AFTER.load(Ordering::Acquire);
    if after == 0 || !ptr_ok(block) || !super::captured() {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = after as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        super::super::hook_stop::lost_return("look_returned");
    };
    unsafe { *slot = ret };
    let Some(placed) = PLACED.get() else {
        return;
    };
    let _ = std::panic::catch_unwind(|| {
        let o = &placed.hooks.look;
        let clock = unsafe { ((placed.base + o.engine_clock) as *const u32).read_unaligned() };
        let (dx, dy) = super::camera_motion(block as usize, gate(), clock);
        let zoom = unsafe {
            let b = block as *const u8;
            [b.add(o.zoom_at).cast::<f32>().read_unaligned(), b.add(o.zoom_at + 4).cast::<f32>().read_unaligned()]
        };
        super::warp_turn_scale(zoom);
        if dx == 0 && dy == 0 {
            return;
        }
        unsafe {
            let b = block as *mut u8;
            let (heading, pitch) = super::camera_turn_now(dx, dy, zoom);
            for (at, turn) in [(o.heading_at, heading), (o.pitch_at, pitch)] {
                let field = b.add(at).cast::<f32>();
                let now = field.read_unaligned();
                field.write_unaligned(if now.is_finite() { now + turn } else { turn });
            }
            b.add(o.weight_at).cast::<f32>().write_unaligned(1.0);
            b.add(o.time_at).cast::<u32>().write_unaligned(clock);
            b.add(o.flag_at).write(1);
        }
    });
}

unsafe fn hud_shown(base: usize, hud: &MouseHud, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        let found = unsafe { (entry as *const u32).read_unaligned() };
        match found.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                unsafe {
                    let component = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(component) {
                        return false;
                    }
                    let vtable = (component as *const u64).read_unaligned();
                    if !ptr_ok(vtable) || ((vtable + hud.state_slot as u64) as *const u64).read_unaligned() != (base + hud.state_function) as u64 {
                        return false;
                    }
                    if ((component + hud.state_at as u64) as *const u8).read() != hud.shown_state
                        || ((component + hud.suppress_at as u64) as *const u16).read_unaligned() != 0
                    {
                        return false;
                    }
                    let visibility = ((component + hud.visibility_at as u64) as *const u32).read_unaligned();
                    return visibility & 2 != 0 || visibility & 1 == 0;
                }
            }
        }
    }
    false
}

pub fn gate() -> CameraGate {
    let Some(placed) = PLACED.get() else {
        return CameraGate::Live;
    };
    if map_active() {
        return CameraGate::Menu;
    }
    let (base, o, hud) = (placed.base, &placed.hooks.look, &placed.hooks.hud);
    let byte = |rva: usize| unsafe { ((base + rva) as *const u8).read() };
    let pointer = |rva: usize| unsafe { ((base + rva) as *const u64).read_unaligned() };
    if byte(o.frontend) != 0 || byte(o.user_pause) != 0 || byte(o.menu_pause) != 0 || byte(o.system_pause) != 0 || pointer(o.local_player) == 0 {
        return CameraGate::Menu;
    }
    let manager = pointer(hud.manager);
    if ptr_ok(manager) {
        let (entries, count) = unsafe {
            (
                ((manager + hud.entries_at as u64) as *const u64).read_unaligned(),
                usize::from(((manager + hud.count_at as u64) as *const u16).read_unaligned()),
            )
        };
        if (1..=4096).contains(&count) && ptr_ok(entries) {
            let shown = |hash: u32| unsafe { hud_shown(base, hud, entries, count, hash) };
            if shown(hud.pause_menu) || shown(hud.shop_menu) {
                return CameraGate::Menu;
            }
            if shown(hud.weapon_wheel) {
                return CameraGate::Wheel;
            }
        }
    }
    if unsafe { ((base + o.other_pause) as *const u32).read_unaligned() } != 0 {
        return CameraGate::Menu;
    }
    let modal = pointer(o.modal_manager);
    if ptr_ok(modal) && unsafe { ((modal + o.modal_count_at as u64) as *const u32).read_unaligned() } != 0 {
        return CameraGate::Menu;
    }
    if super::gestures::on() {
        return CameraGate::Gesture;
    }
    CameraGate::Live
}

pub fn ui_mode() -> UiMode {
    if !MENUS_ON.load(Ordering::Relaxed) {
        return UiMode::World;
    }
    if map_active() {
        return UiMode::Map;
    }
    match gate() {
        CameraGate::Menu => UiMode::Menu,
        CameraGate::Live | CameraGate::Wheel | CameraGate::Gesture => UiMode::World,
    }
}

mod layout {
    pub const HOLDER_WIDGET: u64 = 0x10;
    pub const WIDGET_FLAGS: u64 = 0x148;
    pub const WIDGET_HIDDEN_BIT: u32 = 0x400;
    pub const WIDGET_SHOWN_A: u64 = 0x153;
    pub const WIDGET_SHOWN_B: u64 = 0x155;
    pub const WIDGET_PARENT: u64 = 0x70;
    pub const WIDGET_CHILD_COUNT: u64 = 0x16C;
    pub const WIDGET_CHILDREN: u64 = 0x170;
    pub const HANDLER_ACTIVE: u64 = 0x3C;
    pub const HANDLER_INPUT: u64 = 0x48;
    pub const HANDLER_CAMERA_HOLDER: u64 = 0x30;
    pub const HANDLER_CURSOR_ON: u64 = 0x159;
    pub const CAMERA_VIEWPORT: u64 = 0x1C0;
    pub const CAMERA_PLANE: u64 = 0x308;
    pub const CAMERA_HEADING: u64 = 0x238;
    pub const CAMERA_ZOOM: u64 = 0x314;
    pub const CAMERA_LERP: u64 = 0x350;
    pub const CAMERA_LERP_TIME: u64 = 0x478;
    pub const CAMERA_OPENING: u64 = 0x450;
    pub const CAMERA_INTERIOR: u64 = 0x3CC;
    pub const CAMERA_PULL: u64 = 0x48B;
    pub const MANAGER_INTERIOR_LOCK: u64 = 0x486;
    pub const FOCUS_INPUT: u64 = 0x48;
    pub const FOCUS_INPUT_ACTIVE: u64 = 0x20;
    pub const FOCUS_HOLDER: u64 = 0x30;
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4([f32; 4]);

#[repr(C)]
struct HitTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

impl HitTarget {
    fn widget(widget: u64) -> Self {
        Self { widget, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 }
    }
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    let w = unsafe { ((holder + layout::HOLDER_WIDGET) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    unsafe {
        ptr_ok((w as *const u64).read_unaligned())
            && ((w + layout::WIDGET_FLAGS) as *const u32).read_unaligned() & layout::WIDGET_HIDDEN_BIT == 0
            && ((w + layout::WIDGET_SHOWN_A) as *const u8).read() == 1
            && ((w + layout::WIDGET_SHOWN_B) as *const u8).read() == 1
    }
}

unsafe fn map_handler_bound(base: usize, vtable: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    unsafe {
        (handler as *const u64).read_unaligned() == (base + vtable) as u64
            && ((handler + layout::HANDLER_ACTIVE) as *const u8).read() != 0
            && ptr_ok(((handler + layout::HANDLER_INPUT) as *const u64).read_unaligned())
    }
}

unsafe fn map_active_at(placed: &Placed, handler: u64, cam: u64, recent: bool) -> bool {
    unsafe {
        if !recent || !map_handler_bound(placed.base, placed.hooks.map.handler_vtable, handler) {
            return false;
        }
        let cam = if ptr_ok(cam) && cam & 0x0f == 0 {
            cam
        } else {
            match widget_from_holder(((handler + layout::HANDLER_CAMERA_HOLDER) as *const u64).read_unaligned()) {
                Some(c) => c,
                None => return false,
            }
        };
        widget_visible(cam) && ptr_ok(((cam + layout::CAMERA_VIEWPORT) as *const u64).read_unaligned())
    }
}

pub fn map_active() -> bool {
    let Some(placed) = PLACED.get() else { return false };
    if !MAP_HOOKED.load(Ordering::Relaxed) {
        return false;
    }
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    unsafe {
        map_active_at(placed, LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64, LIVE_MAP_CAM.load(Ordering::Acquire) as u64, recent)
    }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    menus::set_map_cursor_active(false);
    visibility::reset();
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let handler = unsafe { (*regs).rcx };
    let vtable = placed.hooks.map.handler_vtable;
    unsafe {
        if !ptr_ok(handler) || (handler as *const u64).read_unaligned() != (placed.base + vtable) as u64 {
            return;
        }
        if map_handler_bound(placed.base, vtable, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let handler = unsafe { (*regs).rcx };
    unsafe {
        if !map_handler_bound(placed.base, placed.hooks.map.handler_vtable, handler) {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + layout::HANDLER_CAMERA_HOLDER) as *const u64).read_unaligned())
            && cam & 0x0f == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbound(regs: *mut Regs) {
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if super::kbm_ignore::blocked() || ui_mode() != UiMode::Map || !menus::map_cursor_active() {
        return;
    }
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &*regs };
    if !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(menus::cursor_norm());
        if MAP_HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + layout::HANDLER_CURSOR_ON) as *const u8).read() == 0 {
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(placed.base + placed.hooks.map.set_cursor_active.rva);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    let after = MAP_CAM_AFTER.load(Ordering::Relaxed);
    if after == 0 {
        return;
    }
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = after as u64;
}

unsafe fn ensure_map_cursor(placed: &Placed, handler: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    let m = &placed.hooks.map;
    unsafe {
        if ((handler + layout::HANDLER_CURSOR_ON) as *const u8).read() == 0 {
            let init: unsafe extern "C" fn(u64) = std::mem::transmute(placed.base + m.init_cursor.rva);
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(placed.base + m.set_cursor_active.rva);
            init(handler);
            set_active(handler, 1);
        }
    }
}

unsafe fn after_pan_or_zoom(placed: &Placed, handler: u64, cam: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    let m = &placed.hooks.map;
    unsafe {
        ((cam + layout::CAMERA_PULL) as *mut u8).write(2);
        let on_drag_post: unsafe extern "C" fn(u64) = std::mem::transmute(placed.base + m.on_drag_post.rva);
        on_drag_post(cam);
        let manager = ((placed.base + m.manager) as *const u64).read_unaligned();
        if ptr_ok(manager) {
            let reset_idle: unsafe extern "C" fn(u64) = std::mem::transmute(placed.base + m.reset_idle.rva);
            reset_idle(manager);
        }
        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(placed.base + m.mark_panned.rva);
        mark_panned(handler, 1);
    }
}

unsafe fn cancel_pan_lerp(cam: u64) {
    unsafe {
        if ((cam + layout::CAMERA_LERP) as *const u32).read_unaligned() != 0 {
            ((cam + layout::CAMERA_LERP) as *mut u32).write_unaligned(0);
            ((cam + layout::CAMERA_LERP_TIME) as *mut u32).write_unaligned(0);
        }
    }
}

unsafe fn drag_world_delta(placed: &Placed, cam: u64, step: DragStep) -> Option<[f32; 2]> {
    if !MAP_RAYCAST_OK.load(Ordering::Relaxed) || step.prev_norm == step.cur_norm {
        return None;
    }
    let safe = |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    let (a, b) = if safe(step.prev_norm) && safe(step.cur_norm) {
        (step.prev_norm, step.cur_norm)
    } else {
        let dx = (step.cur_norm[0] - step.prev_norm[0]).clamp(-0.8, 0.8);
        let dy = (step.cur_norm[1] - step.prev_norm[1]).clamp(-0.7, 0.7);
        ([0.5 - 0.5 * dx, 0.5 - 0.5 * dy], [0.5 + 0.5 * dx, 0.5 + 0.5 * dy])
    };
    unsafe {
        let viewport = ((cam + layout::CAMERA_VIEWPORT) as *const u64).read_unaligned();
        let plane = ((cam + layout::CAMERA_PLANE) as *const f32).read_unaligned();
        if !ptr_ok(viewport) || !plane.is_finite() {
            return None;
        }
        let to_world: unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8 =
            std::mem::transmute(placed.base + placed.hooks.map.screen_to_world.rva);
        let (pa, pb) = (Vec4([a[0], a[1], 0.0, 0.0]), Vec4([b[0], b[1], 0.0, 0.0]));
        let (mut wa, mut wb) = (Vec4([f32::NAN; 4]), Vec4([f32::NAN; 4]));
        if to_world(viewport, &pa.0, plane, &mut wa.0) == 0 || to_world(viewport, &pb.0, plane, &mut wb.0) == 0 {
            return None;
        }
        let k = MAP_DRAG_SENS / 2.5;
        let (dx, dy) = ((wa.0[0] - wb.0[0]) * k, (wa.0[1] - wb.0[1]) * k);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) && dx.hypot(dy) <= 8_000.0).then_some([dx, dy])
    }
}

pub(super) fn drag_pixels_delta(dx: i32, dy: i32, heading_deg: f32, zoom: f32) -> [f32; 2] {
    let (u, v) = (-(dx as f32), dy as f32);
    let zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let (s, c) = if heading_deg.is_finite() { heading_deg.to_radians().sin_cos() } else { (0.0, 1.0) };
    let k = MAP_DRAG_SENS / zoom;
    [(u * c + v * s) * k, (v * c - u * s) * k]
}

pub(super) fn zoom_factor(wheel: i32) -> f32 {
    1.24_f32.powf((wheel as f32 / 120.0).clamp(-12.0, 12.0))
}

unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        super::super::hook_stop::lost_return("map_cam_returned");
    };
    unsafe { *slot = ret };
    let Some(placed) = PLACED.get() else { return };
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let cam = rax;
    if !ptr_ok(cam) || cam & 0x0f != 0 || !unsafe { map_active_at(placed, handler, cam, true) } {
        let _ = (menus::take_drag(), menus::take_zoom_wheel());
        return;
    }
    LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
    LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
    if super::kbm_ignore::blocked() || ui_mode() != UiMode::Map {
        let _ = (menus::take_drag(), menus::take_zoom_wheel());
        return;
    }
    if !LOGGED_MAP.swap(true, Ordering::Relaxed) {
        tracing::info!("mouse: the map is open, its cursor follows the mouse");
    }
    if unsafe { ((cam + layout::CAMERA_OPENING) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let drag = menus::take_drag();
    let wheel = menus::take_zoom_wheel();
    let follow = menus::map_cursor_active();
    if !follow && drag.is_none() && wheel == 0 {
        unsafe { visibility::observe(handler, follow) };
        return;
    }
    let m = &placed.hooks.map;
    let base = placed.base;
    let _ = std::panic::catch_unwind(|| {
        unsafe {
            if follow && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                ensure_map_cursor(placed, handler);
                ((cam + layout::CAMERA_PULL) as *mut u8).write(2);
                let norm = menus::cursor_norm();
                let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) = std::mem::transmute(base + m.set_cursor_norm.rva);
                let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + m.set_cursor_active.rva);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }
            if let Some(step) = drag {
                ensure_map_cursor(placed, handler);
                cancel_pan_lerp(cam);
                let delta = drag_world_delta(placed, cam, step).unwrap_or_else(|| {
                    let heading = ((cam + layout::CAMERA_HEADING) as *const f32).read_unaligned();
                    let zoom = ((cam + layout::CAMERA_ZOOM) as *const f32).read_unaligned();
                    drag_pixels_delta(step.dx_px, step.dy_px, heading, zoom)
                });
                if delta.iter().all(|d| d.is_finite()) && delta != [0.0, 0.0] {
                    let d = Vec4([delta[0], delta[1], 0.0, 0.0]);
                    let add: unsafe extern "C" fn(u64, *const [f32; 4]) -> u8 = std::mem::transmute(base + m.add_target_delta.rva);
                    let _ = add(cam, &d.0);
                    after_pan_or_zoom(placed, handler, cam);
                }
            }
            if wheel != 0 && MAP_ZOOM_HOOKED.load(Ordering::Relaxed) {
                ensure_map_cursor(placed, handler);
                cancel_pan_lerp(cam);
                if ((cam + layout::CAMERA_INTERIOR) as *const u8).read() != 0 {
                    let manager = ((base + m.manager) as *const u64).read_unaligned();
                    let locked = ptr_ok(manager) && ((manager + layout::MANAGER_INTERIOR_LOCK) as *const u8).read() != 0;
                    if wheel < 0 && !locked && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let set_interior: unsafe extern "C" fn(u64, u8, u8) = std::mem::transmute(base + m.set_interior_mode.rva);
                        let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + m.set_cursor_active.rva);
                        set_interior(cam, 0, 1);
                        set_active(handler, 1);
                        after_pan_or_zoom(placed, handler, cam);
                    }
                } else {
                    let factor = zoom_factor(wheel);
                    if factor.is_finite() && factor > 0.0 {
                        let [x, y] = menus::cursor_norm();
                        let pivot = Vec4([x, y, 0.0, 0.0]);
                        let zoom: unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8 = std::mem::transmute(base + m.zoom_step_pivot.rva);
                        let _ = zoom(cam, factor, &pivot.0);
                        after_pan_or_zoom(placed, handler, cam);
                    }
                }
            }
        }
    });
    unsafe { visibility::observe(handler, follow) };
}

unsafe fn focus_input_active(node: u64) -> bool {
    unsafe {
        ptr_ok(node) && {
            let p = ((node + layout::FOCUS_INPUT) as *const u64).read_unaligned();
            ptr_ok(p) && ((p + layout::FOCUS_INPUT_ACTIVE) as *const u8).read() != 0
        }
    }
}

unsafe fn top_root_widget(mut w: u64) -> u64 {
    for _ in 0..16 {
        let parent = unsafe { ((w + layout::WIDGET_PARENT) as *const u64).read_unaligned() };
        if !ptr_ok(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

unsafe fn widget_bounds(placed: &Placed, w: u64) -> Option<[f32; 4]> {
    let mut rect = Vec4::default();
    unsafe {
        let get: unsafe extern "C" fn(u64, *mut [f32; 4]) = std::mem::transmute(placed.base + placed.hooks.menus.widget_bounds.rva);
        get(w, &mut rect.0);
    }
    (rect.0.iter().all(|v| v.is_finite()) && rect.0[2] > 1e-4 && rect.0[3] > 1e-4).then_some(rect.0)
}

pub(super) fn rect_area_at(rect: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = rect;
    const EPS: f32 = 0.001;
    (w > 0.0 && h > 0.0 && px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS).then_some(w * h)
}

#[derive(Clone, Copy)]
enum Hover {
    Widget {
        mgr: bool,
        root: u64,
        widget: u64,
    },
    ListItem {
        mgr: bool,
        root: u64,
        list: u64,
        list_widget: u64,
        id0: i32,
    },
}

fn consider(best: &mut Option<(f32, Hover)>, area: f32, hover: Hover) {
    if area > 0.0 && best.is_none_or(|(a, _)| area < a) {
        *best = Some((area, hover));
    }
}

unsafe fn hovered_list_item(placed: &Placed, root: u64, px: f32, py: f32, depth: usize) -> Option<(i32, f32)> {
    let menus = &placed.hooks.menus;
    unsafe {
        if depth > 5 || !widget_visible(root) {
            return None;
        }
        let count = ((root + layout::WIDGET_CHILD_COUNT) as *const i32).read_unaligned();
        let children = ((root + layout::WIDGET_CHILDREN) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !ptr_ok(children) {
            return None;
        }
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(placed.base + menus.dynamic_list.rva);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(placed.base + menus.list_item_id.rva);
        let is_list = dyn_list(root) != 0;
        let mut best: Option<(i32, f32)> = None;
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if !widget_visible(child) {
                continue;
            }
            if let Some((id, area)) = hovered_list_item(placed, child, px, py, depth + 1)
                && best.is_none_or(|(_, a)| area < a)
            {
                best = Some((id, area));
            }
            if is_list
                && let Some(bounds) = widget_bounds(placed, child)
                && let Some(area) = rect_area_at(bounds, px, py)
                && best.is_none_or(|(_, a)| area < a)
            {
                let id = item_id0(root, i as i32);
                if id != -1 {
                    best = Some((id, area));
                }
            }
        }
        best
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn walk_focus(placed: &Placed, mgr: bool, root: u64, node: u64, px: f32, py: f32, depth: usize, best: &mut Option<(f32, Hover)>) {
    let menus = &placed.hooks.menus;
    let (children_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, menus.manager_focusable.rva) } else { (0x60, 0x68, 0x1A8, menus.controller_focusable.rva) };
    unsafe {
        if depth > 6 || !focus_input_active(node) {
            return;
        }
        let focusable: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(placed.base + focusable);
        let count = ((node + count_at) as *const u16).read_unaligned() as usize;
        let children = ((node + children_at) as *const u64).read_unaligned();
        if (1..=256).contains(&count) && ptr_ok(children) {
            for i in 0..count {
                let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                if !focus_input_active(child) {
                    continue;
                }
                let Some(w) = widget_from_holder(((child + layout::FOCUS_HOLDER) as *const u64).read_unaligned()) else { continue };
                if !widget_visible(w) {
                    continue;
                }
                let sub = ((child + count_at) as *const u16).read_unaligned();
                if sub > 0 {
                    walk_focus(placed, mgr, root, child, px, py, depth + 1, best);
                }
                if focusable(child) == 0 {
                    continue;
                }
                if ((child + list_at) as *const u32).read_unaligned() != 0 {
                    if let Some((id0, area)) = hovered_list_item(placed, w, px, py, 0) {
                        consider(best, area, Hover::ListItem { mgr, root, list: child, list_widget: w, id0 });
                    }
                } else if sub == 0
                    && let Some(bounds) = widget_bounds(placed, w)
                    && let Some(area) = rect_area_at(bounds, px, py)
                {
                    consider(best, area, Hover::Widget { mgr, root, widget: w });
                }
            }
        } else if ((node + list_at) as *const u32).read_unaligned() != 0
            && focusable(node) != 0
            && let Some(w) = widget_from_holder(((node + layout::FOCUS_HOLDER) as *const u64).read_unaligned())
            && let Some((id0, area)) = hovered_list_item(placed, w, px, py, 0)
        {
            consider(best, area, Hover::ListItem { mgr, root, list: node, list_widget: w, id0 });
        }
    }
}

unsafe extern "C" fn ui_screens_before(regs: *mut Regs) {
    if super::kbm_ignore::blocked() || ui_mode() != UiMode::Menu {
        return;
    }
    let Some([nx, ny]) = menus::take_hover_if_moved() else { return };
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &*regs };
    let count = regs.rcx as u32 as usize;
    let screens = regs.rdx;
    if !(1..=64).contains(&count) || !ptr_ok(screens) {
        return;
    }
    let menus_offsets = &placed.hooks.menus;
    let base = placed.base;
    let _ = std::panic::catch_unwind(|| {
        unsafe {
            let mut best = None;
            for i in 0..count {
                let wrapper = ((screens + (i * 8) as u64) as *const u64).read_unaligned();
                if !ptr_ok(wrapper) {
                    continue;
                }
                let kind = ((wrapper + 8) as *const u8).read();
                let obj = (wrapper as *const u64).read_unaligned();
                if kind > 1 || !focus_input_active(obj) {
                    continue;
                }
                let Some(root_w) = widget_from_holder(((obj + layout::FOCUS_HOLDER) as *const u64).read_unaligned()) else {
                    continue;
                };
                if !widget_visible(root_w) {
                    continue;
                }
                let (px, py) = match widget_bounds(placed, top_root_widget(root_w)) {
                    Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
                    None => (nx, ny),
                };
                walk_focus(placed, kind == 1, obj, obj, px, py, 0, &mut best);
            }
            let Some((_, hover)) = best else { return };
            let set_target = |mgr: bool, root: u64, widget: u64| {
                let (rva, how) = if mgr { (menus_offsets.manager_set_target.rva, 2) } else { (menus_offsets.controller_set_target.rva, 3) };
                let f: unsafe extern "C" fn(u64, *const HitTarget, u32) = std::mem::transmute(base + rva);
                let target = HitTarget::widget(widget);
                f(root, &target, how);
            };
            match hover {
                Hover::Widget { mgr, root, widget } => set_target(mgr, root, widget),
                Hover::ListItem { mgr, root, list, list_widget, id0 } => {
                    if list != root {
                        set_target(mgr, root, list_widget);
                    }
                    let (current, wanted, how, process) = if mgr {
                        (0x190, 0x178, 2, menus_offsets.manager_process_focus.rva)
                    } else {
                        (0x19C, 0x180, 3, menus_offsets.controller_process_focus.rva)
                    };
                    if ((list + current) as *const i32).read_unaligned() != id0 {
                        ((list + wanted) as *mut u32).write_unaligned(id0 as u32);
                        ((list + wanted + 4) as *mut u32).write_unaligned(u32::MAX);
                        let f: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + process);
                        f(list, how, 1);
                    }
                }
            }
        }
    });
}

unsafe fn install_menus(base: usize, hooks: &MouseHooks) {
    MENUS_ON.store(true, Ordering::Release);
    let m = &hooks.map;
    match unsafe { callhook::hook_entry(base + m.update.rva, m.update.entry, map_update_entered) } {
        Ok(()) => {
            let bind = unsafe { callhook::hook_entry(base + m.bind_input.rva, m.bind_input.entry, map_bind_entered) };
            let unbind = if same(base, &m.unbind_input) {
                unsafe { callhook::hook_entry(base + m.unbind_input.rva, &m.unbind_input.entry[..5], map_unbound) }
            } else {
                Ok(())
            };
            let destructor = unsafe { callhook::hook_entry(base + m.destructor.rva, m.destructor.entry, map_unbound) };
            if let Err(e) = bind.and(unbind).and(destructor) {
                tracing::warn!("mouse: a map hook is not in ({e}); the map may keep the mouse a moment longer");
            }
            MAP_HOOKED.store(true, Ordering::Release);
        }
        Err(e) => tracing::warn!("mouse: no map (its update is not the code expected: {e})"),
    }
    if MAP_HOOKED.load(Ordering::Relaxed) && same(base, &m.add_target_delta) {
        match callhook::after_stub(map_cam_returned) {
            Ok(stub) => {
                MAP_CAM_AFTER.store(stub, Ordering::Release);
                match unsafe { callhook::redirect_call(base + m.get_camera_site, base + m.get_camera, map_get_cam_before) } {
                    Ok(()) => {
                        MAP_ZOOM_HOOKED.store(same(base, &m.zoom_step_pivot), Ordering::Release);
                        MAP_RAYCAST_OK.store(same(base, &m.screen_to_world), Ordering::Release);
                        let helpers = [m.set_interior_mode, m.on_drag_post, m.set_cursor_norm, m.init_cursor, m.set_cursor_active, m.mark_panned, m.reset_idle]
                            .iter()
                            .all(|f| same(base, f));
                        MAP_HELPERS_OK.store(helpers, Ordering::Release);
                        if helpers
                            && let Err(e) = unsafe {
                                callhook::redirect_call(
                                    base + m.center_cursor_site,
                                    base + m.set_cursor_norm.rva,
                                    map_center_cursor_before,
                                )
                            }
                        {
                            tracing::warn!("mouse: the map's cursor re-centring is not hooked ({e})");
                        }
                        tracing::info!(
                            zoom = map_zoom_hooked(),
                            raycast = MAP_RAYCAST_OK.load(Ordering::Relaxed),
                            helpers,
                            "mouse: the map's cursor, drag and wheel zoom hooked"
                        );
                    }
                    Err(e) => tracing::warn!("mouse: no map drag (its call is not the code expected: {e})"),
                }
            }
            Err(e) => tracing::warn!("mouse: no map drag (no return stub: {e})"),
        }
    }
    let n = &hooks.menus;
    let fwui = [
        n.widget_bounds,
        n.controller_focusable,
        n.manager_focusable,
        n.dynamic_list,
        n.list_item_id,
        n.controller_process_focus,
        n.controller_set_target,
        n.manager_process_focus,
        n.manager_set_target,
    ]
    .iter()
    .all(|f| same(base, f));
    if !fwui {
        tracing::warn!("mouse: no hover-to-select on the menus (their code is not as expected)");
        return;
    }
    match unsafe { callhook::hook_entry(base + n.screens_loop.rva, n.screens_loop.entry, ui_screens_before) } {
        Ok(()) => tracing::info!("mouse: hover-to-select on the title's menus hooked"),
        Err(e) => tracing::warn!("mouse: no hover-to-select ({e})"),
    }
}
