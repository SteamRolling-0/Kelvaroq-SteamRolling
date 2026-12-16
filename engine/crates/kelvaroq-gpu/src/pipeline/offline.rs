// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod compact;
mod sources;

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use super::manifest::{self, Manifest};
use super::blobs::{self, Left};
use super::{created, host::HostPipeline, make, pressure};
use anyhow::{Context, Result, ensure};
use kelvaroq_core::logging::PRECOMPILE;
pub use sources::Counts;

static THREAD_CAP: AtomicUsize = AtomicUsize::new(0);

pub fn set_thread_cap(threads: usize) {
    THREAD_CAP.store(threads, Ordering::Relaxed);
}

pub fn thread_cap() -> usize {
    THREAD_CAP.load(Ordering::Relaxed)
}

pub fn set_quiet(on: bool) {
    crate::host::background_threads::set_quiet(on);
}

pub fn for_preparation() {
    let switch = |name: &str| floor_switch(std::env::var(name).ok().as_deref());
    let all_cores = switch("KELVAROQ_PRECOMPILE_ALL_CORES");
    let driver_free = switch("KELVAROQ_PRECOMPILE_DRIVER_BG_FREE");
    let compiles = if all_cores {
        pressure::for_preparation();
        "under the memory guard alone, no ceiling of eight"
    } else {
        "held to eight on a PC of 32 GB or less"
    };
    let runtime = if driver_free {
        crate::host::background_threads::for_preparation();
        "left as the runtime made them"
    } else {
        "at the idle priority on the last processors"
    };
    tracing::info!(
        target: PRECOMPILE,
        all_cores,
        driver_free,
        "precompile: out of the game, compiles {compiles} (KELVAROQ_PRECOMPILE_ALL_CORES), the \
         runtime's background threads {runtime} (KELVAROQ_PRECOMPILE_DRIVER_BG_FREE)"
    );
}

static BUSY: AtomicUsize = AtomicUsize::new(0);

static STARTED: AtomicUsize = AtomicUsize::new(0);

const MAX_THREADS: usize = 32;

fn threads_for_free(free_mb: u64, kept_mb: u64) -> usize {
    (free_mb.saturating_sub(kept_mb) / MB_PER_THREAD).clamp(1, MAX_THREADS as u64) as usize
}

fn withholds_mark(missing: usize, own: usize) -> bool {
    missing > 0 && missing.saturating_mul(100) >= own
}

fn retry_threads(threads: usize, jobs: usize) -> usize {
    (threads / 2).max(1).min(jobs.max(1))
}

fn active_threads(limit: usize) -> usize {
    at_work_now(limit).allowed
}

fn at_work_now(started: usize) -> AtWork {
    let (memory, free) = memory_allowed(started);
    let cap = THREAD_CAP.load(Ordering::Relaxed);
    let card = super::guard::card_cap();
    let uncapped = logical().saturating_sub(1).clamp(1, MAX_THREADS).min(by_memory());
    let w = at_work_of(memory, floor_now(free, started, cap), free, started, cap).with_card(card, uncapped);
    let caps = crate::memory::commit::caps().map(|c| c.worker_bound(kept_now()));
    let w = under_commit(w, super::make::commit_bound(super::make::PREPARATION, caps));
    under_pressure(w, pressure::limit())
}

fn under_pressure(w: AtWork, limit: usize) -> AtWork {
    if limit < w.allowed {
        AtWork {
            allowed: limit,
            memory: limit,
            floor: w.floor.min(limit),
            bound: Bound::Memory,
            ..w
        }
    } else {
        w
    }
}

fn under_commit(w: AtWork, by_commit: Option<usize>) -> AtWork {
    match by_commit {
        Some(c) if c.max(1) < w.allowed => AtWork { allowed: c.max(1), bound: Bound::Memory, ..w },
        _ => w,
    }
}

fn commit_line(allowed: usize) -> String {
    match crate::memory::commit::caps() {
        Some(c) => {
            let (workers, mb) = c.worker_bound(kept_now());
            format!(
                "; commit margin {} MB, worker budget {mb} MB allows {workers} (one per {} MB, KELVAROQ_COMMIT_MARGIN_CAPS){}",
                c.room.margin_mb,
                crate::memory::commit::MB_PER_WORKER,
                if workers <= allowed {
                    ", bound memory"
                } else {
                    ""
                }
            )
        }
        None => String::new(),
    }
}

pub(super) fn busy_now() -> u64 {
    BUSY.load(Ordering::Relaxed) as u64
}

struct PassLeft {
    began: Instant,
    work: super::time_left::Work,
    seen: super::time_left::TimeLeft,
}

static PASS_LEFT: std::sync::Mutex<Option<PassLeft>> = std::sync::Mutex::new(None);

fn pass_begins(costs: impl Iterator<Item = u32>) {
    let mut work = super::time_left::Work::default();
    for cost in costs {
        work.add(cost);
    }
    *PASS_LEFT.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(PassLeft { began: Instant::now(), work, seen: super::time_left::TimeLeft::default() });
}

fn job_made(cost: u32, took: std::time::Duration) {
    if let Some(pass) = PASS_LEFT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        pass.work.remove(cost);
        pass.seen.made(cost, u64::try_from(took.as_millis()).unwrap_or(u64::MAX));
    }
}

fn memory_allowed(most: usize) -> (usize, u64) {
    use std::sync::Mutex;
    static NOW: Mutex<Option<(Instant, usize, u64)>> = Mutex::new(None);
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let (at, allowed, free) = *now.get_or_insert_with(|| {
        let (free, _) = at_start();
        (Instant::now(), memory_step(kept_now(), free, most, None), free)
    });
    if at.elapsed() < MEMORY_EVERY {
        return (allowed, free);
    }
    let free = free_mb();
    let next = memory_step(kept_now(), free, most, Some(allowed));
    if next != allowed {
        tracing::debug!(target: PRECOMPILE, threads = next, before = allowed, free_mb = free, "precompile: the memory free changed the threads at work");
    }
    *now = Some((Instant::now(), next, free));
    (next, free)
}

fn memory_step(kept_mb: u64, free_mb: u64, started: usize, before: Option<usize>) -> usize {
    match before {
        None => threads_for_free(free_mb, kept_mb).min(started).max(1),
        Some(allowed) => next_allowed(allowed, free_mb, kept_mb, MB_PER_THREAD, started),
    }
}

