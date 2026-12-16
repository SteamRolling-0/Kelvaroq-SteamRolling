// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) fn arena_decommit() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = arena_decommit_asked(std::env::var("KELVAROQ_ARENA_DECOMMIT").ok().as_deref());
        tracing::info!(
            on,
            "commit: the loaded textures' pages of the streamed arena, on the card from their place on, {} \
             (KELVAROQ_ARENA_DECOMMIT=1: decommitted; off by default)",
            if on { "go back to the system with their commit" } else { "are discarded with their commit kept" }
        );
        on
    })
}

fn arena_decommit_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub(crate) fn give_back_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = give_back_asked(std::env::var("KELVAROQ_COMMIT_GIVE_BACK").ok().as_deref());
        tracing::info!(
            on,
            "commit: a commit the system refuses for its limit {} (KELVAROQ_COMMIT_GIVE_BACK=0: refused at once, as before; \
             on by default)",
            if on {
                "has the layer give back what it may do without, and is asked again (a storage read waits)"
            } else {
                "is refused at once"
            }
        );
        on
    })
}

fn give_back_asked(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0")
}

pub fn title_retry_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = title_retry_asked(std::env::var("KELVAROQ_TITLE_ALLOC_RETRY").ok().as_deref());
        tracing::info!(
            on,
            "commit: a title allocation the system refuses for its commit limit {} (KELVAROQ_TITLE_ALLOC_RETRY=0: its \
             failure at once, as before; on by default)",
            if on {
                "has the layer give back what it may do without and is asked again, the title waiting, before the failure \
                 its call foresees"
            } else {
                "gets the failure its call foresees at once"
            }
        );
        on
    })
}

fn title_retry_asked(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0")
}

pub fn heap_again_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = title_retry_asked(std::env::var("KELVAROQ_HEAP_ASK_AGAIN").ok().as_deref());
        tracing::info!(
            on,
            "commit: an allocation of the engine's heap the system refuses for its commit limit {} \
             (KELVAROQ_HEAP_ASK_AGAIN=0: the report at once, as before; on by default)",
            if on {
                "has the layer give back what it may do without and is asked again, 5 s at most, before the \
                 out-of-memory report"
            } else {
                "ends in the out-of-memory report at once"
            }
        );
        on
    })
}

thread_local! {
    static GIVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn heap_wait(bytes: u64) {
    if !GIVING.with(std::cell::Cell::get) {
        short(Asker::Heap, bytes, HEAP_WAIT);
    }
    std::thread::sleep(HEAP_PAUSE);
}

const HEAP_PAUSE: Duration = Duration::from_millis(50);

mod caps;
pub(crate) mod compact;
mod driver_work;
pub(crate) mod host_part;
mod reserve;
pub(crate) mod margin;
mod room;

pub(crate) use caps::{caps, compile_room, margin_caps_on, room, room_now, say_cap};
pub(crate) use room::{MB_PER_WORKER, threshold_mb as margin_threshold_mb};
#[cfg(test)]
pub(crate) use room::{Caps, PoolWatch, STARVED_REFUSALS, Watched, card_cap_given, room_of};

pub(crate) use caps::physical_budgets_on;
pub(crate) use room::Room;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Asker {
    Arena = 0,
    Heap = 1,
    Title = 2,
}

pub(crate) const ARENA_WAIT: Duration = Duration::from_millis(100);
const HEAP_WAIT: Duration = Duration::from_millis(500);
pub(crate) const DEFER_MOST: Duration = Duration::from_secs(20);
const GAP: Duration = Duration::from_millis(250);

pub(crate) fn spent(error: &std::io::Error) -> bool {
    error.raw_os_error().is_some_and(spent_code)
}

pub fn spent_code(code: i32) -> bool {
    matches!(code, 1455 | 8 | 14)
}

pub fn last_code() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

static REFUSED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static MET: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static REFUSED_AGAIN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static TITLE_MET: AtomicU64 = AtomicU64::new(0);
static TITLE_FAILED: AtomicU64 = AtomicU64::new(0);
static HANDLER_MET: AtomicU64 = AtomicU64::new(0);
static HANDLER_FAILED: AtomicU64 = AtomicU64::new(0);
static WAITS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static GIVE_BACKS: AtomicU64 = AtomicU64::new(0);
static GIVEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

struct Giver {
    asked: u64,
    done: u64,
    ended: Option<Instant>,
}

static GIVER: Mutex<Giver> = Mutex::new(Giver { asked: 0, done: 0, ended: None });
static WAKE: Condvar = Condvar::new();
static DONE: Condvar = Condvar::new();
static STARTED: AtomicBool = AtomicBool::new(false);

fn giver() -> std::sync::MutexGuard<'static, Giver> {
    GIVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        give_back_on();
        title_retry_on();
        crate::heap::log_choice();
        let made = std::thread::Builder::new().name("kelvaroq-commit".to_owned()).spawn(|| {
            loop {
                let target = {
                    let mut g = giver();
                    while g.asked == g.done {
                        g = WAKE.wait(g).unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    g.asked
                };
                GIVING.with(|c| c.set(true));
                give_back();
                GIVING.with(|c| c.set(false));
                let mut g = giver();
                g.done = target;
                g.ended = Some(Instant::now());
                DONE.notify_all();
            }
        });
        match made {
            Ok(_) => {
                STARTED.store(true, Relaxed);
                if heap_again_on() {
                    crate::out_of_memory::on_refused_wait(heap_wait);
                }
            }
            Err(e) => tracing::warn!(error = %e, "commit: the give-back's thread could not be made; refusals are not answered"),
        }
    });
}

