// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::time::{Duration, Instant};

mod callers;

const EVERY: Duration = Duration::from_secs(10);

const SAMPLE: usize = 256 << 10;

const BATCH: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Pools,
    Full,
}

fn requested(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("pools") => Mode::Pools,
        Some("1") => Mode::Full,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| requested(std::env::var("KELVAROQ_MEMORY_CENSUS").ok().as_deref()))
}

pub(crate) fn on() -> bool {
    mode() != Mode::Off
}

pub fn begin() {
    if mode() == Mode::Full || crate::memory::commit::host_part::engine_heap_count_on() {
        crate::out_of_memory::count_engine_heap();
    }
    if mode() == Mode::Full {
        callers::install();
    }
}

pub fn title_image(base: usize) {
    if mode() == Mode::Full {
        callers::title_image(base);
    }
}

pub(crate) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !on() {
        return;
    }
    STARTED.get_or_init(|| {
        let made = std::thread::Builder::new().name("kelvaroq-memory-census".to_owned()).spawn(|| {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let selected = mode();
            if selected == Mode::Full {
                tracing::info!("memory pools and owners: written every {} s (KELVAROQ_MEMORY_CENSUS)", EVERY.as_secs());
            } else {
                tracing::info!("memory pools only: written every {} s", EVERY.as_secs());
            }
            loop {
                std::thread::sleep(EVERY);
                sample(selected, pool_counters, || {
                    pools();
                    owners();
                });
            }
        });
        if let Err(e) = made {
            tracing::warn!(error = %e, "memory pools and owners: the census thread could not be made; no census");
        }
    });
}

fn sample(selected: Mode, light: impl FnOnce(), full: impl FnOnce()) {
    match selected {
        Mode::Off => {}
        Mode::Pools => light(),
        Mode::Full => full(),
    }
}

fn pool_counters() {
    tracing::info!("memory pools: {}", crate::memory::host_pools::census_text());
    let [upload, readback, shared, tiles] =
        crate::memory::heaps::pc_occupancy().map(|row| row.map(|bytes| bytes >> 20));
    let [containers, bytes, translations, dxil] = crate::pipeline::kept();
    let [returned, _, _, faults] = crate::memory::pager::given();
    tracing::info!(
        "memory pools: PC heaps MiB [capacity, holes, spare] upload {upload:?} readback {readback:?} \
         shared {shared:?} tiles {tiles:?}, shader containers {containers} ({} MiB), translations \
         {translations} ({} MiB), container copies avoided since start {} MiB, arena committed {} MiB, \
         placed pages decommitted now {} MiB, recommit faults {faults}",
        bytes >> 20,
        dxil >> 20,
        crate::pipeline::container_copies_saved() >> 20,
        crate::memory::pager::committed() >> 20,
        returned >> 20,
    );
}

fn pools() {
    let mb = |b: u64| b >> 20;
    let c = crate::memory::shadow::census();
    tracing::info!(
        "memory pools: {}; title memory copies: {} alive ({} MB); windows outside buffers {} ({} MB: {} MB between the \
         lowest and the highest address asked for in each, {} MB of pages ever copied, {} MB in windows asked for without \
         a length, {} MB in windows a descriptor slot holds; {} let go since the start, {} MB); copies of title buffers \
         in the card's memory {} ({} MB), of them never written by shaders {} ({} MB); {}",
        crate::memory::host_pools::census_text(),
        c[0],
        mb(c[1]),
        c[2],
        mb(c[3]),
        mb(c[4]),
        mb(c[5]),
        mb(c[6]),
        mb(c[7]),
        c[8],
        mb(c[9]),
        c[10],
        mb(c[11]),
        c[12],
        mb(c[13]),
        crate::memory::hybrid::direct_reads::census(),
    );
    let page = crate::memory::watch::PAGE as u64;
    let fill = |f: [u64; 5]| {
        format!(
            "{} ({} MB, {} MB of pages ever copied: {} % full; {} held by under a tenth of their pages, {} MB)",
            f[0],
            mb(f[1]),
            mb(f[2]),
            (f[2] * 100).checked_div(f[1]).unwrap_or(0),
            f[3],
            mb(f[4])
        )
    };
    tracing::info!(
        "memory pools: copies as arenas, each buffer committed whole: windows outside buffers {}; numbered for raw \
         addresses {}",
        fill(fill_of(page, &crate::memory::shadow::windows_fill())),
        fill(fill_of(page, &crate::memory::by_address::census_fill())),
    );
}

