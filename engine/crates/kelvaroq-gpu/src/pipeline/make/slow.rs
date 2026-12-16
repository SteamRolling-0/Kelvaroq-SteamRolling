// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Pending;

pub(in crate::pipeline) const SLOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
pub(in crate::pipeline) struct Memory {
    pub(in crate::pipeline) working_set: u64,
    pub(in crate::pipeline) private: u64,
    pub(in crate::pipeline) available: u64,
}

pub(in crate::pipeline) fn memory() -> Memory {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    Memory {
        working_set: (c.WorkingSetSize >> 20) as u64,
        private: (c.PagefileUsage >> 20) as u64,
        available: m.ullAvailPhys >> 20,
    }
}

pub(in crate::pipeline) struct Began {
    at: Instant,
    memory: Memory,
}

pub(in crate::pipeline) fn began() -> Began {
    let _ = super::super::blobs::how();
    Began { at: Instant::now(), memory: memory() }
}

pub(in crate::pipeline) fn place() -> &'static str {
    match std::thread::current().name() {
        Some(n) if n.starts_with("kelvaroq-pipelines") => "a worker",
        _ => "a title thread",
    }
}

pub(in crate::pipeline) fn after<'a>(
    began: Began,
    place: &str,
    key: &str,
    base: Option<&str>,
    shaders: impl Iterator<Item = (&'a str, &'a str)>,
    made: bool,
    kept: bool,
) {
    let took = began.at.elapsed();
    if took < SLOW {
        return;
    }
    let (b, a) = (began.memory, memory());
    let how = super::super::blobs::how().unwrap_or_else(|| "no pipeline from the host".to_owned());
    let shaders: Vec<String> = shaders.map(|(stage, hash)| format!("{stage} {hash}")).collect();
    let (shaders, working_set, private, available) = (
        shaders.join(", "),
        format!("{} -> {}", b.working_set, a.working_set),
        format!("{} -> {}", b.private, a.private),
        format!("{} -> {}", b.available, a.available),
    );
    let (ms, base) = (took.as_millis() as u64, base.unwrap_or("-"));
    if place == "the precompile" {
        tracing::info!(
            target: kelvaroq_core::logging::PRECOMPILE,
            ms,
            place,
            key,
            base,
            made,
            how = %how,
            shaders = %shaders,
            working_set_mb = %working_set,
            private_mb = %private,
            available_mb = %available,
            "pipeline: made in a second or more"
        );
        return;
    }
    tracing::info!(
        ms,
        place,
        key,
        base,
        made,
        kept,
        how = %how,
        shaders = %shaders,
        working_set_mb = %working_set,
        private_mb = %private,
        available_mb = %available,
        "pipeline: made in a second or more (noted in slow-keys.txt when kept: made first at the next start)"
    );
    if kept {
        note(key, base, took);
        super::super::manifest::session::slow(key, (base != "-").then_some(base), took.as_millis() as u64);
    }
}

fn path() -> Option<std::path::PathBuf> {
    super::super::blobs::dir().map(|d| d.join("slow-keys.txt"))
}

struct Noted {
    keys: HashMap<String, u64>,
    file: Option<std::fs::File>,
    read: bool,
}

impl Noted {
    fn open(path: Option<std::path::PathBuf>, read: bool) -> Noted {
        let mut keys: HashMap<String, u64> = HashMap::new();
        if read && let Some(text) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            for (key, _, ms) in lines(&text) {
                let most = keys.entry(key.to_owned()).or_default();
                *most = (*most).max(ms);
            }
        }
        let file = path.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        Noted { keys, file, read }
    }

    fn note(&mut self, key: &str, base: &str, ms: u64) {
        if !due(&mut self.keys, key, ms, self.read) {
            return;
        }
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{key} {base} {ms}");
        }
    }
}

fn due(noted: &mut HashMap<String, u64>, key: &str, ms: u64, longer: bool) -> bool {
    match noted.get_mut(key) {
        None => {
            noted.insert(key.to_owned(), ms);
            true
        }
        Some(most) if longer && ms > *most => {
            *most = ms;
            true
        }
        Some(_) => false,
    }
}

fn lines(text: &str) -> impl Iterator<Item = (&str, &str, u64)> {
    text.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let (key, base, ms) = (fields.next()?, fields.next()?, fields.next()?);
        Some((key, base, ms.parse::<u64>().unwrap_or(0)))
    })
}

pub(in crate::pipeline) fn precompile_quads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_PRECOMPILE_SLOW_QUADS").is_none_or(|v| v != "0"))
}

