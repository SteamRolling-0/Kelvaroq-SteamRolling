use std::collections::HashMap;
use std::panic::Location;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

type Job = Box<dyn FnOnce() + Send>;

pub(crate) struct Workers {
    queue: mpsc::SyncSender<Job>,
}

pub(crate) enum Ticket<T> {
    Ready(T),
    Pending(mpsc::Receiver<T>),
}

impl<T> Ticket<T> {
    pub(crate) fn join(self) -> T {
        match self {
            Self::Ready(result) => result,
            Self::Pending(receiver) => receiver
                .recv()
                .expect("recording worker exited before completion"),
        }
    }

    pub(crate) fn join_measured(self) -> T {
        let start = Instant::now();
        let result = self.join();
        waited(start);
        result
    }
}

impl Workers {
    fn new(count: usize) -> Self {
        let (queue, receiver) = mpsc::sync_channel::<Job>(8);
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..count {
            let receiver = Arc::clone(&receiver);
            let thread = std::thread::Builder::new().name(format!("kelvaroq-record-{index}"));
            if thread
                .spawn(move || {
                    loop {
                        let next = receiver.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(job) = next else { break };
                        job();
                    }
                })
                .is_err()
            {
                break;
            }
        }
        Self { queue }
    }

    pub(crate) fn record<T: Send + 'static>(
        &self,
        record: impl FnOnce() -> T + Send + 'static,
    ) -> Ticket<T> {
        let (send, receive) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            let _ = send.send(record());
        });
        if let Err(mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job)) =
            self.queue.try_send(job)
        {
            INLINE.fetch_add(1, Relaxed);
            job();
        }
        Ticket::Pending(receive)
    }
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| chosen(std::env::var("KELVAROQ_DEFERRED_RECORD").ok().as_deref()))
}

fn chosen(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(crate) fn wide() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DEFERRED_WIDE").map_or(true, |v| v.trim() != "0"))
}

pub(crate) fn keep_objects() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DEFERRED_KEEP_OBJECTS").map_or(true, |v| v.trim() != "0"))
}

pub(crate) fn resume_after_external() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DEFERRED_EXTERNAL_RESUME").is_ok_and(|v| v.trim() == "1"))
}

pub(crate) fn chunk() -> usize {
    static CHUNK: OnceLock<usize> = OnceLock::new();
    *CHUNK.get_or_init(|| {
        std::env::var("KELVAROQ_DEFERRED_CHUNK")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map_or(256, |n| n.clamp(16, 4096))
    })
}

pub(crate) struct Pool {
    queue: Option<mpsc::Sender<Job>>,
}

impl Pool {
    fn new(count: usize) -> Self {
        if count == 0 {
            return Self { queue: None };
        }
        let (queue, receiver) = mpsc::channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        let mut started = 0;
        for index in 0..count {
            let receiver = Arc::clone(&receiver);
            let thread = std::thread::Builder::new().name(format!("kelvaroq-stream-{index}"));
            let spawned = thread.spawn(move || {
                ON_WORKER.set(true);
                register(index);
                loop {
                    let next = receiver.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = next else { break };
                    job();
                }
            });
            started += usize::from(spawned.is_ok());
        }
        Self { queue: (started > 0).then_some(queue) }
    }

    pub(crate) fn run(&self, job: impl FnOnce() + Send + 'static) {
        let job: Job = Box::new(job);
        match &self.queue {
            Some(queue) => {
                if let Err(mpsc::SendError(job)) = queue.send(job) {
                    INLINE.fetch_add(1, Relaxed);
                    job();
                }
            }
            None => {
                INLINE.fetch_add(1, Relaxed);
                job();
            }
        }
    }
}

thread_local! {
    static ON_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SLOT: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

const RAISABLE: usize = 16;

struct Raise {
    handle: AtomicUsize,
    base: AtomicI32,
    raised: AtomicBool,
}

static RAISES: [Raise; RAISABLE] = [const {
    Raise { handle: AtomicUsize::new(0), base: AtomicI32::new(0), raised: AtomicBool::new(false) }
}; RAISABLE];

static RAISED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn demand_priority() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| demand_priority_of(std::env::var("KELVAROQ_STREAM_DEMAND_PRIORITY").ok().as_deref()))
}

