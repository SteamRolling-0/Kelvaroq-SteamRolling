// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod context;
mod profile;
mod progress;
mod stand;

pub(crate) use context::{bench_phase, game_tick};

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use crate::host::batch_lifetime::{self, Event as BatchEvent};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Doing {
    Nothing = 0,
    Idle,
    GuardsLock,
    JournalLock,
    ReadingWait,
    ChangeWait,
    Handler,
    CardWait,
    LineWait,
    WideWait,
    PipelineWait,
    PipelineMake,
}

impl Doing {
    fn from(n: u32) -> Doing {
        const ALL: [Doing; 12] = [
            Doing::Nothing,
            Doing::Idle,
            Doing::GuardsLock,
            Doing::JournalLock,
            Doing::ReadingWait,
            Doing::ChangeWait,
            Doing::Handler,
            Doing::CardWait,
            Doing::LineWait,
            Doing::WideWait,
            Doing::PipelineWait,
            Doing::PipelineMake,
        ];
        ALL.get(n as usize).copied().unwrap_or(Doing::Nothing)
    }
}

const WAIT_SLOT_COUNT: usize = 256;

#[repr(align(64))]
struct WaitSlot {
    thread: AtomicU32,
    what: AtomicU32,
    arg: AtomicU64,
    since: AtomicU64,
    #[cfg(feature = "diagnostics")]
    counts: [AtomicU64; 2],
}

static WAIT_SLOTS: [WaitSlot; WAIT_SLOT_COUNT] = [const {
    WaitSlot {
        thread: AtomicU32::new(0),
        what: AtomicU32::new(0),
        arg: AtomicU64::new(0),
        since: AtomicU64::new(0),
        #[cfg(feature = "diagnostics")]
        counts: [const { AtomicU64::new(0) }; 2],
    }
}; WAIT_SLOT_COUNT];

static COARSE_CLOCK_MS: AtomicU64 = AtomicU64::new(0);

fn read_coarse_clock() -> u64 {
    match COARSE_CLOCK_MS.load(Relaxed) {
        0 => read_clock_ms(),
        at => at,
    }
}
static TAKEN: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static OWN_SLOT_INDEX: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}

