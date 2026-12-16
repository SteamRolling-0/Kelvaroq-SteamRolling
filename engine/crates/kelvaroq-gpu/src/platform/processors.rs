// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

pub mod power;
mod diagnostic;
pub use diagnostic::report_cpu_sets;

pub fn usable() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let all = std::thread::available_parallelism().map_or(4, |n| n.get());
        let held = held_counts(std::env::var("KELVAROQ_PROCESSORS_HELD").ok().as_deref());
        let (mask, sets) = if held { (affinity(), default_cpu_sets()) } else { (None, None) };
        let n = usable_of(all, mask, sets);
        tracing::info!(
            usable = n,
            pc = all,
            affinity = mask.map_or_else(|| "unknown".to_owned(), |(p, s)| format!("{p:#x} of {s:#x}")),
            cpu_sets = sets.unwrap_or(0),
            held,
            "processors: the worker pools are sized on the processors this process may run on \
             (KELVAROQ_PROCESSORS_HELD=0: on the PC's, whatever the process is held to)"
        );
        n
    })
}

fn held_counts(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0")
}

pub(crate) fn usable_of(all: usize, mask: Option<(usize, usize)>, cpu_sets: Option<usize>) -> usize {
    let mut n = all.max(1);
    if let Some((process, system)) = mask
        && process != 0
        && process != system
    {
        n = n.min(process.count_ones() as usize);
    }
    if let Some(sets) = cpu_sets
        && sets > 0
    {
        n = n.min(sets);
    }
    n.max(1)
}

fn affinity() -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};
    let (mut process, mut system) = (0usize, 0usize);
    let ok = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) } != 0;
    ok.then_some((process, system))
}

type DefaultSets = unsafe extern "system" fn(
    windows_sys::Win32::Foundation::HANDLE,
    *mut u32,
    u32,
    *mut u32,
) -> windows_sys::core::BOOL;

fn default_sets_query() -> Option<DefaultSets> {
    static QUERY: OnceLock<Option<DefaultSets>> = OnceLock::new();
    *QUERY.get_or_init(|| {
        unsafe {
            super::proc_address("kernel32.dll", c"GetProcessDefaultCpuSets")
                .map(|p| std::mem::transmute::<*const std::ffi::c_void, DefaultSets>(p))
        }
    })
}

fn default_cpu_sets() -> Option<usize> {
    count_defaults(default_sets_query(), super::compat::active())
}

fn count_defaults(query: Option<DefaultSets>, compat: bool) -> Option<usize> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let Some(query) = query else {
        return compat.then_some(0);
    };
    let mut count = 0u32;
    let ok = unsafe { query(GetCurrentProcess(), std::ptr::null_mut(), 0, &mut count) } != 0;
    if ok || unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER { Some(count as usize) } else { None }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    Off,
    #[default]
    Pipelines,
    All,
}

pub const BACKGROUND_WORDS: [&str; 3] = ["pipelines", "all", "off"];

impl Background {
    pub const ALL: [Background; 3] = [Background::Pipelines, Background::All, Background::Off];

    pub fn index(self) -> usize {
        match self {
            Background::Pipelines => 0,
            Background::All => 1,
            Background::Off => 2,
        }
    }

    pub fn word(self) -> &'static str {
        BACKGROUND_WORDS[self.index()]
    }
}

static SETTING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_background_setting(mode: Background) {
    SETTING.store(mode.index() as u8, std::sync::atomic::Ordering::Relaxed);
    if let Some((decided, _)) = TABLE.get()
        && *decided != mode
    {
        tracing::info!(asked = mode.word(), kept = decided.word(), "processors: decided already; efficient_cores waits for the next start");
    }
}

fn background_setting() -> Background {
    let at = usize::from(SETTING.load(std::sync::atomic::Ordering::Relaxed));
    Background::ALL.get(at).copied().unwrap_or_default()
}

pub fn background_forced() -> Option<Background> {
    forced_of(std::env::var("KELVAROQ_ECORE_BACKGROUND").ok().as_deref())
}

fn forced_of(value: Option<&str>) -> Option<Background> {
    value.filter(|v| !v.trim().is_empty()).map(|v| background_of(Some(v)))
}

pub(crate) fn background_from(forced: Option<Background>, file: Background) -> Background {
    forced.unwrap_or(file)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worker {
    Pipelines,
    Storage,
}

pub(crate) fn background_of(value: Option<&str>) -> Background {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Background::Off,
        Some("all") => Background::All,
        _ => Background::Pipelines,
    }
}

fn background_mode() -> Background {
    background_from(background_forced(), background_setting())
}

