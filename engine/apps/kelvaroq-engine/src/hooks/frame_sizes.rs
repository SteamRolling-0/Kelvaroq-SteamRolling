// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};

use kelvaroq_game::hooks::GuestFunction;
use kelvaroq_hle::dlss::title_sizes;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

pub(super) fn install(base: usize, sizes: &GuestFunction, live: bool) {
    if !title_sizes::enabled_for_reset(live, super::TAAU_FALLBACK.load(Ordering::Relaxed)) {
        return;
    }
    let hook = frame_sizes as *const () as usize;
    if let Err(error) = unsafe {
        kelvaroq_loader::detour(
            base + sizes.rva,
            sizes.entry,
            sizes.rip_relative,
            hook,
            &ORIGINAL,
        )
    } {
        tracing::warn!(%error, "upscaler: frame sizes hook unavailable, keeping the title's sizes");
    }
}

extern "system" fn frame_sizes(
    rw: *mut i32,
    rh: *mut i32,
    pw: *mut i32,
    ph: *mut i32,
    width: i32,
    height: i32,
) {
    type Sizes = extern "system" fn(*mut i32, *mut i32, *mut i32, *mut i32, i32, i32);
    let original: Sizes = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(rw, rh, pw, ph, width, height);
    unsafe {
        let render = [rw.read(), rh.read()];
        let post = [pw.read(), ph.read()];
        if let Some([[w, h], [display_w, display_h]]) =
            title_sizes::resolve([width, height], render, post)
        {
            rw.write(w);
            rh.write(h);
            pw.write(display_w);
            ph.write(display_h);
        }
    }
}