fn floor_switch(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn kept_now() -> u64 {
    kept_free(total_mb())
}

fn floor_now(free_mb: u64, started: usize, cap: usize) -> usize {
    floor_in_mode(free_mb, logical(), started, cap, maximum_all())
}

fn maximum_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| floor_switch(std::env::var("KELVAROQ_PRECOMPILE_MAX_ALL").ok().as_deref()))
}

fn floor_in_mode(free_mb: u64, logical: usize, started: usize, cap: usize, all: bool) -> usize {
    if all && cap == 0 && free_mb >= FLOOR_FREE_MB {
        return working(0, started).min(logical).max(1);
    }
    floor_of(free_mb, logical, started, cap)
}

const FLOOR_FREE_MB: u64 = 2048;

fn floor_of(free_mb: u64, logical: usize, started: usize, cap: usize) -> usize {
    if free_mb < FLOOR_FREE_MB {
        return 0;
    }
    (working(cap, started).min(logical) / 2).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Memory,
    Cap,
    Floor,
    Cores,
    CardCap,
}

impl Bound {
    pub fn name(self) -> &'static str {
        match self {
            Bound::Memory => "memory",
            Bound::Cap => "cap",
            Bound::Floor => "floor",
            Bound::Cores => "cores",
            Bound::CardCap => "card_cap",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtWork {
    pub busy: usize,
    pub allowed: usize,
    pub memory: usize,
    pub floor: usize,
    pub cap: usize,
    pub started: usize,
    pub free_mb: u64,
    pub bound: Bound,
    pub card_cap: usize,
    pub card_vendor: Option<&'static str>,
    pub card_arch: Option<&'static str>,
    pub card_cap_reason: Option<&'static str>,
}

impl AtWork {
    fn with_card(self, card: Option<super::guard::CardCap>, uncapped: usize) -> AtWork {
        let Some(card) = card else { return self };
        let bound = if self.bound == Bound::Cores && self.allowed == card.cap && uncapped > card.cap {
            Bound::CardCap
        } else {
            self.bound
        };
        AtWork {
            bound,
            card_cap: card.cap,
            card_vendor: Some(super::guard::CardCap::VENDOR),
            card_arch: Some(card.arch.name()),
            card_cap_reason: Some(card.reason()),
            ..self
        }
    }
}

fn at_work_of(memory: usize, floor: usize, free_mb: u64, started: usize, cap: usize) -> AtWork {
    let limit = working(cap, started);
    let gate = memory.max(floor);
    let bound = if gate < limit {
        if floor > memory { Bound::Floor } else { Bound::Memory }
    } else if cap != 0 && limit < working(0, started) {
        Bound::Cap
    } else {
        Bound::Cores
    };
    AtWork {
        busy: 0,
        allowed: limit.min(gate),
        memory,
        floor,
        cap,
        started,
        free_mb,
        bound,
        card_cap: 0,
        card_vendor: None,
        card_arch: None,
        card_cap_reason: None,
    }
}

fn logical() -> usize {
    crate::platform::processors::usable()
}

const SAY_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

fn say_due(since_last: std::time::Duration, ended: bool) -> bool {
    ended || since_last >= SAY_EVERY
}

fn at_work_line(w: &AtWork) -> String {
    let some = |n: usize| match n {
        0 => "none".to_owned(),
        n => n.to_string(),
    };
    let card = match w.card_cap {
        0 => String::new(),
        cap => format!(
            ", card cap {cap} ({} {}: {})",
            w.card_vendor.unwrap_or("?"),
            w.card_arch.unwrap_or("?"),
            w.card_cap_reason.unwrap_or("?")
        ),
    };
    format!(
        "precompile: threads at work: {} busy, {} allowed (memory {}, floor {}, launcher cap {}, started {}), free memory {} MB{card}, bound {}",
        w.busy,
        w.allowed,
        w.memory,
        some(w.floor),
        some(w.cap),
        w.started,
        w.free_mb,
        w.bound.name()
    )
}

fn say_at_work(busy: usize, started: usize) {
    let w = AtWork { busy, ..at_work_now(started) };
    tracing::info!(target: PRECOMPILE, "{}{}", at_work_line(&w), commit_line(w.allowed));
    if let Some(total) = super::make::emulated_mb() {
        tracing::info!(
            target: PRECOMPILE,
            "precompile: emulated memory: {} MB seen on a {total} MB PC ({} MB taken by the other programs, {} MB \
             private to the process), {} MB really free",
            w.free_mb,
            emulated_others_mb(),
            private_mb(),
            available_mb()
        );
    }
}

const MEMORY_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

fn next_allowed(allowed: usize, free_mb: u64, kept_mb: u64, per_thread_mb: u64, most: usize) -> usize {
    let most = most.max(1);
    if free_mb < kept_mb {
        allowed.saturating_sub(1).clamp(1, most)
    } else if free_mb >= kept_mb + per_thread_mb {
        (allowed + 1).clamp(1, most)
    } else {
        allowed.clamp(1, most)
    }
}

fn free_mb() -> u64 {
    let emulated = super::make::emulated_mb();
    let private = if emulated.is_some() { private_mb() } else { 0 };
    seen_free(available_mb(), emulated, emulated_others_mb(), private)
}

fn available_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 { m.ullAvailPhys >> 20 } else { u64::MAX >> 20 }
}

fn total_mb() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| super::make::emulated_mb().unwrap_or_else(super::make::total_mb))
}

fn private_mb() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) };
    (c.PrivateUsage >> 20) as u64
}

fn emulated_others_mb() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| others_of(std::env::var("KELVAROQ_RAM_EMULATE_OTHERS_MB").ok().as_deref()))
}

fn others_of(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(super::make::EMULATED_OTHERS_MB)
}

fn seen_free(real: u64, emulated: Option<u64>, others: u64, private_mb: u64) -> u64 {
    match emulated {
        None => real,
        Some(total) => real.min(total.saturating_sub(others).saturating_sub(private_mb)),
    }
}

fn working(cap: usize, limit: usize) -> usize {
    super::guard::workers_for_card(match cap {
        0 => limit,
        cap => cap.min(limit),
    })
}
use sources::Token;

use kelvaroq_core::store::file_stamp;