fn fill_of(page: u64, arenas: &[(u64, u64, u64)]) -> [u64; 5] {
    let mut out = [0u64; 5];
    for &(bytes, copied, pages) in arenas {
        out[0] += 1;
        out[1] += bytes;
        out[2] += (copied * page).min(bytes);
        if copied * 10 < pages {
            out[3] += 1;
            out[4] += bytes;
        }
    }
    out
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum Owner {
    Arena = 0,
    WcHeap,
    AliasPool,
    TitlePrivate,
    TitleViews,
    WriteCombined,
    Private,
    Sections,
    DriverCaches,
    Files,
    Images,
}
const OWNERS: usize = 11;

#[derive(Default)]
struct Tally {
    committed: [u64; OWNERS],
    resident: [f64; OWNERS],
}

struct Samples {
    pages: Vec<windows_sys::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION>,
    stand_for: Vec<(Owner, f64)>,
}

impl Samples {
    fn add(&mut self, tally: &mut Tally, at: usize, owner: Owner, bytes: f64) {
        self.pages.push(windows_sys::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION {
            VirtualAddress: at as *mut _,
            ..Default::default()
        });
        self.stand_for.push((owner, bytes));
        if self.pages.len() == BATCH {
            self.ask(tally);
        }
    }

    fn ask(&mut self, tally: &mut Tally) {
        use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if self.pages.is_empty() {
            return;
        }
        let cb = (self.pages.len() * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32;
        let asked = unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), self.pages.as_mut_ptr().cast(), cb) } != 0;
        if asked {
            for (page, &(owner, bytes)) in self.pages.iter().zip(&self.stand_for) {
                if unsafe { page.VirtualAttributes.Flags } & 1 != 0 {
                    tally.resident[owner as usize] += bytes;
                }
            }
        }
        self.pages.clear();
        self.stand_for.clear();
    }
}

#[derive(Default)]
struct PrivateSplit {
    heaps: Vec<usize>,
    current: Option<(usize, u64, bool, bool)>,
    heap_first: u64,
    classes: [(u64, u64); 4],
    stacks: (u64, u64),
    protection: [u64; 6],
}

impl PrivateSplit {
    fn region(&mut self, allocation: usize, len: u64, protect: u32) {
        if self.current.is_some_and(|c| c.0 != allocation) {
            self.flush();
        }
        let heap = self.heaps.binary_search(&allocation).is_ok();
        let guard = protect & windows_sys::Win32::System::Memory::PAGE_GUARD != 0;
        if !heap {
            self.protection[protection_class(protect)] += len;
        }
        let c = self.current.get_or_insert((allocation, 0, false, heap));
        c.1 += len;
        c.2 |= guard;
    }

    fn flush(&mut self) {
        let Some((_, bytes, guard, heap)) = self.current.take() else { return };
        if heap {
            self.heap_first += bytes;
        } else if guard {
            self.stacks.0 += 1;
            self.stacks.1 += bytes;
        } else {
            let c = &mut self.classes[size_class(bytes)];
            c.0 += 1;
            c.1 += bytes;
        }
    }
}

fn size_class(bytes: u64) -> usize {
    match bytes {
        b if b < 1 << 20 => 0,
        b if b < 16 << 20 => 1,
        b if b < 256 << 20 => 2,
        _ => 3,
    }
}

fn protection_class(protect: u32) -> usize {
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
        PAGE_READONLY, PAGE_READWRITE,
    };
    if protect & PAGE_GUARD != 0 {
        return 3;
    }
    match protect & 0xff {
        PAGE_READWRITE => 0,
        PAGE_READONLY => 1,
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => 2,
        PAGE_NOACCESS => 4,
        _ => 5,
    }
}

