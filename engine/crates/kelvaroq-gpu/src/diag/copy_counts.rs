// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_tracy::{Counters, Tally};

pub(crate) enum C {
    Submissions,
    Copies,
    CopyBytes,
    Refreshes,
    RefreshBytes,
    Skipped,
    SkippedBytes,
    Runs,
    RunUs,
    Queries,
    QueryUs,
    MoveUs,
    Unmapped,
    Watches,
    WatchUs,
    Checked,
    Unchanged,
    Fallbacks,
    GuardFaults,
    Frames,
    RecordCalls,
    RecordNs,
    PipelineWaitUs,
    DynamicAsked,
    DynamicRefused,
    DynamicNs,
    NoteNs,
    GpuWrites,
    SnapshotUs,
    BackCompared,
    SparseUs,
    GuardUs,
    WholeBytes,
    BackSubmissions,
    PaceWaits,
    PaceUs,
    UntilRecordUs,
    UntilSubmitUs,
    TailUs,
    ResetNs,
    BackScanUs,
    BackDiffer,
    BackSyncUs,
    Forced,
    GpuWritesLeftOut,
    GpuWritesLeftOutBytes,
    WaitChecks,
    WaitCheckNs,
    HostLists,
    HostListNs,
    HostListsNotRun,
    HostListsOver,
    PartsTogether,
    WholeUs,
    CardUnder2,
    Card2To8,
    Card8To32,
    CardOver32,
    CardUnder2Us,
    Card2To8Us,
    Card8To32Us,
    CardOver32Us,
    NothingBack,
    NothingBackUs,
    WaitsForGroups,
    WaitsForBuffers,
    IndirectBounded,
    TimedGroups,
    TimedOutsideUs,
    TimedOutsideFirstUs,
    UntimedCommands,
}
const COUNTER_SLOTS: usize = 80;
static COUNTER_TOTALS: Counters<COUNTER_SLOTS> = Counters::new();

pub(crate) fn add(c: C, n: u64) {
    COUNTER_TOTALS.add(c as usize, n);
}

pub(crate) fn read_counter(c: C) -> u64 {
    COUNTER_TOTALS.get(c as usize)
}

type RefreshSpans = Tally<(usize, usize), (u64, u64, u64, u32)>;
static REFRESH_SPANS: RefreshSpans = Tally::new();

static FULL_COPIES: Tally<(usize, usize), (u64, u64)> = Tally::new();

pub(crate) fn whole(src: usize, len: usize, us: u64) {
    add(C::WholeUs, us);
    FULL_COPIES.update((src, len), |e| {
        e.0 += 1;
        e.1 += us;
    });
}

static LONGEST_GPU_WAIT: Mutex<(u64, String)> = Mutex::new((0, String::new()));

static GPU_WAITS_BY_WORK: Tally<String, (u64, u64)> = Tally::new();

static TIMED_COMMANDS_BY_KEY: Tally<String, (u64, u64, u64)> = Tally::new();

const PLACEMENT_TAGS: [&str; 9] = ["pcw", "pcb", "mapped", "card", "up", "dir-pc", "dir-card", "faults-pc", "strides-pc"];

const SYSTEM_MEMORY_HOT_TAGS: [&str; 4] = ["pcw", "pcb", "dir-pc", "strides-pc"];

static TIMED_BY_PLACEMENT: Mutex<[(u64, u64); 4 + PLACEMENT_TAGS.len()]> = Mutex::new([(0, 0); 4 + PLACEMENT_TAGS.len()]);

const BINDING_REPORT_COUNT: usize = 24;

static BINDING_REPORT_KEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static BINDINGS_NOTED: Tally<String, (String, u64)> = Tally::new();

pub(crate) fn where_wanted(op: &str) -> Option<String> {
    let wanted = BINDING_REPORT_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    if wanted.is_empty() {
        return None;
    }
    let key = derive_command_key(op);
    wanted.contains(&key).then_some(key)
}

pub(crate) fn where_note(key: String, text: String) {
    BINDINGS_NOTED.update(key, |e| {
        e.0 = text;
        e.1 += 1;
    });
}

pub(crate) fn record_command_time(op: &str, ms: f64) {
    let us = (ms * 1e3) as u64;
    if let Some(at) = op.rfind("{mem ") {
        let list = op[at + 5..].split('}').next().unwrap_or("");
        let has = |w: &str| list.split(',').any(|p| p == w);
        let pc = has("pcw") || has("pcb");
        let any_pc = SYSTEM_MEMORY_HOT_TAGS.iter().any(|w| has(w));
        let mut by = TIMED_BY_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
        let mut add = |i: usize| {
            by[i].0 += 1;
            by[i].1 += us;
        };
        if pc {
            add(0);
        } else {
            add(1);
        }
        if any_pc {
            add(2);
        } else {
            add(3);
        }
        for (i, w) in PLACEMENT_TAGS.iter().enumerate() {
            if has(w) {
                add(4 + i);
            }
        }
    }
    TIMED_COMMANDS_BY_KEY.update(derive_command_key(op), |e| {
        e.0 += 1;
        e.1 += us;
        e.2 = e.2.max(us);
    });
}

fn derive_command_key(op: &str) -> String {
    let head = op.split(" | ").next().unwrap_or(op);
    let word = head.split(' ').next().unwrap_or("");
    match (head.find('['), head.find(']')) {
        (Some(a), Some(b)) if a < b => format!("{word} {}", &head[a..=b]),
        _ => head.split(' ').take(2).collect::<Vec<_>>().join(" "),
    }
}

pub(crate) fn record_gpu_wait(us: u64, what: impl FnOnce() -> String) {
    let (n, t) = match us {
        0..2_000 => (C::CardUnder2, C::CardUnder2Us),
        2_000..8_000 => (C::Card2To8, C::Card2To8Us),
        8_000..32_000 => (C::Card8To32, C::Card8To32Us),
        _ => (C::CardOver32, C::CardOver32Us),
    };
    add(n, 1);
    add(t, us);
    let text = what();
    GPU_WAITS_BY_WORK.update(text.clone(), |e| {
        e.0 += 1;
        e.1 += us;
    });
    let mut longest = LONGEST_GPU_WAIT.lock().unwrap_or_else(|e| e.into_inner());
    if us > longest.0 {
        *longest = (us, text);
    }
}

static WRITEBACK_COMPARES: Tally<(usize, usize), (u64, u64)> = Tally::new();

pub(crate) fn compared(src: usize, len: usize, written: usize) {
    crate::memory::regions::compared(src, len, written);
    WRITEBACK_COMPARES.update((src, len), |e| {
        e.0 += 1;
        e.1 += written as u64;
    });
}

pub(crate) fn record_refresh_span(src: usize, len: usize, us: u64, kind: u32) {
    crate::memory::regions::refreshed(src, len, us);
    REFRESH_SPANS.update_with((src, len), || (0, 0, 0, kind), |e| {
        e.0 += 1;
        e.1 += len as u64;
        e.2 += us;
    });
}

