// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::{Layout, dealloc};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_COMMITMENT_LIMIT, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MEM_ADDRESS_REQUIREMENTS, MEM_COMMIT, MEM_EXTENDED_PARAMETER,
    MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE,
    MEM_RESERVE_PLACEHOLDER, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3,
    MemExtendedParameterAddressRequirements, PAGE_NOACCESS, PAGE_READWRITE, SEC_COMMIT,
    SEC_RESERVE, UnmapViewOfFile2, VirtualAlloc, VirtualAlloc2, VirtualFree, VirtualQueryEx,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::core::BOOL;

use crate::{HleModule, hle_export};

mod low_hold;
pub use low_hold::{before_device as hold_low_memory_before_device, hold as hold_low_memory};

const MIB: usize = 1 << 20;

static TRANSFERRED: AtomicUsize = AtomicUsize::new(0);

const PAGE_2M_BIT: u32 = 0x2000_0000;
const PAGE_64K_EXTRA_BIT: u32 = 0x40_0000;
const PAGE_64K_BITS: u32 = PAGE_2M_BIT | PAGE_64K_EXTRA_BIT;
const WINDOWS_PROTECTION_MASK: u32 = 0x1ff;
const XMEM_GRAPHICS_FLAGS: u64 = 3;
const XMEM_LOW_4G_FLAG: u64 = 4;
const MEM_WRITE_WATCH: u32 = 0x20_0000;
const MEM_COALESCE_PLACEHOLDERS: u32 = 0x1;

fn address_range(flags: u64) -> (usize, usize) {
    let bits = match (flags & XMEM_LOW_4G_FLAG, flags >> 12 & 7) {
        (0, 0) => 40,
        (0, field) => 47 - field,
        _ => return (0, u32::MAX as usize),
    };
    (1 << 32, (1 << bits) - 1)
}

pub extern "system" fn XMemVirtualAlloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
) -> *mut c_void {
    let (asked_kind, asked_protect) = (kind, protect);
    let (lowest, highest) = address_range(flags);
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: highest as *mut c_void,
        Alignment: if kind & (PAGE_2M_BIT | PAGE_64K_EXTRA_BIT) == PAGE_2M_BIT {
            2 * MIB
        } else {
            0
        },
    };
    let mut protect = match protect & WINDOWS_PROTECTION_MASK {
        0 => PAGE_NOACCESS,
        p => p,
    };
    let placeholder = kind & PAGE_64K_BITS == PAGE_64K_BITS && kind & MEM_COMMIT == 0;
    if placeholder {
        if kind & MEM_REPLACE_PLACEHOLDER != 0 {
            kelvaroq_gpu::memory::regions::reserved(base as usize, size, asked_kind, flags, asked_protect, true);
            return base;
        }
        protect = PAGE_NOACCESS;
    }
    let mut kind = kind & !(PAGE_2M_BIT | PAGE_64K_EXTRA_BIT);
    let on_demand = base.is_null() && kelvaroq_gpu::memory::wc_heap::commit_on_use::on_demand(asked_kind, flags, asked_protect);
    if on_demand {
        kind &= !MEM_COMMIT;
    }
    if placeholder {
        kind |= MEM_RESERVE | MEM_RESERVE_PLACEHOLDER;
    }
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    let constrained = base.is_null();
    if constrained {
        kind |= MEM_RESERVE;
        if kind & MEM_RESERVE_PLACEHOLDER == 0 {
            kind |= MEM_WRITE_WATCH;
        }
    }
    let mut place = || unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            base,
            size,
            kind,
            protect,
            if constrained {
                &mut parameter
            } else {
                std::ptr::null_mut()
            },
            constrained.into(),
        )
    };
    let low = constrained && flags & XMEM_LOW_4G_FLAG != 0;
    let mut ask = || {
        if low
            && kind == MEM_RESERVE | MEM_RESERVE_PLACEHOLDER
            && protect == PAGE_NOACCESS
            && requirements.Alignment == 0
            && let Some(at) = low_hold::take_placeholder(size)
        {
            return Ok(at as *mut c_void);
        }
        let at = place();
        if !at.is_null() {
            return Ok(at);
        }
        let code = kelvaroq_gpu::memory::commit::last_code();
        let at = low_hold::serve(base as usize, size, low, &mut place);
        if at.is_null() { Err(code) } else { Ok(at) }
    };
    let at = if kind & MEM_COMMIT != 0 {
        kelvaroq_gpu::memory::commit::for_title("XMemVirtualAlloc", size as u64, ask)
    } else {
        ask()
    }
    .unwrap_or(std::ptr::null_mut());
    if at.is_null() && low {
        low_hold::refused(size);
    }
    if base.is_null() {
        tracing::debug!(
            size,
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            at = format_args!("{at:p}"),
            "XMemVirtualAlloc: placed by the host"
        );
    }
    if !at.is_null() {
        kelvaroq_gpu::memory::regions::reserved(at as usize, size, asked_kind, flags, asked_protect, !base.is_null());
    }
    if on_demand && !at.is_null() {
        kelvaroq_gpu::memory::wc_heap::commit_on_use::reserved(at as usize, size, protect);
    }
    if kind & MEM_RESERVE_PLACEHOLDER != 0 && !at.is_null() {
        physical().reservations.insert(at as usize, size);
    }
    at
}