fn read_clock_ms() -> u64 {
    static CLOCK_ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    CLOCK_ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn query_thread_id() -> u32 {
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

fn slot() -> Option<&'static WaitSlot> {
    let i = OWN_SLOT_INDEX.try_with(|m| {
        if m.get() == u32::MAX {
            let i = TAKEN.fetch_add(1, Relaxed).min(WAIT_SLOT_COUNT as u32);
            if (i as usize) < WAIT_SLOT_COUNT {
                WAIT_SLOTS[i as usize].thread.store(query_thread_id(), Relaxed);
            }
            m.set(i);
        }
        m.get()
    });
    i.ok().and_then(|i| WAIT_SLOTS.get(i as usize))
}

pub(crate) struct Noted {
    before: Option<(u32, u64, u64)>,
    #[allow(dead_code)]
    zone: kelvaroq_tracy::Zone,
}

fn zone(what: Doing) -> kelvaroq_tracy::Zone {
    use kelvaroq_tracy::location as at;
    if !kelvaroq_tracy::connected() {
        return kelvaroq_tracy::Zone::off();
    }
    kelvaroq_tracy::Zone::at(match what {
        Doing::Nothing => return kelvaroq_tracy::Zone::off(),
        Doing::Idle => at!("idle"),
        Doing::GuardsLock => at!("wait: the guards' lock"),
        Doing::JournalLock => at!("wait: the write-watch journal's lock"),
        Doing::ReadingWait => at!("wait: reading in place while the mapping changes"),
        Doing::ChangeWait => at!("wait: a mapping change until reads in place end"),
        Doing::Handler => at!("guard fault: a write to a guarded block"),
        Doing::CardWait => at!("wait: the card (a fence)"),
        Doing::LineWait => at!("wait: the line of flights"),
        Doing::WideWait => at!("wait: the other threads' refresh jobs"),
        Doing::PipelineWait => at!("pipeline: wait for another thread's"),
        Doing::PipelineMake => at!("pipeline: make here"),
    })
}

impl Drop for Noted {
    fn drop(&mut self) {
        if let (Some((what, arg, since)), Some(s)) = (self.before, slot()) {
            s.what.store(what, Relaxed);
            s.arg.store(arg, Relaxed);
            s.since.store(since, Relaxed);
        }
    }
}

pub(crate) fn doing(what: Doing, arg: u64) -> Noted {
    let zone = zone(what);
    let Some(s) = slot() else {
        return Noted { before: None, zone };
    };
    #[cfg(feature = "diagnostics")]
    s.counts[0].store(s.counts[0].load(Relaxed) + 1, Relaxed);
    let before = (s.what.load(Relaxed), s.arg.load(Relaxed), s.since.load(Relaxed));
    s.arg.store(arg, Relaxed);
    s.since.store(read_coarse_clock(), Relaxed);
    s.what.store(what as u32, Relaxed);
    Noted { before: Some(before), zone }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn notes() -> [u64; 2] {
    static NOTE_COUNTS_SEEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    let taken = (TAKEN.load(Relaxed) as usize).min(WAIT_SLOT_COUNT);
    std::array::from_fn(|i| {
        let all: u64 = WAIT_SLOTS[..taken].iter().map(|s| s.counts[i].load(Relaxed)).sum();
        all.saturating_sub(NOTE_COUNTS_SEEN[i].swap(all, Relaxed))
    })
}

pub(crate) static LOCK_LAST_TAKER: [[AtomicU64; 2]; 2] = [const { [const { AtomicU64::new(0) }; 2] }; 2];

pub(crate) fn took(which: usize) {
    #[cfg(feature = "diagnostics")]
    if let Some(s) = slot() {
        s.counts[1].store(s.counts[1].load(Relaxed) + 1, Relaxed);
    }
    let (thread, at) = (u64::from(query_thread_id()), read_coarse_clock());
    if LOCK_LAST_TAKER[which][0].load(Relaxed) != thread {
        LOCK_LAST_TAKER[which][0].store(thread, Relaxed);
    }
    if LOCK_LAST_TAKER[which][1].load(Relaxed) != at {
        LOCK_LAST_TAKER[which][1].store(at, Relaxed);
    }
}

fn read_stall_seconds() -> u64 {
    static S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("KELVAROQ_STALL_S").ok().and_then(|v| v.parse().ok()).unwrap_or(20))
}

fn hang_s() -> u64 {
    static S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("KELVAROQ_HANG_S").ok().and_then(|v| v.parse().ok()).unwrap_or(3 * read_stall_seconds()))
}

static ON_HANG: std::sync::OnceLock<fn(u64, &str) -> !> = std::sync::OnceLock::new();

pub fn on_hang(report: fn(u64, &str) -> !) {
    let _ = ON_HANG.set(report);
}

static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn last_report() -> String {
    match LAST.try_lock() {
        Ok(last) if !last.is_empty() => last.clone(),
        Ok(_) => "none".to_owned(),
        Err(_) => "being written when the run stopped".to_owned(),
    }
}

fn debugged() -> bool {
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::IsDebuggerPresent() != 0 }
}