static OWN: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

fn block_class(size: usize) -> usize {
    match size {
        0..0x1000 => 0,
        0x1000..0x1_0000 => 1,
        0x1_0000..0x10_0000 => 2,
        _ => 3,
    }
}

fn own(size: usize, made: bool) {
    let class = block_class(size);
    if made {
        OWN[class].fetch_add(size as u64, Relaxed);
        OWN[4 + class].fetch_add(1, Relaxed);
    } else {
        OWN[class].fetch_sub(size as u64, Relaxed);
        OWN[4 + class].fetch_sub(1, Relaxed);
    }
}

static BIG_BLOCKS: BigBlocks = BigBlocks::new();
const BIG: usize = 32 << 20;

struct BigBlocks {
    at: [std::sync::atomic::AtomicUsize; 64],
    bytes: [AtomicU64; 64],
}

impl BigBlocks {
    const fn new() -> Self {
        BigBlocks {
            at: [const { std::sync::atomic::AtomicUsize::new(0) }; 64],
            bytes: [const { AtomicU64::new(0) }; 64],
        }
    }

    fn note(&self, at: *mut u8, size: usize, made: bool) {
        if size < BIG {
            return;
        }
        for (place, bytes) in self.at.iter().zip(&self.bytes) {
            if made {
                if place.compare_exchange(0, at as usize, Relaxed, Relaxed).is_ok() {
                    bytes.store(size as u64, Relaxed);
                    return;
                }
            } else if place.load(Relaxed) == at as usize {
                bytes.store(0, Relaxed);
                place.store(0, Relaxed);
                return;
            }
        }
    }

    fn sizes(&self) -> Vec<u64> {
        self.bytes.iter().map(|b| b.load(Relaxed)).filter(|&b| b != 0).collect()
    }

    fn reallocated(&self, at: *mut u8, old: usize, size: usize, early: bool, inner: impl FnOnce() -> *mut u8) -> *mut u8 {
        if early {
            self.note(at, old, false);
        }
        let moved = inner();
        if moved.is_null() {
            if early {
                self.note(at, old, true);
            }
        } else {
            if !early {
                self.note(at, old, false);
            }
            self.note(moved, size, true);
        }
        moved
    }
}

fn big_blocks() -> String {
    let mut sizes = BIG_BLOCKS.sizes();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let text: Vec<String> = sizes.iter().map(|b| format!("{:.2}", *b as f64 / (1 << 20) as f64)).collect();
    if text.is_empty() { "none".into() } else { text.join(", ") }
}

struct Counting;

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        let at = crate::out_of_memory::served(layout.size(), unsafe { crate::heap::alloc(layout) }, || unsafe {
            crate::heap::alloc(layout)
        });
        if !at.is_null() {
            own(layout.size(), true);
            BIG_BLOCKS.note(at, layout.size(), true);
        }
        at
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        let first = unsafe { crate::heap::alloc_zeroed(layout) };
        let at = crate::out_of_memory::served(layout.size(), first, || unsafe { crate::heap::alloc_zeroed(layout) });
        if !at.is_null() {
            own(layout.size(), true);
            BIG_BLOCKS.note(at, layout.size(), true);
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        own(layout.size(), false);
        BIG_BLOCKS.note(at, layout.size(), false);
        unsafe { crate::heap::dealloc(at, layout) };
    }

    unsafe fn realloc(&self, at: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        let moved = BIG_BLOCKS.reallocated(at, layout.size(), size, true, || {
            let first = unsafe { crate::heap::realloc(at, layout, size) };
            crate::out_of_memory::served(size, first, || unsafe { crate::heap::realloc(at, layout, size) })
        });
        if !moved.is_null() {
            own(layout.size(), false);
            own(size, true);
        }
        moved
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

pub(crate) fn system_block(layout: std::alloc::Layout, zeroed: bool) -> *mut u8 {
    use std::alloc::GlobalAlloc;
    let ask = || unsafe {
        if zeroed { std::alloc::System.alloc_zeroed(layout) } else { std::alloc::System.alloc(layout) }
    };
    let at = crate::out_of_memory::served(layout.size(), ask(), ask);
    if !at.is_null() {
        own(layout.size(), true);
        BIG_BLOCKS.note(at, layout.size(), true);
    }
    at
}

fn query_process_memory() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.WorkingSetSize as u64, c.PagefileUsage as u64)
}

fn query_system_memory() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    (m.ullAvailPhys, m.ullAvailPageFile)
}

fn sample_residency(asked: &mut Vec<[usize; 2]>, stands: &mut Vec<(usize, u64)>, present: &mut [u64; 10]) {
    use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let ok = unsafe {
        K32QueryWorkingSetEx(GetCurrentProcess(), asked.as_mut_ptr().cast(), (asked.len() * 16) as u32)
    } != 0;
    if ok {
        for (a, &(kind, bytes)) in asked.iter().zip(stands.iter()) {
            if a[1] & 1 != 0 {
                present[kind] += bytes;
            }
        }
    }
    asked.clear();
    stands.clear();
}