#[repr(C)]
pub struct ConsoleMemoryInfo {
    host: MEMORY_BASIC_INFORMATION,
    flags: u64,
    tag_code: u32,
    tag: [u8; 4],
}

pub extern "system" fn XMemVirtualQuery(
    process: HANDLE,
    address: *const c_void,
    out: *mut ConsoleMemoryInfo,
) -> BOOL {
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    unsafe {
        if VirtualQueryEx(process, address, out.cast(), size) == 0 {
            return 0;
        }
        let info = &mut *out;
        info.flags = if info.host.State == MEM_COMMIT {
            XMEM_GRAPHICS_FLAGS
        } else {
            0
        };
        info.tag_code = 0;
        info.tag = [0; 4];
    }
    1
}

const ATTR_ALIGN_SHIFT: u64 = 24;
const ALLOC_32BIT: u64 = 1 << 33;
const HEADER: usize = 2 * size_of::<usize>();

fn layout(size: usize, attributes: u64) -> Option<Layout> {
    let align = 1usize << (attributes >> ATTR_ALIGN_SHIFT & 0x1f).max(4);
    Layout::from_size_align(size.checked_add(align)?, align).ok()
}

type GuestAllocHook = extern "system" fn(usize, u64) -> *mut c_void;
type GuestFreeHook = extern "system" fn(*mut c_void, u64);

fn allocation_hooks() -> [usize; 2] {
    static AT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = match AT.get() {
        Some(&at) => at,
        None => match crate::runtime::main_image() {
            Some(base) => *AT.get_or_init(|| {
                use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
                let at = unsafe {
                    GetProcAddress(base as _, c"__XMemAllocationHooks__".as_ptr().cast())
                }
                .map_or(0, |f| f as usize);
                tracing::debug!(found = at != 0, "xmem allocation hooks: looked up");
                at
            }),
            None => 0,
        },
    };
    if at == 0 {
        return [0; 2];
    }
    unsafe { (at as *const [usize; 2]).read() }
}

pub extern "system" fn XMemAlloc(size: usize, attributes: u64) -> *mut c_void {
    match allocation_hooks()[0] {
        0 => XMemAllocDefault(size, attributes),
        hook => {
            let alloc: GuestAllocHook = unsafe { std::mem::transmute(hook) };
            alloc(size, attributes)
        }
    }
}

pub extern "system" fn XMemFree(address: *mut c_void, attributes: u64) {
    match allocation_hooks()[1] {
        0 => XMemFreeDefault(address, attributes),
        hook => {
            let free: GuestFreeHook = unsafe { std::mem::transmute(hook) };
            free(address, attributes)
        }
    }
}

pub extern "system" fn XMemAllocDefault(size: usize, attributes: u64) -> *mut c_void {
    if attributes & ALLOC_32BIT != 0 {
        return XMemVirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT,
            XMEM_GRAPHICS_FLAGS | XMEM_LOW_4G_FLAG,
            PAGE_READWRITE,
        );
    }
    let Some(layout) = layout(size, attributes) else {
        return std::ptr::null_mut();
    };
    let block = kelvaroq_gpu::memory::commit::title_alloc(layout, "XMemAllocDefault");
    if block.is_null() {
        return block.cast();
    }
    unsafe {
        let user = block.add(layout.align());
        user.sub(HEADER)
            .cast::<[usize; 2]>()
            .write([layout.size(), layout.align()]);
        user.cast()
    }
}

pub extern "system" fn XMemFreeDefault(address: *mut c_void, attributes: u64) {
    if address.is_null() {
        return;
    }
    unsafe {
        if attributes & ALLOC_32BIT != 0 {
            VirtualFree(address, 0, MEM_RELEASE);
            return;
        }
        let user = address.cast::<u8>();
        let [size, align] = user.sub(HEADER).cast::<[usize; 2]>().read();
        dealloc(
            user.sub(align),
            Layout::from_size_align_unchecked(size, align),
        );
    }
}

pub extern "system" fn XMemIsToolsMemAvailable() -> BOOL {
    0
}

const PAGE: usize = 64 << 10;

struct PhysicalAllocation(HANDLE, Box<[std::sync::atomic::AtomicU64]>, usize, Mutex<SlotMap>, bool);