pub(crate) fn covers(mode: Background, who: Worker) -> bool {
    match mode {
        Background::Off => false,
        Background::Pipelines => who == Worker::Pipelines,
        Background::All => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CpuSet {
    pub(crate) id: u32,
    pub(crate) group: u16,
    pub(crate) index: u8,
    core: u8,
    pub(crate) class: u8,
    parked: bool,
}

impl CpuSet {
    fn allowed(&self, mask: usize, defaults: &[u32]) -> bool {
        (mask == 0 || (self.index < 64 && (mask as u64 >> self.index) & 1 == 1))
            && (defaults.is_empty() || defaults.contains(&self.id))
    }
}

pub(crate) fn efficient_of(sets: &[CpuSet], mask: usize, defaults: &[u32]) -> Option<Vec<u32>> {
    if sets.iter().any(|s| s.group != 0) {
        return None;
    }
    let ours: Vec<&CpuSet> = sets.iter().filter(|s| s.allowed(mask, defaults)).collect();
    let fastest = ours.iter().map(|s| s.class).max()?;
    let efficient: Vec<u32> = ours.iter().filter(|s| s.class < fastest).map(|s| s.id).collect();
    (efficient.len() >= 2).then_some(efficient)
}

static TABLE: OnceLock<(Background, Option<Vec<u32>>)> = OnceLock::new();

pub fn efficient_for(who: Worker) -> Option<&'static [u32]> {
    let (mode, sets) = TABLE.get_or_init(|| {
        let mode = background_mode();
        let table = system_cpu_sets();
        let mask = affinity().map_or(0, |(process, _)| process);
        let sets = efficient_of(&table, mask, &default_cpu_set_ids().unwrap_or_default());
        match &sets {
            Some(e) => tracing::info!(
                efficient = e.len(),
                logical = table.len(),
                ?mode,
                "processors: a hybrid processor; in the world the pipeline workers prefer its efficient cores, the \
                 title's threads keep the others (KELVAROQ_ECORE_BACKGROUND unset or =pipelines; =all adds the \
                 storage workers; =0 off)"
            ),
            None => tracing::info!(
                logical = table.len(),
                ?mode,
                "processors: one class of cores for this process, no worker placed by class (KELVAROQ_ECORE_BACKGROUND)"
            ),
        }
        (mode, sets)
    });
    if covers(*mode, who) { sets.as_deref() } else { None }
}

pub fn select_for_current_thread(sets: Option<&[u32]>) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};
    let sets = sets.unwrap_or(&[]);
    let at = if sets.is_empty() { std::ptr::null() } else { sets.as_ptr() };
    unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), at, sets.len() as u32) != 0 }
}

pub(crate) fn clear_for_thread(id: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenThread, SetThreadSelectedCpuSets, THREAD_SET_LIMITED_INFORMATION};
    unsafe {
        let thread = OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, id);
        if thread.is_null() {
            return false;
        }
        let done = SetThreadSelectedCpuSets(thread, std::ptr::null(), 0) != 0;
        CloseHandle(thread);
        done
    }
}

fn system_cpu_sets() -> Vec<CpuSet> {
    use windows_sys::Win32::System::SystemInformation::{
        CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
        SYSTEM_CPU_SET_INFORMATION_PARKED,
    };
    let mut length = 0u32;
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut length, std::ptr::null_mut(), 0) };
    if length == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    if unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr().cast(), length, &mut length, std::ptr::null_mut(), 0) }
        == 0
    {
        return Vec::new();
    }
    let bytes = buffer.as_ptr().cast::<u8>();
    let mut sets = Vec::new();
    let mut at = 0usize;
    while at + size_of::<u32>() * 2 <= length as usize {
        let entry = unsafe { &*bytes.add(at).cast::<SYSTEM_CPU_SET_INFORMATION>() };
        if entry.Size == 0 {
            break;
        }
        if entry.Type == CpuSetInformation {
            let set = unsafe { entry.Anonymous.CpuSet };
            let flags = unsafe { set.Anonymous1.AllFlags };
            sets.push(CpuSet {
                id: set.Id,
                group: set.Group,
                index: set.LogicalProcessorIndex,
                core: set.CoreIndex,
                class: set.EfficiencyClass,
                parked: u32::from(flags) & SYSTEM_CPU_SET_INFORMATION_PARKED != 0,
            });
        }
        at += entry.Size as usize;
    }
    sets
}

fn default_cpu_set_ids() -> Option<Vec<u32>> {
    default_ids(default_sets_query(), super::compat::active())
}

fn default_ids(query: Option<DefaultSets>, compat: bool) -> Option<Vec<u32>> {
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let count = count_defaults(query, compat)?;
    if count == 0 {
        return Some(Vec::new());
    }
    let query = query?;
    let mut ids = vec![0u32; count];
    let mut written = 0u32;
    let ok = unsafe {
        query(
            GetCurrentProcess(),
            ids.as_mut_ptr(),
            count as u32,
            &mut written,
        )
    } != 0;
    if !ok {
        return None;
    }
    ids.truncate(written as usize);
    Some(ids)
}