fn log_address_space() {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_WRITECOMBINE,
        VirtualQuery,
    };
    const REGION_KIND_LABELS: [&str; 10] = [
        "the title's heaps (private, console addresses)",
        "views of the title's pages (mapped, console addresses)",
        "the title's page pool (mapped, 1 GB and more)",
        "process heap segments (private, 15.8 MB each)",
        "windows of title memory and other 4 MiB allocations",
        "write-combined (buffers shared with the card)",
        "other private allocations of 1 MB and more",
        "other private allocations under 1 MB",
        "files and other mappings at host addresses",
        "programs and libraries",
    ];
    const GUEST_ADDRESS_LIMIT: usize = 1 << 40;
    const RESIDENCY_SAMPLE_STRIDE: usize = 64 << 10;
    let started = std::time::Instant::now();
    type AddressRegion = (usize, usize, usize, bool, u32, u32);
    let mut regions: Vec<AddressRegion> = Vec::new();
    let mut at = 0usize;
    loop {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        if m.State != MEM_FREE {
            regions.push((
                m.AllocationBase as usize,
                m.BaseAddress as usize,
                m.RegionSize,
                m.State == MEM_COMMIT,
                m.Type,
                m.Protect,
            ));
        }
        let next = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        if next <= at {
            break;
        }
        at = next;
    }
    let mut whole: HashMap<usize, usize> = HashMap::new();
    for r in &regions {
        *whole.entry(r.0).or_default() += r.2;
    }
    let kind = |r: &AddressRegion| -> usize {
        let size = whole.get(&r.0).copied().unwrap_or(0);
        let console = r.0 < GUEST_ADDRESS_LIMIT;
        if r.4 == MEM_IMAGE {
            9
        } else if r.4 == MEM_MAPPED {
            match (console, size >= 1 << 30) {
                (false, _) => 8,
                (true, true) => 2,
                (true, false) => 1,
            }
        } else if console {
            0
        } else if size == 0xfd_0000 {
            3
        } else if size == 4 << 20 {
            4
        } else if r.5 & PAGE_WRITECOMBINE != 0 {
            5
        } else if size >= 1 << 20 {
            6
        } else {
            7
        }
    };
    let mut committed = [0u64; 10];
    let mut present = [0u64; 10];
    let mut asked: Vec<[usize; 2]> = Vec::with_capacity(4096);
    let mut stands: Vec<(usize, u64)> = Vec::with_capacity(4096);
    for r in regions.iter().filter(|r| r.3) {
        let k = kind(r);
        committed[k] += r.2 as u64;
        let mut offset = 0;
        while offset < r.2 {
            asked.push([r.1 + offset, 0]);
            stands.push((k, RESIDENCY_SAMPLE_STRIDE.min(r.2 - offset) as u64));
            if asked.len() == 4096 {
                sample_residency(&mut asked, &mut stands, &mut present);
            }
            offset += RESIDENCY_SAMPLE_STRIDE;
        }
    }
    if !asked.is_empty() {
        sample_residency(&mut asked, &mut stands, &mut present);
    }
    let text: Vec<String> = (0..REGION_KIND_LABELS.len())
        .filter(|&k| committed[k] > 0)
        .map(|k| format!("{} {} MB ({} MB in memory)", REGION_KIND_LABELS[k], committed[k] >> 20, present[k] >> 20))
        .collect();
    tracing::debug!(
        "memory map ({} regions, {} ms): {}",
        regions.len(),
        started.elapsed().as_millis(),
        text.join("; ")
    );
    let mut by_allocation: HashMap<usize, (usize, u64)> = HashMap::new();
    for r in regions.iter().filter(|r| r.3) {
        let k = kind(r);
        if k == 5 || k == 6 {
            by_allocation.entry(r.0).or_insert((k, 0)).1 += r.2 as u64;
        }
    }
    let mut groups: HashMap<(usize, usize), (u64, u64)> = HashMap::new();
    for (base, &(k, bytes)) in &by_allocation {
        let group = groups.entry((k, whole.get(base).copied().unwrap_or(0))).or_default();
        group.0 += 1;
        group.1 += bytes;
    }
    let mut groups: Vec<((usize, usize), (u64, u64))> = groups.into_iter().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.1));
    let biggest: Vec<String> = groups
        .iter()
        .take(20)
        .map(|&((k, size), (n, bytes))| {
            format!(
                "{n} of {:.2} MB{}: {} MB",
                size as f64 / (1 << 20) as f64,
                if k == 5 { " write-combined" } else { "" },
                bytes >> 20
            )
        })
        .collect();
    tracing::debug!(
        "memory map, other private allocations by size, the {} biggest groups of {} (committed): {}",
        biggest.len(),
        groups.len(),
        biggest.join("; ")
    );
}

fn log_memory_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let mb = |v: u64| v as f64 / (1 << 20) as f64;
    let (working, private) = query_process_memory();
    let (free, left) = query_system_memory();
    let c = crate::memory::shadow::census();
    let copies = [c[0], c[1], c[2], c[3], c[14], c[15]];
    let textures = [0, 1].map(|i| crate::textures::resource::HOST_TEXTURES[i].load(Relaxed));
    let made: Vec<u64> = crate::host::MADE.iter().map(|m| m.load(Relaxed)).collect();
    let windows = crate::memory::shadow::windows();
    let textures_now = crate::textures::resource::census();
    let census = textures_now.counts;
    let copies_made = crate::textures::resource::COPIES_MADE.load(Relaxed);
    let card = crate::host::host()
        .and_then(|h| h.video_memory())
        .unwrap_or_default();
    if let Some(h) = crate::host::host() {
        h.log_video_memory("with the memory line");
    }
    static MEMORY_REPORTS: AtomicU64 = AtomicU64::new(0);
    static ADDRESS_WALK_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if MEMORY_REPORTS.fetch_add(1, Relaxed) % 6 == 5 && !ADDRESS_WALK_RUNNING.swap(true, Relaxed) {
        let walk = std::thread::Builder::new().name("kelvaroq-memory-map".into()).spawn(|| {
            log_address_space();
            ADDRESS_WALK_RUNNING.store(false, Relaxed);
        });
        if walk.is_err() {
            ADDRESS_WALK_RUNNING.store(false, Relaxed);
        }
    }
    let kept = crate::pipeline::kept();
    tracing::debug!(
        "memory kept beside the lines below: {} shader containers {:.0} MB, {} translations \
         {:.0} MB",
        kept[0],
        mb(kept[1]),
        kept[2],
        mb(kept[3]),
    );
    tracing::debug!(
        "memory of textures: {} title textures have no host copy yet ({:.0} MB of title memory); \
         host copies the host renders to or writes: {} alive {:.0} MB; host copies the title \
         fills: {} alive {:.0} MB ({} of them placed); {} host copies made in all; the card: \
         {:.0} MB in use of a budget of {:.0} MB, {:.0} MB of the PC's memory shared with it in use",
        census[2],
        mb(census[3]),
        census[0],
        mb(census[1]),
        census[4],
        mb(census[5]),
        census[6],
        copies_made,
        mb(card[1]),
        mb(card[0]),
        mb(card[3]),
    );
    log_host_texture_census(&textures_now);
    crate::memory::regions::log_pool(&textures_now.in_pool, &textures_now.pool_all);
    crate::memory::alias_pool::report();
    tracing::debug!(
        "memory let go since the start: {} windows outside buffers {:.0} MB; of the windows alive, \
         {:.0} MB lie between the lowest and highest address asked for in each",
        windows[0],
        mb(windows[1]),
        mb(windows[2]),
    );
    tracing::debug!(
        "memory: {:.0} MB private ({:.0} MB of it in memory; the PC has {:.0} MB free and {:.0} MB \
         left to commit); host copies of title memory: {} alive {:.0} MB, of them {} windows \
         outside buffers {:.0} MB; snapshot buffers kept: {} reserving {:.0} MB; host textures: {} \
         alive {:.0} MB, \
         {} placed in title memory; made so far: {} upload buffers {:.0} MB, {} shared buffers \
         {:.0} MB, {} card buffers {:.0} MB",
        mb(private),
        mb(working),
        mb(free),
        mb(left),
        copies[0],
        mb(copies[1]),
        copies[2],
        mb(copies[3]),
        copies[4],
        mb(copies[5]),
        textures[0],
        mb(textures[1]),
        crate::textures::resource::placed_textures(),
        made[0],
        mb(made[1]),
        made[2],
        mb(made[3]),
        made[4],
        mb(made[5]),
    );
    tracing::debug!(
        "memory, placed textures: {} of them were asked for again with other filler words in their description (one resource and host copy each since the filler left the key)",
        crate::textures::resource::placed_filler_twins()
    );
    let alive: Vec<u64> = crate::host::ALIVE.iter().map(|a| a.load(Relaxed)).collect();
    let window = crate::memory::shadow::window_use();
    let views = crate::submission::descriptor::views_kept();
    let own: Vec<u64> = OWN.iter().map(|o| o.load(Relaxed)).collect();
    tracing::debug!(
        "memory, what holds it: {} host lists alive; their scratch memory: {} chunks {:.0} MB, of them {} chunks {:.0} MB spare ({} taken from the spare ones so far); their other upload buffers: {} alive {:.0} MB; windows outside buffers: {:.0} MB of their pages ever copied, {} shown by descriptor slots {:.0} MB, {} held by lists or the pass over the heap {:.0} MB, {} asked for without a length {:.0} MB; buffer views of the heap whose slot showed another copy than the one brought up to date: {}; distinct views kept: {} ({} free) {:.0} MB; our own allocations: {:.0} MB in {} blocks (under 4 KiB {:.0} MB in {}, to 64 KiB {:.0} MB in {}, to 1 MiB {:.0} MB in {}, larger {:.0} MB in {})",
        alive[0],
        alive[1],
        mb(alive[2]),
        alive[3],
        mb(alive[4]),
        alive[5],
        alive[6],
        mb(alive[7]),
        mb(window[0]),
        window[1],
        mb(window[2]),
        window[3],
        mb(window[4]),
        window[5],
        mb(window[6]),
        crate::submission::draw::HEAP_VIEWS_ELSEWHERE.load(Relaxed),
        views[0],
        views[1],
        mb(views[2]),
        mb(own[..4].iter().sum()),
        own[4..].iter().sum::<u64>(),
        mb(own[0]),
        own[4],
        mb(own[1]),
        own[5],
        mb(own[2]),
        own[6],
        mb(own[3]),
        own[7],
    );
    let lists: Vec<u64> = crate::host::LISTS.iter().map(|l| l.load(Relaxed)).collect();
    tracing::debug!(
        "memory, more: views named whole in their records since the start: {} constant buffer \
         views, {} views of placed memory; of the view table's entries {} are constant buffer \
         views and {} views of placed memory; shapes of placed views kept: {}; host lists: {} \
         made by the host, {} preludes made for them, private bytes grew {:.0} MB while \
         lists were made; twins of depth textures: {:.0} MB; host copies of \
         placed textures whose title memory is not mapped any more (estimate): {:.0} MB, of \
         them still shown by a descriptor slot {:.0} MB; our own blocks of 32 MB and more, in MB: {}",
        views[6],
        views[7],
        views[3],
        views[4],
        views[5],
        lists[0],
        lists[1],
        lists[2] as i64 as f64 / (1 << 20) as f64,
        mb(census[7]),
        mb(census[8]),
        mb(census[9]),
        big_blocks(),
    );
    tracing::debug!(
        "memory, windows: the {:.0} MB of windows lie over {:.0} MB of title memory (the rest is \
         memory that is in more than one window, and is copied once for each); host lists never \
         reset since they were made: {}",
        mb(copies[3]),
        mb(crate::memory::shadow::window_cover()),
        lists[3],
    );
}