fn ask() -> u64 {
    start();
    let mut g = giver();
    if g.asked == g.done && g.ended.is_some_and(|at| at.elapsed() < GAP) {
        return g.done;
    }
    if g.asked == g.done {
        g.asked += 1;
        WAKE.notify_one();
    }
    g.asked
}

pub(crate) fn wake() {
    if !STARTED.load(Relaxed) || !give_back_on() {
        return;
    }
    let mut g = giver();
    if g.asked == g.done && !g.ended.is_some_and(|at| at.elapsed() < GAP) {
        g.asked += 1;
        WAKE.notify_one();
    }
}

pub(crate) fn short(asker: Asker, bytes: u64, wait: Duration) {
    REFUSED[asker as usize].fetch_add(1, Relaxed);
    LAST_REFUSED.store(bytes, Relaxed);
    if !give_back_on() {
        return;
    }
    let target = ask();
    let g = giver();
    drop(DONE.wait_timeout_while(g, wait, |g| g.done < target).unwrap_or_else(std::sync::PoisonError::into_inner));
}

static LAST_REFUSED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn asked_again(asker: Asker, met: bool) {
    let counts = if met { &MET } else { &REFUSED_AGAIN };
    counts[asker as usize].fetch_add(1, Relaxed);
}

pub fn zeroed(len: usize, what: &'static str) -> Option<Vec<u8>> {
    zeroed_within(len, what, DEFER_MOST)
}

