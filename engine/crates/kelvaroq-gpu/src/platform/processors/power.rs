// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Once;

use kelvaroq_core::logging::PRECOMPILE;
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread,
    GetPriorityClass, GetProcessInformation, GetThreadInformation, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    ProcessPowerThrottling, REALTIME_PRIORITY_CLASS, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
};

#[derive(Clone, Copy)]
pub enum Phase {
    Precompile { background_requested: bool },
    Prepare { background_requested: bool },
    Execution,
}

pub fn record(phase: Phase) {
    static ONCE: Once = Once::new();
    let setting = || std::env::var("KELVAROQ_CPU_POWER_DIAG").ok();
    record_once(&ONCE, setting, phase, read, |line| match phase {
        Phase::Precompile { .. } => tracing::info!(target: PRECOMPILE, "{line}"),
        _ => tracing::info!("{line}"),
    });
}

fn record_once(
    once: &Once,
    setting: impl FnOnce() -> Option<String>,
    phase: Phase,
    probe: impl FnOnce() -> Sample,
    write: impl FnOnce(&str),
) {
    once.call_once(|| {
        if setting().as_deref() == Some("1") {
            write(&format_sample(phase, probe()));
        }
    });
}

struct Sample {
    priority_class: u32,
    process: Option<(u32, u32)>,
    thread: Option<(u32, u32)>,
}

fn read() -> Sample {
    let mut process = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    let mut thread = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    unsafe {
        let priority_class = GetPriorityClass(GetCurrentProcess());
        let process_ok = GetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw mut process).cast(),
            size_of_val(&process) as u32,
        );
        let thread_ok = GetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw mut thread).cast(),
            size_of_val(&thread) as u32,
        );
        Sample {
            priority_class,
            process: masks(process_ok, process.ControlMask, process.StateMask),
            thread: masks(thread_ok, thread.ControlMask, thread.StateMask),
        }
    }
}

fn masks(success: i32, control: u32, state: u32) -> Option<(u32, u32)> {
    (success != 0).then_some((control, state))
}

fn priority_name(class: u32) -> &'static str {
    match class {
        IDLE_PRIORITY_CLASS => "idle",
        BELOW_NORMAL_PRIORITY_CLASS => "below_normal",
        NORMAL_PRIORITY_CLASS => "normal",
        ABOVE_NORMAL_PRIORITY_CLASS => "above_normal",
        HIGH_PRIORITY_CLASS => "high",
        REALTIME_PRIORITY_CLASS => "realtime",
        _ => "unknown",
    }
}

fn speed_throttling(masks: Option<(u32, u32)>, speed: u32) -> &'static str {
    let Some((control, state)) = masks else {
        return "unknown";
    };
    if control & speed == 0 {
        "automatic"
    } else if state & speed != 0 {
        "explicit_on"
    } else {
        "explicit_off"
    }
}

fn format_sample(phase: Phase, sample: Sample) -> String {
    let (phase, observed_thread, requested) = match phase {
        Phase::Precompile {
            background_requested,
        } => ("precompile", "engine-main", background_requested),
        Phase::Prepare {
            background_requested,
        } => ("prepare", "engine-main", background_requested),
        Phase::Execution => ("execution", "title-main", false),
    };
    let priority = priority_name(sample.priority_class);
    let process = speed_throttling(sample.process, PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
    let thread = speed_throttling(sample.thread, THREAD_POWER_THROTTLING_EXECUTION_SPEED);
    format!(
        "cpu power: phase={phase} observed_thread={observed_thread} engine_background_requested={requested} \
         priority_class={priority} process_speed_throttling={process} thread_speed_throttling={thread}"
    )
}