fn log_host_texture_census(c: &crate::textures::resource::Census) {
    use crate::textures::resource::{KINDS, SIZES};
    let mib = |v: u64| v as f64 / (1 << 20) as f64;
    let place = |by: &[[[u64; 2]; SIZES.len()]; KINDS.len()]| {
        let sum = |cells: &[[u64; 2]]| cells.iter().fold([0u64; 2], |a, c| [a[0] + c[0], a[1] + c[1]]);
        let all = sum(by.iter().map(|k| sum(&k[..])).collect::<Vec<_>>().as_slice());
        let kinds: Vec<String> = KINDS
            .iter()
            .zip(by)
            .filter(|(_, k)| k.iter().any(|c| c[0] > 0))
            .map(|(name, k)| {
                let [n, bytes] = sum(&k[..]);
                let sizes: Vec<String> = SIZES
                    .iter()
                    .zip(k)
                    .filter(|(_, c)| c[0] > 0)
                    .map(|(size, c)| format!("{size} {} {:.1} MiB", c[0], mib(c[1])))
                    .collect();
                format!("{name} {n} {:.1} MiB ({})", mib(bytes), sizes.join(", "))
            })
            .collect();
        format!("{} {:.1} MiB: {}", all[0], mib(all[1]), if kinds.is_empty() { "none".to_owned() } else { kinds.join(", ") })
    };
    tracing::debug!(
        "memory of textures, host copies by place, kind and size: in the alias pool {}; outside the alias pool {}; \
         no host copy yet: in the alias pool {} ({:.1} MiB of title memory), outside it {} ({:.1} MiB)",
        place(&c.by[0]),
        place(&c.by[1]),
        c.unmade[0][0],
        mib(c.unmade[0][1]),
        c.unmade[1][0],
        mib(c.unmade[1][1]),
    );
    tracing::debug!(
        "memory of textures, the {} largest host copies: {}",
        c.largest.len(),
        c.largest.iter().map(|(_, what)| what.as_str()).collect::<Vec<_>>().join("; "),
    );
    let t = &c.twins;
    tracing::debug!(
        "memory of textures, depth twins: {} colour twins {:.1} MiB, {} depth plane twins {:.1} MiB, {} through \
         buffers {:.1} MiB; asked for an unordered access view or barrier since made: {} colour twins {:.1} MiB, {} \
         depth plane twins {:.1} MiB; depth textures none of whose twins was ever asked for: {}, their twins and \
         through buffers {:.1} MiB",
        t[0],
        mib(t[1]),
        t[2],
        mib(t[3]),
        t[4],
        mib(t[5]),
        t[6],
        mib(t[7]),
        t[8],
        mib(t[9]),
        t[10],
        mib(t[11]),
    );
}