static ALIAS_POOL_LEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ALIAS_POOL_FAULTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn alias_pool_pages(count: usize) {
    ALIAS_POOL_LEN.store(count, std::sync::atomic::Ordering::Relaxed);
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn commit_alias_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 || r.ExceptionInformation[0] > 1 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];
        use windows_sys::Win32::System::Memory::{MEM_MAPPED, VirtualQuery};
        let page = at & !0xFFF;
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let known = unsafe { VirtualQuery(page as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
        if !known || info.Type != MEM_MAPPED || info.State != MEM_RESERVE {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let commit = || unsafe { !VirtualAlloc(page as *const c_void, 0x1000, MEM_COMMIT, PAGE_READWRITE).is_null() };
        if !kelvaroq_gpu::memory::commit::in_handler(commit) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let n = ALIAS_POOL_FAULTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::warn!(
                n,
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = r.ExceptionInformation[0] == 1,
                "alias pool: the title accessed its memory, the page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    kelvaroq_gpu::memory::commit::start();
    static FAULT_HANDLER_ONCE: std::sync::Once = std::sync::Once::new();
    FAULT_HANDLER_ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(commit_alias_fault));
    });
    static LINE_ONCE: std::sync::Once = std::sync::Once::new();
    LINE_ONCE.call_once(|| {
        let made = std::thread::Builder::new().name("kelvaroq-alias-pool".to_owned()).spawn(|| loop {
            std::thread::sleep(POOL_LINE_EVERY);
            alias_pool_line("every 10 s");
        });
        if let Err(e) = made {
            tracing::warn!(error = %e, "alias pool: no thread for its line; it is said at the exit only");
        }
    });
}

static POOL_FIRST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static POOL_HIGH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const POOL_LINE_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

fn pool_index(number: usize, first: usize, len: usize) -> Option<usize> {
    let k = number.checked_sub(first)? / FRAMES_PER_PAGE;
    (first != 0 && k < len).then_some(k)
}

fn note_pool_pages(pages: &[usize]) {
    use std::sync::atomic::Ordering::Relaxed;
    let (first, len) = (POOL_FIRST.load(Relaxed), ALIAS_POOL_LEN.load(Relaxed));
    if first == 0 {
        return;
    }
    if let Some(high) = pages.iter().filter_map(|&number| pool_index(number, first, len)).max() {
        POOL_HIGH.fetch_max(high + 1, Relaxed);
    }
}

pub(crate) fn alias_pool_line(when: &str) {
    use std::sync::atomic::Ordering::Relaxed;
    let (len, high) = (ALIAS_POOL_LEN.load(Relaxed), POOL_HIGH.load(Relaxed));
    if len == 0 {
        return;
    }
    tracing::info!(
        "alias pool: the most pages the title has mapped {high:#x} of {len:#x} ({} of {} MiB, {} %), {when}; pages \
         committed after a stray access {}",
        high >> 4,
        len >> 4,
        high * 100 / len,
        ALIAS_POOL_FAULTS.load(Relaxed)
    );
}

#[derive(Default)]
struct SlotMap {
    taken: Vec<u64>,
    next: usize,
}

impl PhysicalAllocation {
    fn take(&self, wanted: Option<usize>) -> usize {
        let n = self.2 / PAGE;
        let mut places = self.3.lock().unwrap_or_else(|e| e.into_inner());
        if places.taken.is_empty() {
            places.taken = vec![0; n.div_ceil(64)];
        }
        let free = |places: &SlotMap, i: usize| places.taken[i / 64] >> (i % 64) & 1 == 0;
        let at = match wanted.filter(|&i| i < n && free(&places, i)) {
            Some(i) => i,
            None => {
                while places.next < n && !free(&places, places.next) {
                    places.next += 1;
                }
                places.next.min(n.saturating_sub(1))
            }
        };
        places.taken[at / 64] |= 1 << (at % 64);
        at
    }
}

unsafe impl Send for PhysicalAllocation {}
unsafe impl Sync for PhysicalAllocation {}

impl Drop for PhysicalAllocation {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone)]
struct SectionSlot {
    section: Arc<PhysicalAllocation>,
    index: usize,
}

struct PhysicalPage {
    section: Arc<PhysicalAllocation>,
    place: Option<usize>,
}

#[derive(Default)]
struct PhysicalState {
    next_page: usize,
    pages: HashMap<usize, PhysicalPage>,
    reservations: BTreeMap<usize, usize>,
    views: BTreeMap<usize, (usize, SectionSlot)>,
    placeholders: PlaceholderExtents,
}

#[derive(Default)]
struct PlaceholderExtents(BTreeMap<usize, usize>);

impl PlaceholderExtents {
    fn is_whole(&self, base: usize, len: usize) -> bool {
        self.0.get(&base) == Some(&len)
    }

