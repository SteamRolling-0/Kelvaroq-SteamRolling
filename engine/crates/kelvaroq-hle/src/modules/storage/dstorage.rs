// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::os::windows::fs::FileExt;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

use kelvaroq_formats::bcpack::{self, Tables};
use kelvaroq_gpu::textures::mips::Destination;

mod read;
mod retry;
mod stats;
mod store;
mod stream_error;

use read::QueuedRead;
use stats::{Phase, Served, SubmitTime};

use crate::modules::system::xasync::{E_INVALIDARG, E_NOTIMPL, E_PENDING};
use crate::modules::system::xgameruntime::{Guid, HRESULT, Methods, Object, S_OK, add_ref, missing, put};
use crate::{HleModule, hle_export};

const FACTORY: Guid = Guid::new(
    0x6295_9d11,
    0xd45f,
    0x4884,
    [0xa0, 0xa3, 0xf7, 0x86, 0x2e, 0xa2, 0x43, 0xae],
);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;
const E_HANDLE_EOF: HRESULT = 0x8007_0026_u32 as i32;
const E_INVALID_DATA: HRESULT = 0x8007_000D_u32 as i32;

type Out = *mut *mut c_void;

static FACTORY_OBJECT: Object = Object::new("dstorage factory", &FACTORY_METHODS);

pub extern "system" fn DStorageGetFactory(iid: *const Guid, out: Out) -> HRESULT {
    match unsafe { iid.as_ref() } {
        Some(&iid) if iid == FACTORY => {
            put(out, std::ptr::from_ref(&FACTORY_OBJECT).cast_mut().cast())
        }
        iid => {
            tracing::warn!(iid = ?iid.map(Guid::to_string), "DStorageGetFactory: unknown interface");
            E_NOINTERFACE
        }
    }
}

#[repr(C)]
struct Instance<T> {
    base: Object,
    refs: AtomicU32,
    state: T,
}

impl<T> Instance<T> {
    fn create(base: Object, state: T) -> *mut c_void {
        Box::into_raw(Box::new(Instance {
            base,
            refs: AtomicU32::new(1),
            state,
        }))
        .cast()
    }
}

extern "system" fn add_object_ref<T>(this: *const Instance<T>) -> u32 {
    unsafe { &*this }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

extern "system" fn release<T>(this: *mut Instance<T>) -> u32 {
    let left = unsafe { &*this }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this) });
    }
    left
}

fn format_iid(iid: *const Guid) -> String {
    unsafe { iid.as_ref() }.map_or_else(|| "null".into(), Guid::to_string)
}

fn hresult_from_io(error: &std::io::Error) -> HRESULT {
    error
        .raw_os_error()
        .map_or(E_INVALIDARG, |e| (0x8007_0000 | (e as u32 & 0xffff)) as i32)
}

type FactoryPtr = *const Object;

extern "system" fn open_file(_: FactoryPtr, path: *const u16, iid: *const Guid, out: Out) -> HRESULT {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    if path.is_null() {
        return E_INVALIDARG;
    }
    let handle = crate::modules::storage::files::CreateFileW(
        path,
        GENERIC_READ,
        FILE_SHARE_READ,
        std::ptr::null(),
        OPEN_EXISTING,
        0,
        std::ptr::null_mut(),
    );
    let name = unsafe {
        let len = (0..).take_while(|&i| *path.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(path, len))
    };
    if handle as isize == -1 {
        let error = std::io::Error::last_os_error();
        tracing::warn!(path = name, %error, "dstorage: opening a file failed");
        return hresult_from_io(&error);
    }
    tracing::debug!(path = name, iid = format_iid(iid), "dstorage: file opened");
    let file = unsafe { std::fs::File::from_raw_handle(handle) };
    let id = store::FileFingerprint::of(&name, &file);
    let file = Instance::create(Object::new("dstorage file", &FILE_METHODS), File::new(file, id));
    put(out, file)
}

extern "system" fn create_status_array(
    _: FactoryPtr,
    capacity: u32,
    name: *const c_char,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    tracing::debug!(
        capacity,
        name = text(name),
        iid = format_iid(iid),
        "dstorage: status array"
    );
    let entries = (0..capacity).map(|_| AtomicI32::new(S_OK)).collect();
    let array = Instance::create(
        Object::new("dstorage status array", &STATUS_ARRAY_METHODS),
        StatusArray { entries },
    );
    put(out, array)
}

#[repr(C)]
struct QueueDesc {
    source_type: u64,
    capacity: u16,
    priority: i8,
    name: *const c_char,
    unknown: u64,
}

extern "system" fn create_queue(
    _: FactoryPtr,
    desc: *const QueueDesc,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let name = text(desc.name);
    tracing::debug!(
        source = desc.source_type,
        capacity = desc.capacity,
        priority = desc.priority,
        name,
        unknown = desc.unknown,
        iid = format_iid(iid),
        "dstorage: queue"
    );
    let Some(scheduler) = scheduler() else {
        return E_OUTOFMEMORY;
    };
    let mut lanes = scheduler.lock();
    let id = lanes.next_id;
    lanes.next_id += 1;
    let lane = Lane::new(desc.priority, desc.capacity, lanes.realtime);
    let queue = Queue {
        id,
        held: Arc::clone(&lane.held),
    };
    lanes.lanes.insert(id, lane);
    drop(lanes);
    put(
        out,
        Instance::create(Object::new("dstorage queue", &QUEUE_METHODS), queue),
    )
}

extern "system" fn set_staging_buffer_size(_: FactoryPtr, size: u32) -> HRESULT {
    let staging = staging_for(u64::from(size), staging_floor_on(), physical_gib());
    tracing::debug!(size, staging, "dstorage: staging buffer size");
    if let Some(scheduler) = scheduler() {
        scheduler.lock().staging = staging;
    }
    S_OK
}

fn physical_gib() -> Option<u64> {
    static GIB: OnceLock<Option<u64>> = OnceLock::new();
    *GIB.get_or_init(|| {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        let known = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
        known.then_some(status.ullTotalPhys >> 30)
    })
}

fn staging_floor(ram_gib: Option<u64>) -> u64 {
    match ram_gib {
        Some(gib) if gib >= LARGE_RAM_GIB => STAGING_FLOOR_LARGE,
        Some(gib) if gib >= MEDIUM_RAM_GIB => STAGING_FLOOR_MEDIUM,
        _ => STAGING,
    }
}

