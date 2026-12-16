// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::room::{self, Caps, MB_PER_WORKER, Room};

pub(crate) fn physical_budgets_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        physical_budgets_asked(std::env::var("KELVAROQ_PHYSICAL_BUDGETS").ok().as_deref())
    })
}

fn physical_budgets_asked(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() == "1")
}

pub(crate) fn margin_caps_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = margin_caps_asked(std::env::var("KELVAROQ_COMMIT_MARGIN_CAPS").ok().as_deref());
        let r = room();
        tracing::info!(
            on,
            physical_budgets = physical_budgets_on(),
            "commit margin caps: {}; commit margin {} MB ({} of {} MB committed, the tightest of the PC's and the \
             job's), available {} MB of {} MB, the job's commit limit {} (ProcessMemoryLimit / JobMemoryLimit), small \
             machine {}, under pressure {}",
            if on { "on, what grows with the machine is capped on the commit margin" } else { "off, the fixed bounds" },
            r.margin_mb,
            r.committed_mb,
            r.limit_mb,
            r.available_mb,
            r.total_mb,
            job_words(&r),
            yes(r.small(physical_budgets_on())),
            yes(r.pressed()),
        );
        on
    })
}

fn margin_caps_asked(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0")
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

static LAST_ROOM: Mutex<Option<(Instant, Room)>> = Mutex::new(None);

fn static_room_set(r: Room) {
    *LAST_ROOM.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), r));
}

const ROOM_EVERY: Duration = Duration::from_millis(500);

pub(crate) fn room() -> Room {
    let mut last = LAST_ROOM.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, r)) if at.elapsed() < ROOM_EVERY => r,
        _ => {
            let r = measure_room();
            *last = Some((Instant::now(), r));
            r
        }
    }
}

pub(crate) fn room_now() -> Room {
    let r = measure_room();
    static_room_set(r);
    r
}

fn measure_room() -> Room {
    measure().0
}

pub(crate) fn compile_room() -> (Room, u64, u64) {
    let sample = measure();
    static_room_set(sample.0);
    sample
}

fn measure() -> (Room, u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (Room::UNKNOWN, 0, 0);
    }
    let job = job();
    let private = super::private() >> 20;
    let ceiling = match job.limit_mb() {
        0 => u64::MAX,
        _ if private == 0 => 0,
        limit => limit.saturating_sub(private),
    };
    let room = room::room_of(
        [
            m.ullTotalPhys >> 20,
            m.ullAvailPhys >> 20,
            m.ullTotalPageFile >> 20,
            m.ullAvailPageFile >> 20,
        ],
        emulated_mb(),
        job,
        private,
    );
    (room, m.ullAvailVirtual >> 20, ceiling)
}

fn job() -> room::Job {
    use windows_sys::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        QueryInformationJobObject,
    };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    let asked = unsafe {
        QueryInformationJobObject(
            std::ptr::null_mut(),
            JobObjectExtendedLimitInformation,
            (&raw mut info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            std::ptr::null_mut(),
        )
    } != 0;
    if !asked {
        return room::Job::default();
    }
    let flags = info.BasicLimitInformation.LimitFlags;
    let mb = |set: bool, bytes: usize| if set { (bytes as u64) >> 20 } else { 0 };
    room::Job {
        process_limit_mb: mb(
            flags & JOB_OBJECT_LIMIT_PROCESS_MEMORY != 0,
            info.ProcessMemoryLimit,
        ),
        job_limit_mb: mb(
            flags & JOB_OBJECT_LIMIT_JOB_MEMORY != 0,
            info.JobMemoryLimit,
        ),
    }
}

fn emulated_mb() -> Option<u64> {
    static N: OnceLock<Option<u64>> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("KELVAROQ_RAM_EMULATE_MB")
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|&n| n > 0)
    })
}

fn job_words(r: &Room) -> String {
    match r.job_limit_mb {
        0 => "none".to_owned(),
        mb => format!("{mb} MB"),
    }
}

pub(crate) fn caps() -> Option<Caps> {
    margin_caps_on().then(|| Caps::of(room(), physical_budgets_on()))
}

pub(crate) fn say_cap(what: &str, value: &str) {
    let r = room();
    tracing::info!(
        "commit margin caps: {what}: {value}; commit margin {} MB, available {} MB, the PC {} MB, the job's commit limit \
         {}, small machine {}, under pressure {} (caps {})",
        r.margin_mb,
        r.available_mb,
        r.total_mb,
        job_words(&r),
        yes(r.small(physical_budgets_on())),
        yes(r.pressed()),
        if margin_caps_on() { "on" } else { "off" },
    );
}

pub(super) fn line() {
    let Some(c) = caps() else {
        tracing::info!("commit margin caps: off, the fixed bounds");
        return;
    };
    let mb = |b: u64| b >> 20;
    let r = c.room;
    tracing::info!(
        "commit margin caps: commit margin {} MB ({} of {} MB committed, the tightest of the PC's and the job's), available \
         {} MB, the job's commit limit {}, small machine {}, under pressure {}; the pipeline workers at most {} \
         before reserves (one per {MB_PER_WORKER} MB), the snapshot pool {} MB beside its largest, the texture thread's read \
         ahead {} MB, the pieces' uploads waiting {} MB, idle scratch chunks {} MB, idle upload arenas let go {}",
        r.margin_mb,
        r.committed_mb,
        r.limit_mb,
        r.available_mb,
        job_words(&r),
        yes(r.small(physical_budgets_on())),
        yes(r.pressed()),
        c.worker_bound(0).0,
        mb(c.snapshot_pool),
        mb(c.read_ahead),
        mb(c.pieces_waiting),
        mb(c.idle_scratch),
        if crate::memory::staging::let_go_on() {
            "on"
        } else {
            "off"
        },
    );
}