    fn drop_overlapping(&mut self, base: usize, len: usize) {
        let end = base + len;
        if let Some((&at, &size)) = self.0.range(..base).next_back()
            && at + size > base
        {
            self.0.remove(&at);
        }
        let inside: Vec<usize> = self.0.range(base..end).map(|(&at, _)| at).collect();
        for at in inside {
            self.0.remove(&at);
        }
    }

    fn one(&mut self, base: usize, len: usize) {
        self.drop_overlapping(base, len);
        self.0.insert(base, len);
    }

    fn split(&mut self, base: usize, len: usize) {
        let end = base + len;
        let holder = self
            .0
            .range(..=base)
            .next_back()
            .map(|(&at, &size)| (at, at + size))
            .filter(|&(_, past)| past >= end);
        self.one(base, len);
        if let Some((at, past)) = holder {
            if at < base {
                self.0.insert(at, base - at);
            }
            if past > end {
                self.0.insert(end, past - end);
            }
        }
    }
}

impl PhysicalState {
    fn slice(&mut self, page: usize, wanted: Option<usize>) -> Option<SectionSlot> {
        let p = self.pages.get_mut(&page)?;
        let index = match p.place {
            Some(index) => index,
            None => {
                let index = p.section.take(wanted);
                p.place = Some(index);
                index
            }
        };
        Some(SectionSlot { section: p.section.clone(), index })
    }

    fn placed(&self, page: usize) -> Option<SectionSlot> {
        let p = self.pages.get(&page)?;
        Some(SectionSlot { section: p.section.clone(), index: p.place? })
    }

    fn wanted(&self, address: usize) -> Option<usize> {
        let (&base, &len) = self.reservations.range(..=address).next_back()?;
        (address < base + len).then(|| (address - base) / PAGE)
    }
}

static PHYSICAL_STATE: LazyLock<Mutex<PhysicalState>> = LazyLock::new(|| {
    Mutex::new(PhysicalState {
        next_page: 0x10_0000,
        ..Default::default()
    })
});

fn physical() -> MutexGuard<'static, PhysicalState> {
    PHYSICAL_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub extern "system" fn XMemAllocatePhysicalPages(
    flags: u64,
    count: *mut usize,
    pages: *mut usize,
) -> BOOL {
    if count.is_null() || pages.is_null() {
        return 0;
    }
    let n = unsafe { *count };
    let Some(size) = n.checked_mul(PAGE).filter(|&s| s > 0) else {
        return 0;
    };
    let make = |kind| {
        unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | kind,
                (size as u64 >> 32) as u32,
                size as u32,
                std::ptr::null(),
            )
        }
    };
    let pool = n == ALIAS_POOL_LEN.load(std::sync::atomic::Ordering::Relaxed);
    let mut handle = if pool { make(SEC_RESERVE) } else { make(SEC_COMMIT) };
    let whole = !pool && !handle.is_null();
    if !whole && !pool {
        let error = std::io::Error::last_os_error();
        tracing::warn!(
            n,
            %error,
            "physical pages: a section could not be committed whole, made reserved with its pages committed as they are mapped"
        );
        handle = make(SEC_RESERVE);
    }
    if handle.is_null() {
        let first = std::cell::Cell::new(Some(kelvaroq_gpu::memory::commit::last_code()));
        handle = kelvaroq_gpu::memory::commit::for_title("XMemAllocatePhysicalPages", size as u64, || {
            if let Some(code) = first.take() {
                return Err(code);
            }
            let h = make(SEC_RESERVE);
            if h.is_null() { Err(kelvaroq_gpu::memory::commit::last_code()) } else { Ok(h) }
        })
        .unwrap_or(std::ptr::null_mut());
    }
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!(n, %error, "XMemAllocatePhysicalPages: failed");
        unsafe { count.write(0) };
        return 0;
    }
    tracing::debug!(
        n,
        flags = format_args!("{flags:#x}"),
        "XMemAllocatePhysicalPages: allocated"
    );
    let committed = (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(if whole { u64::MAX } else { 0 })).collect();
    let section = Arc::new(PhysicalAllocation(handle, committed, size, Mutex::default(), pool));
    let mut physical = physical();
    let first = physical.next_page;
    physical.next_page += n * FRAMES_PER_PAGE;
    if pool {
        POOL_FIRST.store(first, std::sync::atomic::Ordering::Relaxed);
    }
    for index in 0..n {
        let number = first + index * FRAMES_PER_PAGE;
        physical.pages.insert(number, PhysicalPage { section: section.clone(), place: None });
        unsafe { pages.add(index).write(number) };
    }
    1
}

const FRAMES_PER_PAGE: usize = PAGE >> 12;

pub extern "system" fn XMemFreePhysicalPages(n: usize, pages: *const usize) -> BOOL {
    if pages.is_null() {
        return 0;
    }
    let mut physical = physical();
    for i in 0..n {
        physical.pages.remove(&unsafe { *pages.add(i) });
    }
    1
}