pub fn zeroed_within(len: usize, what: &'static str, most: Duration) -> Option<Vec<u8>> {
    let once = || -> Option<Vec<u8>> {
        if len == 0 {
            return Some(Vec::new());
        }
        let layout = std::alloc::Layout::array::<u8>(len).ok()?;
        let at = crate::out_of_memory::fallible(|| unsafe { std::alloc::alloc_zeroed(layout) });
        (!at.is_null()).then(|| unsafe { Vec::from_raw_parts(at, len, len) })
    };
    if let Some(v) = once() {
        return Some(v);
    }
    if !give_back_on() {
        REFUSED[Asker::Heap as usize].fetch_add(1, Relaxed);
        return None;
    }
    let began = Instant::now();
    let mut pause = Duration::from_millis(20);
    WAITS[0].fetch_add(1, Relaxed);
    loop {
        short(Asker::Heap, len as u64, HEAP_WAIT);
        let got = once();
        asked_again(Asker::Heap, got.is_some());
        let waited = began.elapsed();
        if let Some(v) = got {
            WAITS[1].fetch_add(waited.as_millis() as u64, Relaxed);
            if say_now() {
                tracing::warn!(
                    bytes = len,
                    waited_ms = waited.as_millis() as u64,
                    "commit: {what}: its buffer, refused by the system for its commit limit, given after the layer gave \
                     memory back (a slow read, not a stop)"
                );
            }
            return Some(v);
        }
        if waited >= most {
            tracing::error!(
                bytes = len,
                waited_ms = waited.as_millis() as u64,
                "commit: {what}: its buffer still refused by the system for its commit limit after the layer gave back \
                 what it may do without, {} ms of asks",
                most.as_millis()
            );
            return None;
        }
        if say_now() {
            tracing::warn!(
                bytes = len,
                waited_ms = waited.as_millis() as u64,
                "commit: {what}: its buffer refused by the system for its commit limit; the layer gives memory back and \
                 the read waits, asking again (at most {} ms)",
                most.as_millis()
            );
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(500));
    }
}

pub(crate) const TITLE_ASKS: u32 = 12;
pub(crate) const TITLE_MOST: Duration = Duration::from_secs(10);
const TITLE_WAIT: Duration = Duration::from_millis(250);
pub(crate) const HANDLER_MOST: Duration = Duration::from_secs(1);

fn pause(k: u32) -> Duration {
    Duration::from_millis(20u64 << k.saturating_sub(1).min(5)).min(Duration::from_millis(500))
}

fn ask_again<T>(
    once: &mut impl FnMut() -> Result<T, i32>,
    code: i32,
    mut give: impl FnMut(u32),
    mut elapsed: impl FnMut() -> Duration,
    most: Duration,
    most_asks: u32,
    mut said: impl FnMut(bool),
) -> (Result<T, i32>, u32) {
    let (mut last, mut asks) = (code, 1);
    while asks < most_asks && elapsed() < most {
        give(asks);
        let got = once();
        asks += 1;
        said(got.is_ok());
        match got {
            Ok(v) => return (Ok(v), asks),
            Err(c) if spent_code(c) => last = c,
            Err(c) => return (Err(c), asks),
        }
    }
    (Err(last), asks)
}

pub fn for_title<T>(what: &'static str, bytes: u64, mut once: impl FnMut() -> Result<T, i32>) -> Result<T, i32> {
    let code = match once() {
        Ok(v) => return Ok(v),
        Err(code) => code,
    };
    if !spent_code(code) {
        return Err(code);
    }
    if !title_retry_on() || !give_back_on() {
        REFUSED[Asker::Title as usize].fetch_add(1, Relaxed);
        TITLE_FAILED.fetch_add(1, Relaxed);
        return Err(code);
    }
    let _zone = kelvaroq_tracy::zone!("commit: a title allocation asked again");
    if say_now() {
        tracing::warn!(
            bytes,
            code,
            "commit: {what}: refused by the system for its commit limit; the layer gives memory back and the title waits, \
             asking again ({TITLE_ASKS} asks over {} s at most)",
            TITLE_MOST.as_secs()
        );
    }
    let began = Instant::now();
    let (got, asks) = ask_again(
        &mut once,
        code,
        |k| {
            short(Asker::Title, bytes, TITLE_WAIT);
            std::thread::sleep(pause(k));
        },
        || began.elapsed(),
        TITLE_MOST,
        TITLE_ASKS,
        |met| asked_again(Asker::Title, met),
    );
    let waited_ms = began.elapsed().as_millis() as u64;
    match &got {
        Ok(_) => {
            TITLE_MET.fetch_add(1, Relaxed);
            if say_now() {
                tracing::warn!(
                    bytes,
                    asks,
                    waited_ms,
                    "commit: {what}: given after the layer gave memory back (the title waited, nothing refused it)"
                );
            }
        }
        Err(code) => {
            let n = TITLE_FAILED.fetch_add(1, Relaxed) + 1;
            if n <= 16 || n.is_power_of_two() {
                tracing::error!(
                    bytes,
                    asks,
                    waited_ms,
                    code,
                    n,
                    "commit: {what}: still refused by the system for its commit limit after the layer gave back what it may \
                     do without: the title gets the failure its call foresees (the first 16 said, then each that doubles \
                     the count)"
                );
            }
        }
    }
    got
}