fn staging_for(asked: u64, floor_on: bool, ram_gib: Option<u64>) -> u64 {
    if floor_on {
        asked.max(staging_floor(ram_gib))
    } else {
        asked
    }
}

fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

static FACTORY_METHODS: Methods<16> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    open_file as *const (),
    create_status_array as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
    set_staging_buffer_size as *const (),
    missing::<9> as *const (),
    create_queue as *const (),
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    missing::<15> as *const (),
]);

struct File {
    file: std::fs::File,
    id: Option<store::FileFingerprint>,
    others: Box<[OnceLock<Option<std::fs::File>>]>,
}

fn on_unless_zero(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn handles() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var_os("KELVAROQ_DSTORAGE_HANDLES").as_deref());
        if on {
            tracing::info!("dstorage: each worker reads a file through a handle of its own (KELVAROQ_DSTORAGE_HANDLES)");
        }
        on
    })
}

impl File {
    fn new(file: std::fs::File, id: Option<store::FileFingerprint>) -> File {
        let others = if handles() { kelvaroq_gpu::platform::processors::usable() } else { 0 };
        File { file, id, others: (0..others).map(|_| OnceLock::new()).collect() }
    }

    fn for_this_thread(&self) -> &std::fs::File {
        match self.others.len() {
            0 => &self.file,
            n => self.others[this_thread() % n].get_or_init(|| reopen(&self.file)).as_ref().unwrap_or(&self.file),
        }
    }
}

fn this_thread() -> usize {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    thread_local! {
        static NUMBER: usize = NEXT.fetch_add(1, Ordering::Relaxed) as usize;
    }
    NUMBER.with(|n| *n)
}

fn reopen(file: &std::fs::File) -> Option<std::fs::File> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, ReOpenFile};
    let handle = unsafe { ReOpenFile(file.as_raw_handle(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(error = %std::io::Error::last_os_error(), "dstorage: a file could not be opened again for a worker; it reads through the title's handle (said once)");
        });
        return None;
    }
    Some(unsafe { std::fs::File::from_raw_handle(handle) })
}

static FILE_METHODS: Methods<8> = Methods([
    missing::<0> as *const (),
    add_object_ref::<File> as *const (),
    release::<File> as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    missing::<5> as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
]);

struct StatusArray {
    entries: Box<[AtomicI32]>,
}

type Array = *mut Instance<StatusArray>;

extern "system" fn get_hresult(this: Array, index: u32) -> HRESULT {
    let entries = &unsafe { &*this }.state.entries;
    entries
        .get(index as usize)
        .map_or(E_INVALIDARG, |e| e.load(Ordering::Acquire))
}

extern "system" fn is_complete(this: Array, index: u32) -> bool {
    get_hresult(this, index) != E_PENDING
}

static STATUS_ARRAY_METHODS: Methods<5> = Methods([
    missing::<0> as *const (),
    add_object_ref::<StatusArray> as *const (),
    release::<StatusArray> as *const (),
    is_complete as *const (),
    get_hresult as *const (),
]);

struct Queue {
    id: u64,
    held: Arc<Mutex<Held>>,
}

struct Held {
    commands: Vec<Command>,
    room: usize,
    closed: bool,
}

unsafe impl Send for Held {}

impl Drop for Queue {
    fn drop(&mut self) {
        remove_lane(self.id);
    }
}

type QueuePtr = *const Instance<Queue>;

struct WorkerPool {
    lanes: Mutex<Lanes>,
    work: Condvar,
    finished: Condvar,
}

const BYTE_WEIGHT: [u64; 3] = [100, 10, 1];
const BYTE_WEIGHT_REALTIME: [u64; 4] = [1000, 100, 10, 1];

fn realtime_class() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var_os("KELVAROQ_DSTORAGE_REALTIME").as_deref());
        if on {
            tracing::info!("dstorage: real-time requests form a class of their own (KELVAROQ_DSTORAGE_REALTIME)");
        }
        on
    })
}

fn class_of(priority: i8, realtime: bool) -> usize {
    priority.clamp(-1, if realtime { 2 } else { 1 }).wrapping_add(1) as usize
}
const URGENT_CLASS: usize = 2;
const STAGING: u64 = 32 << 20;
const STAGING_FLOOR_MEDIUM: u64 = 64 << 20;
const STAGING_FLOOR_LARGE: u64 = 96 << 20;
const MEDIUM_RAM_GIB: u64 = 14;
const LARGE_RAM_GIB: u64 = 20;
const PLAIN_UNCOUNTED: u64 = 8 << 20;

struct Lanes {
    lanes: HashMap<u64, Lane>,
    next_id: u64,
    next_seq: u64,
    staged: u64,
    staging: u64,
    large_plain: bool,
    starved: bool,
    clock: [u64; 4],
    now: u64,
    lane_now: [u64; 4],
    realtime: bool,
    busy_primaries: usize,
    primary_workers: usize,
    burst_threshold: Option<usize>,
}

struct Lane {
    class: usize,
    capacity: usize,
    clock: u64,
    held: Arc<Mutex<Held>>,
    reads: VecDeque<(u64, QueuedRead, SubmitTime, std::time::Instant)>,
    statuses: VecDeque<(u64, Status)>,
    running: BTreeMap<u64, Option<(usize, usize)>>,
    failures: BTreeMap<u64, HRESULT>,
}

unsafe impl Send for Lane {}

struct Job {
    lane: u64,
    seq: u64,
    read: QueuedRead,
    staging: u64,
    queued: SubmitTime,
    burst: bool,
    pressed: bool,
}

unsafe impl Send for Job {}