pub extern "system" fn XMemMapPhysicalPages(
    address: *mut c_void,
    n: usize,
    pages: *const usize,
) -> *mut c_void {
    lift_thread();
    let base = address as usize;
    #[cfg(feature = "diagnostics")]
    count_mapping_call(n, !pages.is_null());
    let mut physical = physical();
    if !pages.is_null() && n > 0 {
        let wanted = unsafe { std::slice::from_raw_parts(pages, n) };
        if shown_already(&physical, base, wanted) {
            kelvaroq_gpu::mapping_note(3, n as u64);
            return address;
        }
    }
    let (from, to) = disturbed_range(&physical, base, n * PAGE);
    let (from, to) = if pages.is_null() { (from, to) } else { merged_reach(&physical, from, to) };
    let _changing = kelvaroq_gpu::title_memory_remapping(from, to - from);
    unmap_range(&mut physical, base, n * PAGE);
    if pages.is_null() {
        return address;
    }
    let pages = unsafe { std::slice::from_raw_parts(pages, n) };
    note_pool_pages(pages);
    let wanted = physical.wanted(base);
    for (k, page) in pages.iter().enumerate() {
        physical.slice(*page, wanted.map(|w| w + k));
    }
    let mut i = 0;
    while i < n {
        let Some(first) = physical.placed(pages[i]) else {
            tracing::warn!(page = pages[i], "XMemMapPhysicalPages: unknown page");
            return std::ptr::null_mut();
        };
        let run = 1 + pages[i + 1..]
            .iter()
            .zip(1..)
            .take_while(|&(page, k)| {
                physical.placed(*page).is_some_and(|s| {
                    Arc::ptr_eq(&s.section, &first.section) && s.index == first.index + k
                })
            })
            .count();
        if let Some(next) = pages.get(i + run).and_then(|page| physical.placed(*page)) {
            let why = if Arc::ptr_eq(&next.section, &first.section) {
                kelvaroq_gpu::ViewShort::Place
            } else {
                kelvaroq_gpu::ViewShort::Section
            };
            kelvaroq_gpu::title_memory_view_short(why, 1);
        }
        if !map_joined(&mut physical, base + i * PAGE, run * PAGE, first) {
            return std::ptr::null_mut();
        }
        i += run;
    }
    address
}

#[cfg(feature = "diagnostics")]
thread_local! {
    static IN_SCATTER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(feature = "diagnostics")]
#[inline(never)]
fn count_mapping_call(n: usize, map: bool) {
    let origin = if IN_SCATTER.get() {
        kelvaroq_gpu::MappingOrigin::Scatter
    } else {
        use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
        let mut frame = std::ptr::null_mut();
        let found = unsafe { RtlCaptureStackBackTrace(2, 1, &mut frame, std::ptr::null_mut()) } == 1;
        kelvaroq_gpu::MappingOrigin::Title {
            at: if found { frame as usize } else { 0 },
            image: crate::runtime::main_image().unwrap_or(0),
        }
    };
    kelvaroq_gpu::mapping_change(origin, map, n as u64);
}

fn list_mapped_pages(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool {
    let physical = match PHYSICAL_STATE.try_lock() {
        Ok(physical) => physical,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    let first = physical
        .views
        .range(..=from)
        .next_back()
        .filter(|(base, (len, _))| **base + len > from)
        .map_or(from, |(&base, _)| base);
    for (&base, (len, slice)) in physical.views.range(first..to) {
        let section = Arc::as_ptr(&slice.section) as usize;
        let mut at = if base < from { base + (from - base).next_multiple_of(PAGE) } else { base };
        while at < (base + len).min(to) {
            out.push((at, [section, slice.index + (at - base) / PAGE]));
            at += PAGE;
        }
    }
    true
}

fn shown_already(physical: &PhysicalState, base: usize, pages: &[usize]) -> bool {
    pages.iter().enumerate().all(|(k, page)| {
        let at = base + k * PAGE;
        let Some(want) = physical.placed(*page) else {
            return false;
        };
        physical
            .views
            .range(..=at)
            .next_back()
            .filter(|(start, (size, _))| at < *start + size)
            .is_some_and(|(start, (_, slice))| {
                Arc::ptr_eq(&slice.section, &want.section) && slice.index + (at - start) / PAGE == want.index
            })
    })
}

fn lift_thread() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    static ON: LazyLock<bool> = LazyLock::new(|| {
        let on = std::env::var_os("KELVAROQ_STREAM_PRIORITY").is_some_and(|v| v == "1");
        if on {
            tracing::info!("thread priorities: a title thread mapping physical pages below normal is lifted to above normal (KELVAROQ_STREAM_PRIORITY)");
        }
        on
    });
    if !*ON {
        return;
    }
    unsafe {
        let thread = GetCurrentThread();
        if matches!(GetThreadPriority(thread), -2..0) {
            SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL);
        }
    }
}