pub(crate) fn start() {
    static WATCH_STARTED: std::sync::Once = std::sync::Once::new();
    if read_stall_seconds() == 0 {
        return;
    }
    WATCH_STARTED.call_once(|| {
        COARSE_CLOCK_MS.store(read_clock_ms(), Relaxed);
        let _ = stalls_log();
        let mut progress = progress::Progress::from_env();
        let _ = std::thread::Builder::new().name("kelvaroq-stall".into()).spawn(move || {
            let mut frame = crate::submission::frame::current();
            let mut stand = stand::Stand::new(frame, read_clock_ms());
            let mut made = crate::pipeline::splash_counts().0;
            let mut quiet = std::time::Instant::now();
            let mut profile_progress = profile::start(made);
            let mut said = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let clock = read_clock_ms();
                COARSE_CLOCK_MS.store(clock, Relaxed);
                crate::host::tick();
                let now = crate::submission::frame::current();
                let now_made = crate::pipeline::splash_counts().0;
                super::dark_entry::poll();
                if now != frame || now_made != made {
                    progress.observe(clock, made, now_made);
                    (made, quiet) = (now_made, std::time::Instant::now());
                }
                let stood = stand.stood_ms(clock);
                let detail = profile::observe(profile_progress.as_mut(), stood, now_made, now != frame);
                let due = stand.tick(now, clock);
                if due.notes || (now != frame && stood >= stand::STEP_MS) {
                    detail.report();
                }
                let describe = |why| progress.describe(why, &stand, clock, made);
                if now != frame {
                    if stood >= stand::STEP_MS {
                        batch_lifetime::report(BatchEvent::Resume);
                    }
                    if stood >= stand::STEP_MS && context::on() {
                        context::resumed(clock, stood);
                        let back = describe(format!(
                            "stall watch: frames resumed (frame {now}) after {stood} ms{detail}"
                        ));
                        keep_in_stalls_log(&back, std::iter::empty());
                        tracing::warn!("{back}");
                    }
                    (frame, said) = (now, 0);
                    continue;
                }
                if let Some(ms) = due.warn {
                    if due.notes {
                        batch_lifetime::report(BatchEvent::Stall);
                    }
                    harness_stand(frame, ms);
                }
                if due.notes || due.stacks {
                    let why = describe(format!("no frame begun for {stood} ms (frame {frame}){detail}"));
                    if due.notes {
                        say(&why);
                    }
                    if due.stacks {
                        print_all_stacks(&why);
                    }
                }
                let s = stand.stood_ms(clock) / 1000;
                if (said == 0 && s >= read_stall_seconds()) || (said == 1 && s >= 3 * read_stall_seconds()) {
                    said += 1;
                    say(&describe(format!("no frame begun for {s} s (frame {frame}){detail}")));
                }
                let still = quiet.elapsed().as_secs();
                if hang_s() != 0 && still >= hang_s() && !debugged()
                    && let Some(report) = ON_HANG.get()
                {
                    let why = describe(format!(
                        "no frame begun and no pipeline made for {still} s (frame {frame}); the run is hung and ends{detail}"
                    ));
                    let text = say(&why);
                    report(still, &text);
                }
            }
        });
    });
}

fn harness_stand(frame: u64, ms: u64) {
    let removed = crate::host::host().and_then(|h| unsafe { h.device.GetDeviceRemovedReason() }.err());
    match &removed {
        Some(e) => tracing::warn!("stall watch: the submitting thread stands: no frame begun (frame {frame}) for {ms} ms; device removed: {e}"),
        None => tracing::warn!("stall watch: the submitting thread stands: no frame begun (frame {frame}) for {ms} ms"),
    }
    if removed.is_some() && ms >= 10_000 {
        crate::host::fail(format_args!("no frame begun for {ms} ms (frame {frame}) and the host device is removed"));
    }
}

static STACK_WALKER: std::sync::OnceLock<fn() -> String> = std::sync::OnceLock::new();

pub(crate) fn set_stack_walker(walk: fn() -> String) {
    let _ = STACK_WALKER.set(walk);
}

fn print_all_stacks(why: &str) {
    let Some(&walk) = STACK_WALKER.get() else {
        return;
    };
    let head = format!("stall: {why}; every thread's stack follows (once per run)");
    let _ = std::thread::Builder::new()
        .name("kelvaroq-stall-stacks".into())
        .spawn(move || {
            let stacks = walk();
            keep_in_stalls_log(&head, stacks.lines());
            tracing::warn!("{head}\n{}", stacks.trim_end());
        });
}

