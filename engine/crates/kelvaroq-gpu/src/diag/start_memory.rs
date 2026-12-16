// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod residency;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn window_s() -> f64 {
    static S: OnceLock<f64> = OnceLock::new();
    *S.get_or_init(|| {
        std::env::var("KELVAROQ_START_MEMORY_S")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(60.0, |s| f64::from(s.clamp(15, 600)))
    })
}
const SAY_RISE_MB: i64 = 1024;
const SAY_TITLE_MS: f64 = 1000.0;
const EVERY: Duration = Duration::from_millis(100);
const BEGINS_MB: i64 = 128;
const GOES_ON_MB: i64 = 32;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_START_MEMORY").map_or(true, |v| v.trim() != "0"))
}

static OVER: AtomicBool = AtomicBool::new(false);

fn created() -> u64 {
    static CREATED: OnceLock<u64> = OnceLock::new();
    *CREATED.get_or_init(|| {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut made, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) } != 0;
        if ok { u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime) } else { now() }
    })
}

fn now() -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    let mut t = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe { GetSystemTimePreciseAsFileTime(&mut t) };
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

pub fn since_start_s() -> f64 {
    now().saturating_sub(created()) as f64 / 1e7
}

fn watching() -> bool {
    if OVER.load(Relaxed) || !on() {
        return false;
    }
    if since_start_s() > window_s() {
        OVER.store(true, Relaxed);
        return false;
    }
    true
}

#[derive(Clone, Copy, Default)]
struct Mem {
    ws: i64,
    private: i64,
}

fn memory() -> Mem {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) };
    Mem { ws: (c.WorkingSetSize >> 20) as i64, private: (c.PrivateUsage >> 20) as i64 }
}

struct Active {
    id: u64,
    own: bool,
    what: String,
    at_s: f64,
}

static ACTIVE: Mutex<Vec<Active>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct Tally {
    own: u64,
    own_ms: f64,
    title: u64,
    firsts: [bool; 2],
    rises: u64,
    biggest: Option<(i64, f64, String)>,
}

static TALLY: Mutex<Tally> = Mutex::new(Tally { own: 0, own_ms: 0.0, title: 0, firsts: [false; 2], rises: 0, biggest: None });

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) enum Made {
    Own,
    TitleFromBlob,
    TitleCompiled,
}

pub(crate) fn watch<T>(kind: Made, what: impl FnOnce() -> String, make: impl FnOnce() -> T) -> T {
    if !watching() {
        return make();
    }
    let own = matches!(kind, Made::Own);
    let what = what();
    let id = NEXT.fetch_add(1, Relaxed);
    let at_s = since_start_s();
    let before = memory();
    lock(&ACTIVE).push(Active { id, own, what: what.clone(), at_s });
    let began = Instant::now();
    let made = make();
    let ms = began.elapsed().as_secs_f64() * 1e3;
    let after = memory();
    lock(&ACTIVE).retain(|a| a.id != id);
    let first = {
        let mut t = lock(&TALLY);
        match kind {
            Made::Own => {
                t.own += 1;
                t.own_ms += ms;
                false
            }
            Made::TitleFromBlob | Made::TitleCompiled => {
                t.title += 1;
                let i = usize::from(matches!(kind, Made::TitleCompiled));
                !std::mem::replace(&mut t.firsts[i], true)
            }
        }
    };
    if own || first || after.ws - before.ws >= SAY_RISE_MB || ms >= SAY_TITLE_MS {
        tracing::info!(
            at_s = %format!("{at_s:.2}"),
            what = %what,
            ms = %format!("{ms:.1}"),
            working_set_mb = %format!("{} -> {}", before.ws, after.ws),
            private_mb = %format!("{} -> {}", before.private, after.private),
            "start-up memory: a creation that reaches the driver, in the first minute (the working set before and after it)"
        );
    }
    made
}

fn under_way() -> Vec<String> {
    let active = lock(&ACTIVE);
    let mut out: Vec<String> = active.iter().filter(|a| a.own).map(|a| format!("{} (since {:.2} s)", a.what, a.at_s)).collect();
    let title: Vec<&Active> = active.iter().filter(|a| !a.own).collect();
    if let Some(oldest) = title.iter().min_by(|a, b| a.at_s.total_cmp(&b.at_s)) {
        out.push(format!("{} title pipelines, the oldest {} (since {:.2} s)", title.len(), oldest.what, oldest.at_s));
    }
    out
}

fn driver_cache_views() -> (u64, String) {
    visit_cache_views(None)
}

