// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use windows_sys::Win32::System::SystemInformation::SYSTEM_CPU_SET_INFORMATION_0_0 as CpuSet;

mod load;

pub(super) const PREFIX: &str = "D3D Background Thread";

const PERIOD: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Low,
    Off,
}

pub(super) fn mode_of(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "off" || v == "0" => Mode::Off,
        _ => Mode::Low,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let value = std::env::var("KELVAROQ_DRIVER_BG_THREADS").ok();
        mode_in(
            PREPARATION.load(Relaxed) && freed_in_preparation(),
            value.as_deref(),
        )
    })
}

fn freed_in_preparation() -> bool {
    let lever = super::vendor_profile::Lever::PrecompileDriverBgFree;
    let vendor = super::vendor_profile::vendor();
    let freed = freed_on(std::env::var(lever.switch()).ok().as_deref(), vendor);
    if !freed {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "precompile: the runtime's background threads keep the game's low placement on this \
             card [{vendor:#06x}] (vendor profile; {}=1 leaves them free)",
            lever.switch()
        );
    }
    freed
}

fn freed_on(value: Option<&str>, vendor: u32) -> bool {
    let lever = super::vendor_profile::Lever::PrecompileDriverBgFree;
    super::vendor_profile::state(lever, value, vendor) != Some(false)
}

static PREPARATION: AtomicBool = AtomicBool::new(false);

pub(crate) fn for_preparation() {
    PREPARATION.store(true, Relaxed);
}

fn mode_in(preparation: bool, value: Option<&str>) -> Mode {
    if preparation {
        Mode::Off
    } else {
        mode_of(value)
    }
}

static QUIET: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_quiet(on: bool) {
    QUIET.store(on, Relaxed);
}

fn game_rule() -> Mode {
    static RULE: OnceLock<Mode> = OnceLock::new();
    *RULE.get_or_init(|| mode_of(std::env::var("KELVAROQ_DRIVER_BG_THREADS").ok().as_deref()))
}

fn placement() -> Mode {
    placement_in(QUIET.load(Relaxed), mode(), game_rule())
}

fn placement_in(quiet: bool, own: Mode, rule: Mode) -> Mode {
    if quiet { rule } else { own }
}

pub(super) fn is_background(name: &str) -> bool {
    name.starts_with(PREFIX)
}

pub(super) fn ours(entries: &[(u32, u32)], pid: u32) -> Vec<u32> {
    entries.iter().filter(|&&(owner, _)| owner == pid).map(|&(_, thread)| thread).collect()
}

pub(super) fn last_processors(mask: usize) -> Vec<u32> {
    let n = if mask.count_ones() >= 4 { 2 } else { 1 };
    (0..usize::BITS).rev().filter(|&i| mask & (1 << i) != 0).take(n).collect()
}

static SET: AtomicU64 = AtomicU64::new(0);

pub(crate) fn said() -> String {
    match placement() {
        Mode::Off => "left as they are (KELVAROQ_DRIVER_BG_THREADS=off)".to_owned(),
        Mode::Low => format!(
            "{} set to the idle priority on the last logical processors since the start (KELVAROQ_DRIVER_BG_THREADS=low)",
            SET.load(Relaxed)
        ),
    }
}

pub(super) fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let first = placement();
        let measure = load::enabled(std::env::var("KELVAROQ_DRIVER_BG_LOAD").ok().as_deref());
        let policy = if first == Mode::Low { "low" } else { "off" };
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "driver background settings: KELVAROQ_DRIVER_BG_THREADS={policy} KELVAROQ_DRIVER_BG_LOAD={}",
            u8::from(measure)
        );
        let watched = if PREPARATION.load(Relaxed) { Mode::Low } else { first };
        let Some(mut watch) = Watch::new(watched, measure) else {
            return;
        };
        let made = std::thread::Builder::new()
            .name("kelvaroq-driver-threads".to_owned())
            .spawn(move || loop {
                watch.pass(placement() == Mode::Low, &our_threads(), load::read);
                std::thread::sleep(PERIOD);
            });
        if let Err(e) = made {
            tracing::warn!(
                target: "kelvaroq_gpu::host",
                error = %e,
                "driver background threads: could not start the monitor"
            );
        }
    });
}

struct Watch {
    done: Option<HashMap<u32, i32>>,
    sampler: Option<load::Sampler>,
}

impl Watch {
    fn new(placement: Mode, measure: bool) -> Option<Self> {
        if placement == Mode::Off && !measure {
            return None;
        }
        Some(Self {
            done: (placement == Mode::Low).then(HashMap::new),
            sampler: measure.then(load::Sampler::default),
        })
    }

    fn pass(
        &mut self,
        low: bool,
        threads: &[u32],
        read: impl FnMut(u32) -> Option<load::Times>,
    ) -> usize {
        let placed = match self.done.as_mut() {
            Some(done) if low => place(done, threads),
            Some(done) => {
                give_back(done);
                0
            }
            None => 0,
        };
        if let Some(sampler) = &mut self.sampler {
            sampler.report(threads, read);
        }
        placed
    }
}

