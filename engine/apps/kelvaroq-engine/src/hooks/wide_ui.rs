// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use kelvaroq_game::hooks::{
    DESIGN, GuestFunction, NO_BORDER, SHOW_ALL, STRETCH, USE_SCISSOR, WideUiSites,
};
use kelvaroq_loader::callhook::{self, Regs};

const SAME_SHAPE: f64 = 0.01;

pub(crate) fn stage_scissor(viewport: [i32; 4]) -> Option<[i32; 4]> {
    let [left, top, width, height] = viewport;
    if width <= 0 || height <= 0 {
        return None;
    }
    let stage = (f64::from(height) * 16.0 / 9.0).round();
    if f64::from(width) <= stage * (1.0 + SAME_SHAPE) {
        return None;
    }
    let stage = stage as i32;
    Some([left + (width - stage) / 2, top, stage, height])
}

pub(crate) fn intersect(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    [left, top, (right - left).max(0), (bottom - top).max(0)]
}

pub(crate) fn widened_design(design: [f32; 2], view: [f32; 2]) -> Option<f32> {
    if design != DESIGN
        || !(view[0].is_finite() && view[1].is_finite())
        || view[0] <= 0.0
        || view[1] <= 0.0
    {
        return None;
    }
    let shape = f64::from(view[0]) / f64::from(view[1]);
    if shape <= 16.0 / 9.0 * (1.0 + SAME_SHAPE) {
        return None;
    }
    Some((f64::from(design[1]) * shape) as f32)
}

fn switch(name: &str) -> bool {
    std::env::var_os(name).is_none_or(|v| v != "0")
}

struct Placed {
    base: usize,
    sites: WideUiSites,
    view_returned: usize,
}

static PLACED: OnceLock<Placed> = OnceLock::new();

thread_local! {
    static VIEW_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static LAYOUT: RefCell<Option<(u64, u64)>> = const { RefCell::new(None) };
}

unsafe fn get<T: Copy>(at: u64) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

unsafe fn put<T>(at: u64, v: T) {
    unsafe { (at as *mut T).write_unaligned(v) }
}

unsafe extern "C" fn view_update_entered(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &mut *regs };
    let movie = regs.rcx;
    if movie == 0 {
        return;
    }
    let s = &placed.sites;
    unsafe {
        if get::<u32>(movie + s.scale_mode_at as u64) != NO_BORDER {
            return;
        }
        let viewport: [i32; 4] = get(movie + s.viewport_at as u64);
        let Some(stage) = stage_scissor(viewport) else {
            return;
        };
        let flags: u32 = get(movie + s.viewport_flags_at as u64);
        let scissor = if flags & USE_SCISSOR != 0 {
            intersect(get(movie + s.scissor_at as u64), stage)
        } else {
            stage
        };
        put(movie + s.scissor_at as u64, scissor);
        put(movie + s.viewport_flags_at as u64, flags | USE_SCISSOR);
        put(movie + s.scale_mode_at as u64, SHOW_ALL);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(
                "hook: wide interface: a loading screen's art shown whole on its 16:9 stage {scissor:?} of a {}x{} \
                 viewport (KELVAROQ_LOAD_ART_STAGE=0: zoomed to cover it, as the title has it)",
                viewport[2],
                viewport[3]
            );
        }
    }
    VIEW_CALLS.with(|c| c.borrow_mut().push((regs.ret, movie)));
    regs.ret = placed.view_returned as u64;
}

unsafe extern "C" fn view_update_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, movie)) = VIEW_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    unsafe { *slot = ret };
    let Some(placed) = PLACED.get() else { return };
    let at = movie + placed.sites.scale_mode_at as u64;
    unsafe {
        if get::<u32>(at) == SHOW_ALL {
            put(at, NO_BORDER);
        }
    }
}

unsafe extern "C" fn canvas_entered(regs: *mut Regs) {
    let regs = unsafe { &*regs };
    LAYOUT.with(|l| *l.borrow_mut() = Some((regs.rcx, regs.rdx)));
}