fn demand_priority_of(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn register(index: usize) {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetThreadPriority};
    if index >= RAISABLE || !demand_priority() {
        return;
    }
    let mut handle: HANDLE = std::ptr::null_mut();
    let made = unsafe {
        let process = GetCurrentProcess();
        DuplicateHandle(process, GetCurrentThread(), process, &mut handle, 0, 0, DUPLICATE_SAME_ACCESS)
    };
    if made == 0 || handle.is_null() {
        return;
    }
    let slot = &RAISES[index];
    slot.base.store(unsafe { GetThreadPriority(GetCurrentThread()) }, Relaxed);
    slot.handle.store(handle as usize, std::sync::atomic::Ordering::Release);
    SLOT.set(index);
}

pub(crate) fn worker_slot() -> Option<usize> {
    let slot = SLOT.get();
    (slot < RAISABLE).then_some(slot)
}

pub(crate) fn raise_drainer(slot: usize) {
    use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
    let Some(r) = RAISES.get(slot) else { return };
    let handle = r.handle.load(std::sync::atomic::Ordering::Acquire);
    if handle == 0 || r.base.load(Relaxed) >= THREAD_PRIORITY_ABOVE_NORMAL || r.raised.swap(true, Relaxed) {
        return;
    }
    if unsafe { SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, THREAD_PRIORITY_ABOVE_NORMAL) } != 0 {
        RAISED.fetch_add(1, Relaxed);
    } else {
        r.raised.store(false, Relaxed);
    }
}

pub(crate) fn drain_ended() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
    let Some(r) = worker_slot().map(|slot| &RAISES[slot]) else { return };
    if r.raised.swap(false, Relaxed) {
        unsafe { SetThreadPriority(GetCurrentThread(), r.base.load(Relaxed)) };
    }
}

pub(crate) fn on_stream_worker() -> bool {
    ON_WORKER.get()
}

pub(crate) fn streams() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let usable = crate::platform::processors::usable();
        let pc = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
        let processors = sized_on(usable, pc);
        let count = stream_count(std::env::var("KELVAROQ_DEFERRED_WORKERS").ok().as_deref(), processors);
        tracing::info!(target: "kelvaroq_gpu::host", workers = count, processors, pc, chunk = chunk(), wide = wide(),
            "deferred list recording: stream workers, a third of the processors this process may run on");
        Pool::new(count)
    })
}

fn sized_on(usable: usize, pc: usize) -> usize {
    usable.min(pc.max(1))
}

fn stream_count(asked: Option<&str>, processors: usize) -> usize {
    asked.and_then(|v| v.trim().parse::<usize>().ok()).map_or((processors / 3).clamp(2, 6), |n| n.min(16))
}

pub(crate) fn workers() -> &'static Workers {
    static WORKERS: OnceLock<Workers> = OnceLock::new();
    WORKERS.get_or_init(|| Workers::new(2))
}

static RECORDED: AtomicU64 = AtomicU64::new(0);
static MIXED: AtomicU64 = AtomicU64::new(0);
static RECORD_NS: AtomicU64 = AtomicU64::new(0);
static JOIN_NS: AtomicU64 = AtomicU64::new(0);
static INLINE: AtomicU64 = AtomicU64::new(0);
static BEGUN: AtomicU64 = AtomicU64::new(0);
static CLOSED: AtomicU64 = AtomicU64::new(0);
static DIRECT_FIRST: AtomicU64 = AtomicU64::new(0);
static SECTIONS: AtomicU64 = AtomicU64::new(0);
static WORKER_COMMANDS: AtomicU64 = AtomicU64::new(0);
static INLINE_COMMANDS: AtomicU64 = AtomicU64::new(0);
static SYNC_NS: AtomicU64 = AtomicU64::new(0);
static HELPED: AtomicU64 = AtomicU64::new(0);
static KEPT_ON_TITLE: AtomicU64 = AtomicU64::new(0);
static CANDIDATES_DIRECT: AtomicU64 = AtomicU64::new(0);
static CANDIDATES_COMPUTE: AtomicU64 = AtomicU64::new(0);

type Sites = Mutex<Option<HashMap<(&'static str, u32), u64>>>;
static FALLBACK_SITES: Sites = Mutex::new(None);
static SECTION_SITES: Sites = Mutex::new(None);

fn note_site(sites: &Sites, site: &'static Location<'static>, what: &str) {
    static SEEN: Mutex<Option<std::collections::HashSet<(&'static str, u32)>>> = Mutex::new(None);
    let key = (site.file(), site.line());
    *sites.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).entry(key).or_insert(0) += 1;
    if SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key) {
        tracing::info!(target: "kelvaroq_gpu::host", site = format_args!("{}:{}", site.file(), site.line()),
            "deferred list recording: first {what}");
    }
}