pub extern "system" fn XMemMapPhysicalPagesScatter(
    addresses: *const *mut c_void,
    n: usize,
    pages: *const usize,
) -> BOOL {
    if addresses.is_null() {
        return 0;
    }
    lift_thread();
    #[cfg(feature = "diagnostics")]
    {
        let (addresses, pages) = unsafe {
            (std::slice::from_raw_parts(addresses, n), (!pages.is_null()).then(|| std::slice::from_raw_parts(pages, n)))
        };
        let clear = |i: usize| pages.is_none_or(|p| p[i] == 0);
        let runs = (0..n)
            .filter(|&i| i == 0 || addresses[i] as usize != addresses[i - 1] as usize + PAGE || clear(i) != clear(i - 1))
            .count();
        kelvaroq_gpu::mapping_note(0, 1);
        kelvaroq_gpu::mapping_note(1, n as u64);
        kelvaroq_gpu::mapping_note(2, runs as u64);
    }
    #[cfg(feature = "diagnostics")]
    let _scattering = {
        struct Scattering;
        impl Drop for Scattering {
            fn drop(&mut self) {
                IN_SCATTER.set(false);
            }
        }
        IN_SCATTER.set(true);
        Scattering
    };
    let address = |i: usize| unsafe { *addresses.add(i) };
    let clear = |i: usize| pages.is_null() || unsafe { *pages.add(i) } == 0;
    let shown: Vec<bool> = {
        let physical = physical();
        (0..n)
            .map(|i| {
                !clear(i) && shown_already(&physical, address(i) as usize, unsafe { std::slice::from_raw_parts(pages.add(i), 1) })
            })
            .collect()
    };
    let mut i = 0;
    while i < n {
        if shown[i] {
            kelvaroq_gpu::mapping_note(3, 1);
            i += 1;
            continue;
        }
        let mut run = 1;
        while i + run < n
            && !shown[i + run]
            && address(i + run) as usize == address(i) as usize + run * PAGE
            && clear(i + run) == clear(i)
        {
            run += 1;
        }
        let page = if clear(i) { std::ptr::null() } else { unsafe { pages.add(i) } };
        if XMemMapPhysicalPages(address(i), run, page).is_null() {
            return 0;
        }
        i += run;
    }
    1
}

const MAX_VIEW_BYTES: usize = 64 * PAGE;

fn map_joined(physical: &mut PhysicalState, mut base: usize, mut len: usize, mut slice: SectionSlot) -> bool {
    let fresh = (base, base + len);
    let mut joined = 0;
    if let Some((&at, (size, s))) = physical.views.range(..base).next_back()
        && at + size == base
        && size + len <= MAX_VIEW_BYTES
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index + size / PAGE == slice.index
    {
        let (size, s) = (*size, s.clone());
        unmap_for_merge(physical, at);
        (base, len, slice) = (at, len + size, s);
        joined += 1;
    }
    if let Some((size, s)) = physical.views.get(&(base + len))
        && size + len <= MAX_VIEW_BYTES
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index == slice.index + len / PAGE
    {
        let size = *size;
        unmap_for_merge(physical, base + len);
        len += size;
        joined += 1;
    }
    if joined > 0 {
        kelvaroq_gpu::title_memory_view_short(kelvaroq_gpu::ViewShort::Joined, joined);
        join(physical, base, len);
    }
    map(physical, base, len, slice, fresh)
}

fn merged_reach(physical: &PhysicalState, from: usize, to: usize) -> (usize, usize) {
    let mut reach = (from, to);
    if let Some((&at, &(size, _))) = physical.views.range(..from).next_back()
        && at + size == from
        && size < MAX_VIEW_BYTES
    {
        reach.0 = at;
    }
    if let Some(&(size, _)) = physical.views.get(&to)
        && size < MAX_VIEW_BYTES
    {
        reach.1 = to + size;
    }
    reach
}

fn unmap_for_merge(physical: &mut PhysicalState, at: usize) {
    let Some((size, _)) = physical.views.remove(&at) else {
        return;
    };
    kelvaroq_gpu::title_memory_view_again(at, size);
    let unmapped = kelvaroq_gpu::mapping_call(true, || unsafe {
        UnmapViewOfFile2(GetCurrentProcess(), MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut c_void }, MEM_PRESERVE_PLACEHOLDER)
    });
    if unmapped != 0 {
        physical.placeholders.one(at, size);
    }
    kelvaroq_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
}

fn join(physical: &mut PhysicalState, base: usize, len: usize) -> bool {
    if physical.placeholders.is_whole(base, len) {
        return true;
    }
    for edge in [base, base + len - PAGE] {
        let split = kelvaroq_gpu::mapping_call_of(
            kelvaroq_gpu::MappingCall::Split,
            || unsafe { VirtualFree(edge as *mut c_void, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(edge, PAGE);
        }
    }
    let joined = kelvaroq_gpu::mapping_call_of(
        kelvaroq_gpu::MappingCall::Split,
        || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS) != 0 },
        |&joined| joined,
    );
    if joined {
        physical.placeholders.one(base, len);
    }
    joined
}

