// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dxgi::{DXGI_MWA_NO_ALT_ENTER, IDXGIFactory, IDXGISwapChain3};
use windows::Win32::UI::WindowsAndMessaging::{WM_ACTIVATE, WM_SIZE};
use windows::core::{IUnknown, Interface};

pub(super) fn guard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_ALT_ENTER_GUARD")
            .as_deref()
            .map(str::trim)
            != Ok("0")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Factory {
    Maker,
    System,
    Parent,
}

pub(super) fn told(
    guard: bool,
    maker: Option<usize>,
    system: Option<usize>,
    parent: Option<usize>,
) -> Vec<Factory> {
    if !guard {
        return parent.map(|_| Factory::Parent).into_iter().collect();
    }
    let mut seen: Vec<usize> = Vec::with_capacity(3);
    let mut which = Vec::with_capacity(3);
    for (factory, id) in [
        (Factory::Maker, maker),
        (Factory::System, system),
        (Factory::Parent, parent),
    ] {
        if let Some(id) = id.filter(|id| !seen.contains(id)) {
            seen.push(id);
            which.push(factory);
        }
    }
    which
}

fn identity<T: Interface>(object: &T) -> Option<usize> {
    object
        .cast::<IUnknown>()
        .ok()
        .map(|unknown| unknown.as_raw() as usize)
}

pub(super) fn keep_alt_enter_off(
    hwnd: HWND,
    maker: &IDXGIFactory,
    system: &IDXGIFactory,
    swap_chain: &IDXGISwapChain3,
) {
    let parent = unsafe { swap_chain.GetParent::<IDXGIFactory>() };
    let guard = guard();
    let which = told(
        guard,
        identity(maker),
        identity(system),
        parent.as_ref().ok().and_then(identity),
    );
    if !guard && let Err(e) = &parent {
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            error = %e,
            "window: DXGI still handles Alt+Enter (its full-screen state shows nothing)"
        );
    }
    for factory in which {
        let object = match factory {
            Factory::Maker => maker,
            Factory::System => system,
            Factory::Parent => match &parent {
                Ok(p) => p,
                Err(_) => continue,
            },
        };
        if let Err(e) = unsafe { object.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) } {
            tracing::warn!(
                target: "kelvaroq_gpu::host",
                error = %e,
                factory = ?factory,
                "window: DXGI still handles Alt+Enter (its full-screen state shows nothing)"
            );
        }
    }
}

static CHECK_ASKED: AtomicBool = AtomicBool::new(false);

pub(crate) fn window_event(message: u32) {
    if matches!(message, WM_ACTIVATE | WM_SIZE) && guard() {
        CHECK_ASKED.store(true, Relaxed);
    }
}

fn exclusive_when_asked(asked: &AtomicBool, state: impl FnOnce() -> Option<bool>) -> bool {
    if !asked.load(Relaxed) || !asked.swap(false, Relaxed) {
        return false;
    }
    state() == Some(true)
}

pub(super) fn leave_before_present(swap_chain: &IDXGISwapChain3) {
    let exclusive = exclusive_when_asked(&CHECK_ASKED, || {
        let mut full = windows::core::BOOL(0);
        unsafe { swap_chain.GetFullscreenState(Some(&mut full), None) }.ok()?;
        Some(full.as_bool())
    });
    if !exclusive {
        return;
    }
    if let Err(e) = unsafe { swap_chain.SetFullscreenState(false, None) } {
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            error = %e,
            "window: the swap chain could not leave DXGI's exclusive full screen"
        );
        return;
    }
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "window: the swap chain left DXGI's exclusive full screen"
    );
}