fn visit_cache_views(mut sample: Option<&mut residency::Pages>) -> (u64, String) {
    use windows_sys::Win32::System::Memory::{MEM_FREE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let (mut at, mut base_seen, mut cache, mut bytes) = (0usize, usize::MAX, false, 0u64);
    let mut files = std::collections::BTreeSet::new();
    let mut pipeline_file = false;
    loop {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        if m.Type == MEM_MAPPED && m.State != MEM_FREE {
            let base = m.AllocationBase as usize;
            if base != base_seen {
                base_seen = base;
                let mut name = [0u16; 520];
                let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), m.BaseAddress, name.as_mut_ptr(), name.len() as u32) };
                let name = String::from_utf16_lossy(&name[..n as usize]).to_ascii_lowercase();
                cache = n != 0
                    && ["\\dxcache\\", "\\glcache\\", "\\d3dscache\\", "\\dxccache\\", "\\vkcache\\", "\\shadercache\\", ".nvph"]
                        .iter()
                        .any(|part| name.contains(part));
                pipeline_file = sample.is_some() && residency::pipeline_file(&name);
                if cache {
                    files.insert(name.rsplit('\\').next().unwrap_or("").to_owned());
                }
            }
            if cache {
                bytes += m.RegionSize as u64;
                if pipeline_file && m.State == windows_sys::Win32::System::Memory::MEM_COMMIT
                    && let Some(pages) = sample.as_deref_mut()
                {
                    pages.add(m.BaseAddress as usize, m.RegionSize);
                }
            }
        }
        match (m.BaseAddress as usize).checked_add(m.RegionSize) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    (bytes >> 20, files.into_iter().collect::<Vec<_>>().join(" "))
}

struct Rise {
    from_s: f64,
    before: Mem,
    peak: Mem,
    to_s: f64,
    quiet: u32,
    during: Vec<String>,
}

impl Rise {
    fn note(&mut self, now: Vec<String>) {
        for what in now {
            if !self.during.contains(&what) && self.during.len() < 8 {
                self.during.push(what);
            }
        }
    }

    fn say(self) {
        let rose = self.peak.ws - self.before.ws;
        if rose < SAY_RISE_MB {
            return;
        }
        let (views_mb, files) = driver_cache_views();
        let during = if self.during.is_empty() { "nothing of the layer's or the title's".to_owned() } else { self.during.join("; ") };
        tracing::info!(
            from_s = %format!("{:.1}", self.from_s),
            to_s = %format!("{:.1}", self.to_s),
            working_set_mb = %format!("{} -> {}", self.before.ws, self.peak.ws),
            private_mb = %format!("{} -> {}", self.before.private, self.peak.private),
            driver_cache_views_mb = views_mb,
            driver_cache_files = %files,
            during = %during,
            "start-up memory: the working set rose (what was being created while it did)"
        );
        let mut t = lock(&TALLY);
        t.rises += 1;
        if t.biggest.as_ref().is_none_or(|b| rose > b.0) {
            t.biggest = Some((rose, self.from_s, self.during.first().cloned().unwrap_or_default()));
        }
    }
}

pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !on() {
        return;
    }
    STARTED.get_or_init(|| {
        let _ = created();
        let spawned = std::thread::Builder::new().name("kelvaroq-start-memory".into()).spawn(sample);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "start-up memory: no sampler thread");
        }
    });
}

fn sample() {
    let mut prev = memory();
    let mut rise: Option<Rise> = None;
    let mut said_15 = false;
    let mut pressure = residency::Pressure::new();
    loop {
        std::thread::sleep(EVERY);
        let s = since_start_s();
        let now = memory();
        let step = now.ws - prev.ws;
        let ended = match rise.as_mut() {
            None => {
                if step >= BEGINS_MB {
                    let mut r = Rise { from_s: s - EVERY.as_secs_f64(), before: prev, peak: now, to_s: s, quiet: 0, during: Vec::new() };
                    r.note(under_way());
                    rise = Some(r);
                }
                false
            }
            Some(r) => {
                r.note(under_way());
                if step >= GOES_ON_MB {
                    r.quiet = 0;
                    r.peak = now;
                    r.to_s = s;
                    false
                } else {
                    r.quiet += 1;
                    r.quiet >= 3
                }
            }
        };
        if ended && let Some(r) = rise.take() {
            r.say();
        }
        if pressure.due(s, crate::host::available_physical_ram) {
            crate::pipeline::report_blob_pressure(s);
            let mut pages = residency::Pages::default();
            visit_cache_views(Some(&mut pages));
            pages.report(s);
        }
        if !said_15 && s >= 15.0 {
            said_15 = true;
            let (views_mb, files) = driver_cache_views();
            tracing::info!(
                working_set_mb = now.ws,
                private_mb = now.private,
                driver_cache_views_mb = views_mb,
                driver_cache_files = %files,
                "start-up memory at +15 s"
            );
        }
        if s >= window_s() {
            if let Some(r) = rise.take() {
                r.say();
            }
            OVER.store(true, Relaxed);
            let (views_mb, files) = driver_cache_views();
            let t = lock(&TALLY);
            let (rose, at, during) = t.biggest.clone().unwrap_or((0, 0.0, String::new()));
            tracing::info!(
                rises = t.rises,
                window_s = window_s(),
                biggest_rise_mb = rose,
                biggest_rise_at_s = %format!("{at:.1}"),
                biggest_rise_during = %during,
                own_creations = t.own,
                own_ms = %format!("{:.0}", t.own_ms),
                title_creations = t.title,
                working_set_mb = now.ws,
                private_mb = now.private,
                driver_cache_views_mb = views_mb,
                driver_cache_files = %files,
                "start-up memory: the first minute (rises of 1 GB or more of the working set, and what was being created)"
            );
            return;
        }
        prev = now;
    }
}