fn scheduler() -> Option<&'static WorkerPool> {
    static WORKER_POOL: OnceLock<Option<WorkerPool>> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let scheduler = WORKER_POOL
        .get_or_init(|| {
            let mut lanes = Lanes::new(realtime_class());
            let floor = staging_floor_on();
            lanes.staging = staging_for(STAGING, floor, physical_gib());
            lanes.large_plain = floor;
            Some(WorkerPool {
                lanes: Mutex::new(lanes),
                work: Condvar::new(),
                finished: Condvar::new(),
            })
        })
        .as_ref()?;
    STARTED.call_once(|| {
        use kelvaroq_gpu::platform::processors::{
            Worker, efficient_for, select_for_current_thread,
        };
        let every = kelvaroq_gpu::platform::processors::usable();
        let asked = std::env::var("KELVAROQ_STORAGE_WORKERS").ok();
        let cores = crate::modules::system::placement::process_cores();
        let workers = workers_for(asked.as_deref(), every, cores).unwrap_or_else(|why| {
            tracing::warn!(
                "storage: KELVAROQ_STORAGE_WORKERS={} {why}; one worker per host thread",
                asked.as_deref().unwrap_or("")
            );
            every
        });
        let asked_priority = std::env::var("KELVAROQ_STORAGE_PRIORITY").ok();
        let priority = priority_for(asked_priority.as_deref(), cores, normal_first())
            .unwrap_or_else(|why| {
                tracing::warn!(
                    "storage: KELVAROQ_STORAGE_PRIORITY={} {why}; normal priority",
                    asked_priority.as_deref().unwrap_or("")
                );
                0
            });
        let efficient = efficient_for(Worker::Storage);
        let burst = burst_for(
            burst_on(std::env::var("KELVAROQ_STORAGE_BURST").ok().as_deref()),
            workers_asked(asked.as_deref()),
            every,
            workers,
            efficient.is_some(),
        );
        let (boost, by_hand) = (boost_on(), priority_by_hand(asked_priority.as_deref()));
        let many_threads = every > ABOVE_NORMAL_PAST;
        let mut leading = 0;
        let (started, extra) = spawn_split(workers, burst, |i, overflow| {
            let lead = !overflow && leading < LEADING_WORKERS;
            let pace = Pace {
                base: if overflow { BURST_PRIORITY } else { priority },
                overflow,
                adaptive: adapts(boost, by_hand, overflow, lead),
                many_threads,
            };
            let name = if overflow {
                format!("dstorage burst {i}")
            } else {
                format!("dstorage {i}")
            };
            let spawned = std::thread::Builder::new()
                .name(name)
                .spawn(move || {
                    if pace.base != 0 {
                        set_priority(pace.base);
                    }
                    if let Some(sets) = efficient {
                        select_for_current_thread(Some(sets));
                    }
                    work(scheduler, pace)
                })
                .is_ok();
            if spawned && lead {
                leading += 1;
            }
            spawned
        });
        {
            let mut lanes = scheduler.lock();
            lanes.primary_workers = started;
            lanes.burst_threshold = if extra > 0 {
                Some((2 * started).max(4))
            } else {
                None
            };
        }
        WORKERS.store(started as u32, Ordering::Relaxed);
        PRIORITY.store(priority, Ordering::Relaxed);
        tracing::info!(
            workers = started,
            burst = extra,
            host_threads = every,
            cores = cores.unwrap_or(0),
            priority = if priority == 0 {
                "normal"
            } else {
                "below normal"
            },
            boost = boost && !by_hand,
            above_normal = boost && !by_hand && many_threads,
            "storage: workers started (KELVAROQ_STORAGE_WORKERS, KELVAROQ_STORAGE_PRIORITY, \
             KELVAROQ_STORAGE_BURST, KELVAROQ_STORAGE_BOOST)"
        );
        kelvaroq_gpu::diag::teleport::set_storage_source(gauge);
        #[cfg(feature = "diagnostics")]
        kelvaroq_gpu::on_report(stats::report);
    });
    Some(scheduler)
}

impl WorkerPool {
    fn lock(&self) -> MutexGuard<'_, Lanes> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn use_cache(dir: std::path::PathBuf) {
    stream_error::enabled();
    stream_error::zero_reads_named();
    store::open(dir);
}

#[cfg(feature = "diagnostics")]
fn count_requests() -> (usize, usize) {
    let Some(scheduler) = scheduler() else {
        return (0, 0);
    };
    let lanes = scheduler.lock();
    lanes
        .lanes
        .values()
        .fold((0, 0), |(w, r), l| (w + l.reads.len(), r + l.running.len()))
}

static WAITED: Mutex<VecDeque<(std::time::Instant, std::time::Duration)>> = Mutex::new(VecDeque::new());
const WAITED_KEPT: usize = 256;

pub(super) fn recent_status_delay() -> Option<std::time::Duration> {
    let waited = WAITED.try_lock().ok()?;
    recent_delay(&waited, std::time::Instant::now())
}

fn recent_delay(
    waited: &VecDeque<(std::time::Instant, std::time::Duration)>,
    now: std::time::Instant,
) -> Option<std::time::Duration> {
    waited
        .iter()
        .filter(|(at, _)| now.duration_since(*at) <= std::time::Duration::from_secs(2))
        .map(|(_, delay)| *delay)
        .max()
}

fn waited(at: std::time::Instant) {
    let now = std::time::Instant::now();
    let mut waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    if waited.len() == WAITED_KEPT {
        waited.pop_front();
    }
    waited.push_back((now, now.saturating_duration_since(at)));
}

fn gauge() -> String {
    let Some(scheduler) = scheduler() else {
        return "no workers".to_owned();
    };
    let now = std::time::Instant::now();
    let (waiting, running, pending, oldest) = {
        let lanes = scheduler.lock();
        lanes.lanes.values().fold((0, 0, 0, std::time::Duration::ZERO), |(w, r, p, o), l| {
            let oldest = l.statuses.front().map_or(o, |(_, s)| o.max(now.saturating_duration_since(s.at)));
            (w + l.reads.len(), r + l.running.len(), p + l.statuses.len(), oldest)
        })
    };
    let (written, longest) = WAITED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(at, _)| now.saturating_duration_since(*at) <= std::time::Duration::from_secs(2))
        .fold((0, std::time::Duration::ZERO), |(n, l), (_, w)| (n + 1, l.max(*w)));
    format!(
        "{waiting} reads waiting, {running} running, {pending} status entries pending (the oldest {} ms), {written}          written in the last 2 s (the longest wait {} ms){}",
        oldest.as_millis(),
        longest.as_millis(),
        io_delay().map_or(String::new(), |d| format!(", {} ms added to each read (KELVAROQ_IO_DELAY_MS)", d.as_millis()))
    )
}