fn take_sites(sites: &Sites, frames: f64) -> String {
    let Some(mut taken) = sites.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return String::new();
    };
    let mut sorted: Vec<_> = taken.drain().collect();
    sorted.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    sorted
        .iter()
        .take(4)
        .map(|((file, line), n)| {
            let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
            format!("{file}:{line} {:.2}", *n as f64 / frames)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn waited(started: Instant) {
    JOIN_NS.fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
}
pub(crate) fn begun() {
    BEGUN.fetch_add(1, Relaxed);
}
pub(crate) fn closed_deferred() {
    CLOSED.fetch_add(1, Relaxed);
    RECORDED.fetch_add(1, Relaxed);
}
pub(crate) fn fallback(site: &'static Location<'static>, captured: u64) {
    if captured > 0 {
        MIXED.fetch_add(1, Relaxed);
    } else {
        DIRECT_FIRST.fetch_add(1, Relaxed);
    }
    note_site(&FALLBACK_SITES, site, "end of a capture at a raw borrow");
}
pub(crate) fn native_section(site: &'static Location<'static>) {
    SECTIONS.fetch_add(1, Relaxed);
    note_site(&SECTION_SITES, site, "native section");
}
pub(crate) fn issued(commands: usize, started: Instant) {
    WORKER_COMMANDS.fetch_add(commands as u64, Relaxed);
    RECORD_NS.fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
}
pub(crate) fn inline(commands: usize) {
    INLINE_COMMANDS.fetch_add(commands as u64, Relaxed);
}
pub(crate) fn kept_on_title() {
    KEPT_ON_TITLE.fetch_add(1, Relaxed);
}
pub(crate) fn candidate_closed(compute: bool) {
    let counter = if compute { &CANDIDATES_COMPUTE } else { &CANDIDATES_DIRECT };
    counter.fetch_add(1, Relaxed);
}
pub(crate) fn helped() {
    HELPED.fetch_add(1, Relaxed);
}
pub(crate) fn synced(started: Instant) {
    SYNC_NS.fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
}

#[cfg(test)]
pub(crate) fn counts() -> [u64; 10] {
    [
        &BEGUN,
        &CLOSED,
        &MIXED,
        &DIRECT_FIRST,
        &SECTIONS,
        &WORKER_COMMANDS,
        &INLINE_COMMANDS,
        &CANDIDATES_DIRECT,
        &CANDIDATES_COMPUTE,
        &KEPT_ON_TITLE,
    ]
    .map(|n| n.load(Relaxed))
}

pub(crate) fn log(frames: f64) {
    if enabled() {
        let per = |n: &AtomicU64| n.swap(0, Relaxed) as f64 / frames;
        let ms = |n: &AtomicU64| n.swap(0, Relaxed) as f64 / frames / 1e6;
        let begun = BEGUN.swap(0, Relaxed);
        let closed = CLOSED.swap(0, Relaxed);
        let worker = WORKER_COMMANDS.swap(0, Relaxed);
        let inline = INLINE_COMMANDS.swap(0, Relaxed);
        let share = |part: u64, whole: u64| if whole == 0 { 0.0 } else { part as f64 / whole as f64 };
        let (lock_waits, lock_ms, lock_outside) = crate::host::queue_lock::take(frames);
        tracing::info!(target: "kelvaroq_gpu::host",
            lists_per_frame = per(&RECORDED),
            mixed_per_frame = per(&MIXED),
            begun_per_frame = begun as f64 / frames,
            deferred_per_frame = closed as f64 / frames,
            deferred_share = share(closed, begun),
            direct_first_per_frame = per(&DIRECT_FIRST),
            native_sections_per_frame = per(&SECTIONS),
            worker_commands_per_frame = worker as f64 / frames,
            inline_commands_per_frame = inline as f64 / frames,
            command_share = share(worker, worker + inline),
            inline_jobs_per_frame = per(&INLINE),
            record_ms_per_frame = ms(&RECORD_NS),
            sync_ms_per_frame = ms(&SYNC_NS),
            submit_join_ms_per_frame = ms(&JOIN_NS),
            helped_per_frame = per(&HELPED),
            raised_per_frame = per(&RAISED),
            kept_on_title_per_frame = per(&KEPT_ON_TITLE),
            candidates_direct_per_frame = per(&CANDIDATES_DIRECT),
            candidates_compute_per_frame = per(&CANDIDATES_COMPUTE),
            queue_lock_waits_per_frame = lock_waits,
            queue_lock_wait_ms_per_frame = lock_ms,
            queue_lock_outside_per_frame = lock_outside,
            fallback_sites = take_sites(&FALLBACK_SITES, frames),
            native_sites = take_sites(&SECTION_SITES, frames),
            "deferred list recording");
    }
}