pub fn title_alloc(layout: std::alloc::Layout, what: &'static str) -> *mut u8 {
    if layout.size() == 0 {
        return std::ptr::null_mut();
    }
    if !title_retry_on() {
        return crate::heap::system_alloc(layout);
    }
    let got = for_title(what, layout.size() as u64, || {
        let at = crate::out_of_memory::fallible(|| crate::heap::system_alloc(layout));
        if at.is_null() { Err(8) } else { Ok(at) }
    });
    got.unwrap_or_else(|_| {
        crate::out_of_memory::refused(layout.size());
        std::ptr::null_mut()
    })
}

pub fn in_handler(mut once: impl FnMut() -> bool) -> bool {
    if once() {
        return true;
    }
    if !title_retry_on() || !give_back_on() {
        return false;
    }
    let began = Instant::now();
    let mut k = 1;
    while began.elapsed() < HANDLER_MOST {
        wake();
        std::thread::sleep(pause(k));
        k += 1;
        if once() {
            HANDLER_MET.fetch_add(1, Relaxed);
            return true;
        }
    }
    HANDLER_FAILED.fetch_add(1, Relaxed);
    false
}

fn say_now() -> bool {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

fn give_back() {
    let (before, [pool, kept, copies], after) = give_back_parts(true);
    GIVE_BACKS.fetch_add(1, Relaxed);
    for (i, b) in [pool, kept, copies, before.saturating_sub(after)].into_iter().enumerate() {
        GIVEN[i].fetch_add(b, Relaxed);
    }
    if say_now() {
        let mb = |b: u64| b >> 20;
        let (total, limit) = system();
        tracing::warn!(
            "commit: the system refused {} KB for its commit limit ({} of {} MB committed on the PC): the layer gave back \
             what it may do without, the snapshot pool {} MB, the kept mip textures {} MB, cold host copies of title \
             textures {} MB, the process heap's free pages; private bytes {} -> {} MB; asked again (give-backs since the \
             start {}; refusals: the streamed arena {}, storage reads' buffers {}, the title's allocations {})",
            LAST_REFUSED.load(Relaxed) >> 10,
            mb(total),
            mb(limit),
            mb(pool),
            mb(kept),
            mb(copies),
            mb(before),
            mb(after),
            GIVE_BACKS.load(Relaxed),
            REFUSED[Asker::Arena as usize].load(Relaxed),
            REFUSED[Asker::Heap as usize].load(Relaxed),
            REFUSED[Asker::Title as usize].load(Relaxed),
        );
    }
}

fn give_back_parts(drop_kept: bool) -> (u64, [u64; 3], u64) {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
    let _zone = kelvaroq_tracy::zone!("commit: the give-back");
    let before = private();
    let pool = crate::memory::shadow::trim_pool();
    let kept = if drop_kept { crate::textures::mips::drop_kept_all() } else { 0 };
    let [_, copies, ..] = crate::textures::resource::give_back_pass(COPIES_GOAL);
    unsafe { HeapCompact(GetProcessHeap(), 0) };
    crate::heap::trim();
    (before, [pool, kept, copies], private())
}

const COPIES_GOAL: u64 = 1 << 30;

fn private() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 { c.PagefileUsage as u64 } else { 0 }
}

fn system() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (0, 0);
    }
    (m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile), m.ullTotalPageFile)
}