pub(crate) fn io_delay() -> Option<std::time::Duration> {
    static DELAY: OnceLock<Option<std::time::Duration>> = OnceLock::new();
    *DELAY.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_IO_DELAY_MS").ok()?;
        match asked.trim().parse::<u64>() {
            Ok(0) => None,
            Ok(ms) => {
                tracing::warn!(
                    "storage: KELVAROQ_IO_DELAY_MS={ms}: each storage request read from a file and each of the title's                      ReadFile calls wait {ms} ms more (a slow disk, for tests)"
                );
                Some(std::time::Duration::from_millis(ms))
            }
            Err(_) => {
                tracing::warn!("storage: KELVAROQ_IO_DELAY_MS={asked} is not a number of milliseconds; no wait is added");
                None
            }
        }
    })
}

fn workers_for(asked: Option<&str>, every: usize, cores: Option<usize>) -> Result<usize, &'static str> {
    let every = every.max(1);
    let fewer = |cores: Option<usize>| {
        let fewer = cores.map_or(every / 2, |c| c.saturating_sub(2));
        fewer.clamp(2, every.max(2))
    };
    match asked.map(str::trim) {
        Some("all") => Ok(every),
        Some("cores") => Ok(fewer(cores)),
        None | Some("" | "auto") if is_small(cores) => Ok(fewer(cores)),
        None | Some("" | "auto") => Ok(every),
        Some(n) => match n.parse::<usize>() {
            Ok(n) if (1..=64).contains(&n) => Ok(n),
            _ => Err("is not all, cores, auto or a number from 1 to 64"),
        },
    }
}

const SMALL_PROCESSOR: usize = 8;

fn is_small(cores: Option<usize>) -> bool {
    cores.is_some_and(|c| c <= SMALL_PROCESSOR)
}

fn priority_for(asked: Option<&str>, cores: Option<usize>, normal_first: bool) -> Result<i32, &'static str> {
    match asked.map(str::trim) {
        Some("normal") => Ok(0),
        Some("below") => Ok(-1),
        None | Some("" | "auto") => Ok(if !normal_first && is_small(cores) { -1 } else { 0 }),
        Some(_) => Err("is not normal, below or auto"),
    }
}

fn normal_first() -> bool {
    on_unless_zero(std::env::var_os("KELVAROQ_STORAGE_PRIORITY_NORMAL").as_deref())
}

const BURST_WORKERS: usize = 2;
const BURST_MAX_THREADS: usize = 12;
const BURST_PRIORITY: i32 = -1;

fn burst_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn workers_asked(asked: Option<&str>) -> bool {
    !matches!(asked.map(str::trim), None | Some("" | "auto"))
}

fn priority_by_hand(asked: Option<&str>) -> bool {
    !matches!(asked.map(str::trim), None | Some("" | "auto"))
}

const ENQUEUE_LOCAL: &str = "KELVAROQ_STORAGE_ENQUEUE_LOCAL";
const BOOST: &str = "KELVAROQ_STORAGE_BOOST";
const STAGING_FLOOR: &str = "KELVAROQ_STORAGE_STAGING_FLOOR";

fn switch_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn read_switch(name: &str, what: &str) -> bool {
    let on = switch_on(std::env::var(name).ok().as_deref());
    if on {
        tracing::info!("dstorage: {what} ({name})");
    } else {
        tracing::info!("dstorage: {name}=0: as in the 44");
    }
    on
}

fn enqueue_local() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| read_switch(ENQUEUE_LOCAL, "enqueues take their queue's lock alone"))
}

fn boost_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| read_switch(BOOST, "workers raise their priority for pressed reads"))
}

fn staging_floor_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        read_switch(
            STAGING_FLOOR,
            "the staging cap is at least 64 MiB from 14 GiB of RAM and 96 MiB from 20 GiB; plain \
             reads above 8 MiB count against it",
        )
    })
}

const PRESSED_WAITING: usize = 8;
const PRESSED_AGE: std::time::Duration = std::time::Duration::from_millis(4);
const LEADING_WORKERS: usize = 2;
const ABOVE_NORMAL_PAST: usize = 16;
const NORMAL_PRIORITY: i32 = 0;
const ABOVE_NORMAL_PRIORITY: i32 = 1;

fn is_pressed(overflow: bool, waiting: usize, age: std::time::Duration) -> bool {
    overflow || waiting >= PRESSED_WAITING || age >= PRESSED_AGE
}

fn adapts(switch: bool, by_hand: bool, overflow: bool, leading: bool) -> bool {
    switch && !by_hand && (overflow || leading)
}

#[derive(Clone, Copy)]
struct Pace {
    base: i32,
    overflow: bool,
    adaptive: bool,
    many_threads: bool,
}

impl Pace {
    fn for_read(self, pressed: bool) -> i32 {
        if !(self.adaptive && pressed) {
            return self.base;
        }
        let raised = if self.overflow || !self.many_threads {
            NORMAL_PRIORITY
        } else {
            ABOVE_NORMAL_PRIORITY
        };
        self.base.max(raised)
    }
}

fn set_priority(priority: i32) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
    let done = unsafe { SetThreadPriority(GetCurrentThread(), priority) } != 0;
    if !done {
        let error = std::io::Error::last_os_error();
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                priority,
                %error,
                "dstorage: the system refused a storage worker's priority (said once)"
            );
        });
    }
    done
}

fn burst_for(on: bool, explicit: bool, every: usize, primaries: usize, efficient: bool) -> usize {
    if !on || explicit || efficient || every > BURST_MAX_THREADS {
        return 0;
    }
    every.saturating_sub(primaries).min(BURST_WORKERS)
}

fn spawn_split(
    primary: usize,
    burst: usize,
    mut spawn: impl FnMut(usize, bool) -> bool,
) -> (usize, usize) {
    let (mut primaries, mut overflow) = (0, 0);
    for i in 0..primary + burst {
        let is_overflow = primaries + overflow >= primary;
        if spawn(i, is_overflow) {
            if is_overflow {
                overflow += 1;
            } else {
                primaries += 1;
            }
        }
    }
    (primaries, overflow)
}

fn bcpack_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_unless_zero(std::env::var_os("KELVAROQ_BCPACK_FAST").as_deref()))
}

static WORKERS: AtomicU32 = AtomicU32::new(0);
static PRIORITY: AtomicI32 = AtomicI32::new(0);

static RUN: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