unsafe extern "C" fn design_before(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let canvas = unsafe { (*regs).rcx };
    let Some((owner, view)) = LAYOUT.with(|l| l.borrow_mut().take()) else {
        return;
    };
    if canvas == 0 || owner == 0 || view == 0 {
        return;
    }
    let s = &placed.sites;
    unsafe {
        if get::<u8>(canvas + s.own_design_at as u64) == 0 {
            return;
        }
        let fit = get::<u64>(owner + s.fit_at as u64);
        if fit == 0 {
            return;
        }
        let cast: unsafe extern "C" fn(u64) -> u64 =
            std::mem::transmute(placed.base + s.fit_cast.rva);
        let fit = cast(fit);
        if fit == 0 || get::<u32>(fit + s.fit_mode_at as u64) != STRETCH {
            return;
        }
        let at = canvas + s.design_at as u64;
        let design: [f32; 2] = get(at);
        let view: [f32; 2] = get(view);
        let Some(width) = widened_design(design, view) else {
            return;
        };
        put(at, [width, design[1]]);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(
                "hook: wide interface: a full-screen canvas fitted by stretching laid out {width}x{} for a {}x{} viewport \
                 (KELVAROQ_UI_FIT=0: stretched from 3840x2160)",
                design[1],
                view[0],
                view[1]
            );
        }
    }
}

fn same(base: usize, f: &GuestFunction) -> bool {
    unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry }
}

pub fn install(blake3_hex: &str, base: usize, wide: bool) {
    let (art, fit) = (switch("KELVAROQ_LOAD_ART_STAGE"), switch("KELVAROQ_UI_FIT"));
    if !wide {
        return;
    }
    if !art && !fit {
        tracing::info!(
            "hook: wide interface: loading art and canvases as the title has them (both switches 0)"
        );
        return;
    }
    let Some(sites) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.wide_ui)
    else {
        tracing::info!(
            "hook: none for this build (wide interface): its loading art is zoomed on a wide output"
        );
        return;
    };
    let s = &sites;
    let (read, read_bytes) = s.scale_mode_read;
    let read_ok = unsafe {
        std::slice::from_raw_parts((base + read) as *const u8, read_bytes.len()) == read_bytes
    };
    let design_ok = callhook::is_call_to(
        unsafe { std::slice::from_raw_parts((base + s.design_site) as *const u8, 5) },
        base + s.design_site,
        base + s.design_getter,
    );
    if !read_ok
        || !design_ok
        || ![&s.view_update, &s.canvas_layout, &s.fit_cast]
            .into_iter()
            .all(|f| same(base, f))
    {
        tracing::warn!(
            "hook: wide interface: the code is not as expected; loading art and canvases as the title has them"
        );
        return;
    }
    let view_returned = match callhook::after_stub(view_update_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("hook: wide interface: no return stub ({e})");
            return;
        }
    };
    if PLACED
        .set(Placed {
            base,
            sites,
            view_returned,
        })
        .is_err()
    {
        return;
    }
    if art {
        match unsafe {
            callhook::hook_entry(
                base + s.view_update.rva,
                s.view_update.entry,
                view_update_entered,
            )
        } {
            Ok(()) => tracing::info!(
                "hook: wide interface: loading art shown whole on its 16:9 stage (KELVAROQ_LOAD_ART_STAGE=0: zoomed)"
            ),
            Err(e) => tracing::warn!("hook: wide interface: loading art as the title has it ({e})"),
        }
    }
    if fit {
        let placed = unsafe {
            callhook::redirect_call(base + s.design_site, base + s.design_getter, design_before)
        }
        .and_then(|()| unsafe {
            callhook::hook_entry(
                base + s.canvas_layout.rva,
                s.canvas_layout.entry,
                canvas_entered,
            )
        });
        match placed {
            Ok(()) => tracing::info!(
                "hook: wide interface: full-screen canvases fitted at their shape (KELVAROQ_UI_FIT=0: stretched)"
            ),
            Err(e) => tracing::warn!(
                "hook: wide interface: canvases stretched as the title has them ({e})"
            ),
        }
    }
}