pub(super) fn context() -> Option<&'static str> {
    static ID: OnceLock<Option<String>> = OnceLock::new();
    ID.get_or_init(|| {
        let mut h = blake3::Hasher::new();
        h.update(crate::host::adapter_identity()?.as_bytes());
        h.update(blobs::entries()?.file_name()?.as_encoded_bytes());
        crate::submission::descriptor::host::probe_view_limit();
        let translator = super::translator::chosen();
        h.update(&translator.view_heap_limit().to_le_bytes());
        h.update(&translator.view_title_limit().to_le_bytes());
        for name in translator.switches() {
            h.update(name.as_bytes());
            if let Some(value) = std::env::var_os(name) {
                h.update(value.as_encoded_bytes());
            }
            h.update(&[0]);
        }
        h.update(super::shader_cache::build());
        super::translator::terrain::feed_context(&mut h);
        super::translator::temporal::feed_context(&mut h);
        super::amd::feed_context(&mut h, translator);
        super::translator::shadow_tiles::feed_context(&mut h);
        super::shader_replace::wave64::feed_context(&mut h);
        h.update(&super::code_digest::PIPELINE_HOST);
        if super::sampler_order::on() {
            h.update(b"static sampler table ");
            h.update(super::sampler_table::version().as_bytes());
            h.update(&super::code_digest::SAMPLER_TABLE);
            h.update(&super::code_digest::SAMPLER_ORDER);
        }
        hash_replacements(&mut h, &super::shader_replace::folder().ok()?)?;
        Some(h.finalize().to_hex()[..32].to_owned())
    })
    .as_deref()
}

fn hash_replacements(h: &mut blake3::Hasher, dir: &Path) -> Option<()> {
    hash_replacements_with(h, dir, |dir, paths| {
        super::shader_replace::select_forms(dir, paths);
    })
}

pub(super) fn hash_replacements_with(
    h: &mut blake3::Hasher,
    dir: &Path,
    select: impl Fn(&Path, &mut Vec<PathBuf>),
) -> Option<()> {
    let mut paths = Vec::new();
    for entry in dir.read_dir().ok()? {
        let path = entry.ok()?.path();
        if path.metadata().ok()?.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    if std::env::var("KELVAROQ_PREP_VARIANT_RECEIPTS").as_deref() != Ok("0") {
        select(dir, &mut paths);
        h.update(b"effective replacements v1\0");
        h.update(&[u8::from(kelvaroq_shader::shadow_atlas::enabled())]);
        h.update(&[u8::from(super::shader_replace::wide_tiles())]);
    }
    for path in paths {
        h.update(path.file_name()?.as_encoded_bytes());
        h.update(blake3::hash(&std::fs::read(path).ok()?).as_bytes());
    }
    Some(())
}

fn directory() -> Result<&'static Path> {
    blobs::dir()
        .map(PathBuf::as_path)
        .context("pipeline cache is not configured")
}

struct Entry {
    blob: String,
    path: PathBuf,
    stamp: Option<String>,
    ready: OnceLock<bool>,
}

impl Entry {
    fn verified(&self) -> bool {
        self.blob == NO_BLOB || (self.stamp.is_some() && file_stamp(&self.path) == self.stamp)
    }

    fn ready(&self) -> bool {
        if self.blob == NO_BLOB {
            return false;
        }
        *self.ready.get_or_init(|| match self.stamp {
            Some(_) => self.verified(),
            None => blobs::on_disk_at(&self.blob, &self.path),
        })
    }
}

const NO_BLOB: &str = "no-blob";

fn is_name(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|c| c.is_ascii_hexdigit())
}

fn parse(text: &str, host: &str, entries: &Path) -> HashMap<String, Entry> {
    let mut keys = HashMap::new();
    for line in text.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(key), Some(context), Some(blob)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        if key.len() != 32 || context != host || !(is_name(blob) || blob == NO_BLOB) {
            continue;
        }
        let entry = Entry {
            blob: blob.to_owned(),
            path: blobs::path_of(entries, blob),
            stamp: fields.next().map(str::to_owned),
            ready: OnceLock::new(),
        };
        keys.insert(key.to_owned(), entry);
    }
    keys
}

fn keys() -> &'static HashMap<String, Entry> {
    static KNOWN: OnceLock<HashMap<String, Entry>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let (Some(host), Some(entries)) = (context(), blobs::entries()) else {
            return HashMap::new();
        };
        let path = make::warm_skip::path();
        let text = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
        if let (Some(path), Some(text)) = (&path, &text)
            && kelvaroq_core::bounded::on()
        {
            held_to_context(path, text, host);
        }
        parse(text.as_deref().unwrap_or_default(), host, &entries)
    })
}

fn held_to_context(path: &Path, text: &str, host: &str) {
    match compact::at_start(path, text, host) {
        Ok(compact::Compacted::Kept) => {}
        Ok(compact::Compacted::Rewritten { from, to }) => tracing::info!(
            from_bytes = from,
            to_bytes = to,
            "pipelines: warm-keys.txt held to the lines of this context and the previous one; those of older \
             drivers, translations and versions dropped (KELVAROQ_STORE_CLEAN, =0 off)"
        ),
        Err(error) => tracing::info!(
            %error,
            "pipelines: warm-keys.txt left as it was (another process has it open, or it could not be rewritten)"
        ),
    }
}

pub(super) fn warm(key: &str) -> bool {
    keys().get(key).is_some_and(Entry::ready)
}

pub(super) fn noted(key: &str, blob: &str) -> bool {
    keys().get(key).is_some_and(|e| e.blob == blob && e.ready())
}

fn verified(key: &str) -> bool {
    keys().get(key).is_some_and(Entry::verified)
}

const COMPLETE: &str = "precompile-complete.txt";

pub fn scope_essential() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_PRECOMPILE_SCOPE").is_ok_and(|v| v.trim() == "essential"))
}

pub const MANIFEST_VAR: &str = "KELVAROQ_PIPELINE_MANIFEST";

pub fn manifest_path(named: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = named {
        return Some(path.to_owned());
    }
    if let Some(path) = std::env::var_os(MANIFEST_VAR).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    sources::packaged(exe.parent()?, console().name()).into_iter().find(|p| p.is_file())
}

fn console() -> manifest::Console {
    match crate::device::console::current() {
        crate::device::console::Console::SeriesX => manifest::Console::SeriesX,
        crate::device::console::Console::SeriesS => manifest::Console::SeriesS,
    }
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..32].to_owned()
}

pub struct ManifestFile {
    pub path: PathBuf,
    pub digest: String,
    pub manifest: std::result::Result<Manifest, String>,
}

impl ManifestFile {
    pub fn open(path: &Path) -> io::Result<ManifestFile> {
        let bytes = std::fs::read(path)?;
        Ok(ManifestFile {
            path: path.to_owned(),
            digest: digest(&bytes),
            manifest: manifest::from_bytes(&bytes).map(|(m, _)| m).map_err(|e| format!("{e:#}")),
        })
    }
}

