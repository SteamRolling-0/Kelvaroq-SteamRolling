// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows_sys::Win32::Foundation;
use windows_sys::Win32::System::Diagnostics::Debug;
use windows_sys::Win32::System::Threading;

use crate::crash::{AlignedContext, locate, this_thread_stack};

const WORDS: [usize; 3] = [0x188, 0x198, 0x1A8];
const SMALL: std::ops::Range<u64> = 1..0x10000;
const WARNINGS: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Never = 0,
    Trying = 1,
    Armed = 2,
    NotSet = 3,
    Mute = 4,
}

impl Stage {
    fn of(bits: u64) -> Stage {
        [Stage::Never, Stage::Trying, Stage::Armed, Stage::NotSet, Stage::Mute]
            .into_iter()
            .find(|s| *s as u64 == bits & 7)
            .unwrap_or(Stage::Never)
    }
}

const STAGE_WORDS: [&str; 5] = [
    "this thread was never armed",
    "this thread was armed, its test writes running",
    "this thread was armed",
    "this thread's debug registers did not read back as set",
    "this thread's debug registers read back as set but its test writes did not fire",
];

#[derive(Clone, Copy)]
struct Mark(u64);

impl Mark {
    const SMALL_SEEN: u64 = 1 << 3;
    const COUNT_BITS: u32 = 20;
    const COUNT_MAX: u64 = (1 << Self::COUNT_BITS) - 1;

    fn stage(self) -> Stage {
        Stage::of(self.0)
    }

    fn at(self, stage: Stage) -> Mark {
        Mark(self.0 & !7 | stage as u64)
    }

    fn shift(word: usize) -> u32 {
        4 + Self::COUNT_BITS * word as u32
    }

    fn count(self, word: usize) -> u64 {
        self.0 >> Self::shift(word) & Self::COUNT_MAX
    }

    fn counted(self, word: usize) -> Mark {
        let more = (self.count(word) + 1).min(Self::COUNT_MAX);
        Mark(self.0 & !(Self::COUNT_MAX << Self::shift(word)) | more << Self::shift(word))
    }

    fn saw_small(self) -> bool {
        self.0 & Self::SMALL_SEEN != 0
    }
}

static SLOT_PLUS_ONE: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
enum Tally {
    Armed,
    NotSet,
    Mute,
    Hits,
    Small,
}
static TALLIES: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static WARNED: AtomicU32 = AtomicU32::new(0);

fn bump(tally: Tally) -> bool {
    TALLIES[tally as usize].fetch_add(1, Ordering::Relaxed) == 0
}

#[derive(Clone, Copy, Debug)]
pub struct TlsWatchCounts {
    pub threads_armed: u32,
    pub threads_not_set: u32,
    pub threads_not_firing: u32,
    pub hits: u64,
    pub small_hits: u64,
}

pub fn tls_watch_counts() -> TlsWatchCounts {
    let [armed, not_set, mute, hits, small] = TALLIES.each_ref().map(|t| t.load(Ordering::Relaxed));
    let threads = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
    TlsWatchCounts {
        threads_armed: threads(armed),
        threads_not_set: threads(not_set),
        threads_not_firing: threads(mute),
        hits,
        small_hits: small,
    }
}

fn keeping_last_error<R>(f: impl FnOnce() -> R) -> R {
    let error = unsafe { Foundation::GetLastError() };
    let result = f();
    unsafe { Foundation::SetLastError(error) };
    result
}

impl Mark {
    fn load() -> Option<(u32, Mark)> {
        let slot = SLOT_PLUS_ONE.load(Ordering::Acquire).checked_sub(1)?;
        let raw = keeping_last_error(|| unsafe { Threading::TlsGetValue(slot) }) as u64;
        Some((slot, Mark(raw)))
    }

    fn store(self, slot: u32) {
        keeping_last_error(|| unsafe { Threading::TlsSetValue(slot, std::ptr::without_provenance(self.0 as usize)) });
    }
}