pub(crate) fn line(card: [u64; 4]) {
    let mb = |b: u64| b >> 20;
    let private = private();
    let (total, limit) = system();
    let video = card[1] + card[3];
    let [now, ever, at_hand_out, faults] = crate::memory::pager::given();
    let heap_again = crate::out_of_memory::asked_again();
    let mips_refused = crate::textures::mips::reads_refused();
    let held_back = crate::pipeline::emergency_holds();
    let (_, slot_waits, slot_ms, _) = crate::pipeline::compile_slots();
    let (driver_held, driver_holds) = driver_work::state();
    tracing::info!(
        "commit: the process {} MB private: {} MB the system's backing store for its video memory (the card {} MB, \
         shared {} MB: every byte of video memory carries its commit), {} MB the host's; the PC {} of {} MB committed; \
         the streamed arena {} MB committed, its loaded textures' pages given back with their commit {} MB now, {} MB \
         since the start, committed again {} MB at a hand-out and {} pages at an access (their decommit {}); \
         refused by the system since the start: the arena {} (met when asked again {}, refused again {}), storage \
         reads' buffers {} (waits {}, {} ms in all), the title's allocations {} (met after the give-back {}, given \
         their failure {}; an exception handler's pages met after a wait {}, not {}; {}), the engine's heap asked again \
         {} times (met {}, {}), mip reads not made for their buffer {} ({} MB), pipelines held back in the \
         emergency under {} MB of margin {} (draws and dispatches dropped while one stood refused {}), creations that \
         waited for their share of the margin {} ({} ms in all; KELVAROQ_PIPELINE_COMMIT_SLOTS), the driver's \
         background work {} ({} holds since the start; the hold: {}; KELVAROQ_DRIVER_BACKGROUND_HOLD), the commit \
         reserve {} (KELVAROQ_COMMIT_RESERVE_MB), lists given up \
         at a close {}; give-backs {}: the snapshot \
         pool {} MB, the kept mip textures {} MB, cold host copies of title textures {} MB, private bytes {} MB fewer",
        mb(private),
        mb(video),
        mb(card[1]),
        mb(card[3]),
        mb(private.saturating_sub(video)),
        mb(total),
        mb(limit),
        mb(crate::memory::pager::committed()),
        mb(now),
        mb(ever),
        mb(at_hand_out),
        faults,
        if arena_decommit() {
            "on: KELVAROQ_ARENA_DECOMMIT=1"
        } else if compact::trim_textures() {
            "selective on placed GPU blocks"
        } else {
            "off, the default: KELVAROQ_ARENA_DECOMMIT=1 turns it on"
        },
        REFUSED[0].load(Relaxed),
        MET[0].load(Relaxed),
        REFUSED_AGAIN[0].load(Relaxed),
        REFUSED[1].load(Relaxed),
        WAITS[0].load(Relaxed),
        WAITS[1].load(Relaxed),
        REFUSED[2].load(Relaxed),
        TITLE_MET.load(Relaxed),
        TITLE_FAILED.load(Relaxed),
        HANDLER_MET.load(Relaxed),
        HANDLER_FAILED.load(Relaxed),
        if title_retry_on() {
            "asked again, KELVAROQ_TITLE_ALLOC_RETRY=0 for the failure at once"
        } else {
            "the failure at once: KELVAROQ_TITLE_ALLOC_RETRY=0"
        },
        heap_again.0 + heap_again.1,
        heap_again.0,
        if heap_again_on() {
            "the rest reported; KELVAROQ_HEAP_ASK_AGAIN=0 for the report at once"
        } else {
            "off: KELVAROQ_HEAP_ASK_AGAIN=0"
        },
        mips_refused.0,
        mb(mips_refused.1),
        crate::pipeline::EMERGENCY_MB,
        held_back.0,
        held_back.1,
        slot_waits,
        slot_ms,
        if driver_held { "held" } else { "the driver's" },
        driver_holds,
        driver_work::availability(),
        reserve::said(),
        crate::host::closes_given_up(),
        GIVE_BACKS.load(Relaxed),
        mb(GIVEN[0].load(Relaxed)),
        mb(GIVEN[1].load(Relaxed)),
        mb(GIVEN[2].load(Relaxed)),
        mb(GIVEN[3].load(Relaxed)),
    );
    crate::memory::shadow::pool_line();
    crate::memory::staging::line();
    caps::line();
    host_part::line();
    crate::memory::heaps::fresh_line();
}