#[derive(Clone, Copy)]
pub enum Taken<'a> {
    None,
    Used {
        manifest: &'a Manifest,
        digest: &'a str,
    },
    Refused {
        digest: &'a str,
    },
}

pub(super) fn complete() -> bool {
    let Some(dir) = blobs::dir() else {
        return false;
    };
    let Ok(saved) = std::fs::read_to_string(dir.join(COMPLETE)) else {
        return false;
    };
    if !make::warm_skip::present()
        || !blobs::entries().is_some_and(|p| p.is_dir())
    {
        return false;
    }
    let source = borrowed_list(dir).unwrap_or_else(|| dir.to_owned());
    let shipped = manifest_path(None).and_then(|p| std::fs::read(p).ok()).map(|bytes| digest(&bytes));
    context()
        .zip(created::list_stamp(&source))
        .is_some_and(|(host, stamp)| sources::completes(&saved, host, &stamp, shipped.as_deref()))
}

pub(super) fn borrowed_list(dir: &Path) -> Option<PathBuf> {
    let has_records =
        |d: &Path| std::fs::metadata(d.join(created::FILE)).is_ok_and(|m| m.len() > created::TAG.len() as u64);
    if has_records(dir) || blobs::shared().is_none() {
        return None;
    }
    kelvaroq_core::store::other_console(dir).filter(|other| has_records(other))
}

struct Job {
    record: usize,
    key: String,
    quad: bool,
    cost: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Essential {
    pub total: usize,
    pub made: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    Container,
    Translation,
    Unsupported,
    Refused,
    Receipt,
    Removed,
}

const CAUSES: [Cause; 6] = [
    Cause::Container,
    Cause::Translation,
    Cause::Unsupported,
    Cause::Refused,
    Cause::Receipt,
    Cause::Removed,
];

impl Cause {
    fn label(self) -> &'static str {
        match self {
            Cause::Container => "shader container missing from created-shaders.bin",
            Cause::Translation => "translation failed",
            Cause::Unsupported => "not made by the engine",
            Cause::Refused => "host refused the pipeline",
            Cause::Receipt => "no receipt, blob not written or not stored",
            Cause::Removed => "not tried after the host device's removal",
        }
    }
}

struct Failure {
    cause: Cause,
    detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    Blob,
    NoBlob,
}

fn built(build: Option<Result<Left, String>>, refused: impl FnOnce() -> Failure) -> Result<Left, Failure> {
    match build {
        Some(Ok(left)) => Ok(left),
        Some(Err(why)) => Err(Failure { cause: Cause::Receipt, detail: why }),
        None => Err(refused()),
    }
}

const SAID: usize = 10;

pub struct Built {
    pub done: usize,
    pub failed: usize,
    total: usize,
    threads: usize,
    causes: [usize; CAUSES.len()],
    no_blob: usize,
    retried: usize,
    retry_threads: usize,
    recovered: usize,
    seconds: f64,
    removed: Option<String>,
    left: [usize; CAUSES.len()],
}

impl Built {
    fn new(total: usize, threads: usize) -> Built {
        Built {
            done: 0,
            failed: 0,
            total,
            threads,
            causes: [0; CAUSES.len()],
            no_blob: 0,
            retried: 0,
            retry_threads: 0,
            recovered: 0,
            seconds: 0.0,
            removed: None,
            left: [0; CAUSES.len()],
        }
    }

    fn tried(&mut self, outcome: Result<Kept, Failure>) -> Result<(), Failure> {
        if outcome? == Kept::NoBlob {
            self.no_blob += 1;
        }
        self.done += 1;
        Ok(())
    }

    pub fn removed(&self) -> Option<&str> {
        self.removed.as_deref()
    }

    pub fn waiting_for_containers(&self) -> usize {
        self.causes[0]
    }

    pub fn left(&self) -> usize {
        self.left.iter().sum()
    }

    pub fn give_up(&mut self) {
        for (n, left) in self.left.iter_mut().enumerate() {
            self.causes[n] += *left;
            self.done += *left;
            self.failed += *left;
            *left = 0;
        }
    }
}

impl std::fmt::Display for Built {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} jobs, {} made, {} failed ({}); made with no blob: {} (a static sampler outside the table); {} retried on {} threads, {} recovered; {} threads, {:.1} s",
            self.total,
            self.done - self.failed,
            self.failed,
            by_cause(&self.causes),
            self.no_blob,
            self.retried,
            self.retry_threads,
            self.recovered,
            self.threads,
            self.seconds
        )?;
        if let Some(removed) = &self.removed {
            write!(f, "; host device removed: {removed}")?;
        }
        if self.left() > 0 {
            write!(f, "; {} left to a new device ({})", self.left(), by_cause(&self.left))?;
        }
        Ok(())
    }
}

fn removed() -> Option<windows::core::Error> {
    crate::host::host().and_then(|h| unsafe { h.device.GetDeviceRemovedReason() }.err())
}

fn described(e: &windows::core::Error) -> String {
    format!("HRESULT {:#010x} {}", e.code().0 as u32, e.message())
}

fn refusal(reason: Option<super::host::Refusal>) -> Failure {
    use super::host::Refusal;
    let (cause, detail) = match reason {
        Some(Refusal::NoDevice) => (Cause::Refused, "no host device".to_owned()),
        Some(Refusal::Translation { stage, hash, form, error }) => (
            Cause::Translation,
            format!("{stage} {hash} ({form}): {}", error.as_deref().unwrap_or("its error was not kept")),
        ),
        Some(Refusal::Unsupported(reason)) => (Cause::Unsupported, reason.to_owned()),
        Some(Refusal::Host { what, error, debug }) => (
            Cause::Refused,
            format!(
                "{what}: {}; debug layer: {}",
                described(&error),
                debug.as_deref().unwrap_or("no message (KELVAROQ_D3D12_DEBUG=1 for its messages)")
            ),
        ),
        None => (Cause::Unsupported, "no reason given".to_owned()),
    };
    Failure { cause, detail }
}

fn say(said: &mut [usize; CAUSES.len()], job: &Job, failure: &Failure, attempt: &str) {
    let n = &mut said[failure.cause as usize];
    *n += 1;
    if *n <= SAID {
        tracing::warn!(
            target: PRECOMPILE,
            key = %job.key,
            quad = job.quad,
            "precompile: not made ({attempt}): {}: {}",
            failure.cause.label(),
            failure.detail
        );
    }
}

