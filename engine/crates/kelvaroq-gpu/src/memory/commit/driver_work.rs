// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED, D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK,
    D3D12_MEASUREMENTS_ACTION_KEEP_ALL, ID3D12Device6,
};
use windows::core::Interface;

use super::room::{self, Room};

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        super::margin_caps_on() && std::env::var("KELVAROQ_DRIVER_BACKGROUND_HOLD").map_or(true, |v| v.trim() != "0")
    })
}

pub(super) fn held(r: &Room, was: bool) -> bool {
    room::margin_pressed(r.margin_mb, r.limit_mb, was)
}

pub(super) fn ask(r: &Room, was: bool) -> Option<bool> {
    let now = held(r, was);
    (now != was).then_some(now)
}

pub(super) const PERIOD: Duration = Duration::from_millis(250);

static HELD: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);
static CHANGES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static AVAILABLE: AtomicU8 = AtomicU8::new(NOT_ASKED);
static ANSWER: AtomicI32 = AtomicI32::new(0);
const NOT_ASKED: u8 = 0;
const TAKEN: u8 = 1;
const NO_DEVICE6: u8 = 2;
const REFUSED_BY: u8 = 3;

pub(crate) fn state() -> (bool, u64) {
    (HELD.load(Relaxed), CHANGES[0].load(Relaxed))
}

pub(crate) fn availability() -> String {
    if !on() {
        return "off (KELVAROQ_DRIVER_BACKGROUND_HOLD=0)".to_owned();
    }
    match AVAILABLE.load(Relaxed) {
        TAKEN => "the device takes it".to_owned(),
        NO_DEVICE6 => "unavailable: the device has no ID3D12Device6".to_owned(),
        REFUSED_BY => format!("unavailable: the device refuses it, {}", answer_name(ANSWER.load(Relaxed))),
        _ => "not asked yet".to_owned(),
    }
}

pub(super) fn answer_name(code: i32) -> String {
    let name = match code as u32 {
        0x887A_002D => "DXGI_ERROR_SDK_COMPONENT_MISSING, a component of the system the call needs is missing",
        0x887A_0004 => "DXGI_ERROR_UNSUPPORTED",
        0x8000_4001 => "E_NOTIMPL",
        0x8007_0057 => "E_INVALIDARG",
        0x887A_0005 => "DXGI_ERROR_DEVICE_REMOVED",
        _ => "",
    };
    if name.is_empty() { format!("{:#010x}", code as u32) } else { format!("{:#010x} {name}", code as u32) }
}

pub(super) fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    if !on() && !super::reserve::on() {
        return;
    }
    STARTED.call_once(|| {
        let made = std::thread::Builder::new().name("kelvaroq-commit-watch".to_owned()).spawn(|| {
            let mut probed = !on();
            loop {
                if !probed {
                    probed = probe();
                }
                std::thread::sleep(PERIOD);
                let mut r = super::caps::room_now();
                if super::reserve::look(&r) {
                    r = super::caps::room_now();
                }
                if probed && on() && !REFUSED.load(Relaxed) {
                    evaluate(&r);
                }
            }
        });
        if let Err(e) = made {
            tracing::warn!(
                error = %e,
                "commit margin: no thread for the commit reserve and the driver's background work \
                 (KELVAROQ_COMMIT_RESERVE_MB, KELVAROQ_DRIVER_BACKGROUND_HOLD)"
            );
        }
    });
}

fn device6() -> Result<ID3D12Device6, bool> {
    let host = crate::host::host().ok_or(false)?;
    host.device.cast::<ID3D12Device6>().map_err(|_| true)
}

fn probe() -> bool {
    let device = match device6() {
        Ok(d) => d,
        Err(false) => return false,
        Err(true) => {
            AVAILABLE.store(NO_DEVICE6, Relaxed);
            REFUSED.store(true, Relaxed);
            tracing::warn!(
                "commit margin: the driver's background work cannot be held: the device has no ID3D12Device6 \
                 (KELVAROQ_DRIVER_BACKGROUND_HOLD)"
            );
            return true;
        }
    };
    match unsafe {
        device.SetBackgroundProcessingMode(
            D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED,
            D3D12_MEASUREMENTS_ACTION_KEEP_ALL,
            None,
            None,
        )
    } {
        Ok(()) => {
            AVAILABLE.store(TAKEN, Relaxed);
            tracing::info!(
                "commit margin: the device takes the hold of the driver's background work: held under the margin's \
                 threshold, looked at every {} ms (KELVAROQ_DRIVER_BACKGROUND_HOLD)",
                PERIOD.as_millis()
            );
        }
        Err(e) => {
            ANSWER.store(e.code().0, Relaxed);
            AVAILABLE.store(REFUSED_BY, Relaxed);
            REFUSED.store(true, Relaxed);
            tracing::warn!(
                "commit margin: the device refuses the hold of the driver's background work ({}): the driver's \
                 compiler keeps its background work under a low margin (KELVAROQ_DRIVER_BACKGROUND_HOLD)",
                answer_name(e.code().0)
            );
        }
    }
    true
}

fn evaluate(r: &Room) {
    let Some(now) = ask(r, HELD.load(Relaxed)) else {
        return;
    };
    let Ok(device) = device6() else {
        return;
    };
    let mode = if now {
        D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK
    } else {
        D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED
    };
    match unsafe { device.SetBackgroundProcessingMode(mode, D3D12_MEASUREMENTS_ACTION_KEEP_ALL, None, None) } {
        Ok(()) => {
            HELD.store(now, Relaxed);
            CHANGES[usize::from(!now)].fetch_add(1, Relaxed);
            tracing::info!(
                "commit margin: the driver's background work (its compiler's later optimization of the live \
                 pipelines) {}: margin {} MB, its threshold {} MB, {} of {} MB committed \
                 (KELVAROQ_DRIVER_BACKGROUND_HOLD)",
                if now { "held" } else { "allowed again" },
                r.margin_mb,
                room::threshold_mb(r.limit_mb),
                r.committed_mb,
                r.limit_mb,
            );
        }
        Err(e) => {
            ANSWER.store(e.code().0, Relaxed);
            AVAILABLE.store(REFUSED_BY, Relaxed);
            REFUSED.store(true, Relaxed);
            tracing::warn!(
                "commit margin: the device refused to hold the driver's background work ({}); it stays the \
                 driver's (KELVAROQ_DRIVER_BACKGROUND_HOLD)",
                answer_name(e.code().0)
            );
        }
    }
}