fn map(physical: &mut PhysicalState, base: usize, len: usize, slice: SectionSlot, fresh: (usize, usize)) -> bool {
    let replace = || {
        kelvaroq_gpu::mapping_call(false, || unsafe {
            MapViewOfFile3(
                slice.section.0,
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
    };
    let mut view = MEMORY_MAPPED_VIEW_ADDRESS { Value: std::ptr::null_mut() };
    if physical.placeholders.is_whole(base, len) {
        kelvaroq_gpu::mapping_note(4, 1);
        view = replace();
        if view.Value as usize != base {
            kelvaroq_gpu::mapping_note(5, 1);
            physical.placeholders.drop_overlapping(base, len);
        }
    }
    if view.Value as usize != base {
        let split = kelvaroq_gpu::mapping_call_of(
            kelvaroq_gpu::MappingCall::Split,
            || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(base, len);
        }
        view = replace();
    }
    if view.Value as usize != base && len > PAGE && join(physical, base, len) {
        view = replace();
    }
    if view.Value as usize != base && len > PAGE {
        kelvaroq_gpu::title_memory_view_short(kelvaroq_gpu::ViewShort::Placeholders, len / PAGE);
        return (0..len / PAGE).all(|k| {
            let slice = SectionSlot { index: slice.index + k, section: slice.section.clone() };
            map(physical, base + k * PAGE, PAGE, slice, fresh)
        });
    }
    if view.Value as usize != base {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: mapping failed"
        );
        return false;
    }
    physical.placeholders.drop_overlapping(base, len);
    if !commit(base, len, &slice) {
        if unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) } != 0 {
            physical.placeholders.one(base, len);
        }
        return false;
    }
    let (from, to) = (fresh.0.clamp(base, base + len), fresh.1.clamp(base, base + len));
    if from < to {
        kelvaroq_gpu::title_memory_remapped(from, to - from);
    }
    kelvaroq_gpu::title_memory_view(base, len, slice.section.0 as usize, (slice.index * PAGE) as u64);
    physical.views.insert(base, (len, slice));
    kelvaroq_gpu::title_memory_view_call(true, len / PAGE, physical.views.len());
    true
}

fn commit(base: usize, len: usize, slice: &SectionSlot) -> bool {
    use std::sync::atomic::Ordering::{Acquire, Release};
    let pages = slice.index..slice.index + len.div_ceil(PAGE);
    if slice.section.4 {
        return true;
    }
    let committed = &slice.section.1;
    if pages.clone().all(|i| committed[i / 64].load(Acquire) >> (i % 64) & 1 != 0) {
        return true;
    }
    let met = kelvaroq_gpu::memory::commit::for_title("XMemMapPhysicalPages", len as u64, || {
        if unsafe { VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
            Err(kelvaroq_gpu::memory::commit::last_code())
        } else {
            Ok(())
        }
    });
    if met.is_ok() {
        for i in pages {
            committed[i / 64].fetch_or(1 << (i % 64), Release);
        }
        return true;
    }
    let error = met.err().map_or_else(std::io::Error::last_os_error, std::io::Error::from_raw_os_error);
    if error.raw_os_error() == Some(ERROR_COMMITMENT_LIMIT as i32) {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        let queried = unsafe { K32GetPerformanceInfo(&mut info, info.cb) } != 0;
        kelvaroq_loader::log_crash(&describe_commit_limit(len, queried.then_some(&info)));
    } else {
        tracing::warn!(len, %error, "physical pages: committing failed");
    }
    false
}

fn describe_commit_limit(len: usize, info: Option<&PERFORMANCE_INFORMATION>) -> String {
    let mut message = format!(
        "Kelvaroq: Windows commit limit reached while committing {len} bytes of physical pages (os error {ERROR_COMMITMENT_LIMIT}).\n"
    );
    if let Some(info) = info {
        use std::fmt::Write;

        let committed = info.CommitTotal * info.PageSize / MIB;
        let limit = info.CommitLimit * info.PageSize / MIB;
        let _ = writeln!(
            message,
            "System commit: {committed} MiB of {limit} MiB in use."
        );
    }
    message
}

fn disturbed_range(physical: &PhysicalState, base: usize, len: usize) -> (usize, usize) {
    let end = base.saturating_add(len);
    if len == 0 {
        return (base, end);
    }
    let mut reach = (base, end);
    if let Some((&at, &(size, _))) = physical.views.range(..=base).next_back()
        && at + size > base
    {
        reach = (at, end.max(at + size));
    }
    if let Some((&at, &(size, _))) = physical.views.range(base + 1..end).next_back() {
        reach.1 = reach.1.max(at + size);
    }
    reach
}