fn heaps() -> Vec<(usize, u64, u64)> {
    use windows_sys::Win32::System::Memory::{GetProcessHeaps, HEAP_SUMMARY, HeapSummary};
    let mut handles = Vec::new();
    for _ in 0..2 {
        let n = unsafe { GetProcessHeaps(handles.len() as u32, handles.as_mut_ptr()) } as usize;
        if n <= handles.len() {
            handles.truncate(n);
            break;
        }
        handles = vec![std::ptr::null_mut(); n + 8];
    }
    handles.retain(|h| !h.is_null());
    let mut out: Vec<(usize, u64, u64)> = handles
        .into_iter()
        .map(|h| {
            let mut sum = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
            let ok = unsafe { HeapSummary(h, 0, &mut sum) } != 0;
            (h as usize, if ok { sum.cbCommitted as u64 } else { 0 }, if ok { sum.cbAllocated as u64 } else { 0 })
        })
        .collect();
    out.sort_by_key(|&(_, committed, _)| std::cmp::Reverse(committed));
    out
}

fn other_private_line(split: &PrivateSplit, heaps: &[(usize, u64, u64)], other: u64, pools: u64) {
    use std::fmt::Write;
    let mb = |b: u64| b >> 20;
    let process = unsafe { windows_sys::Win32::System::Memory::GetProcessHeap() } as usize;
    let (committed, handed) = heaps.iter().fold((0, 0), |(c, a), h| (c + h.1, a + h.2));
    let mut largest = String::new();
    for (rank, h) in heaps.iter().take(8).enumerate() {
        let _ = write!(
            largest,
            "{}#{}{} {}/{}",
            if rank == 0 { "" } else { ", " },
            rank + 1,
            if h.0 == process { " (the process heap)" } else { "" },
            mb(h.1),
            mb(h.2)
        );
    }
    let c = |i: usize| format!("{} ({} MB)", split.classes[i].0, mb(split.classes[i].1));
    let p = |i: usize| mb(split.protection[i]);
    tracing::info!(
        "memory owners: other private {} MB split: the process's heaps {} ({} MB committed, {} handed out; the largest, MB \
         committed/handed out: {}); outside the heaps' first segments ({} MB in them), allocations by size: under 1 MB \
         {}, 1-16 MB {}, 16-256 MB {}, 256 MB and more {}; the threads' stacks (a guard page) {} ({} MB); by protection, \
         MB: read-write {}, read-only {}, execute {}, guard {}, no access {}, other {}; the layer's pools in the PC's \
         memory {} MB; no owner (the other private less the heaps less the pools) {} MB",
        mb(other),
        heaps.len(),
        mb(committed),
        mb(handed),
        largest,
        mb(split.heap_first),
        c(0),
        c(1),
        c(2),
        c(3),
        split.stacks.0,
        mb(split.stacks.1),
        p(0),
        p(1),
        p(2),
        p(3),
        p(4),
        p(5),
        mb(pools),
        mb(other.saturating_sub(committed).saturating_sub(pools)),
    );
}

fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|&(_, n)| n > 0);
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (base, n) in ranges {
        let end = base.saturating_add(n);
        match out.last_mut() {
            Some(last) if base <= last.1 => last.1 = last.1.max(end),
            _ => out.push((base, end)),
        }
    }
    out
}

fn within(ranges: &[(usize, usize)], at: usize) -> bool {
    let i = ranges.partition_point(|&(start, _)| start <= at);
    i > 0 && at < ranges[i - 1].1
}

fn mapped_file(at: usize) -> (bool, bool) {
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut name = [0u16; 520];
    let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), at as *const _, name.as_mut_ptr(), name.len() as u32) };
    if n == 0 {
        return (false, false);
    }
    let name = String::from_utf16_lossy(&name[..n as usize]).to_ascii_lowercase();
    let cache = ["\\dxcache\\", "\\glcache\\", "\\d3dscache\\", "\\dxccache\\", "\\vkcache\\", "\\shadercache\\", ".nvph"]
        .iter()
        .any(|part| name.contains(part));
    (cache, true)
}