pub(in crate::pipeline) fn quad_bases_in(dir: &std::path::Path) -> HashSet<String> {
    let text = std::fs::read_to_string(dir.join("slow-keys.txt")).unwrap_or_default();
    quad_bases(&text)
}

fn quad_bases(text: &str) -> HashSet<String> {
    lines(text).filter(|(_, base, _)| *base != "-" && base.len() == 32).map(|(_, base, _)| base.to_owned()).collect()
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

fn note(key: &str, base: &str, took: Duration) {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted
        .get_or_insert_with(|| Noted::open(path(), kelvaroq_core::bounded::on()))
        .note(key, base, took.as_millis() as u64);
}

struct Known {
    keys: HashMap<String, u64>,
    quads: HashMap<String, String>,
}

fn known() -> &'static Known {
    static KNOWN: OnceLock<Known> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let mut known = Known { keys: HashMap::new(), quads: HashMap::new() };
        let text = path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        for (key, base, ms) in lines(&text) {
            let most = known.keys.entry(key.to_owned()).or_default();
            *most = (*most).max(ms);
            if base != "-" {
                known.quads.insert(base.to_owned(), key.to_owned());
            }
        }
        if let Some(shipped) = super::super::manifest::play::in_play() {
            for (key, ms) in shipped.slow() {
                let most = known.keys.entry(key.clone()).or_default();
                *most = (*most).max(u64::from(ms));
            }
            for (base, variant) in &shipped.quad_bases {
                if shipped.cost.get(variant).is_some_and(|&ms| ms >= super::super::manifest::SLOW_MS) {
                    known.quads.entry(base.clone()).or_insert_with(|| variant.clone());
                }
            }
        }
        known
    })
}

pub(in crate::pipeline) fn noted_ms(key: &str) -> Option<u64> {
    known().keys.get(key).copied()
}

fn held_undispatched(p: &Pending, ms: u64) -> bool {
    let at_least = undispatched_hold_ms();
    at_least > 0 && p.computes() && p.base.is_none() && ms >= at_least
}

pub(in crate::pipeline) fn undispatched_hold_ms() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| {
        let ms = std::env::var("KELVAROQ_PIPELINE_UNDISPATCHED_HOLD_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(10_000);
        tracing::info!(
            ms,
            "pipelines: the compute pipelines no run dispatched, noted this long or longer, are made first, the menu's \
             hold waiting for them (KELVAROQ_PIPELINE_UNDISPATCHED_HOLD_MS, 0 off)"
        );
        ms
    })
}

pub(in crate::pipeline) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PIPELINE_SLOW_FIRST").is_none_or(|v| v != "0");
        let n = known().keys.len();
        if n > 0 {
            tracing::info!(
                on,
                noted = n,
                "pipelines: those an earlier run took a second or more to make are queued first, made by a worker \
                 and kept (KELVAROQ_PIPELINE_SLOW_FIRST, =0 off)"
            );
        }
        on
    })
}

static FIRST: AtomicU64 = AtomicU64::new(0);

pub(in crate::pipeline) fn first(p: &Arc<Pending>) {
    if known().keys.is_empty() || !on() || super::super::prepare::recording_only() {
        return;
    }
    let noted = known().keys.get(&p.key).copied();
    let quad = if p.base.is_none() { known().quads.get(&p.key) } else { None };
    let held = super::start_set(p) || noted.is_some_and(|ms| held_undispatched(p, ms));
    if (noted.is_none() && quad.is_none()) || !held {
        return;
    }
    if let Some(ms) = noted {
        first_one(p, ms);
    }
    if let Some(quad_key) = quad {
        let quad = super::shared(Pending::quad_of(p));
        if quad.key == *quad_key {
            first_one(&quad, known().keys.get(quad_key).copied().unwrap_or(0));
        }
    }
}

fn first_one(p: &Arc<Pending>, ms: u64) {
    if p.made.get().is_some()
        || p.asked.compare_exchange(u64::MAX, 0, Ordering::Relaxed, Ordering::Relaxed).is_err()
    {
        return;
    }
    p.kept_drawn.store(true, Ordering::Relaxed);
    p.slow.store(true, Ordering::Relaxed);
    if super::super::skipped_shader(&p.shaders).is_some() || p.shaders.is_empty() {
        return;
    }
    super::start_slow(p, ms);
    let n = FIRST.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        key = %p.key,
        quad_mask_variant = p.base.is_some(),
        ms_noted = ms,
        queued_first = n,
        "pipelines: one an earlier run took a second or more to make is queued first, made by a worker and kept"
    );
}