static RUN_LINE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn run_line() {
    use std::sync::atomic::AtomicU64;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let last = RUN_LINE_MS.load(Ordering::Relaxed);
    if now < last + 30_000 || RUN_LINE_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let [runs, bytes, us, longest, waiting] = RUN.each_ref().map(|c: &AtomicU64| c.swap(0, Ordering::Relaxed));
    tracing::info!(
        "storage over the last {} s: workers={} priority={} requests={runs} written_mb={:.1} run_ms_average={:.2} \
         run_ms_longest={:.1} waiting_most={waiting}",
        (now - last) / 1000,
        WORKERS.load(Ordering::Relaxed),
        if PRIORITY.load(Ordering::Relaxed) == 0 { "normal" } else { "below" },
        bytes as f64 / 1e6,
        if runs == 0 { 0.0 } else { us as f64 / 1e3 / runs as f64 },
        longest as f64 / 1e3,
    );
}

fn work(scheduler: &'static WorkerPool, pace: Pace) {
    let burst = pace.overflow;
    let (mut current, mut refused) = (pace.base, false);
    let mut lanes = scheduler.lock();
    loop {
        let Some(job) = lanes.start_as(burst) else {
            if current != pace.base && !refused {
                drop(lanes);
                if set_priority(pace.base) {
                    current = pace.base;
                } else {
                    refused = true;
                }
                lanes = scheduler.lock();
                continue;
            }
            lanes = scheduler.work.wait(lanes).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        refused = false;
        if !burst && lanes.burst_wake() {
            scheduler.work.notify_all();
        }
        drop(lanes);
        let wanted = pace.for_read(job.pressed);
        if wanted != current && set_priority(wanted) {
            current = wanted;
        }
        let result = job.read.run(job.queued);
        lanes = scheduler.lock();
        lanes.finish_as(job.burst, job.lane, job.seq, job.staging, result);
        if std::mem::take(&mut lanes.starved) {
            scheduler.work.notify_all();
        }
        scheduler.finished.notify_all();
    }
}

impl Lanes {
    fn new(realtime: bool) -> Lanes {
        Lanes {
            lanes: HashMap::new(),
            next_id: 0,
            next_seq: 0,
            staged: 0,
            staging: STAGING,
            large_plain: false,
            starved: false,
            clock: [0; 4],
            now: 0,
            lane_now: [0; 4],
            realtime,
            busy_primaries: 0,
            primary_workers: 0,
            burst_threshold: None,
        }
    }

    fn weight(&self, class: usize) -> u64 {
        if self.realtime { BYTE_WEIGHT_REALTIME[class] } else { BYTE_WEIGHT[class] }
    }

    #[cfg(test)]
    fn start(&mut self) -> Option<Job> {
        self.start_as(false)
    }

    fn burst_wanted(&self) -> bool {
        let Some(threshold) = self.burst_threshold else {
            return false;
        };
        let waiting: usize = self.lanes.values().map(|l| l.reads.len()).sum();
        waiting >= threshold
            || (self.busy_primaries >= self.primary_workers
                && self.lanes.values().any(|l| l.class >= URGENT_CLASS && !l.reads.is_empty()))
    }

    fn burst_wake(&self) -> bool {
        self.burst_threshold.is_some()
            && self.busy_primaries == self.primary_workers
            && self.burst_wanted()
    }

    fn start_as(&mut self, burst: bool) -> Option<Job> {
        if burst && !self.burst_wanted() {
            return None;
        }
        let busy = || self.lanes.iter().filter(|(_, l)| !l.reads.is_empty());
        let waiting: usize = busy().map(|(_, l)| l.reads.len()).sum();
        RUN[4].fetch_max(waiting as u64, Ordering::Relaxed);
        let realtime = self.realtime;
        let (_, _, class) = busy()
            .map(|(_, l)| (self.clock[l.class], if realtime { 3 - l.class } else { l.class }, l.class))
            .min()?;
        let (_, _, id) = busy()
            .filter(|(_, l)| l.class == class)
            .filter_map(|(&id, l)| Some((l.clock, l.reads.front()?.0, id)))
            .min()?;
        let weight = self.weight(class);
        let lane = self.lanes.get_mut(&id)?;
        let staging = staging_charge(&lane.reads.front()?.1.request, self.large_plain);
        if self.staged > 0 && self.staged + staging > self.staging {
            self.starved = true;
            stats::refused();
            return None;
        }
        let (seq, read, queued, at) = lane.reads.pop_front()?;
        let age = std::time::Instant::now().saturating_duration_since(at);
        let pressed = is_pressed(burst, waiting, age);
        let request = &read.request;
        lane.running.insert(seq, request.written_range());
        self.staged += staging;
        let size = u64::from(request.destination_size.max(request.source_size)).max(1);
        self.now = self.clock[class];
        self.clock[class] += size * weight;
        self.lane_now[class] = lane.clock;
        lane.clock += size;
        if !burst {
            self.busy_primaries += 1;
        }
        Some(Job {
            lane: id,
            seq,
            read,
            staging,
            queued,
            burst,
            pressed,
        })
    }

    #[cfg(test)]
    fn finish(&mut self, id: u64, seq: u64, staging: u64, result: Result<(), HRESULT>) {
        self.finish_as(false, id, seq, staging, result);
    }

    fn finish_as(
        &mut self,
        burst: bool,
        id: u64,
        seq: u64,
        staging: u64,
        result: Result<(), HRESULT>,
    ) {
        if !burst {
            self.busy_primaries = self.busy_primaries.saturating_sub(1);
        }
        self.staged -= staging;
        if let Some(lane) = self.lanes.get_mut(&id) {
            lane.running.remove(&seq);
            if let Err(hr) = result {
                lane.failures.insert(seq, hr);
            }
            lane.flush();
        }
    }

    fn lower_running(&self, class: usize) -> bool {
        self.lanes.values().any(|lane| lane.class < class && !lane.running.is_empty())
    }

    fn submit(&mut self, id: u64) {
        let Some(class) = self.lanes.get(&id).map(|l| l.class) else {
            return;
        };
        if !self
            .lanes
            .values()
            .any(|l| l.class == class && !l.reads.is_empty())
        {
            self.clock[class] = self.clock[class].max(self.now);
        }
        let lower_running = kelvaroq_gpu::textures::mips::stream_diagnostics_enabled() && self.lower_running(class);
        let Some(lane) = self.lanes.get_mut(&id) else {
            return;
        };
        if lane.reads.is_empty() {
            lane.clock = lane.clock.max(self.lane_now[class]);
        }
        let now = SubmitTime::now();
        let at = std::time::Instant::now();
        let commands = {
            let mut held = lane.held.lock().unwrap_or_else(|e| e.into_inner());
            held.room = lane.room().saturating_sub(held.commands.len());
            std::mem::take(&mut held.commands)
        };
        tracing::trace!(commands = commands.len(), "dstorage: submit");
        for command in commands {
            let seq = self.next_seq;
            self.next_seq += 1;
            match command {
                Command::Read(mut read) => {
                    read.submitted(at, lower_running);
                    lane.reads.push_back((seq, read, now, at));
                }
                Command::Status(mut status) => {
                    status.submitted = now;
                    status.at = at;
                    lane.statuses.push_back((seq, status));
                }
            }
        }
        lane.flush();
        stats::depth(self.lanes.values().map(|l| l.reads.len()).sum());
    }
}

impl Lane {
    fn new(priority: i8, capacity: u16, realtime: bool) -> Lane {
        Lane {
            class: class_of(priority, realtime),
            capacity: usize::from(capacity),
            clock: 0,
            held: Arc::new(Mutex::new(Held {
                commands: Vec::new(),
                room: usize::from(capacity.max(2)) - 1,
                closed: false,
            })),
            reads: VecDeque::new(),
            statuses: VecDeque::new(),
            running: BTreeMap::new(),
            failures: BTreeMap::new(),
        }
    }

    fn room(&self) -> usize {
        let used = self.reads.len() + self.statuses.len() + self.running.len();
        (self.capacity.max(2) - 1).saturating_sub(used)
    }

    #[cfg(test)]
    fn hold(&self, command: Command) {
        self.held.lock().unwrap().commands.push(command);
    }

    fn holds_write(&self, meets: impl Fn(Option<(usize, usize)>) -> bool) -> bool {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.commands
            .iter()
            .any(|c| matches!(c, Command::Read(r) if meets(r.request.written_range())))
    }

    fn flush(&mut self) {
        while let Some(&(seq, _)) = self.statuses.front() {
            let waiting = self.reads.front().map(|r| r.0);
            if waiting.into_iter().chain(self.running.first_key_value().map(|r| *r.0)).any(|s| s < seq) {
                return;
            }
            let Some((_, status)) = self.statuses.pop_front() else {
                return;
            };
            let later = self.failures.split_off(&seq);
            let first = std::mem::replace(&mut self.failures, later)
                .into_values()
                .next();
            status
                .entry()
                .store(first.unwrap_or(S_OK), Ordering::Release);
            stats::record_status_delay(status.submitted);
            waited(status.at);
        }
    }
}

fn staging_charge(request: &Request, large_plain: bool) -> u64 {
    if request.options & OPT_MEMORY_SOURCE != 0 {
        return 0;
    }
    let size = u64::from(request.source_size);
    let buffered = request.options & (OPT_ZLIB | OPT_BCPACK) != 0;
    if buffered || (large_plain && size > PLAIN_UNCOUNTED) {
        size
    } else {
        0
    }
}

fn remove_lane(id: u64) {
    if let Some(scheduler) = scheduler() {
        scheduler.close_lane(id);
    }
}

impl WorkerPool {
    fn close_lane(&self, id: u64) {
        let mut lanes = self.lock();
        let Some(lane) = lanes.lanes.get_mut(&id) else {
            return;
        };
        let dropped = {
            let mut held = lane.held.lock().unwrap_or_else(|e| e.into_inner());
            held.closed = true;
            std::mem::take(&mut held.commands)
        };
        drop(dropped);
        lane.reads.clear();
        lane.statuses.clear();
        while lanes.lanes.get(&id).is_some_and(|l| !l.running.is_empty()) {
            lanes = self.finished.wait(lanes).unwrap_or_else(|e| e.into_inner());
        }
        lanes.lanes.remove(&id);
        self.finished.notify_all();
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    options: u64,
    destination: *mut c_void,
    _page_offset: u64,
    destination_size: u32,
    source: *const c_void,
    offset: u64,
    source_size: u32,
    intermediate_size: u32,
    tag: u64,
    name: *const c_char,
}

impl Request {
    fn written_range(&self) -> Option<(usize, usize)> {
        (self.options & OPT_PAGE_LIST == 0).then_some((self.destination as usize, self.destination_size as usize))
    }
}

pub fn destination_in_flight(at: usize, len: usize) -> bool {
    let Some(scheduler) = scheduler() else {
        return false;
    };
    writes_into(&scheduler.lock(), at, len)
}

fn writes_into(lanes: &Lanes, at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    let meets = |d: Option<(usize, usize)>| {
        d.is_some_and(|(a, n)| a < end && at < a.saturating_add(n.max(1)))
    };
    lanes.lanes.values().any(|l| {
        l.holds_write(meets)
            || l.reads.iter().any(|w| meets(w.1.request.written_range()))
            || l.running.values().any(|&d| meets(d))
    })
}

const OPT_ZLIB: u64 = 1;
const OPT_BCPACK: u64 = 0xf << 1;
const OPT_PAGE_LIST: u64 = 1 << 21;
const OPT_MEMORY_SOURCE: u64 = 1 << 22;

enum Command {
    Read(QueuedRead),
    Status(Status),
}

struct Status {
    array: Array,
    index: u32,
    submitted: SubmitTime,
    at: std::time::Instant,
}

impl Drop for Status {
    fn drop(&mut self) {
        release(self.array);
    }
}

impl Status {
    fn entry(&self) -> &AtomicI32 {
        &unsafe { &*self.array }.state.entries[self.index as usize]
    }
}

extern "system" fn enqueue_request(this: QueuePtr, request: *const Request) {
    let Some(&request) = (unsafe { request.as_ref() }) else {
        return;
    };
    queue(this, Command::Read(QueuedRead::new(request)));
}

extern "system" fn enqueue_status(this: QueuePtr, array: Array, index: u32) {
    let Some(entries) = (unsafe { array.as_ref() }).map(|a| &a.state.entries) else {
        return;
    };
    let Some(entry) = entries.get(index as usize) else {
        tracing::warn!(index, "dstorage: status entry out of range");
        return;
    };
    entry.store(E_PENDING, Ordering::Release);
    add_object_ref(array);
    queue(
        this,
        Command::Status(Status {
            array,
            index,
            submitted: SubmitTime::now(),
            at: std::time::Instant::now(),
        }),
    );
}

fn queue(this: QueuePtr, command: Command) {
    let state = &unsafe { &*this }.state;
    let Some(scheduler) = scheduler() else {
        return;
    };
    scheduler.enqueue(state.id, &state.held, command, enqueue_local());
}

impl WorkerPool {
    fn enqueue(&self, id: u64, held: &Mutex<Held>, command: Command, local: bool) {
        if local {
            let mut kept = held.lock().unwrap_or_else(|e| e.into_inner());
            if !kept.closed && kept.commands.len() < kept.room {
                kept.commands.push(command);
                return;
            }
        }
        let mut lanes = self.lock();
        while let Some(lane) = lanes.lanes.get(&id) {
            let mut kept = held.lock().unwrap_or_else(|e| e.into_inner());
            if kept.closed {
                break;
            }
            kept.room = lane.room();
            if kept.commands.len() < kept.room {
                kept.commands.push(command);
                return;
            }
            let submit = !kept.commands.is_empty();
            drop(kept);
            if submit {
                lanes.submit(id);
                self.work.notify_all();
                continue;
            }
            lanes = self.finished.wait(lanes).unwrap_or_else(|e| e.into_inner());
        }
        drop(lanes);
    }
}

extern "system" fn submit(this: QueuePtr) {
    let _zone = kelvaroq_tracy::zone!("dstorage: the title submits");
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    lanes.submit(id);
    scheduler.work.notify_all();
}

extern "system" fn close(this: QueuePtr) {
    remove_lane(unsafe { &*this }.state.id);
}

fn fail(request: &Request, hr: HRESULT, why: impl std::fmt::Display) -> HRESULT {
    tracing::warn!(
        options = format_args!("{:#x}", request.options),
        offset = request.offset,
        source_size = request.source_size,
        destination_size = request.destination_size,
        intermediate_size = request.intermediate_size,
        tag = request.tag,
        name = text(request.name),
        hr = format_args!("{:#010x}", hr as u32),
        "dstorage: request failed: {why}"
    );
    hr
}

fn execute(request: &Request, into: Option<&Destination>) -> Result<Served, HRESULT> {
    let _zone = kelvaroq_tracy::zone!("dstorage: request", "{} B", request.destination_size);
    let options = request.options;
    let fail = |hr: HRESULT, why: &str| fail(request, hr, why);
    if options & OPT_PAGE_LIST != 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                options = format_args!("{options:#x}"),
                destination_size = request.destination_size,
                name = text(request.name),
                "dstorage: requests that name their destination by physical pages are not supported: they fail \
                 with their destinations unwritten"
            );
        });
        return Err(E_NOTIMPL);
    }
    if options & !(OPT_ZLIB | OPT_BCPACK | OPT_MEMORY_SOURCE) != 0 {
        return Err(fail(E_NOTIMPL, "unsupported options"));
    }
    if request.source.is_null() || request.destination.is_null() {
        return Err(fail(E_INVALIDARG, "no source or destination"));
    }
    let bc = ((options & OPT_BCPACK) >> 1) as u8;
    let size = request.destination_size as usize;
    if options & (OPT_ZLIB | OPT_BCPACK) == 0 {
        if request.source_size > request.destination_size {
            return Err(fail(E_INVALIDARG, "source larger than destination"));
        }
        let size = request.source_size as usize;
        let bounce = options & OPT_MEMORY_SOURCE == 0;
        return stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                if bounce {
                    let mut data = own_buffer(size);
                    read_into(request, &mut data)?;
                    out.copy_from_slice(&data);
                } else {
                    read_into(request, out)?;
                }
                icon_movie(out);
                Ok(size)
            })
        })
        .map(|()| Served::Plain)
        .map_err(|hr| fail(hr, "copying"));
    }
    let tables = if bc != 0 { Some(decoder_tables()?) } else { None };
    let wanted = store::wanted(request, find_fingerprint(request));
    let stored = wanted.as_ref().and_then(|w| stats::timed(Phase::Store, || w.get()));
    if let (Some(wanted), Some(stored)) = (&wanted, stored) {
        let bytes = stored.bytes();
        if store::check() {
            let mut decoded = vec![0; size];
            let n = final_stage_input(request, bc)
                .and_then(|source| unpack(request, bc, tables, &source, &mut decoded))
                .ok();
            wanted.checked(request, bytes, n.map(|n| &decoded[..n]));
        }
        let n = bytes.len().min(size);
        stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                out[..n].copy_from_slice(&bytes[..n]);
                if bc == 0 {
                    icon_movie(&mut out[..n]);
                }
                Ok(n)
            })
        })?;
        return Ok(Served::Stored);
    }
    let source = final_stage_input(request, bc)?;
    let mut kept = None;
    stats::timed(Phase::Write, || {
        into_destination(request, into, size, |out| {
            let n = unpack(request, bc, tables, &source, out)
                .or_else(|hr| retry::file_block(request, out, hr))?;
            if let Some(wanted) = &wanted {
                kept = stats::timed(Phase::Store, || wanted.keep(&out[..n]));
            }
            if bc == 0 {
                icon_movie(&mut out[..n]);
            }
            Ok(n)
        })
    })?;
    if let (Some(wanted), Some(kept)) = (wanted, kept) {
        wanted.put(kept);
    }
    tracing::trace!(
        options = format_args!("{options:#x}"),
        offset = request.offset,
        size,
        "dstorage: request done"
    );
    Ok(Served::Decoded)
}