pub(crate) fn install() {
    let slot = unsafe { Threading::TlsAlloc() };
    if slot == Threading::TLS_OUT_OF_INDEXES {
        tracing::debug!("TLS write watch: no TLS slot free, nothing is watched");
        return;
    }
    SLOT_PLUS_ONE.store(slot + 1, Ordering::Release);
    unsafe { Debug::AddVectoredExceptionHandler(1, Some(on_single_step)) };
}

fn debug_registers() -> Option<AlignedContext> {
    let mut context = AlignedContext(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = Debug::CONTEXT_DEBUG_REGISTERS_AMD64;
    let read = unsafe { Debug::GetThreadContext(Threading::GetCurrentThread(), &mut context.0) };
    (read != 0).then_some(context)
}

fn dr7_with_ours(dr7: u64) -> u64 {
    let fields = (0..3).fold(0, |f, k| f | 0b11 << (2 * k) | 0xF << (16 + 4 * k));
    let wanted = (0..3).fold(0, |f, k| f | 1 << (2 * k) | 0b1001 << (16 + 4 * k));
    dr7 & !fields | wanted
}

fn place_breakpoints(at: [u64; 3]) -> bool {
    let Some(mut registers) = debug_registers() else { return false };
    let r = &mut registers.0;
    [r.Dr0, r.Dr1, r.Dr2] = at;
    r.Dr6 = 0;
    r.Dr7 = dr7_with_ours(r.Dr7);
    if unsafe { Debug::SetThreadContext(Threading::GetCurrentThread(), &registers.0) } == 0 {
        return false;
    }
    debug_registers().is_some_and(|now| {
        let n = &now.0;
        [n.Dr0, n.Dr1, n.Dr2] == at && dr7_with_ours(n.Dr7) == n.Dr7
    })
}

pub(crate) fn arm_this_thread() {
    let Some((slot, before)) = Mark::load() else { return };
    let Some(block) = crate::tls::this_thread_block().filter(|b| b % 8 == 0) else { return };
    let thread = unsafe { Threading::GetCurrentThreadId() };
    let at = WORDS.map(|offset| (block + offset) as u64);
    if !place_breakpoints(at) {
        before.at(Stage::NotSet).store(slot);
        if bump(Tally::NotSet) {
            tracing::debug!(thread, "TLS write watch: the debug registers did not read back as set, this thread is not watched");
        }
        return;
    }
    Mark(0).at(Stage::Trying).store(slot);
    for word in at {
        let word = word as *mut u64;
        unsafe { word.write_volatile(word.read_volatile()) };
    }
    let Some((_, tried)) = Mark::load() else { return };
    if (0..WORDS.len()).all(|k| tried.count(k) == 1) {
        tried.at(Stage::Armed).store(slot);
        if bump(Tally::Armed) {
            tracing::debug!(thread, block = format_args!("{block:#x}"), "TLS write watch: armed (the first thread)");
        }
    } else {
        tried.at(Stage::Mute).store(slot);
        if bump(Tally::Mute) {
            tracing::debug!("TLS write watch: the debug registers read back as set, but the test writes did not all fire");
        }
    }
}

unsafe extern "system" fn on_single_step(info: *mut Debug::EXCEPTION_POINTERS) -> i32 {
    let (code, context) = unsafe { ((*(*info).ExceptionRecord).ExceptionCode, &mut *(*info).ContextRecord) };
    let Some((slot, mark, block)) = watched_thread(code) else { return Debug::EXCEPTION_CONTINUE_SEARCH };
    if !with_debug_registers(context) {
        return Debug::EXCEPTION_CONTINUE_SEARCH;
    }
    let (mark, ours) = take_hits(context, block, mark);
    if ours == 0 {
        return Debug::EXCEPTION_CONTINUE_SEARCH;
    }
    mark.store(slot);
    context.Dr6 &= !ours;
    let other_single_step = context.Dr6 & 1 << 14 != 0;
    if other_single_step { Debug::EXCEPTION_CONTINUE_SEARCH } else { Debug::EXCEPTION_CONTINUE_EXECUTION }
}

fn watched_thread(code: i32) -> Option<(u32, Mark, usize)> {
    if code != Foundation::EXCEPTION_SINGLE_STEP {
        return None;
    }
    let (slot, mark) = Mark::load()?;
    let armed = matches!(mark.stage(), Stage::Trying | Stage::Armed | Stage::Mute);
    Some((slot, mark, crate::tls::this_thread_block().filter(|_| armed)?))
}

fn with_debug_registers(context: &mut Debug::CONTEXT) -> bool {
    let flag = Debug::CONTEXT_DEBUG_REGISTERS_AMD64;
    if context.ContextFlags & flag == flag {
        return true;
    }
    let Some(read) = debug_registers() else { return false };
    let r = &read.0;
    [context.Dr0, context.Dr1, context.Dr2, context.Dr3, context.Dr6, context.Dr7] =
        [r.Dr0, r.Dr1, r.Dr2, r.Dr3, r.Dr6, r.Dr7];
    context.ContextFlags |= flag;
    true
}

fn take_hits(context: &Debug::CONTEXT, block: usize, mut mark: Mark) -> (Mark, u64) {
    let trying = mark.stage() == Stage::Trying;
    let aimed = [context.Dr0, context.Dr1, context.Dr2];
    let mut ours = 0;
    for (k, offset) in WORDS.into_iter().enumerate() {
        let word = block + offset;
        if context.Dr6 >> k & 1 == 0 || aimed[k] != word as u64 {
            continue;
        }
        ours |= 1 << k;
        mark = mark.counted(k);
        if trying {
            continue;
        }
        bump(Tally::Hits);
        let value = unsafe { (word as *const u64).read_volatile() };
        if SMALL.contains(&value) {
            mark = Mark(mark.0 | Mark::SMALL_SEEN);
            bump(Tally::Small);
            if WARNED.fetch_add(1, Ordering::Relaxed) < WARNINGS {
                warn_small(context, value, offset);
            }
        }
    }
    (mark, ours)
}

fn warn_small(context: &Debug::CONTEXT, value: u64, offset: usize) {
    let thread = unsafe { Threading::GetCurrentThreadId() };
    let at = locate(context.Rip as usize);
    let callers = this_thread_stack(context).iter().skip(1).map(|&pc| locate(pc as usize)).collect::<Vec<_>>().join(" ");
    tracing::warn!(
        "TLS write watch: thread {thread} wrote {value:#x} to its title block +{offset:#x}; the writing instruction is \
         the one before {at} (a data breakpoint traps after the write); return addresses: {callers}"
    );
}

pub(crate) fn report_line() -> String {
    let Some((_, mark)) = Mark::load() else { return "  TLS write watch: not installed".to_owned() };
    let block = crate::tls::this_thread_block();
    let holds_small = |offset: usize| {
        block.is_some_and(|b| SMALL.contains(&unsafe { ((b + offset) as *const u64).read_volatile() }))
    };
    let unexplained = !mark.saw_small() && WORDS.into_iter().any(holds_small);
    let counts = tls_watch_counts();
    let mut parts = vec![
        format!("  TLS write watch: {}", STAGE_WORDS[mark.stage() as usize]),
        format!("hits on this thread: +0x188 {}, +0x198 {}, +0x1a8 {}", mark.count(0), mark.count(1), mark.count(2)),
        format!("small-value write recorded on this thread: {}", if mark.saw_small() { "yes" } else { "no" }),
    ];
    if unexplained {
        parts.push(
            "a word holds a small value no watched write on this thread left: it was written by another thread, by the \
             kernel during a system call (a hardware breakpoint set this way does not fire on a kernel-mode write), or \
             before this thread was armed"
                .to_owned(),
        );
    }
    parts.push(format!(
        "in the process: {} threads armed, {} not set, {} not firing, {} hits, {} small",
        counts.threads_armed, counts.threads_not_set, counts.threads_not_firing, counts.hits, counts.small_hits
    ));
    parts.join("; ")
}