fn by_cause(causes: &[usize; CAUSES.len()]) -> String {
    CAUSES
        .iter()
        .zip(causes)
        .map(|(cause, n)| format!("{}: {n}", cause.label()))
        .collect::<Vec<_>>()
        .join("; ")
}

const MB_PER_THREAD: u64 = 512;

const MB_KEPT_FREE: u64 = 4096;

const MB_KEPT_FREE_SMALL: u64 = 3072;

fn kept_free(total_mb: u64) -> u64 {
    if total_mb > 0 && total_mb <= super::make::SMALL_PC_MB { MB_KEPT_FREE_SMALL } else { MB_KEPT_FREE }
}

fn thread_limit() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let logical = logical();
        let by_cores = logical.saturating_sub(1).clamp(1, MAX_THREADS);
        let by_memory = by_memory();
        let by_card = limit_of(logical, usize::MAX);
        let n = pressure::workers(by_card);
        let bound = if n < by_card {
            "the physical memory size"
        } else if n < by_cores.min(by_memory) {
            "the card (at most eight on an AMD card)"
        } else if by_memory < by_cores {
            "the memory free"
        } else {
            "the logical processors"
        };
        tracing::info!(
            target: PRECOMPILE,
            threads = n,
            logical,
            by_cores,
            by_memory,
            "precompile: at most {n} threads make pipelines, bound by {bound}; the memory free gates them while they \
             work, {by_memory} at first (the launcher's count, if any, works under it)"
        );
        n
    })
}

fn limit_of(logical: usize, by_memory: usize) -> usize {
    super::guard::workers_for_card(logical.saturating_sub(1).clamp(1, MAX_THREADS).min(by_memory))
}

const CAP_POLL: std::time::Duration = std::time::Duration::from_millis(100);

fn by_memory() -> usize {
    at_start().1
}

fn at_start() -> (u64, usize) {
    static N: OnceLock<(u64, usize)> = OnceLock::new();
    *N.get_or_init(|| {
        let (total, free) = (total_mb(), free_mb());
        let kept = kept_now();
        let n = threads_for_free(free, kept);
        if super::make::emulated_mb().is_some() {
            tracing::info!(
                target: PRECOMPILE,
                total_mb = total,
                others_mb = emulated_others_mb(),
                "precompile: a PC of {total} MB emulated (KELVAROQ_RAM_EMULATE_MB): the memory free seen is the least of \
                 the real one and {total} MB less the other programs' {} MB (KELVAROQ_RAM_EMULATE_OTHERS_MB) less the \
                 process's private memory",
                emulated_others_mb()
            );
        }
        tracing::info!(
            target: PRECOMPILE,
            free_mb = free,
            total_mb = total,
            threads = n,
            "precompile: the memory free allows this many threads ({MB_PER_THREAD} MB each, {kept} MB kept free)"
        );
        (free, n)
    })
}

fn say_floor(started: usize) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let cap = THREAD_CAP.load(Ordering::Relaxed);
        let kept = kept_now();
        let all = maximum_all();
        let floor = floor_in_mode(FLOOR_FREE_MB, logical(), started, cap, all);
        tracing::info!(
            target: PRECOMPILE,
            floor,
            cap,
            started,
            logical = logical(),
            maximum_all = all,
            "precompile: thread floor {floor} while {FLOOR_FREE_MB} MB or more are free (Maximum, no launcher's \
             count: every thread started, KELVAROQ_PRECOMPILE_MAX_ALL=0 for half; with a count: half of it), kept \
             free {kept} MB"
        );
    });
}

fn key_and_targets(item: &created::Listed) -> (String, Option<String>) {
    let graphics = item.graphics();
    let key = make::key_of(item.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), graphics.as_deref());
    (key, graphics.map(|g| g.target_set()))
}

fn estimated_cost(item: &created::Listed, containers: &created::Containers) -> u32 {
    estimated_cost_of(
        item.shaders
            .iter()
            .map(|(stage, hash)| (*stage, containers.get(hash).map(|b| b.len()))),
    )
}

fn estimated_cost_of<'a>(shaders: impl IntoIterator<Item = (&'a str, Option<usize>)>) -> u32 {
    let mut bytes = 0u64;
    for (stage, len) in shaders {
        let Some(len) = len else { return 0 };
        let weight = match stage {
            "compute" => 8,
            "mesh" | "amplification" => 4,
            _ => 1,
        };
        bytes = bytes.saturating_add((len as u64).saturating_mul(weight));
    }
    u32::try_from(bytes / 1024).unwrap_or(u32::MAX)
}

pub struct Plan {
    list: Vec<created::Listed>,
    jobs: Vec<Job>,
    stamp: Option<String>,
    own: usize,
    manifest: Option<(String, bool)>,
    containers: OnceLock<created::Containers>,
    source: PathBuf,
    essential: Option<Essential>,
}