fn icon_movie(out: &mut [u8]) {
    if out.len() >= 3 && matches!(&out[..3], b"GFX" | b"CFX" | b"FWS" | b"CWS") {
        kelvaroq_game::prompts::hook::decoded(out);
    }
}

fn find_fingerprint(request: &Request) -> Option<&store::FileFingerprint> {
    if request.options & OPT_MEMORY_SOURCE != 0 {
        return None;
    }
    unsafe { &*request.source.cast::<Instance<File>>() }
        .state
        .id
        .as_ref()
}

fn final_stage_input(request: &Request, bc: u8) -> Result<Cow<'static, [u8]>, HRESULT> {
    let source = borrow_or_read_source(request).map_err(|hr| fail(request, hr, "reading the source"))?;
    if bc != 0 && request.options & OPT_ZLIB != 0 {
        let mut packed = own_buffer(request.intermediate_size as usize);
        let n = inflate(request, &source, &mut packed)?;
        packed.truncate(n);
        return Ok(Cow::Owned(packed));
    }
    Ok(source)
}

fn unpack(request: &Request, bc: u8, tables: Option<&Tables>, source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    match tables {
        Some(tables) => stats::timed(Phase::Unpack, || {
            if bcpack_fast() {
                bcpack::decode_library(bc, source, out, tables)
            } else {
                bcpack::decode_with(bc, source, out, tables, false)
            }
        })
            .map(|()| out.len())
            .map_err(|e| fail(request, E_INVALID_DATA, e)),
        None => inflate(request, source, out),
    }
}

