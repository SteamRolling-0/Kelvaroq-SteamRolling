// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Once, OnceLock};

use windows_sys::Win32::System::Threading::{
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED,
    PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION as TIMER,
};

pub fn use_console_timers() {
    static SAID: Once = Once::new();
    let speed = full_speed();
    let taken = opt_out(speed, set_throttling);
    SAID.call_once(|| {
        let asked = if speed {
            "execution speed and timer"
        } else {
            "timer alone"
        };
        tracing::info!(
            "process power: kept behind other windows: {asked} (KELVAROQ_EXECUTION_SPEED); \
             Windows took {}",
            words(taken)
        );
    });
    unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
}

fn full_speed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("KELVAROQ_EXECUTION_SPEED").ok();
        wanted(
            value.as_deref(),
            crate::modules::system::lifecycle::prepare_pass(),
        )
    })
}

fn wanted(value: Option<&str>, prepare_pass: bool) -> bool {
    !prepare_pass && value.is_none_or(|v| v.trim() != "0")
}

fn opt_out(speed: bool, mut ask: impl FnMut(u32) -> bool) -> u32 {
    let mut take = |mask| if ask(mask) { mask } else { 0 };
    if !speed {
        return take(TIMER);
    }
    match take(SPEED | TIMER) {
        0 => take(SPEED) | take(TIMER),
        both => both,
    }
}

fn words(taken: u32) -> &'static str {
    match (taken & SPEED != 0, taken & TIMER != 0) {
        (true, true) => "both",
        (true, false) => "the speed's alone",
        (false, true) => "the timer's alone",
        (false, false) => "neither",
    }
}

fn set_throttling(mask: u32) -> bool {
    use windows_sys::Win32::System::Threading::{self as threading, GetCurrentProcess};
    let lifted = threading::PROCESS_POWER_THROTTLING_STATE {
        Version: threading::PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: mask,
        StateMask: 0,
    };
    let size = size_of_val(&lifted) as u32;
    let at = std::ptr::from_ref(&lifted).cast();
    let class = threading::ProcessPowerThrottling;
    unsafe { threading::SetProcessInformation(GetCurrentProcess(), class, at, size) != 0 }
}