fn place(done: &mut HashMap<u32, i32>, threads: &[u32]) -> usize {
    done.retain(|t, _| threads.contains(t));
    let processors = last_processors(allowed_mask());
    let sets = cpu_set_ids(&processors);
    let mut now = 0;
    for &thread in threads {
        if done.contains_key(&thread) {
            continue;
        }
        if let Some(before) = set(thread, &sets) {
            done.insert(thread, before);
            now += 1;
        }
    }
    if now > 0 {
        let before = SET.fetch_add(now as u64, Relaxed);
        if before == 0 {
            tracing::info!(
                target: "kelvaroq_gpu::host",
                threads = now,
                processors = ?processors,
                cpu_sets = ?sets,
                "driver background threads: {now} threads named \"{PREFIX} N\" set to the idle priority and to the \
                 logical processors {processors:?} (KELVAROQ_DRIVER_BG_THREADS=low; off leaves them as they are)"
            );
        } else {
            tracing::debug!(target: "kelvaroq_gpu::host", threads = now, "driver background threads: more set");
        }
    }
    now
}

fn our_threads() -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    let mut entries = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return Vec::new();
        }
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..std::mem::zeroed() };
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            entries.push((entry.th32OwnerProcessID, entry.th32ThreadID));
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        ours(&entries, GetCurrentProcessId())
    }
}

fn allowed_mask() -> usize {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};
    let (mut process, mut system) = (0usize, 0usize);
    if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) } != 0 { process } else { 0 }
}

fn selected_id(processors: &[u32], set: &CpuSet) -> Option<u32> {
    (set.Group == 0 && processors.contains(&u32::from(set.LogicalProcessorIndex))).then_some(set.Id)
}

fn cpu_set_ids(processors: &[u32]) -> Vec<u32> {
    use windows_sys::Win32::System::SystemInformation::{
        CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
    };
    let mut length = 0u32;
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut length, std::ptr::null_mut(), 0) };
    if length == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    if unsafe {
        GetSystemCpuSetInformation(buffer.as_mut_ptr().cast(), length, &mut length, std::ptr::null_mut(), 0)
    } == 0
    {
        return Vec::new();
    }
    let bytes = buffer.as_ptr().cast::<u8>();
    let mut ids = Vec::new();
    let mut at = 0usize;
    while at + size_of::<u32>() * 2 <= length as usize {
        let entry = unsafe { &*bytes.add(at).cast::<SYSTEM_CPU_SET_INFORMATION>() };
        if entry.Size == 0 {
            break;
        }
        if entry.Type == CpuSetInformation {
            let set = unsafe { entry.Anonymous.CpuSet };
            if let Some(id) = selected_id(processors, &set) {
                ids.push(id);
            }
        }
        at += entry.Size as usize;
    }
    ids
}

fn set(thread: u32, sets: &[u32]) -> Option<i32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetThreadPriority, OpenThread, SetThreadPriority, SetThreadSelectedCpuSets,
        THREAD_PRIORITY_IDLE, THREAD_PRIORITY_NORMAL, THREAD_QUERY_LIMITED_INFORMATION,
        THREAD_SET_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION, 0, thread);
        if handle.is_null() {
            return None;
        }
        let before = is_background(&name(handle)).then(|| match GetThreadPriority(handle) {
            i32::MAX => THREAD_PRIORITY_NORMAL,
            p => p,
        });
        if before.is_some() {
            SetThreadPriority(handle, THREAD_PRIORITY_IDLE);
            if !sets.is_empty() {
                SetThreadSelectedCpuSets(handle, sets.as_ptr(), sets.len() as u32);
            }
        }
        CloseHandle(handle);
        before
    }
}

fn give_back(done: &mut HashMap<u32, i32>) -> usize {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenThread, SetThreadPriority, SetThreadSelectedCpuSets, THREAD_SET_LIMITED_INFORMATION,
    };
    let mut given = 0;
    for (&thread, &before) in done.iter() {
        unsafe {
            let handle = OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, thread);
            if handle.is_null() {
                continue;
            }
            SetThreadPriority(handle, before);
            SetThreadSelectedCpuSets(handle, std::ptr::null(), 0);
            CloseHandle(handle);
        }
        given += 1;
    }
    done.clear();
    if given > 0 {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            threads = given,
            "driver background threads: {given} given back their priority and processors"
        );
    }
    given
}

unsafe fn name(handle: windows_sys::Win32::Foundation::HANDLE) -> String {
    use windows_sys::Win32::System::Threading::GetThreadDescription;
    let mut text: *mut u16 = std::ptr::null_mut();
    unsafe {
        if GetThreadDescription(handle, &mut text) < 0 || text.is_null() {
            return String::new();
        }
        let mut n = 0;
        while *text.add(n) != 0 && n < 256 {
            n += 1;
        }
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        windows_sys::Win32::Foundation::LocalFree(text.cast());
        name
    }
}