fn inflate(request: &Request, source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    let _zone = kelvaroq_tracy::zone!("dstorage: inflate");
    stats::timed(Phase::Inflate, || decode_zlib(source, out))
        .map_err(|error| error.report(request, source))
}

fn decode_zlib(source: &[u8], out: &mut [u8]) -> Result<usize, stream_error::Failure> {
    thread_local! {
        static ZLIB_STATE: std::cell::RefCell<zlib_rs::Inflate> =
            std::cell::RefCell::new(zlib_rs::Inflate::new(true, 15));
    }
    ZLIB_STATE.with_borrow_mut(|state| {
        state.reset(true);
        let out_len = out.len();
        let mut scratch = [0u8; 1];
        let dest = if out_len == 0 { &mut scratch[..] } else { out };
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            match state.decompress(
                &source[in_pos..],
                &mut dest[out_pos..],
                zlib_rs::InflateFlush::NoFlush,
            ) {
                Ok(zlib_rs::Status::StreamEnd) => break Ok(zlib_rs::Status::StreamEnd),
                Ok(zlib_rs::Status::Ok) => {
                    let next_in = state.total_in() as usize;
                    let next_out = state.total_out() as usize;
                    if next_in == in_pos && next_out == out_pos {
                        break Ok(zlib_rs::Status::BufError);
                    }
                    in_pos = next_in;
                    out_pos = next_out;
                }
                other => break other,
            }
        };
        let written = state.total_out() as usize;
        match status {
            Ok(zlib_rs::Status::StreamEnd) if written <= out_len => Ok(written),
            other => {
                tracing::debug!(?other, "dstorage: zlib stream");
                Err(stream_error::Failure {
                    status: other,
                    consumed: state.total_in(),
                    written,
                })
            }
        }
    })
}