fn owners() {
    use windows_sys::Win32::System::Memory::{
        GetProcessHeap, HEAP_SUMMARY, HeapSummary, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION,
        PAGE_WRITECOMBINE, VirtualQuery,
    };
    let began = Instant::now();
    let title = joined(crate::memory::regions::reservations());
    let pool = joined(crate::memory::regions::pool_ranges().into_iter().map(|(s, e)| (s, e.saturating_sub(s))).collect());
    let mut tally = Tally::default();
    let mut samples = Samples { pages: Vec::with_capacity(BATCH), stand_for: Vec::with_capacity(BATCH) };
    let heaps = heaps();
    let mut split = PrivateSplit { heaps: heaps.iter().map(|h| h.0).collect(), ..Default::default() };
    split.heaps.sort_unstable();
    let (mut at, mut regions) = (0usize, 0u64);
    loop {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let (base, len) = (m.BaseAddress as usize, m.RegionSize);
        regions += 1;
        if m.State == MEM_COMMIT && len > 0 {
            let owner = if within(&title, base) {
                if crate::memory::pager::in_arena(base, len) {
                    Owner::Arena
                } else if crate::memory::regions::meets_wc_heap(base, len) {
                    Owner::WcHeap
                } else if within(&pool, base) {
                    Owner::AliasPool
                } else if m.Type == MEM_MAPPED {
                    Owner::TitleViews
                } else {
                    Owner::TitlePrivate
                }
            } else if m.Type == MEM_IMAGE {
                Owner::Images
            } else if m.Type == MEM_MAPPED {
                match mapped_file(base) {
                    (true, _) => Owner::DriverCaches,
                    (false, true) => Owner::Files,
                    (false, false) => Owner::Sections,
                }
            } else if m.Protect & PAGE_WRITECOMBINE != 0 {
                Owner::WriteCombined
            } else {
                Owner::Private
            };
            tally.committed[owner as usize] += len as u64;
            if matches!(owner, Owner::Private) {
                split.region(m.AllocationBase as usize, len as u64, m.Protect);
            }
            let n = len.div_ceil(SAMPLE).max(1);
            let each = len as f64 / n as f64;
            for i in 0..n {
                samples.add(&mut tally, base + i * (len / n) / 4096 * 4096, owner, each);
            }
        }
        match base.checked_add(len) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    samples.ask(&mut tally);
    split.flush();
    let mut heap = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
    let heap_ok = unsafe { HeapSummary(GetProcessHeap(), 0, &mut heap) } != 0;
    let mb = |b: u64| b >> 20;
    let o = |owner: Owner| format!("{}/{}", mb(tally.committed[owner as usize]), mb(tally.resident[owner as usize] as u64));
    let pc_pools = crate::memory::host_pools::now().total(crate::memory::host_pools::Place::Pc);
    let (private, working_set) = process_memory();
    tracing::info!(
        "memory owners: MB committed/in RAM; the title's reservations: streamed arena {}, write-combined heap {}, alias pool \
         {}, the rest {} private and {} views; outside them: write-combined private {} (D3D12's and the driver's mappings), \
         other private {} (the process heap {} MB committed, {} handed out; the layer's pools in the PC's memory {} MB), \
         sections {}, the drivers' shader caches {}, other files \
         {}, images {}; the process: private {} MB, working set {} MB; {} regions walked in {} ms",
        o(Owner::Arena),
        o(Owner::WcHeap),
        o(Owner::AliasPool),
        o(Owner::TitlePrivate),
        o(Owner::TitleViews),
        o(Owner::WriteCombined),
        o(Owner::Private),
        if heap_ok { mb(heap.cbCommitted as u64) } else { 0 },
        if heap_ok { mb(heap.cbAllocated as u64) } else { 0 },
        mb(pc_pools),
        o(Owner::Sections),
        o(Owner::DriverCaches),
        o(Owner::Files),
        o(Owner::Images),
        mb(private),
        mb(working_set),
        regions,
        began.elapsed().as_millis(),
    );
    other_private_line(&split, &heaps, tally.committed[Owner::Private as usize], pc_pools);
    callers::line(tally.committed[Owner::Private as usize]);
}

fn process_memory() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.PagefileUsage as u64, c.WorkingSetSize as u64)
}
