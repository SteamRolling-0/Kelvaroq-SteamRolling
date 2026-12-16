// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::hooks::{ReflectionSites, find_build_hooks};
use kelvaroq_hle::device::console;
use kelvaroq_hle::reflections::{Direct, Grid, detach_borrowed};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEARDOWN: AtomicUsize = AtomicUsize::new(0);
static LISTS: OnceLock<[[usize; 2]; 2]> = OnceLock::new();

unsafe fn detach_lists([first, second]: [[usize; 2]; 2]) {
    for layer in 0..3 {
        unsafe {
            let slots = first.map(|a| (a as *mut usize).add(layer));
            let original = slots.map(|p| p.read());
            let mut pair = original;
            detach_borrowed(
                &mut pair,
                second.map(|a| (a as *const usize).add(layer).read()),
            );
            if pair != original {
                for (p, value) in slots.into_iter().zip(pair) {
                    p.write(value);
                }
            }
        }
    }
}

extern "system" fn teardown() -> usize {
    unsafe {
        if let Some(lists) = LISTS.get() {
            detach_lists(*lists);
        }
        let original: extern "system" fn() -> usize =
            std::mem::transmute(TEARDOWN.load(Ordering::Acquire));
        original()
    }
}

fn selector(sites: &ReflectionSites, value: u8) -> Option<[u8; 7]> {
    let (at, [0x0F, 0x97, 0x05, a, b, c, d]) = sites.update else {
        return None;
    };
    let disp = i32::from_le_bytes([a, b, c, d]);
    let target = (at + 7).checked_add_signed(disp as isize)?;
    (target == sites.upscale).then_some([0xC6, 0x05, a, b, c, d, value])
}

unsafe fn place(
    base: usize,
    sites: &ReflectionSites,
    model: console::Console,
    mode: Direct,
) -> Result<(), &'static str> {
    if LISTS.get().is_some() {
        return Err("reflection grid already installed");
    }
    let shifts = sites.shifts.map(|rva| (base + rva) as *mut [u32; 3]);
    let upscale = (base + sites.upscale) as *mut u8;
    let current = unsafe {
        Grid {
            shifts: shifts.map(|p| p.read()),
            upscale: upscale.read(),
        }
    };
    let grid = current
        .direct(model, mode)
        .ok_or("unsupported console or grid")?;
    let (at, old) = sites.update;
    let new = selector(sites, grid.upscale).ok_or("unknown selector store")?;
    if unsafe { ((base + at) as *const [u8; 7]).read() } != old {
        return Err("selector store changed");
    }
    let f = sites.teardown;
    unsafe {
        kelvaroq_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            teardown as *const () as usize,
            &TEARDOWN,
        )
        .map_err(|_| "tile list teardown unavailable")?;
        kelvaroq_loader::patch(base + at, &old, &new).map_err(|_| "selector unavailable")?;
        LISTS.get_or_init(|| sites.lists.map(|row| row.map(|rva| base + rva)));
        if grid.shifts != current.shifts {
            for (dst, row) in shifts.into_iter().zip(grid.shifts) {
                dst.write(row);
            }
        }
        upscale.write(grid.upscale);
    }
    Ok(())
}

pub(crate) fn install(blake3_hex: &str, base: usize) {
    let full = std::env::var("KELVAROQ_RT_SPECULAR_FULL").ok();
    let fix = std::env::var("KELVAROQ_SPEC_LATTICE_FIX").ok();
    let mode = Direct::for_start(
        full.as_deref(),
        fix.as_deref(),
        kelvaroq_hle::settings::fixed_ultra_gi(),
    );
    let active = mode.and_then(|mode| {
        let result = find_build_hooks(blake3_hex)
            .and_then(|h| h.reflections.as_ref())
            .ok_or("unsupported build")
            .and_then(|sites| unsafe { place(base, sites, console::current(), mode) });
        match result {
            Ok(()) => Some(mode),
            Err(why) => {
                tracing::warn!(why, "reflections: keeping the title's grid");
                None
            }
        }
    });
    let state = if active == Some(Direct::AllLevels) {
        "on, direct resolve at render size"
    } else {
        "off"
    };
    tracing::info!("reflections: KELVAROQ_RT_SPECULAR_FULL {state}");
    tracing::info!(
        active = active == Some(Direct::FixedUltra),
        "reflections: KELVAROQ_SPEC_LATTICE_FIX"
    );
}