fn decoder_tables() -> Result<&'static Tables, HRESULT> {
    static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
    static WARNED: AtomicBool = AtomicBool::new(false);
    match TABLES.get_or_init(parse_builtin_tables) {
        Ok(tables) => Ok(tables),
        Err(why) if !WARNED.swap(true, Ordering::Relaxed) => {
            tracing::warn!("dstorage: BCPack requests fail: {why}");
            Err(E_NOTIMPL)
        }
        Err(_) => {
            tracing::trace!("dstorage: BCPack request failed: no tables");
            Err(E_NOTIMPL)
        }
    }
}

fn parse_builtin_tables() -> Result<Tables, String> {
    Tables::builtin().map_err(|e| format!("the built-in BCPack tables: {e}"))
}

fn borrow_or_read_source(request: &Request) -> Result<Cow<'static, [u8]>, HRESULT> {
    let _zone = kelvaroq_tracy::zone!("dstorage: read the source");
    let size = request.source_size as usize;
    if request.options & OPT_MEMORY_SOURCE != 0 {
        let bytes = unsafe { std::slice::from_raw_parts(request.source.cast(), size) };
        return Ok(Cow::Borrowed(bytes));
    }
    let mut bytes = own_buffer(size);
    read_into(request, &mut bytes)?;
    Ok(Cow::Owned(bytes))
}

fn own_buffer(len: usize) -> Vec<u8> {
    kelvaroq_gpu::memory::commit::zeroed(len, "a storage read").unwrap_or_else(|| kelvaroq_gpu::out_of_memory_now(len))
}

fn read_into(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    let _zone = kelvaroq_tracy::zone!("dstorage: read");
    stats::timed(Phase::Read, || fill_from_source(request, out))
}

fn fill_from_source(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    if request.options & OPT_MEMORY_SOURCE != 0 {
        out.copy_from_slice(unsafe { std::slice::from_raw_parts(request.source.cast(), out.len()) });
        return Ok(());
    }
    let file = unsafe { &*request.source.cast::<Instance<File>>() }.state.for_this_thread();
    let mut done = 0;
    loop {
        if done == out.len() {
            break Ok(());
        }
        match file.seek_read(&mut out[done..], request.offset + done as u64) {
            Ok(0) => break Err(E_HANDLE_EOF),
            Ok(n) => done += n,
            Err(error) => break Err(hresult_from_io(&error)),
        }
    }
}

fn into_destination(
    request: &Request,
    into: Option<&Destination>,
    len: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<usize, HRESULT>,
) -> Result<(), HRESULT> {
    let _zone = kelvaroq_tracy::zone!("dstorage: into the destination");
    match into {
        Some(Destination::Title) => {}
        Some(Destination::Buffer(_)) => {
            let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
            return fill(out).map(drop);
        }
        Some(Destination::Refused) | None => return Err(E_INVALIDARG),
    }
    kelvaroq_gpu::kernel_write_begins(request.destination as usize, len);
    let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
    let done = fill(out);
    kelvaroq_gpu::kernel_wrote(request.destination as usize, len);
    done.map(drop)
}

static QUEUE_METHODS: Methods<12> = Methods([
    missing::<0> as *const (),
    add_object_ref::<Queue> as *const (),
    release::<Queue> as *const (),
    enqueue_request as *const (),
    enqueue_status as *const (),
    missing::<5> as *const (),
    submit as *const (),
    missing::<7> as *const (),
    close as *const (),
    missing::<9> as *const (),
    missing::<10> as *const (),
    missing::<11> as *const (),
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dstorage",
        dlls: &["xcrdapi.dll"],
        exports: vec![hle_export!(DStorageGetFactory)],
    }
}