fn read_monotonic_us() -> u64 {
    static COUNTS_CLOCK_ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    COUNTS_CLOCK_ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

static LAST_PRESENT_US: AtomicU64 = AtomicU64::new(0);
static LAST_SUBMISSION_RETURN_US: AtomicU64 = AtomicU64::new(0);
static LIST_CALL_SINCE_PRESENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static SUBMISSION_SINCE_PRESENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[derive(Default, Clone, Copy)]
struct SubmitThreadAccount {
    submissions: u64,
    between: u64,
    between_user: u64,
    between_kernel: u64,
    between_ours: u64,
    lock: u64,
    before: u64,
    inside_user: u64,
    inside_kernel: u64,
    inside_wall: u64,
}

static SUBMIT_THREAD_ACCOUNTS: Mutex<Vec<(u32, SubmitThreadAccount)>> = Mutex::new(Vec::new());
static RECORD_THREAD_TOTALS: Mutex<Vec<(u32, u64, u64)>> = Mutex::new(Vec::new());

thread_local! {
    static LAST_SUBMISSION_EXIT: std::cell::Cell<Option<(u64, u64, u64)>> = const { std::cell::Cell::new(None) };
    static CURRENT_SUBMISSION_ENTRY: std::cell::Cell<(u64, u64, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
    static LIST_CALL_NS_SINCE_SUBMIT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static UNFLUSHED_LIST_CALLS: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn read_thread_id() -> u32 {
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

fn convert_filetime_us(t: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10
}

fn query_thread_cpu_time() -> (u64, u64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) };
    (convert_filetime_us(user), convert_filetime_us(kernel))
}

fn query_process_cpu_time() -> (u64, u64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    (convert_filetime_us(user), convert_filetime_us(kernel))
}

fn find_submit_account(all: &mut Vec<(u32, SubmitThreadAccount)>, id: u32) -> &mut SubmitThreadAccount {
    let at = match all.iter().position(|s| s.0 == id) {
        Some(at) => at,
        None => {
            all.push((id, SubmitThreadAccount::default()));
            all.len() - 1
        }
    };
    &mut all[at].1
}

pub(crate) fn record_list_call(started: std::time::Instant) {
    let ns = started.elapsed().as_nanos() as u64;
    add(C::RecordCalls, 1);
    add(C::RecordNs, ns);
    if !LIST_CALL_SINCE_PRESENT.load(Relaxed) && !LIST_CALL_SINCE_PRESENT.swap(true, Relaxed) {
        let began = read_monotonic_us().saturating_sub(ns / 1000);
        add(C::UntilRecordUs, began.saturating_sub(LAST_PRESENT_US.load(Relaxed)));
        check_fence_before_first_call(began);
    }
    LIST_CALL_NS_SINCE_SUBMIT.with(|o| o.set(o.get() + ns));
    let (unsent, calls) = UNFLUSHED_LIST_CALLS.with(|u| u.get());
    let (unsent, calls) = (unsent + ns, calls + 1);
    if unsent < 2_000_000 {
        UNFLUSHED_LIST_CALLS.with(|u| u.set((unsent, calls)));
        return;
    }
    UNFLUSHED_LIST_CALLS.with(|u| u.set((0, 0)));
    let id = read_thread_id();
    let mut all = RECORD_THREAD_TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|r| r.0 == id) {
        Some(r) => (r.1, r.2) = (r.1 + unsent, r.2 + calls),
        None => all.push((id, unsent, calls)),
    }
}

pub(crate) fn mark_submission_entry() {
    let now = read_monotonic_us();
    if !SUBMISSION_SINCE_PRESENT.load(Relaxed) && !SUBMISSION_SINCE_PRESENT.swap(true, Relaxed) {
        add(C::UntilSubmitUs, now.saturating_sub(LAST_PRESENT_US.load(Relaxed)));
    }
    let (user, kernel) = query_thread_cpu_time();
    CURRENT_SUBMISSION_ENTRY.with(|e| e.set((user, kernel, now)));
    let ours = LIST_CALL_NS_SINCE_SUBMIT.with(|o| o.replace(0));
    if let Some((left, u, k)) = LAST_SUBMISSION_EXIT.with(|l| l.get()) {
        let mut all = SUBMIT_THREAD_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
        let s = find_submit_account(&mut all, read_thread_id());
        s.between += now.saturating_sub(left);
        s.between_user += user.saturating_sub(u);
        s.between_kernel += kernel.saturating_sub(k);
        s.between_ours += ours;
    }
}

pub(crate) fn mark_submission_exit(lock: u64, before: u64) {
    let now = read_monotonic_us();
    LAST_SUBMISSION_RETURN_US.store(now, Relaxed);
    let (user, kernel) = query_thread_cpu_time();
    let (u, k, called) = CURRENT_SUBMISSION_ENTRY.with(|e| e.get());
    LAST_SUBMISSION_EXIT.with(|l| l.set(Some((now, user, kernel))));
    LIST_CALL_NS_SINCE_SUBMIT.with(|o| o.set(0));
    let mut all = SUBMIT_THREAD_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let s = find_submit_account(&mut all, read_thread_id());
    s.submissions += 1;
    s.lock += lock;
    s.before += before;
    s.inside_user += user.saturating_sub(u);
    s.inside_kernel += kernel.saturating_sub(k);
    s.inside_wall += now.saturating_sub(called);
}

pub(crate) fn mark_present_call() {
    add(C::TailUs, read_monotonic_us().saturating_sub(LAST_SUBMISSION_RETURN_US.load(Relaxed)));
}

pub(crate) fn count_presented_frame() {
    add(C::Frames, 1);
    LAST_PRESENT_US.store(read_monotonic_us(), Relaxed);
    LIST_CALL_SINCE_PRESENT.store(false, Relaxed);
    SUBMISSION_SINCE_PRESENT.store(false, Relaxed);
}

fn query_page_faults() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    u64::from(c.PageFaultCount)
}

