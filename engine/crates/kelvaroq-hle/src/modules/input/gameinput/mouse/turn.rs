// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

use kelvaroq_game::hooks::PatchedLoad;

static MOUSE_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn active(on: bool) {
    MOUSE_ACTIVE.store(on, Ordering::Release);
}

fn requested(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn turn_stub(active: usize, clamp: usize) -> Vec<u8> {
    let mut stub = Vec::with_capacity(44);
    stub.extend([0x9C, 0x50]);
    stub.extend([0x48, 0xB8]);
    stub.extend((active as u64).to_le_bytes());
    stub.extend([
        0x80, 0x38, 0x00, 0x75, 0x05, 0x58, 0x9D, 0x77, 0x04, 0xC3, 0x58, 0x9D, 0xC3,
    ]);
    stub.extend([0x48, 0x8D, 0x64, 0x24, 0x08, 0xFF, 0x25, 0, 0, 0, 0]);
    stub.extend((clamp as u64).to_le_bytes());
    stub
}

fn clamp_target(base: usize, site: &PatchedLoad) -> Option<usize> {
    if site.old.len() != 6 || site.old[..2] != [0x0F, 0x87] {
        return None;
    }
    let displacement = i32::from_le_bytes(site.old[2..6].try_into().ok()?);
    (base + site.rva + site.old.len()).checked_add_signed(displacement as isize)
}

pub(super) fn install(base: usize, site: Option<PatchedLoad>) {
    if !requested(
        std::env::var("KELVAROQ_MOUSE_TURN_UNCLAMPED")
            .ok()
            .as_deref(),
    ) {
        tracing::info!(
            "mouse: the guest camera turn clamp stays in force (KELVAROQ_MOUSE_TURN_UNCLAMPED=0)"
        );
        return;
    }
    let Some(site) = site else {
        tracing::info!("mouse: no camera turn clamp site for this build");
        return;
    };
    let Some(clamp) = clamp_target(base, &site) else {
        tracing::warn!(
            at = format_args!("title+{:#x}", site.rva),
            "mouse: unexpected camera turn branch; no patch"
        );
        return;
    };
    active(false);
    let stub = turn_stub(MOUSE_ACTIVE.as_ptr() as usize, clamp);
    match unsafe { kelvaroq_loader::call_stub(base + site.rva, site.old, &stub) } {
        Ok(()) => tracing::info!(
            at = format_args!("title+{:#x}", site.rva),
            "mouse: camera turn clamp bypassed only for mouse input"
        ),
        Err(error) => {
            tracing::warn!(at = format_args!("title+{:#x}", site.rva), error = %error, "mouse: camera turn clamp left unchanged")
        }
    }
}