fn unmap_range(physical: &mut PhysicalState, base: usize, len: usize) {
    if len == 0 {
        return;
    }
    let end = base + len;
    let first = physical
        .views
        .range(..=base)
        .next_back()
        .filter(|(at, (size, _))| *at + size > base)
        .map(|(at, _)| *at);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(physical.views.range(base + 1..end).map(|(at, _)| *at))
        .collect();
    for at in hit {
        let Some((size, slice)) = physical.views.remove(&at) else {
            continue;
        };
        let (gone, gone_end) = (at.max(base), (at + size).min(end));
        kelvaroq_gpu::title_memory_remapped(gone, gone_end - gone);
        if at < gone {
            kelvaroq_gpu::title_memory_view_again(at, gone - at);
        }
        if gone_end < at + size {
            kelvaroq_gpu::title_memory_view_again(gone_end, at + size - gone_end);
        }
        let unmapped = kelvaroq_gpu::mapping_call(true, || unsafe {
            UnmapViewOfFile2(
                GetCurrentProcess(),
                MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: at as *mut c_void,
                },
                MEM_PRESERVE_PLACEHOLDER,
            )
        });
        if unmapped != 0 {
            physical.placeholders.one(at, size);
        }
        kelvaroq_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
        let again = base.saturating_sub(at) + (at + size).saturating_sub(end);
        if again > 0 {
            kelvaroq_gpu::title_memory_view_cut(again / PAGE);
        }
        if at < base {
            map(physical, at, base - at, slice.clone(), (at, at));
        }
        if at + size > end {
            let index = slice.index + (end - at) / PAGE;
            map(physical, end, at + size - end, SectionSlot { index, ..slice }, (end, end));
        }
    }
}

#[repr(C)]
#[derive(Debug, Default)]
pub struct WorkingSet {
    pub title_limit: usize,
    pub title_used: usize,
    pub tools_limit: usize,
    pub tools_used: usize,
    pub stack_used: u32,
    pub physical_pages: u32,
    pub gpu_optimal_limit: usize,
    pub gpu_optimal_used: usize,
    pub tools_gpu_optimal_limit: usize,
    pub tools_gpu_optimal_used: usize,
    pub kernel_pool_used: u32,
    pub kernel_pool_limit: u32,
}

pub extern "system" fn XMemGetWorkingSetStatistics(_which: u32, out: *mut WorkingSet) -> BOOL {
    if out.is_null() {
        return 0;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    let (gpu_optimal, standard) = kelvaroq_gpu::device::console::current().title_memory();
    let stats = WorkingSet {
        title_limit: gpu_optimal + standard - TRANSFERRED.load(Ordering::Relaxed),
        title_used: counters.PagefileUsage,
        gpu_optimal_limit: gpu_optimal,
        ..Default::default()
    };
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let asked = ASKED.fetch_add(1, Ordering::Relaxed);
    if asked.is_multiple_of(1024) {
        tracing::debug!(
            asked = asked + 1,
            which = _which,
            limit_mb = stats.title_limit >> 20,
            used_mb = stats.title_used >> 20,
            "title memory: the title asked how much it uses"
        );
    }
    unsafe { out.write(stats) };
    1
}

pub extern "system" fn XMemTransferMemory(kind: u32, size: usize) -> BOOL {
    const GUEST_TO_SYSTEM: u32 = 0;
    tracing::debug!(kind, size, "XMemTransferMemory: called");
    if size == 0 {
        return 1;
    }
    let Some(size) = size.checked_next_multiple_of(2 * MIB) else {
        return 0;
    };
    let standard = kelvaroq_gpu::device::console::current().title_memory().1;
    let moved = kind == GUEST_TO_SYSTEM
        && TRANSFERRED
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |t| {
                t.checked_add(size).filter(|&t| t <= standard)
            })
            .is_ok();
    moved.into()
}

pub(crate) fn module() -> HleModule {
    kelvaroq_gpu::memory::regions::mapped_pages_from(list_mapped_pages);
    HleModule {
        name: "xmem",
        dlls: &["xmem.dll"],
        exports: vec![
            hle_export!(XMemAlloc),
            hle_export!(XMemFree),
            hle_export!(XMemAllocDefault),
            hle_export!(XMemFreeDefault),
            hle_export!(XMemIsToolsMemAvailable),
            hle_export!(XMemAllocatePhysicalPages),
            hle_export!(XMemFreePhysicalPages),
            hle_export!(XMemMapPhysicalPages),
            hle_export!(XMemMapPhysicalPagesScatter),
            hle_export!(XMemVirtualAlloc),
            hle_export!(XMemVirtualQuery),
            hle_export!(XMemGetWorkingSetStatistics),
            hle_export!(XMemTransferMemory),
        ],
    }
}