pub(crate) fn log(frames: f64) {
    let counted = COUNTER_TOTALS.take(C::Frames as usize);
    let frames = if counted > 0 { counted as f64 } else { frames };
    static LAST_PAGE_FAULTS: AtomicU64 = AtomicU64::new(0);
    let faults = query_page_faults();
    let faults = faults - LAST_PAGE_FAULTS.swap(faults, Relaxed).min(faults);
    let c: Vec<f64> = COUNTER_TOTALS.take_all().iter().map(|&n| n as f64 / frames).collect();
    let mb = |v: f64| v / 1e6;
    let ms = |v: f64| v / 1e3;
    tracing::debug!(
        "copies per frame: {:.1} submissions; {:.0} title copies {:.1} MB; {:.0} refreshes {:.1} MB, \
         {:.0} skipped {:.1} MB; {:.0} runs {:.1} ms; {:.0} queries {:.2} ms, moves {:.2} ms, \
         {:.2} MB unmapped; {:.0} page faults; {:.0} watches {:.2} ms, {:.1} MB checked, {:.1} MB \
         unchanged; {:.1} fallbacks; {:.0} guard faults",
        c[C::Submissions as usize],
        c[C::Copies as usize],
        mb(c[C::CopyBytes as usize]),
        c[C::Refreshes as usize],
        mb(c[C::RefreshBytes as usize]),
        c[C::Skipped as usize],
        mb(c[C::SkippedBytes as usize]),
        c[C::Runs as usize],
        ms(c[C::RunUs as usize]),
        c[C::Queries as usize],
        ms(c[C::QueryUs as usize]),
        ms(c[C::MoveUs as usize]),
        mb(c[C::Unmapped as usize]),
        faults as f64 / frames,
        c[C::Watches as usize],
        ms(c[C::WatchUs as usize]),
        mb(c[C::Checked as usize]),
        mb(c[C::Unchanged as usize]),
        c[C::Fallbacks as usize],
        c[C::GuardFaults as usize],
    );
    tracing::debug!(
        "recording per frame ({frames:.0} frames): {:.0} list calls {:.1} ms (all recording \
         threads); {:.1} ms waiting for pipelines; dynamic slots: {:.0} runs asked, {:.0} \
         refused, {:.1} ms searching; notes {:.1} ms; shader-written ranges: {:.0} steps in \
         {:.1} submissions, snapshots {:.1} ms, {:.1} MB compared back; sparse reads {:.1} ms; \
         guards {:.1} ms; {:.1} MB copied whole (memory not watched); {:.1} frame waits \
         sleeping {:.1} ms (all threads); ranges of shaders that cannot store to buffers: \
         {:.0} steps {:.1} MB left out",
        c[C::RecordCalls as usize],
        c[C::RecordNs as usize] / 1e6,
        ms(c[C::PipelineWaitUs as usize]),
        c[C::DynamicAsked as usize],
        c[C::DynamicRefused as usize],
        c[C::DynamicNs as usize] / 1e6,
        c[C::NoteNs as usize] / 1e6,
        c[C::GpuWrites as usize],
        c[C::BackSubmissions as usize],
        ms(c[C::SnapshotUs as usize]),
        mb(c[C::BackCompared as usize]),
        ms(c[C::SparseUs as usize]),
        ms(c[C::GuardUs as usize]),
        mb(c[C::WholeBytes as usize]),
        c[C::PaceWaits as usize],
        ms(c[C::PaceUs as usize]),
        c[C::GpuWritesLeftOut as usize],
        mb(c[C::GpuWritesLeftOutBytes as usize]),
    );
    let [aliased, mapped, many] = [0, 1, 2].map(|n| crate::memory::watch::ALIASES[n].load(std::sync::atomic::Ordering::Relaxed));
    tracing::debug!(
        "other views of guarded blocks, since the start: {aliased} blocks guarded with other views of their bytes, \
         {mapped} noted written because a view of their bytes was mapped, {many} pages of more than {} views guarded at \
         one address",
        crate::memory::watch::MANY_VIEWS
    );
    static CPU: Mutex<(u64, u64)> = Mutex::new((0, 0));
    let (user, kernel) = query_process_cpu_time();
    let (user, kernel) = {
        let mut last = CPU.lock().unwrap_or_else(|e| e.into_inner());
        let spent = (user.saturating_sub(last.0), kernel.saturating_sub(last.1));
        *last = (user, kernel);
        (spent.0 as f64 / 1e3 / frames, spent.1 as f64 / 1e3 / frames)
    };
    tracing::debug!(
        "frame account per frame: after a present {:.1} ms until the first list call and {:.1} ms \
         until the first submission; {:.1} ms from the last submission to the present call; \
         lists reset in {:.1} ms; the process ran {user:.0} ms user + {kernel:.0} ms kernel on \
         all threads; what shaders wrote: {:.1} ms finding {:.0} pieces that differ, {:.1} ms \
         putting them back; {:.1} held \
         submissions run at the present with their waits not met; waits for memory values: \
         {:.0} looks {:.1} ms; {:.0} host lists made {:.1} ms, {:.0} dropped at their landing as not run by their \
         submission and {:.0} as over the idle pool's bounds; {:.0} parts of held submissions \
         ran alone that the next part could have run with",
        ms(c[C::UntilRecordUs as usize]),
        ms(c[C::UntilSubmitUs as usize]),
        ms(c[C::TailUs as usize]),
        c[C::ResetNs as usize] / 1e6,
        ms(c[C::BackScanUs as usize]),
        c[C::BackDiffer as usize],
        ms(c[C::BackSyncUs as usize]),
        c[C::Forced as usize],
        c[C::WaitChecks as usize],
        c[C::WaitCheckNs as usize] / 1e6,
        c[C::HostLists as usize],
        c[C::HostListNs as usize] / 1e6,
        c[C::HostListsNotRun as usize],
        c[C::HostListsOver as usize],
        c[C::PartsTogether as usize],
    );
    let whole = FULL_COPIES.take_heaviest(|&(_, len), &(n, _)| len as u64 * n);
    tracing::debug!(
        "  copied whole (memory not watched): {:.1} ms per frame in {} ranges; the largest follow",
        ms(c[C::WholeUs as usize]),
        whole.len()
    );
    for ((src, len), (n, us)) in whole.into_iter().take(6) {
        tracing::debug!(
            "  copied whole from {src:#x}+{len:#x}: {:.1}x/frame, {:.2} MB/frame, {:.2} ms/frame",
            n as f64 / frames,
            (len as u64 * n) as f64 / 1e6 / frames,
            us as f64 / 1e3 / frames
        );
    }
    let longest = std::mem::take(&mut *LONGEST_GPU_WAIT.lock().unwrap_or_else(|e| e.into_inner()));
    tracing::debug!(
        "  waiting for the card per frame: {:.1} submissions under 2 ms ({:.1} ms), {:.1} of 2-8 ms \
         ({:.1} ms), {:.1} of 8-32 ms ({:.1} ms), {:.1} longer ({:.1} ms); {:.1} submissions hand \
         nothing back to the title ({:.1} ms of the waiting); the longest since the last line: \
         {:.1} ms, {}",
        c[C::CardUnder2 as usize],
        ms(c[C::CardUnder2Us as usize]),
        c[C::Card2To8 as usize],
        ms(c[C::Card2To8Us as usize]),
        c[C::Card8To32 as usize],
        ms(c[C::Card8To32Us as usize]),
        c[C::CardOver32 as usize],
        ms(c[C::CardOver32Us as usize]),
        c[C::NothingBack as usize],
        ms(c[C::NothingBackUs as usize]),
        longest.0 as f64 / 1e3,
        longest.1
    );
    let by = GPU_WAITS_BY_WORK.take_heaviest(|_, &(_, us)| us);
    for (what, (n, us)) in by.into_iter().take(12) {
        tracing::debug!(
            "  the card's time by what ran: {:.1} ms a frame in {:.1} submissions a frame: {}",
            us as f64 / 1e3 / frames,
            n as f64 / frames,
            what.chars().take(700).collect::<String>()
        );
    }
    let by = TIMED_COMMANDS_BY_KEY.take_heaviest(|_, &(_, us, _)| us);
    if !by.is_empty() {
        let mut kinds: Vec<(String, u64, u64)> = Vec::new();
        for (what, (n, us, _)) in &by {
            let word = what.split(' ').next().unwrap_or("").to_owned();
            match kinds.iter_mut().find(|k| k.0 == word) {
                Some(k) => (k.1, k.2) = (k.1 + n, k.2 + us),
                None => kinds.push((word, *n, *us)),
            }
        }
        kinds.sort_by_key(|k| std::cmp::Reverse(k.2));
        let all: u64 = kinds.iter().map(|k| k.2).sum();
        let text: Vec<String> =
            kinds.iter().map(|(word, n, us)| format!("{word} {:.1} ms in {:.0}", *us as f64 / 1e3 / frames, *n as f64 / frames)).collect();
        tracing::debug!(
            "  the card's time by command (timing run), all {} kinds together: {:.1} ms a frame; by first word: {}",
            by.len(),
            all as f64 / 1e3 / frames,
            text.join(", ")
        );
    }
    if !by.is_empty() {
        crate::raytracing::bvh::timing_line(&by, frames);
        let mem = std::mem::take(&mut *TIMED_BY_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()));
        let part = |(n, us): (u64, u64)| format!("{:.1} ms in {:.0}", us as f64 / 1e3 / frames, n as f64 / frames);
        let words: Vec<String> = PLACEMENT_TAGS
            .iter()
            .zip(&mem[4..])
            .map(|(w, &v)| format!("{w} {}", part(v)))
            .collect();
        tracing::debug!(
            "  the card's time by where commands' buffers live (timing run): reading host copies in the PC's memory {}, \
             the rest {}; binding anything in the PC's memory that they read on every access (a copy, our directory of \
             title memory by address or our stride table there) {}, binding none {}; by what \
             they read (a command counts under each): {} (pcw: windows in the PC's memory, pcb: title buffers' copies \
             there, mapped: windows mapped in the card's memory, card: copies in the card's \
             memory, up: constant buffers filled in scratch memory, dir-pc/dir-card: our directory of title memory by \
             address, read before every access by address, faults-pc: our fault notes, written only where an access \
             finds no copy, strides-pc: our element strides by heap slot, read before every access through a view \
             picked from the heap; views picked from the heap by index are not looked at)",
            part(mem[0]),
            part(mem[1]),
            part(mem[2]),
            part(mem[3]),
            words.join(", ")
        );
    }
    let wanted: Vec<String> = by.iter().take(BINDING_REPORT_COUNT).map(|(what, _)| what.clone()).collect();
    let seen = BINDINGS_NOTED.take();
    for (rank, (what, (n, us, _))) in by.iter().take(BINDING_REPORT_COUNT).enumerate() {
        if let Some((text, noted)) = seen.get(what) {
            tracing::debug!(
                "  where the slowest programs' memory is (timing run) #{}: {what}: {:.2} ms a frame in {:.1} commands \
                 a frame ({noted} noted since the last report; the last one): {text}",
                rank + 1,
                *us as f64 / 1e3 / frames,
                *n as f64 / frames,
            );
        }
    }
    *BINDING_REPORT_KEYS.lock().unwrap_or_else(|e| e.into_inner()) = wanted;
    for (what, (n, us, longest)) in by.into_iter().take(40) {
        tracing::debug!(
            "  the card's time by command (timing run): {:.2} ms a frame in {:.1} commands a frame, the longest {:.2} ms: {what}",
            us as f64 / 1e3 / frames,
            n as f64 / frames,
            longest as f64 / 1e3
        );
    }
    tracing::debug!(
        "  waits for every earlier shader write, per frame: {:.0} for the title's barrier groups, {:.0} \
         for its barriers on buffers; {:.0} indirect commands bounded (a dispatch of ours between two \
         such waits each)",
        c[C::WaitsForGroups as usize],
        c[C::WaitsForBuffers as usize],
        c[C::IndirectBounded as usize],
    );
    if c[C::TimedGroups as usize] > 0.0 {
        tracing::debug!(
            "  the timing run's waits past the timed commands, per frame: {:.1} lists waited for on their own; {:.1} ms \
             in the first list of each submission (with the card copies' list sent ahead of it), {:.1} ms in the others \
             (submission and wake-up, each list's start); {:.0} commands past a list's {} timestamps, not timed",
            c[C::TimedGroups as usize],
            ms(c[C::TimedOutsideFirstUs as usize]),
            ms(c[C::TimedOutsideUs as usize]),
            c[C::UntimedCommands as usize],
            crate::host::STAMPS
        );
    }
    crate::submission::draw::window_report(frames);
    crate::submission::barriers::stats::report(frames);
    crate::passes::report(frames);
    crate::device::root_size::report(frames);
    crate::pipeline::blobs_report();
    crate::pipeline::live_quads_report();
    crate::submission::draw::input_report(frames);
    crate::memory::shadow::kept_report(frames);
    crate::pipeline::lane_reads_report();
    crate::pipeline::lds_meetings_report();
    crate::pipeline::shader_replace::report();
    crate::diag::title_writers::log_writer_chains();
    crate::diag::vm_calls::log_vm_calls(frames);
    crate::memory::streamed::card_pieces::report(frames);
    crate::raytracing::bvh::report(frames);
    crate::presentation::upscale::dlss::report(frames);
    crate::presentation::upscale::sharpen::report(frames);
    crate::presentation::framegen::dlssfg::report(frames);
    crate::raytracing::structures::report(frames);
    crate::diag::translated_loops::log_stopped_loops();
    crate::submission::query::report(frames);
    crate::textures::events::report(frames);
    crate::textures::views::format::report(frames);
    crate::textures::views::halves::report(frames);
    crate::memory::copy_back::report(frames);
    let compared = WRITEBACK_COMPARES.take_heaviest(|&(_, len), &(n, _)| len as u64 * n);
    tracing::debug!("  compared after submissions: {} ranges; the largest follow", compared.len());
    for ((src, len), (n, written)) in compared.into_iter().take(8) {
        tracing::debug!(
            "  compared {src:#x}+{len:#x}: {:.1}x/frame, {:.2} MB/frame, {:.3} MB/frame of it written back",
            n as f64 / frames,
            (len as u64 * n) as f64 / 1e6 / frames,
            written as f64 / 1e6 / frames
        );
    }
    let mut submitters = std::mem::take(&mut *SUBMIT_THREAD_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()));
    submitters.sort_by_key(|s| std::cmp::Reverse(s.1.submissions));
    for &(id, s) in submitters.iter().take(4) {
        let per = |v: u64| v as f64 / 1e3 / frames;
        tracing::debug!(
            "  thread {id} submitted {:.1}x/frame: between its submissions {:.1} ms (running \
             {:.1} ms user + {:.1} ms kernel; {:.1} ms in list calls), in them {:.1} ms (running \
             {:.1} ms user + {:.1} ms kernel; {:.1} ms waiting for the submission lock itself, \
             {:.1} ms from holding it to the preparing: settles for flights in the air and the sweep)",
            s.submissions as f64 / frames,
            per(s.between),
            per(s.between_user),
            per(s.between_kernel),
            s.between_ours as f64 / 1e6 / frames,
            per(s.inside_wall),
            per(s.inside_user),
            per(s.inside_kernel),
            per(s.lock),
            per(s.before),
        );
    }
    let mut recorders = std::mem::take(&mut *RECORD_THREAD_TOTALS.lock().unwrap_or_else(|e| e.into_inner()));
    recorders.sort_by_key(|r| std::cmp::Reverse(r.1));
    let busiest: Vec<String> = recorders
        .iter()
        .take(6)
        .map(|r| format!("thread {} {:.0} ms in {:.0} calls", r.0, r.1 as f64 / 1e6 / frames, r.2 as f64 / frames))
        .collect();
    tracing::debug!("  list calls by thread: {} threads; {}", recorders.len(), busiest.join(", "));
    log_fence_events(frames);
    log_memory_report();
    let mut ranges: Vec<_> = REFRESH_SPANS.take().into_iter().collect();
    {
        let (n, us): (u64, u64) = ranges.iter().fold((0, 0), |a, &(_, (n, _, us, _))| (a.0 + n, a.1 + us));
        let mut by_time = ranges.clone();
        by_time.sort_by_key(|&(_, (_, _, us, _))| std::cmp::Reverse(us));
        let top: u64 = by_time.iter().take(10).map(|&(_, (_, _, us, _))| us).sum();
        tracing::debug!(
            "  refreshed ranges: {} distinct, {:.0} refreshes {:.1} ms a frame; the ten slowest {:.1} ms of it; \
             under 1 ms a refresh: {:.1} ms in {:.0}",
            by_time.len(),
            n as f64 / frames,
            us as f64 / 1e3 / frames,
            top as f64 / 1e3 / frames,
            by_time.iter().filter(|&&(_, (n, _, us, _))| us < 1000 * n.max(1)).map(|&(_, (_, _, us, _))| us).sum::<u64>() as f64
                / 1e3
                / frames,
            by_time.iter().filter(|&&(_, (n, _, us, _))| us < 1000 * n.max(1)).map(|&(_, (n, _, _, _))| n).sum::<u64>() as f64
                / frames,
        );
        for ((src, len), (n, bytes, us, _)) in by_time.into_iter().take(10) {
            tracing::debug!(
                "  slow refresh of {src:#x}+{len:#x}: {:.1}x/frame, {:.2} MB/frame asked, {:.2} ms/frame",
                n as f64 / frames,
                bytes as f64 / 1e6 / frames,
                us as f64 / 1e3 / frames
            );
        }
    }
    ranges.sort_by_key(|&(_, (_, bytes, _, _))| std::cmp::Reverse(bytes));
    for ((src, len), (n, bytes, us, _)) in ranges.into_iter().take(10) {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        unsafe { VirtualQuery(src as *const _, &mut info, size_of_val(&info)) };
        let kind = info.Type;
        tracing::debug!(
            "  copied from {src:#x}+{len:#x} (memory {kind:#x}): {:.1}x/frame, {:.2} MB/frame, {:.2} ms/frame",
            n as f64 / frames,
            bytes as f64 / 1e6 / frames,
            us as f64 / 1e3 / frames
        );
    }
    crate::memory::regions::log(frames);
    crate::memory::finals::report(frames);
    crate::memory::shadow::padded_report(frames);
    crate::diag::refresh_asks::log_refresh_queries(frames);
}