impl Plan {
    pub fn load(taken: Taken<'_>) -> Result<Self> {
        let dir = directory()?;
        let source = borrowed_list(dir).unwrap_or_else(|| dir.to_owned());
        let stamp = created::list_stamp(&source);
        let mut list = created::offline_list(&source)?;
        if source != dir {
            tracing::info!(
                target: PRECOMPILE,
                records = list.len(),
                "precompile: this console has no list of the title's creations yet: the other console's is taken, {}",
                source.display()
            );
        }
        let own = list.len();
        let mut read: Vec<(String, Option<String>)> = list.iter().map(key_and_targets).collect();
        let mut quads = created::read_quads(&source)?;
        if make::slow::precompile_quads() {
            let slow = make::slow::quad_bases_in(dir);
            let added = slow.iter().filter(|base| !quads.contains(*base)).count();
            if !slow.is_empty() {
                tracing::info!(
                    target: PRECOMPILE,
                    noted = slow.len(),
                    added,
                    "precompile: the bases whose quad mask variant a run noted slow join the quad mask keys \
                     (KELVAROQ_PRECOMPILE_SLOW_QUADS, =0 off)"
                );
            }
            quads.extend(slow);
        }
        let known = match taken {
            Taken::Used { manifest, .. } => Some(manifest::play::Known::of(manifest, manifest::play::family())),
            _ => None,
        };
        if let Some(known) = &known {
            quads.extend(known.quads.iter().cloned());
        }
        if let Taken::Used { manifest, .. } = taken {
            let records = manifest.listed();
            let theirs: Vec<(String, Option<String>)> = records.iter().map(key_and_targets).collect();
            let added = sources::new_by_key(
                read.iter().map(|(key, _)| key.as_str()),
                theirs.iter().map(|(key, _)| key.as_str()),
            );
            let mut records: Vec<Option<created::Listed>> = records.into_iter().map(Some).collect();
            for i in added {
                list.extend(records[i].take());
                read.push(theirs[i].clone());
            }
            quads.extend(manifest.quad_keys());
        }
        let targets: HashSet<&String> =
            read.iter().filter(|(key, _)| quads.contains(key)).filter_map(|(_, targets)| targets.as_ref()).collect();
        let mut jobs = Vec::new();
        let mut seen = HashSet::new();
        let mut done = Vec::new();
        for (record, (key, set)) in read.iter().enumerate() {
            let quad = quads.contains(key) && set.as_ref().is_some_and(|s| targets.contains(s));
            for (key, quad) in std::iter::once((key.clone(), false))
                .chain(quad.then(|| (make::quad_key(key), true)))
            {
                if seen.insert(key.clone()) {
                    if verified(&key) {
                        done.push(Job { record, key, quad, cost: 0 });
                    } else {
                        jobs.push(Job { record, key, quad, cost: 0 });
                    }
                }
            }
        }
        let order = manifest::play::Order::new(dir, known.as_ref(), &quads);
        let essential = scope_essential().then(|| {
            let held_ms = make::undispatched_hold_ms();
            let keeps = |job: &Job| {
                let base = job.quad.then(|| read[job.record].0.as_str());
                match order.of(&job.key, base).0 {
                    manifest::play::Class::Slow | manifest::play::Class::Drawn => true,
                    _ => {
                        held_ms > 0
                            && !job.quad
                            && u64::from(order.cost(&job.key)) >= held_ms
                            && list[job.record].shaders.iter().any(|(stage, _)| *stage == "compute")
                    }
                }
            };
            jobs.retain(|job| keeps(job));
            let made = done.iter().filter(|job| keeps(job)).count();
            let e = Essential { total: jobs.len() + made, made };
            tracing::info!(
                target: PRECOMPILE,
                pipelines = e.total,
                made_already = e.made,
                to_make = jobs.len(),
                undispatched_hold_ms = held_ms,
                "precompile: the essential scope (KELVAROQ_PRECOMPILE_SCOPE=essential): the start's set (drawn, \
                 dispatched, quad mask keys and their variants) and the never dispatched compute pipelines the menu's \
                 hold waits for; the rest is the complete scope's"
            );
            e
        });
        let (estimates, containers) = if !jobs.is_empty() && make::slow::on() {
            let saved = created::containers();
            let estimates = list.iter().map(|item| estimated_cost(item, &saved)).collect::<Vec<_>>();
            (estimates, OnceLock::from(saved))
        } else {
            (vec![0; list.len()], OnceLock::new())
        };
        let mut classes = [0usize; 4];
        for job in &mut jobs {
            job.cost = order.cost(&job.key);
        }
        jobs.sort_by_cached_key(|job| {
            let base = job.quad.then(|| read[job.record].0.as_str());
            (order.queue(&job.key, base, estimates[job.record]), job.record, job.quad)
        });
        for job in &jobs {
            let base = job.quad.then(|| read[job.record].0.as_str());
            classes[order.queue(&job.key, base, estimates[job.record]).0 as usize] += 1;
        }
        if !jobs.is_empty() {
            if make::slow::on() {
                tracing::info!(
                    target: PRECOMPILE,
                    first = classes[0],
                    estimated = jobs.iter().filter(|job| job.cost == 0 && estimates[job.record] > 0).count(),
                    drawn = classes[1],
                    rest = classes[3],
                    manifest_drawn = known.as_ref().map_or(0, |k| k.drawn.len()),
                    "precompile: the jobs' order: measured costs the longest first, then shader size and stage \
                     estimates; the start's set next, then the rest"
                );
            } else {
                tracing::info!(
                    target: PRECOMPILE,
                    slow = classes[0],
                    drawn = classes[1],
                    costed = classes[2],
                    rest = classes[3],
                    manifest_drawn = known.as_ref().map_or(0, |k| k.drawn.len()),
                    "precompile: the jobs' order: the start's set (drawn, dispatched, quad mask keys) first, its slow \
                     ones the longest first, then the rest of it in the order of the first draws; then the others with \
                     a cost known, the longest first; then the rest"
                );
            }
        }
        if !jobs.is_empty() {
            match std::fs::remove_file(dir.join(COMPLETE)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let manifest = match taken {
            Taken::None => None,
            Taken::Used { digest, .. } => Some((digest.to_owned(), true)),
            Taken::Refused { digest } => Some((digest.to_owned(), false)),
        };
        Ok(Self { list, jobs, stamp, own, manifest, containers, source, essential })
    }

    pub fn essential(&self) -> Option<Essential> {
        self.essential
    }

    pub fn outstanding(&self) -> usize {
        self.jobs.len()
    }

    pub fn added(&self) -> usize {
        self.list.len() - self.own
    }

    fn containers(&self) -> &created::Containers {
        self.containers.get_or_init(created::containers)
    }

    pub fn buildable(&self) -> usize {
        let containers = self.containers();
        self.jobs
            .iter()
            .filter(|job| self.list[job.record].shaders.iter().all(|(_, hash)| containers.contains_key(hash)))
            .count()
    }

    fn own_without_containers(&self) -> usize {
        if self.jobs.iter().all(|job| job.record >= self.own) {
            return 0;
        }
        let containers = self.containers();
        let records: HashSet<usize> = self
            .jobs
            .iter()
            .filter(|job| job.record < self.own)
            .filter(|job| !self.list[job.record].shaders.iter().all(|(_, hash)| containers.contains_key(hash)))
            .map(|job| job.record)
            .collect();
        records.len()
    }

    pub fn manifest_counts(&self, m: &Manifest) -> Counts {
        let containers = self.containers();
        let present: Vec<bool> =
            m.shaders.iter().map(|&(_, hash)| containers.contains_key(&format!("{hash:016x}"))).collect();
        sources::count(m.records.iter().map(|r| r.shaders.as_slice()), &present)
    }

    fn token(&self) -> Token<'_> {
        match &self.manifest {
            None => Token::None,
            Some((digest, true)) => Token::Used(digest),
            Some((digest, false)) => Token::Refused(digest),
        }
    }

    pub fn threads(&self) -> usize {
        self.jobs.len().min(thread_limit())
    }

    pub fn active_threads(&self) -> usize {
        active_threads(self.threads())
    }

    pub fn at_work(&self) -> AtWork {
        let started = match STARTED.load(Ordering::Relaxed) {
            0 => self.threads(),
            n => n,
        };
        AtWork { busy: BUSY.load(Ordering::Relaxed), ..at_work_now(started) }
    }

    pub fn time_left(&self) -> Option<std::time::Duration> {
        let workers = self.at_work().allowed;
        if workers == 0 {
            return None;
        }
        let pass = PASS_LEFT.lock().unwrap_or_else(|e| e.into_inner());
        pass.as_ref().and_then(|p| p.seen.left(p.began.elapsed().as_secs_f64(), p.work, workers))
    }

    fn attempt(
        &self,
        job: &Job,
        containers: &created::Containers,
        resolution: &mut created::Resolution,
    ) -> Result<Left, Failure> {
        let item = &self.list[job.record];
        let Some(shaders) = item.shaders(containers, resolution) else {
            let missing: Vec<String> = item
                .shaders
                .iter()
                .filter(|(_, hash)| !containers.contains_key(hash))
                .map(|(stage, hash)| format!("{stage} {hash}"))
                .collect();
            return Err(Failure { cause: Cause::Container, detail: format!("missing {}", missing.join(", ")) });
        };
        let mut reason = None;
        let made = || {
            let began = make::slow::began();
            let result = HostPipeline::with_replacements(&shaders, item.graphics().as_deref(), job.quad);
            let made = result.is_ok();
            reason = result.err().flatten();
            let base = job.quad.then(|| item.key());
            make::slow::after(
                began,
                "the precompile",
                &job.key,
                base.as_deref(),
                item.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())),
                made,
                false,
            );
            made
        };
        built(blobs::offline(made), || refusal(reason))
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        which: &[usize],
        threads: usize,
        name: &str,
        stop: &AtomicBool,
        gone: &AtomicBool,
        containers: &created::Containers,
        mut each: impl FnMut(usize, Result<Left, Failure>) -> Result<()>,
    ) -> Result<()> {
        let jobs = std::sync::Mutex::new(
            which
                .iter()
                .copied()
                .collect::<std::collections::VecDeque<_>>(),
        );
        let paused = AtomicBool::new(false);
        let busy: &AtomicUsize = &BUSY;
        STARTED.store(threads, Ordering::Relaxed);
        pass_begins(which.iter().map(|&i| self.jobs[i].cost));
        let mut workers = vec![created::Resolution::default(); threads];
        let walk = Instant::now();
        let passed = std::thread::scope(|scope| -> Result<()> {
            let (send, results) = std::sync::mpsc::sync_channel(threads);
            for (n, resolution) in workers.iter_mut().enumerate() {
                let (send, jobs, paused) = (send.clone(), &jobs, &paused);
                std::thread::Builder::new()
                    .name(format!("{name}-{n}"))
                    .spawn_scoped(scope, move || {
                        while !stop.load(Ordering::Acquire)
                            && !gone.load(Ordering::Acquire)
                            && !paused.load(Ordering::Acquire)
                        {
                            let allowed = active_threads(threads);
                            let mut queue = jobs.lock().unwrap_or_else(|e| e.into_inner());
                            if queue.is_empty() {
                                break;
                            }
                            let taken = if !pressure::on() && n >= allowed {
                                Err(pressure::Blocked::Full)
                            } else {
                                pressure::take(allowed, || queue.pop_front())
                            };
                            drop(queue);
                            let Ok(Some((i, permit))) = taken else {
                                if pressure::expired() && busy.load(Ordering::Acquire) == 0 {
                                    paused.store(true, Ordering::Release);
                                    break;
                                }
                                std::thread::sleep(CAP_POLL);
                                continue;
                            };
                            busy.fetch_add(1, Ordering::Relaxed);
                            let began = Instant::now();
                            let outcome = self.attempt(&self.jobs[i], containers, resolution);
                            let took = began.elapsed();
                            busy.fetch_sub(1, Ordering::Release);
                            drop(permit);
                            if pressure::take_deferred() {
                                jobs.lock().unwrap_or_else(|e| e.into_inner()).push_front(i);
                                std::thread::sleep(CAP_POLL);
                                continue;
                            }
                            if matches!(&outcome, Err(f) if matches!(f.cause, Cause::Refused | Cause::Receipt))
                                && let Some(e) = removed()
                                && !gone.swap(true, Ordering::AcqRel)
                            {
                                super::guard::journal_freeze(super::blobs::last_name().as_deref());
                                tracing::warn!(
                                    target: PRECOMPILE,
                                    "precompile: the host device was removed ({}): no job is started after it",
                                    described(&e)
                                );
                            }
                            if send.send((i, outcome, took)).is_err() {
                                break;
                            }
                        }
                    })?;
            }
            drop(send);
            let mut said = Instant::now();
            loop {
                use std::sync::mpsc::RecvTimeoutError;
                match results.recv_timeout(SAY_EVERY.saturating_sub(said.elapsed())) {
                    Ok((i, outcome, took)) => {
                        job_made(self.jobs[i].cost, took);
                        each(i, outcome)?
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if say_due(said.elapsed(), false) {
                    say_at_work(busy.load(Ordering::Relaxed), threads);
                    said = Instant::now();
                }
            }
            ensure!(
                !paused.load(Ordering::Acquire)
                    || stop.load(Ordering::Acquire)
                    || gone.load(Ordering::Acquire),
                "precompile deferred: insufficient commit headroom, completed entries retained"
            );
            if say_due(said.elapsed(), true) {
                say_at_work(busy.load(Ordering::Relaxed), threads);
            }
            Ok(())
        });
        STARTED.store(0, Ordering::Relaxed);
        let walked = walk.elapsed();
        let mut total = created::Resolution::default();
        for worker in workers {
            total.merge(worker);
        }
        total.report(name, walked);
        passed
    }

    pub fn build(
        &self,
        stop: &AtomicBool,
        mut progress: impl FnMut(usize, usize) -> io::Result<()>,
    ) -> Result<Built> {
        super::guard::settle_last_end();
        super::guard::journal_start();
        struct Journal;
        impl Drop for Journal {
            fn drop(&mut self) {
                super::guard::journal_stop();
            }
        }
        let _journal = Journal;
        let total = self.jobs.len();
        let began = Instant::now();
        let mut built = Built::new(total, self.threads());
        if total == 0 {
            return Ok(built);
        }
        let host = context().context("cannot identify the pipeline cache host")?;
        let dir = blobs::entries().context("missing blob directory")?;
        let mut journal = OpenOptions::new()
            .create(true)
            .append(true)
            .open(make::warm_skip::path().context("missing warm key journal")?)?;
        let containers = self.containers();
        tracing::info!(
            target: PRECOMPILE,
            jobs = total,
            threads = built.threads,
            working_now = self.active_threads(),
            context = host,
            listed = self.list.len(),
            stored_shaders = containers.len(),
            "precompile: making the pipelines with no blob verified for this host and translation"
        );
        say_floor(built.threads);
        let mut journaled = |job: &Job, left: Left| -> Result<Result<Kept, Failure>> {
            let blob = match left {
                Left::Entry(blob) => blob,
                Left::NoBlob => {
                    journal.write_all(format!("{} {host} {NO_BLOB}\n", job.key).as_bytes())?;
                    return Ok(Ok(Kept::NoBlob));
                }
            };
            let Some(stamp) = file_stamp(&blobs::path_of(&dir, &blob)) else {
                return Ok(Err(Failure {
                    cause: Cause::Receipt,
                    detail: format!("its entry {blob} is not on disk after its receipt"),
                }));
            };
            journal.write_all(format!("{} {host} {blob} {stamp}\n", job.key).as_bytes())?;
            Ok(Ok(Kept::Blob))
        };
        let gone = AtomicBool::new(false);

        let settle = |built: &mut Built, cause: Cause| {
            built.causes[cause as usize] += 1;
            built.done += 1;
            built.failed += 1;
        };

        let mut tried = vec![false; total];
        let mut again: Vec<(usize, Cause)> = Vec::new();
        let mut first = [0usize; CAUSES.len()];
        let mut said = [0usize; CAUSES.len()];
        let all: Vec<usize> = (0..total).collect();
        let threads = built.threads;
        self.pass(&all, threads, "precompile", stop, &gone, containers, |i, outcome| {
            tried[i] = true;
            let job = &self.jobs[i];
            let outcome = match outcome {
                Ok(left) => journaled(job, left)?,
                Err(failure) => Err(failure),
            };
            match built.tried(outcome) {
                Ok(()) => {}
                Err(failure) => {
                    say(&mut said, job, &failure, "first try");
                    first[failure.cause as usize] += 1;
                    again.push((i, failure.cause));
                }
            }
            progress(built.done, built.failed - built.waiting_for_containers())?;
            Ok(())
        })?;
        let untried = tried.iter().filter(|&&t| !t).count();
        tracing::info!(
            target: PRECOMPILE,
            "precompile: first try on {} threads: {} made, {} failed ({}), {} not tried",
            built.threads,
            built.done,
            again.len(),
            by_cause(&first),
            untried
        );
        if stop.load(Ordering::Acquire) {
            built.seconds = began.elapsed().as_secs_f64();
            return Ok(built);
        }

        if gone.load(Ordering::Acquire) {
            for &(_, cause) in &again {
                built.left[cause as usize] += 1;
            }
            built.left[Cause::Removed as usize] += untried;
        } else if !again.is_empty() {
            built.retried = again.len();
            built.retry_threads = retry_threads(built.threads, again.len());
            tracing::info!(
                target: PRECOMPILE,
                jobs = again.len(),
                threads = built.retry_threads,
                "precompile: the jobs that failed are tried again, on half as many threads"
            );
            let which: Vec<usize> = again.iter().map(|&(i, _)| i).collect();
            let mut tried = vec![false; total];
            let mut said = [0usize; CAUSES.len()];
            self.pass(&which, built.retry_threads, "precompile-retry", stop, &gone, containers, |i, outcome| {
                tried[i] = true;
                let job = &self.jobs[i];
                let outcome = match outcome {
                    Ok(left) => journaled(job, left)?,
                    Err(failure) => Err(failure),
                };
                match built.tried(outcome) {
                    Ok(()) => built.recovered += 1,
                    Err(failure) => {
                        say(&mut said, job, &failure, "second try");
                        settle(&mut built, failure.cause);
                    }
                }
                progress(built.done, built.failed - built.waiting_for_containers())?;
                Ok(())
            })?;
            if stop.load(Ordering::Acquire) {
                built.seconds = began.elapsed().as_secs_f64();
                return Ok(built);
            }
            let untried = which.iter().filter(|&&i| !tried[i]).count();
            tracing::info!(
                target: PRECOMPILE,
                "precompile: second try on {} threads: {} tried, {} recovered, {} failed again, {} not tried",
                built.retry_threads,
                which.len() - untried,
                built.recovered,
                built.failed,
                untried
            );
            built.left[Cause::Removed as usize] += untried;
        }
        built.removed = gone.load(Ordering::Acquire).then(removed).flatten().map(|e| described(&e));
        built.seconds = began.elapsed().as_secs_f64();
        Ok(built)
    }

    pub fn finish(&self) -> Result<()> {
        if self.list.is_empty() || (self.own == 0 && self.stamp.is_none()) || self.essential.is_some() {
            return Ok(());
        }
        let missing = self.own_without_containers();
        if withholds_mark(missing, self.own) {
            tracing::warn!(
                target: PRECOMPILE,
                missing,
                own = self.own,
                "precompile: the cache's list names pipelines whose shader containers are not in \
                 created-shaders.bin (a cache half deleted: the shared store without the console's \
                 folder, or the reverse): no completion mark, the game makes them itself at its menu; \
                 deleting the whole cache (each console's folder and shared) starts clean"
            );
            return Ok(());
        }
        let dir = directory()?;
        let stamp = self
            .stamp
            .as_ref()
            .context("missing saved shader containers")?;
        ensure!(
            created::list_stamp(&self.source).as_ref() == Some(stamp),
            "pipeline list changed during precompile"
        );
        let host = context().context("cannot identify the pipeline cache host")?;
        let tmp = dir.join(format!("{COMPLETE}.{}.tmp", std::process::id()));
        let complete = sources::completion(host, stamp, self.token());
        if std::fs::read_to_string(dir.join(COMPLETE)).ok().as_ref() == Some(&complete) {
            return Ok(());
        }
        std::fs::write(&tmp, complete)?;
        std::fs::rename(tmp, dir.join(COMPLETE))?;
        Ok(())
    }
}