fn stalls_log() -> Option<&'static std::path::Path> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::path::Path::new(&std::env::var_os("KELVAROQ_DATA_DIR")?).join("stalls.log");
        started(&path, kelvaroq_core::bounded::on());
        Some(path)
    })
    .as_deref()
}

fn started(path: &std::path::Path, on: bool) -> bool {
    let moved = kelvaroq_core::bounded::start_log(path, on);
    if moved {
        tracing::info!("stall watch: stalls.log past 8 MiB moved to stalls.1.log (KELVAROQ_STORE_CLEAN)");
    }
    moved
}

fn keep_in_stalls_log<'a>(head: &str, lines: impl Iterator<Item = &'a str>) {
    use std::io::Write;
    let Some(path) = stalls_log() else { return };
    let mut text = format!("{head}\n");
    for line in lines {
        text.push_str("  ");
        text.push_str(line);
        text.push('\n');
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(text.as_bytes());
    }
}

fn query_thread_name(thread: u32) -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    unsafe {
        let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, thread);
        if handle.is_null() {
            return String::new();
        }
        let mut text: *mut u16 = std::ptr::null_mut();
        let ok = GetThreadDescription(handle, &mut text) >= 0 && !text.is_null();
        let mut name = String::new();
        if ok {
            let mut n = 0;
            while *text.add(n) != 0 && n < 256 {
                n += 1;
            }
            name = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
            windows_sys::Win32::Foundation::LocalFree(text.cast());
        }
        CloseHandle(handle);
        name
    }
}

pub(crate) fn say(why: &str) -> String {
    let now = read_clock_ms();
    let taken = (TAKEN.load(Relaxed) as usize).min(WAIT_SLOT_COUNT);
    let mut lines = Vec::new();
    let mut idle = 0;
    for s in &WAIT_SLOTS[..taken] {
        let what = Doing::from(s.what.load(Relaxed));
        match what {
            Doing::Nothing => continue,
            Doing::Idle => {
                idle += 1;
                continue;
            }
            _ => {}
        }
        let thread = s.thread.load(Relaxed);
        let arg = s.arg.load(Relaxed);
        let at = format!("at {arg:#x}");
        lines.push(format!(
            "thread {thread} \"{}\": {what:?} {at} for {} ms",
            query_thread_name(thread),
            now.saturating_sub(s.since.load(Relaxed))
        ));
    }
    let mut queues = crate::submission::queue::held_report();
    queues.extend(crate::memory::pager::refusals_said());
    let locks = crate::memory::watch::locks_state();
    let taker = |w: usize| {
        let (t, at) = (LOCK_LAST_TAKER[w][0].load(Relaxed), LOCK_LAST_TAKER[w][1].load(Relaxed));
        format!("last taken by thread {t} \"{}\" {} ms ago", query_thread_name(t as u32), now.saturating_sub(at))
    };
    let setting = if context::on() {
        format!("{}; ", context::describe(now))
    } else {
        String::new()
    };
    let head = format!(
        "stall: {why}; {setting}{}; {} threads of ours noted a wait ({idle} more idle); guards' lock {} ({}), journal's {} ({}); {}",
        crate::host::submitting_now(),
        lines.len(),
        if locks.0 { "held" } else { "free" },
        taker(0),
        if locks.1 { "held" } else { "free" },
        taker(1),
        locks.2
    );
    keep_in_stalls_log(&head, lines.iter().chain(&queues).map(String::as_str));
    tracing::warn!("{head}");
    for line in lines.iter().chain(&queues) {
        tracing::warn!("  stall: {line}");
    }
    let mut text = head;
    for line in lines.iter().chain(&queues) {
        text.push_str("\n  ");
        text.push_str(line);
    }
    if let Ok(mut last) = LAST.try_lock() {
        last.clone_from(&text);
    }
    text
}
