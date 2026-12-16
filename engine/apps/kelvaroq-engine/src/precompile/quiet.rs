// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use kelvaroq_core::logging::PRECOMPILE;
use kelvaroq_hle::modules::graphics::d3d12x::offline;

pub(super) const SWITCH: &str = "KELVAROQ_PREP_QUIET";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    On,
    Off,
    Unset,
}

fn switch(value: Option<&str>) -> Switch {
    match value.map(str::trim) {
        Some("1") => Switch::On,
        Some("0") => Switch::Off,
        _ => Switch::Unset,
    }
}

static IN_PRECOMPILE: AtomicBool = AtomicBool::new(false);
static KEPT_OUT: AtomicBool = AtomicBool::new(false);
static QUIET: AtomicBool = AtomicBool::new(false);
static BACKGROUND: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicUsize = AtomicUsize::new(0);
static CHANGE: Mutex<()> = Mutex::new(());

pub(crate) fn start(background: bool) -> bool {
    IN_PRECOMPILE.store(true, Relaxed);
    BACKGROUND.store(background, Relaxed);
    ASKED.store(offline::thread_cap(), Relaxed);
    match switch(std::env::var(SWITCH).ok().as_deref()) {
        Switch::On => set(true),
        Switch::Off => {
            KEPT_OUT.store(true, Relaxed);
            tracing::info!(target: PRECOMPILE, "precompile: never quiet ({SWITCH}=0)");
            false
        }
        Switch::Unset => false,
    }
}

pub(super) fn threads(n: usize) {
    let _one = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    ASKED.store(n, Relaxed);
    offline::set_thread_cap(cap(n, QUIET.load(Relaxed), logical()));
}

pub(super) fn set(on: bool) -> bool {
    if !IN_PRECOMPILE.load(Relaxed) || KEPT_OUT.load(Relaxed) {
        return false;
    }
    let _one = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    if QUIET.swap(on, Relaxed) != on {
        let windows = below(on, BACKGROUND.load(Relaxed));
        let threads = cap(ASKED.load(Relaxed), on, logical());
        offline::set_thread_cap(threads);
        offline::set_quiet(on);
        if on {
            tracing::info!(
                target: PRECOMPILE,
                threads,
                "precompile: quiet, the launcher's Discreet ({windows}; at most {threads} threads make \
                 pipelines; the runtime's background threads at the game's placement)"
            );
        } else {
            tracing::info!(
                target: PRECOMPILE,
                threads,
                "precompile: no longer quiet ({windows}; the launcher's count of threads, 0: all)"
            );
        }
    }
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", line_for(on));
    let _ = out.flush();
    true
}

fn line_for(on: bool) -> &'static str {
    if on {
        "precompile-quiet 1"
    } else {
        "precompile-quiet 0"
    }
}

pub(super) fn line(text: &[u8]) -> Option<bool> {
    let text = std::str::from_utf8(text).ok()?.trim();
    let mut words = text.split_ascii_whitespace();
    if words.next()? != "quiet" {
        return None;
    }
    let on = match words.next()? {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    words.next().is_none().then_some(on)
}

pub(super) fn for_copy(command: &mut std::process::Command) {
    if !IN_PRECOMPILE.load(Relaxed) || KEPT_OUT.load(Relaxed) {
        return;
    }
    if QUIET.load(Relaxed) {
        command.env(SWITCH, "1");
    } else {
        command.env_remove(SWITCH);
    }
}

fn cap(asked: usize, quiet: bool, logical: usize) -> usize {
    if !quiet {
        return asked;
    }
    let half = (logical / 2).max(1);
    if asked == 0 { half } else { asked.min(half) }
}

fn logical() -> usize {
    kelvaroq_hle::platform::processors::usable()
}

fn below(on: bool, background: bool) -> String {
    use windows_sys::Win32::Foundation::{ERROR_PROCESS_MODE_ALREADY_BACKGROUND, GetLastError};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, IDLE_PRIORITY_CLASS, PROCESS_MODE_BACKGROUND_BEGIN,
        PROCESS_MODE_BACKGROUND_END, SetPriorityClass,
    };
    unsafe {
        let me = GetCurrentProcess();
        if on {
            let mode = SetPriorityClass(me, PROCESS_MODE_BACKGROUND_BEGIN) != 0
                || GetLastError() == ERROR_PROCESS_MODE_ALREADY_BACKGROUND;
            let idle = SetPriorityClass(me, IDLE_PRIORITY_CLASS) != 0;
            let eco = throttle(true);
            format!(
                "idle priority {idle}, Windows' background mode {mode}, power throttling on {eco}"
            )
        } else {
            let mode = background || SetPriorityClass(me, PROCESS_MODE_BACKGROUND_END) != 0;
            let eco = throttle(false);
            format!("Windows' background mode ended {mode}, power throttling left to Windows {eco}")
        }
    }
}

fn throttle(on: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: if on { SPEED } else { 0 },
        StateMask: if on { SPEED } else { 0 },
    };
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        ) != 0
    }
}
