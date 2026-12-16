// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod views;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const LATER: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(250);
const WATCH: Duration = Duration::from_millis(500);

fn recheck_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DRIVER_CACHE_RECHECK").ok().is_none_or(|v| v.trim() != "0"))
}

fn now_s() -> f64 {
    kelvaroq_gpu::diag::start_memory::since_start_s()
}

struct Target {
    into: Option<PathBuf>,
    precompile: bool,
}

static TARGET: OnceLock<Target> = OnceLock::new();

static RECORD: Mutex<views::Record> = Mutex::new(views::Record { checks: Vec::new() });

fn record() -> MutexGuard<'static, views::Record> {
    RECORD.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn start(into: Option<PathBuf>, precompile: bool) {
    if TARGET.set(Target { into, precompile }).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("kelvaroq-driver-cache".into()).spawn(|| {
        below_normal();
        check("start");
        while !kelvaroq_gpu::platform::device_made() {
            std::thread::sleep(POLL);
        }
        check("device");
        let device = std::time::Instant::now();
        let mut schedule = views::Schedule::new(now_s(), kelvaroq_gpu::submission::frame::current());
        let mut later = false;
        loop {
            std::thread::sleep(WATCH);
            if !later && device.elapsed() >= LATER {
                check("later");
                later = true;
                schedule.looked(now_s());
                continue;
            }
            if !recheck_on() {
                if later {
                    break;
                }
                continue;
            }
            if let Some(when) = schedule.due(now_s(), kelvaroq_gpu::submission::frame::current(), true) {
                relook(when, target());
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("driver cache views: no thread for the checks ({e})");
    }
}

pub(super) fn finish() {
    if TARGET.get().is_some() {
        check("end");
    }
}

fn below_normal() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

fn relook(when: &'static str, into: Option<PathBuf>) -> bool {
    let files = views::gather(mapped_files(), local_folder().as_deref(), size);
    let line = views::line(&files);
    let check = views::Check { when, at_s: now_s(), at_utc: super::editor::now_utc(), files };
    if !views::keep_if_changed(&mut record(), check) {
        return false;
    }
    if TARGET.get().is_some_and(|t| t.precompile) {
        tracing::info!(target: kelvaroq_core::logging::PRECOMPILE, "{line} (a relook, {when}: changed)");
    } else {
        tracing::info!("{line} (a relook, {when}: changed)");
    }
    if let Some(path) = into {
        super::capabilities::put_driver_cache_views(&path);
    }
    true
}

fn target() -> Option<PathBuf> {
    TARGET.get().map(|t| t.into.clone().unwrap_or_else(super::capabilities::path))
}

pub(super) fn value() -> Option<serde_json::Value> {
    let text = {
        let record = record();
        if record.checks.is_empty() {
            return None;
        }
        record.json()
    };
    serde_json::from_str(&text).ok()
}

fn check(when: &'static str) {
    let folder = local_folder();
    let files = views::gather(mapped_files(), folder.as_deref(), size);
    let line = views::line(&files);
    if TARGET.get().is_some_and(|t| t.precompile) {
        tracing::info!(target: kelvaroq_core::logging::PRECOMPILE, "{line}");
    } else {
        tracing::info!("{line}");
    }
    record().checks.push(views::Check {
        when,
        at_s: kelvaroq_gpu::diag::start_memory::since_start_s(),
        at_utc: super::editor::now_utc(),
        files,
    });
    if let Some(path) = target() {
        super::capabilities::put_driver_cache_views(&path);
    }
}

fn local_folder() -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let drive: Vec<u16> = views::drive(&local)?.encode_utf16().chain([0]).collect();
    let mut device = [0u16; 512];
    let n = (unsafe { QueryDosDeviceW(drive.as_ptr(), device.as_mut_ptr(), device.len() as u32) } as usize).min(device.len());
    let end = device[..n].iter().position(|&c| c == 0).unwrap_or(n);
    views::local_folder(&local, &String::from_utf16_lossy(&device[..end]))
}

fn size(name: &str) -> Option<u64> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    std::fs::metadata(PathBuf::from(local).join("NVIDIA").join("DXCache").join(name)).ok().map(|m| m.len())
}

fn mapped_files() -> Vec<(String, u64)> {
    use windows_sys::Win32::System::Memory::{MEM_FREE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut out: Vec<(String, u64)> = Vec::new();
    let (mut at, mut base_seen, mut cache) = (0usize, usize::MAX, false);
    let mut name = vec![0u16; 1024];
    loop {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        if m.Type == MEM_MAPPED && m.State != MEM_FREE {
            let base = m.AllocationBase as usize;
            if base != base_seen {
                base_seen = base;
                let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), m.BaseAddress, name.as_mut_ptr(), name.len() as u32) } as usize;
                let path = String::from_utf16_lossy(&name[..n.min(name.len())]);
                cache = n > 0 && views::in_dxcache(&path);
                if cache {
                    out.push((path, 0));
                }
            }
            if cache && let Some(last) = out.last_mut() {
                last.1 += m.RegionSize as u64;
            }
        }
        match (m.BaseAddress as usize).checked_add(m.RegionSize) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    out
}