thread_local! {
    static IS_RETIRE_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn mark_retire_thread() {
    IS_RETIRE_THREAD.with(|o| o.set(true));
}

static PENDING_FENCE_EVENTS: Mutex<Vec<(usize, u64, u32)>> = Mutex::new(Vec::new());
static FENCE_EVENT_STATS: Counters<7> = Counters::new();
static FENCE_WAITS_BY_THREAD: Mutex<Vec<(u32, u64, u64)>> = Mutex::new(Vec::new());
static LAST_SIGNALLED_FENCE_EVENT: Mutex<(u64, u32)> = Mutex::new((0, 0));

pub(crate) fn record_fence_request(event: usize) {
    let mut asks = PENDING_FENCE_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    asks.retain(|a| a.0 != event);
    asks.push((event, read_monotonic_us(), read_thread_id()));
}

pub(crate) fn record_fence_signal(event: usize) {
    let now = read_monotonic_us();
    let ask = {
        let mut asks = PENDING_FENCE_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        asks.iter().position(|a| a.0 == event).map(|i| asks.swap_remove(i))
    };
    let Some((_, asked, asker)) = ask else {
        return;
    };
    let waited = now.saturating_sub(asked);
    FENCE_EVENT_STATS.add(0, 1);
    FENCE_EVENT_STATS.add(1, waited);
    FENCE_EVENT_STATS.raise(2, waited);
    if IS_RETIRE_THREAD.with(|o| o.get()) {
        FENCE_EVENT_STATS.add(3, 1);
    }
    {
        let mut askers = FENCE_WAITS_BY_THREAD.lock().unwrap_or_else(|e| e.into_inner());
        match askers.iter_mut().find(|a| a.0 == asker) {
            Some(a) => (a.1, a.2) = (a.1 + 1, a.2 + waited),
            None => askers.push((asker, 1, waited)),
        }
    }
    *LAST_SIGNALLED_FENCE_EVENT.lock().unwrap_or_else(|e| e.into_inner()) = (now, asker);
}

fn check_fence_before_first_call(began: u64) {
    let (set, asker) = *LAST_SIGNALLED_FENCE_EVENT.lock().unwrap_or_else(|e| e.into_inner());
    if set > LAST_PRESENT_US.load(Relaxed) && set <= began {
        FENCE_EVENT_STATS.add(4, 1);
        FENCE_EVENT_STATS.add(5, began - set);
        FENCE_EVENT_STATS.add(6, u64::from(asker == read_thread_id()));
    }
}

fn log_fence_events(frames: f64) {
    let per = |us: u64| us as f64 / 1e3 / frames;
    let fence = FENCE_EVENT_STATS.take_all();
    let mut askers = std::mem::take(&mut *FENCE_WAITS_BY_THREAD.lock().unwrap_or_else(|e| e.into_inner()));
    askers.sort_by_key(|a| std::cmp::Reverse(a.2));
    let asked: Vec<String> = askers
        .iter()
        .take(6)
        .map(|a| format!("thread {} {:.1} events {:.1} ms", a.0, a.1 as f64 / frames, per(a.2)))
        .collect();
    tracing::debug!(
        "  the title's fence events per frame: {:.1} asked for a value not reached yet, set {:.1} ms after the \
         asking on average ({:.1} ms in all, the longest since the last line {:.1} ms), {:.1} of them by a thread \
         of ours landing flights (fence signals sent ahead wait for the flights before them); by the thread that \
         asked: {}; an event was set between a present and the first list call after it in {:.0}% of frames, the \
         call {:.1} ms after it on average, on the thread that had asked for it in {:.0}% of those",
        fence[0] as f64 / frames,
        fence[1] as f64 / 1e3 / fence[0].max(1) as f64,
        per(fence[1]),
        fence[2] as f64 / 1e3,
        fence[3] as f64 / frames,
        if asked.is_empty() { "none".to_owned() } else { asked.join(", ") },
        100.0 * fence[4] as f64 / frames,
        fence[5] as f64 / 1e3 / fence[4].max(1) as f64,
        100.0 * fence[6] as f64 / fence[4].max(1) as f64,
    );
}
