// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{Shader, pressure};
use super::host::{GraphicsState, HostPipeline};

pub(super) mod slow;

pub(super) mod retention;

mod busy;

pub(super) mod retry;

mod workers;

mod take;

mod placement;
pub(crate) mod zones;

pub(super) mod stalls;

pub(super) mod recent;

mod listed_ahead;

pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    queue_state: AtomicU8,
    made: OnceLock<Option<HostPipeline>>,
    zones: OnceLock<Box<zones::Track>>,
    retried: OnceLock<Box<HostPipeline>>,
    key: String,
    asked: AtomicU64,
    warmed: AtomicBool,
    kept_drawn: AtomicBool,
    noted_recent: AtomicBool,
    goes_without: OnceLock<bool>,
    went_without: AtomicBool,
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    base: Option<Arc<Pending>>,
    family: u64,
    ahead: AtomicBool,
    maker: AtomicU32,
    waiters: AtomicU32,
    raised: AtomicI32,
    slow: AtomicBool,
    live: bool,
}

unsafe impl Send for Pending {}
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let key = key_of(shaders.iter().map(|s| (s.stage, s.hash.as_str())), graphics.as_deref());
        let family = if ahead::on() { family_of(shaders.iter().map(|s| (s.stage, s.hash.as_str()))) } else { 0 };
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: OnceLock::new(),
            zones: OnceLock::new(),
            retried: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            kept_drawn: AtomicBool::new(false),
            noted_recent: AtomicBool::new(false),
            goes_without: OnceLock::new(),
            went_without: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            base: None,
            family,
            ahead: AtomicBool::new(false),
            maker: AtomicU32::new(0),
            waiters: AtomicU32::new(0),
            raised: AtomicI32::new(i32::MIN),
            slow: AtomicBool::new(false),
            live: false,
        }
    }

    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: OnceLock::new(),
            zones: OnceLock::new(),
            retried: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            kept_drawn: AtomicBool::new(false),
            noted_recent: AtomicBool::new(false),
            goes_without: OnceLock::new(),
            went_without: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            base: Some(base.clone()),
            family: base.family,
            ahead: AtomicBool::new(false),
            maker: AtomicU32::new(0),
            waiters: AtomicU32::new(0),
            raised: AtomicI32::new(i32::MIN),
            slow: AtomicBool::new(false),
            live: base.live,
        }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    #[cfg(test)]
    pub(crate) fn is_live(&self) -> bool {
        self.live
    }

    pub(super) fn available(&self) -> bool {
        matches!(self.made.get(), Some(Some(_))) || self.retried.get().is_some() || self.resident()
    }

    fn make(&self) -> bool {
        if self.finished() {
            return true;
        }
        let host = || {
            let began = slow::began();
            let made = match &self.base {
                None => HostPipeline::with_replacements(&self.shaders, self.graphics.as_deref(), false).ok(),
                Some(base) => {
                    let made = HostPipeline::with_replacements(&self.shaders, base.graphics.as_deref(), true).ok();
                    if let Some(p) = &made {
                        tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                        #[cfg(feature = "diagnostics")]
                        crate::submission::draw::quad_variant_made(p.quad_stage);
                    }
                    made
                }
            };
            if !self.live {
                slow::after(
                    began,
                    slow::place(),
                    &self.key,
                    self.base.as_ref().map(|b| b.key.as_str()),
                    self.shaders.iter().map(|s| (s.stage, s.hash.as_str())),
                    made.is_some(),
                    self.computes()
                        || self.asked.load(Ordering::Relaxed) != u64::MAX
                        || self.ahead.load(Ordering::Relaxed),
                );
            }
            made
        };
        let warming = !self.live
            && !self.computes()
            && !self.ahead.load(Ordering::Relaxed)
            && self.asked.load(Ordering::Relaxed) == u64::MAX
            && super::offline::warm(&self.key);
        let noted = self.warmed.load(Ordering::Relaxed);
        let injection = retry::Injection::begin(
            self.asked.load(Ordering::Relaxed) != u64::MAX
                || self.kept_drawn.load(Ordering::Relaxed),
        );
        let (mut made, passed) = super::blobs::unless_on_disk(warming, host);
        let mut blob = super::blobs::named();
        if passed {
            let released = {
                let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                let asked = self.asked.load(Ordering::Relaxed) != u64::MAX;
                if !asked {
                    self.warmed.store(true, Ordering::Relaxed);
                    self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
                }
                !asked
            };
            if released {
                let (lock, done) = &DONE;
                let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                done.notify_all();
                return true;
            }
            made = host();
            blob = super::blobs::named();
        }
        if pressure::take_deferred() {
            return false;
        }
        if made.is_some() && !self.computes() && !noted && !self.live {
            warm_skip::note(&self.key, blob.as_deref());
        }
        let refused = made.is_none();
        let for_memory = retry::refused_for_memory();
        let injected = injection.on();
        drop(injection);
        let compute = made.is_some() && self.computes();
        let keep = made.is_none() || compute || {
            let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            let asked = self.asked.load(Ordering::Relaxed) != u64::MAX || self.ahead.load(Ordering::Relaxed);
            if !asked {
                self.warmed.store(true, Ordering::Relaxed);
                self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
            }
            asked
        };
        if keep {
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            self.publish(made);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            super::shader_gate::release(&self.shaders, made);
        }
        if refused {
            retry::after_refusal(self, for_memory, injected);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
        true
    }

    fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::submission::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    fn graphics_state(&self) -> Option<&GraphicsState> {
        self.graphics.as_deref().or_else(|| self.base.as_deref().and_then(|b| b.graphics.as_deref()))
    }

    fn may_go_without(&self) -> bool {
        *self.goes_without.get_or_init(|| !self.lasting() && self.graphics_state().is_some_and(depth_tested))
    }

    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(graphics.map(|g| g.describe()).unwrap_or_default().as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

fn family_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>) -> u64 {
    let mut family = blake3::Hasher::new();
    for (stage, hash) in shaders {
        family.update(stage.as_bytes());
        family.update(hash.as_bytes());
    }
    let bytes: [u8; 8] = family.finalize().as_bytes()[..8].try_into().unwrap_or_default();
    u64::from_le_bytes(bytes)
}

#[cfg(feature = "diagnostics")]
fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::submission::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    if p.resident() {
        return None;
    }
    match p.made.get() {
        Some(Some(_)) => None,
        Some(None) if p.retried.get().is_some() => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn kept_counts() -> [u64; 3] {
    [KEPT_FOR_DRAWS.load(Ordering::Relaxed), KEPT_COMPUTE.load(Ordering::Relaxed), RELEASED.load(Ordering::Relaxed)]
}

static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

const WAIT_BUDGET: Duration = Duration::from_millis(500);

static WAITING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    let frame = crate::submission::frame::current();
    if !p.noted_recent.load(Ordering::Relaxed)
        && !p.noted_recent.swap(true, Ordering::Relaxed)
        && !p.live
    {
        recent::noted(p);
        if let Some(base) = &p.base
            && super::created::note_quad_at_first_draw()
        {
            super::created::note_quad(&base.key);
        }
    }
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        if !p.live {
            drawn::note(p);
            dispatched::note(p);
            super::manifest::session::asked(&p.key, p.base.as_ref().map(|b| b.key.as_str()));
            if let Some(base) = &p.base {
                super::created::note_quad(&base.key);
            }
            ahead::first_ask(p);
        }
        placement::lift(p);
    }
    if !p.finished() {
        if super::prepare::recording_only() && !p.computes() {
            return None;
        }
        start(p, REQUESTED);
        if pressure::expired() && !p.finished() {
            return None;
        }
        if waits_for_all() {
            if !(geometry_goes_on() && p.may_go_without()) {
                wait_for(p, frame);
            } else if !p.finished() {
                drawn::went_without(!p.went_without.swap(true, Ordering::Relaxed), p.kept_drawn.load(Ordering::Relaxed));
            }
        } else {
            wait(p, frame);
            if !p.finished() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
                wait_lasting(p, frame);
            }
        }
    }
    match p.made.get()? {
        Some(made) => Some(made),
        None => retry::made_again(p),
    }
}

fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed)"
        );
        on
    })
}

fn geometry_goes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PIPELINE_GEOMETRY_AHEAD").is_some_and(|v| v == "1");
        if on {
            tracing::info!(
                "pipelines: draws of depth-tested geometry go without their pipeline while it is made \
                 (KELVAROQ_PIPELINE_GEOMETRY_AHEAD=1)"
            );
        }
        on
    })
}

fn depth_tested(g: &GraphicsState) -> bool {
    g.target_set().rsplit(' ').next().is_some_and(|f| f != "0") && depth_test_on(&g.describe())
}

fn depth_test_on(description: &str) -> bool {
    const FIELD: &str = "DepthEnable: BOOL(";
    description
        .find(FIELD)
        .map(|at| &description[at + FIELD.len()..])
        .and_then(|rest| rest[..rest.find(')')?].parse::<i32>().ok())
        .is_some_and(|v| v != 0)
}

static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

fn feeds_always() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_D3D12_DEBUG").is_some()
            && std::env::var_os("KELVAROQ_D3D12_GBV").is_some()
    })
}

static IN_WAIT: AtomicU64 = AtomicU64::new(0);

struct Episode {
    began: Instant,
    frame: u64,
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    ended: Option<Instant>,
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = kelvaroq_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let made_here = claim(p).is_some_and(|_permit| {
        let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::PipelineMake, frame);
        make_here(p)
    });
    if !made_here {
        let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::PipelineWait, frame);
        let _waiting = boost::Waiting::begin(p);
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while !p.finished()
            && p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED
            && !pressure::expired()
        {
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    if waited >= SLOW_WAIT {
        slow_wait(p, waited, made_here, frame);
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

const SLOW_WAIT: Duration = Duration::from_millis(50);

fn wait_kind(p: &Pending) -> &'static str {
    if p.computes() {
        "compute"
    } else if p.lasting() {
        "bake"
    } else if p.graphics_state().is_some_and(depth_tested) {
        "depth-tested geometry"
    } else {
        "other graphics"
    }
}

fn slow_wait(p: &Pending, waited: Duration, made_here: bool, frame: u64) {
    if !p.live {
        stalls::note(p, waited, frame);
    }
    tracing::info!(
        ms = waited.as_millis() as u64,
        kind = wait_kind(p),
        targets = p.graphics_state().map_or(0, |g| g.targets.NumRenderTargets),
        made_here,
        frame,
        being_made = waiting(),
        first_shader = p.shaders.first().map_or("", |s| s.hash.as_str()),
        key = %p.key,
        background = p.ahead.load(Ordering::Relaxed),
        noted_ms = slow::noted_ms(&p.key).unwrap_or(0),
        "pipeline: a draw or dispatch waited for its pipeline"
    );
}

fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::debug!(
            frames_begun_meanwhile = crate::submission::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::submission::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("kelvaroq-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || feeds_always())
                {
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

static FEEDS: AtomicU64 = AtomicU64::new(0);

const LASTING_BANK: Duration = Duration::from_secs(8);

fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        queue.requested.push_front(p.clone());
    }
}

fn claim(p: &Pending) -> Option<pressure::Permit<'static>> {
    let limit = pressure::limit();
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if p.scheduled() || (state != QUEUED && state != REQUESTED) {
        return None;
    }
    let (_, permit) = pressure::take(limit, || {
        p.queue_state.store(MAKING, Ordering::Relaxed);
        Some(())
    })
    .ok()??;
    Some(permit)
}

fn make_here(p: &Arc<Pending>) -> bool {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    let began = Instant::now();
    let made = p.make();
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    if !made {
        put_back(p, false);
        return false;
    }
    zones::made_here(began.elapsed());
    drawn::made_here(p, began.elapsed());
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    start_made(p, began.elapsed());
    finished();
    true
}

static MADE_HERE: AtomicU64 = AtomicU64::new(0);
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

pub(crate) fn waited_for() -> u64 {
    busy::waited_for(WAITING.load(Ordering::Relaxed), IN_WAIT.load(Ordering::Relaxed))
}

static CLASS_NS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static CLASS_N: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn busy_line() {
    static SAID: Mutex<Option<Instant>> = Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let since = *said.get_or_insert_with(Instant::now);
    let over = since.elapsed();
    if over < Duration::from_secs(30) || CLASS_N.iter().all(|n| n.load(Ordering::Relaxed) == 0) {
        return;
    }
    *said = Some(Instant::now());
    drop(said);
    let by_class = std::array::from_fn(|i| {
        (Duration::from_nanos(CLASS_NS[i].swap(0, Ordering::Relaxed)), CLASS_N[i].swap(0, Ordering::Relaxed))
    });
    let background_left = {
        let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let others = queue.ahead.iter().filter(|p| p.queue_state.load(Ordering::Relaxed) == AHEAD).count();
        let slow = queue.ahead_slow.values().filter(|p| p.queue_state.load(Ordering::Relaxed) == AHEAD).count();
        (others + slow) as u64
    };
    let report = busy::Report {
        over,
        workers: WORKERS.load(Ordering::Relaxed),
        by_class,
        waited_for: WAITING.load(Ordering::Relaxed),
        background_left,
        title_waits: IN_WAIT.load(Ordering::Relaxed),
    };
    tracing::info!("{}{}", busy::text(&report), placement::said());
}

static STOPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn stop_making(limit: Duration) -> (u64, u64) {
    STOPPING.store(true, Ordering::Release);
    {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        AVAILABLE.notify_all();
    }
    let began = Instant::now();
    while making_now() > 0 && began.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
    (making_now(), began.elapsed().as_millis() as u64)
}

const LASTING_FRAME: Duration = Duration::from_secs(4);

fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = kelvaroq_tracy::zone!("pipeline: wait past the frame's budget");
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if p.computes() || !claim(p).is_some_and(|_permit| make_here(p)) {
        bump(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.finished();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let _waiting = boost::Waiting::begin(p);
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while !p.finished() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
}

pub(super) fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

pub(crate) fn shared_count() -> Option<usize> {
    Some(SHARED.try_lock().ok()?.as_ref().map_or(0, HashMap::len))
}

static LIVE: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    share_pending(p).0
}

fn share_pending(p: Pending) -> (Arc<Pending>, bool) {
    let live = p.live;
    let map = if live { &LIVE } else { &SHARED };
    let mut shared = map.lock().unwrap_or_else(|e| e.into_inner());
    let mut new = None;
    let p = shared
        .get_or_insert_with(HashMap::new)
        .entry(p.key.clone())
        .or_insert_with(|| {
            let p = Arc::new(p);
            new = Some(p.clone());
            p
        })
        .clone();
    drop(shared);
    let inserted = new.is_some();
    if let Some(new) = new
        && !live
    {
        ahead::note(&new);
    }
    (p, inserted)
}

#[cfg(test)]
pub(super) fn shared_where(key: &str) -> (bool, bool) {
    let has = |map: &Mutex<Option<HashMap<String, Arc<Pending>>>>| {
        map.lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|m| m.contains_key(key))
    };
    (has(&SHARED), has(&LIVE))
}

pub(super) fn live_form(base: &Pending, shaders: Vec<Arc<Shader>>, out: u8) -> Arc<Pending> {
    let mut p = Pending::new(shaders, base.graphics.clone());
    p.key = blake3::hash(format!("{} screen effects {out:x}", base.key).as_bytes()).to_hex()[..32]
        .to_owned();
    p.family = 0;
    p.live = true;
    shared(p)
}

fn queue(p: &Arc<Pending>) {
    if p.warmed.load(Ordering::Relaxed) {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

pub(crate) fn created(p: Pending) -> Arc<Pending> {
    if super::prepare::recording_only() {
        CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
        return shared(p);
    }
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(|| {
        if std::env::var_os("KELVAROQ_PIPELINE_PRECOMPILE").is_some_and(|v| v == "0") {
            tracing::info!("pipelines: menu warm-up disabled by KELVAROQ_PIPELINE_PRECOMPILE");
            LISTED_QUEUED.store(true, Ordering::Relaxed);
            drawn::queue_after_hold();
            progress();
        } else {
            listed();
        }
    });
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    if zones::route(&p) {
        return p;
    }
    if p.computes() || !zones::trained() {
        slow::first(&p);
    }
    if drawn::claim_for_later(&p) {
        return p;
    }
    if !p.warmed.load(Ordering::Relaxed) && (!launcher_ready() || !warm_skip::skips(&p)) {
        if deferred::leaves(&p) {
            return p;
        }
        queue(&p);
    }
    p
}

mod dispatched {
    use std::collections::HashSet;
    use std::io::Write;
    use std::sync::Mutex;

    use super::Pending;

    struct Noted {
        keys: HashSet<String>,
        file: Option<std::fs::File>,
    }

    static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

    pub(super) fn earlier() -> &'static HashSet<String> {
        static EARLIER: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
        EARLIER.get_or_init(|| {
            let mut keys = HashSet::new();
            let Some(dir) = super::super::blobs::dir() else { return keys };
            let mut folders = vec![dir.to_path_buf()];
            if let Some(Ok(entries)) = dir.parent().map(std::fs::read_dir) {
                folders.extend(entries.flatten().map(|e| e.path()).filter(|p| p != dir));
            }
            for folder in folders {
                if let Ok(text) = std::fs::read_to_string(folder.join("dispatched-keys.txt")) {
                    keys.extend(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned));
                }
            }
            keys
        })
    }

    pub(super) fn note(p: &Pending) {
        if !p.computes() {
            return;
        }
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let noted = noted.get_or_insert_with(|| {
            let path = super::super::blobs::dir().map(|d| d.join("dispatched-keys.txt"));
            let keys = path
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|text| text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
                .unwrap_or_default();
            let file = path.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
            Noted { keys, file }
        });
        if noted.keys.insert(p.key.clone())
            && let Some(f) = noted.file.as_mut()
        {
            let _ = writeln!(f, "{}", p.key);
        }
    }
}

mod deferred {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, OnceLock};

    use super::Pending;

    fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("KELVAROQ_PIPELINE_MANIFEST_HOLD").is_none_or(|v| v != "0");
            tracing::info!(
                on,
                "pipelines: the graphics pipelines the manifest does not mark, and the compute ones no run dispatched \
                 when it says which, are left to the launcher's preparation after the game: the menu's hold and the \
                 render phases wait for the marked ones (KELVAROQ_PIPELINE_MANIFEST_HOLD, =0 off)"
            );
            on
        })
    }

    static LEFT: AtomicU64 = AtomicU64::new(0);

    pub(super) fn leaves_compute(p: &Pending) -> bool {
        if !on() || !p.computes() || super::zones::opening_compute(p) {
            return false;
        }
        let Some(known) = super::super::manifest::play::in_play() else { return false };
        known.dispatch_known && !known.drawn_set.contains(&p.key) && !super::dispatched::earlier().contains(&p.key)
    }

    pub(super) fn leaves(p: &Arc<Pending>) -> bool {
        if !on() || p.base.is_some() {
            return false;
        }
        if p.queue_state.load(Ordering::Relaxed) != super::NOT_QUEUED {
            return true;
        }
        let Some(known) = super::super::manifest::play::in_play() else { return false };
        if p.computes() {
            if !leaves_compute(p) {
                return false;
            }
            if super::background::takes(p) {
                return true;
            }
        } else if known.drawn_set.contains(&p.key) || known.quads.contains(&p.key) {
            return false;
        }
        let n = LEFT.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_multiple_of(10_000) {
            tracing::info!(left = n, "pipelines: graphics pipelines the manifest does not mark, left to the launcher's preparation");
        }
        true
    }
}

fn start_set(p: &Pending) -> bool {
    if p.computes() {
        return !deferred::leaves_compute(p);
    }
    static QUADS: OnceLock<HashSet<String>> = OnceLock::new();
    let key = p.base.as_ref().map_or(&p.key, |b| &b.key);
    drawn::knows(key) || QUADS.get_or_init(quads_known).contains(key)
}

mod background {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    use super::{AVAILABLE, Pending, QUEUE};

    static QUEUED: AtomicU64 = AtomicU64::new(0);
    static QUEUED_SLOW: AtomicU64 = AtomicU64::new(0);

    pub(super) fn takes(p: &Arc<Pending>) -> bool {
        if !super::workers() || p.shaders.is_empty() || super::super::skipped_shader(&p.shaders).is_some() {
            return false;
        }
        let noted = super::slow::noted_ms(&p.key);
        let queued = {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            match noted {
                Some(ms) => queue.push_ahead_slow(p, ms),
                None => queue.push_ahead(p),
            }
        };
        if queued {
            AVAILABLE.notify_one();
            let (count, what) = if noted.is_some() {
                (&QUEUED_SLOW, "slow, at the head of the background")
            } else {
                (&QUEUED, "made in the background")
            };
            let n = count.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n.is_multiple_of(500) {
                tracing::info!(queued = n, "pipelines: compute pipelines no run dispatched, {what}");
            }
        }
        true
    }

    static PHASES_BUILT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    pub(super) fn phases_built() {
        PHASES_BUILT.store(true, Ordering::Relaxed);
        AVAILABLE.notify_all();
    }

    pub(super) fn phases_were_built() -> bool {
        PHASES_BUILT.load(Ordering::Relaxed)
    }

    pub(super) fn at_once() -> usize {
        let quarter = super::ahead::at_once();
        limit(
            quarter,
            phases_were_built(),
            crate::platform::compat::active(),
            || {
                let workers = super::allowed_workers();
                let free_gb = usize::try_from(available_mb() / 1024).unwrap_or(0);
                free_gb
                    .saturating_sub(4)
                    .clamp(1, workers.max(1))
                    .max(quarter)
            },
        )
    }

    fn limit(
        quarter: usize,
        in_world: bool,
        compat: bool,
        by_memory: impl FnOnce() -> usize,
    ) -> usize {
        if !in_world {
            quarter
        } else if compat {
            quarter.min(2)
        } else {
            by_memory()
        }
    }

    fn available_mb() -> u64 {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
            return 0;
        }
        m.ullAvailPhys >> 20
    }
}

pub(super) fn undispatched_hold_ms() -> u64 {
    slow::undispatched_hold_ms()
}

fn quads_known() -> HashSet<String> {
    let mut quads = super::created::quads();
    if let Some(shipped) = super::manifest::play::in_play() {
        quads.extend(shipped.quads.iter().cloned());
    }
    quads
}

fn launcher_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(super::offline::complete)
}

fn listed() {
    if !launcher_ready() {
        skip::ready();
        HOLD.store(true, Ordering::Relaxed);
        HELD.store(true, Ordering::Relaxed);
        crate::presentation::splash::open();
        warm_skip::hold_began();
    }
    let spawned = std::thread::Builder::new().name("kelvaroq-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        let list = super::created::list();
        let containers = super::created::containers();
        let quads = quads_known();
        let target_sets = super::created::variant_targets(&list, &quads);
        let [mut queued, mut variants, mut without_shader, mut skipped, mut left] = [0u64; 5];
        let mut resolution = super::created::Resolution::default();
        let mut pending = [0u64; 2];
        let mut register = |p| {
            let (p, inserted) = share_pending(p);
            pending[usize::from(inserted)] += 1;
            p
        };
        let compiled = super::blobs::MADE.load(Ordering::Relaxed);
        let loaded = super::blobs::LOADED.load(Ordering::Relaxed);
        let walk = Instant::now();
        for listed in &list {
            let Some(shaders) = listed.shaders(&containers, &mut resolution) else {
                without_shader += 1;
                continue;
            };
            let graphics = listed.graphics();
            let variant = graphics.as_ref().is_some_and(|g| target_sets.contains(&g.target_set()))
                && quads.contains(&listed.key());
            let p = register(Pending::new(shaders, graphics));
            if zones::route(&p) {
                continue;
            }
            if p.computes() || !zones::trained() {
                slow::first(&p);
            }
            if drawn::claim_for_later(&p) {
                continue;
            }
            if warm_skip::skips(&p) {
                skipped += 1;
            } else if deferred::leaves(&p) {
                left += 1;
                continue;
            } else {
                queue(&p);
                queued += 1;
            }
            if variant {
                let quad = register(Pending::quad_of(&p));
                if !warm_skip::skips(&quad) { queue(&quad); }
                variants += 1;
            }
        }
        let walked = walk.elapsed();
        let elapsed = began.elapsed();
        tracing::info!(
            listed = list.len(),
            queued,
            quad_mask_variants = variants,
            their_target_sets = target_sets.len(),
            without_a_stored_shader = without_shader,
            graphics_with_a_blob_not_queued = skipped,
            left_to_the_preparation = left,
            pending_created = pending[1],
            pending_reused = pending[0],
            compiled_during_walk = super::blobs::MADE.load(Ordering::Relaxed) - compiled,
            loaded_during_walk = super::blobs::LOADED.load(Ordering::Relaxed) - loaded,
            ms = elapsed.as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued (the graphics ones whose blob serves this host and translation are made at their first draw)"
        );
        resolution.report("listed", walked);
        let _ = LISTING.set([list.len() as u64, queued, variants, skipped, left, without_shader]);
        LISTED_QUEUED.store(true, Ordering::Release);
        if !HOLD.load(Ordering::Relaxed) {
            drawn::queue_after_hold();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

static HOLD: AtomicBool = AtomicBool::new(false);

static HELD: AtomicBool = AtomicBool::new(false);

pub(crate) fn held_once() -> bool {
    HELD.load(Ordering::Relaxed)
}

pub(crate) fn launch_prepared() -> bool {
    LISTED_QUEUED.load(Ordering::Relaxed)
        && !HOLD.load(Ordering::Relaxed)
        && drawn::queued()
        && WAITING.load(Ordering::Relaxed) == 0
}

pub(super) mod menu;

pub fn holding_input() -> bool {
    menu::blocked(false)
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

static AT_PHASES: AtomicBool = AtomicBool::new(false);

pub fn wait_until_all_made() {
    let began = Instant::now();
    listed_ahead::feed();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    while (WAITING.load(Ordering::Relaxed) > 0 || listed_ahead::feeding()) && !pressure::expired() {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    background::phases_built();
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        remaining = WAITING.load(Ordering::Relaxed),
        "pipelines: render phase wait ended"
    );
}

static FINISHED: AtomicU64 = AtomicU64::new(0);

static LISTING: OnceLock<[u64; 6]> = OnceLock::new();

pub(super) fn bench_fields() -> (String, u64) {
    let b = super::blobs::bench_counts();
    let w = boost::waits_since_start();
    let mut text = format!(
        "\"made\":{},\"made_by_title_threads\":{},\"queued\":{},\"making\":{},\"loaded\":{:?},\"compiled\":{:?},\"no_blob\":{},\"damaged\":{},\"title_waits\":{},\"title_wait_us\":{},\"title_wait_max_us\":{}",
        FINISHED.load(Ordering::Relaxed),
        MADE_HERE.load(Ordering::Relaxed),
        WAITING.load(Ordering::Relaxed),
        making_now(),
        b.loaded,
        b.compiled,
        b.absent,
        b.damaged,
        w[0],
        w[1],
        w[2]
    );
    if let Some([listed, queued, variants, with_blob, left, without_shader]) = LISTING.get().copied() {
        text.push_str(&format!(
            ",\"cache_listed\":{listed},\"cache_queued\":{queued},\"cache_quad_variants\":{variants},\"cache_with_blob\":{with_blob},\"cache_left_to_preparation\":{left},\"cache_without_shader\":{without_shader}"
        ));
    }
    (text, b.compiled.iter().map(|kind| kind[0]).sum())
}

static FIRST_QUEUED: OnceLock<Instant> = OnceLock::new();

static START_SEEN: Mutex<super::time_left::TimeLeft> = Mutex::new(super::time_left::TimeLeft::new());

fn start_made(p: &Pending, took: Duration) {
    let cost = slow::noted_ms(&p.key).map_or(0, |ms| u32::try_from(ms).unwrap_or(u32::MAX));
    let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
    START_SEEN.lock().unwrap_or_else(|e| e.into_inner()).made(cost, ms);
}

pub(crate) fn start_time_left() -> Option<Duration> {
    static LAST: Mutex<Option<(Instant, Option<Duration>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, left)) = *last
        && at.elapsed() < Duration::from_secs(1)
    {
        return left;
    }
    let Some(began) = FIRST_QUEUED.get() else {
        *last = Some((Instant::now(), None));
        return None;
    };
    let (costed_ms, costed) = {
        let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        queue
            .slow
            .iter()
            .filter(|(_, p)| p.queue_state.load(Ordering::Relaxed) == REQUESTED)
            .fold((0u64, 0usize), |(ms, n), ((std::cmp::Reverse(cost), _), _)| (ms + cost, n + 1))
    };
    let waiting = usize::try_from(WAITING.load(Ordering::Relaxed)).unwrap_or(usize::MAX);
    let work = super::time_left::Work { costed_ms, costed, others: waiting.saturating_sub(costed) };
    let left = START_SEEN.lock().unwrap_or_else(|e| e.into_inner()).left(began.elapsed().as_secs_f64(), work, allowed_workers());
    *last = Some((Instant::now(), left));
    left
}

pub(super) fn splash_counts() -> (u64, u64) {
    let made = FINISHED.load(Ordering::Relaxed);
    (made, made + WAITING.load(Ordering::Relaxed))
}

fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

fn progress() {
    let spawned = std::thread::Builder::new().name("kelvaroq-pipelines-progress".into()).spawn(|| {
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut monitor = zones::Monitor::default();
        loop {
            if zones::observing() {
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_millis(50));
                    monitor.tick();
                }
            } else {
                std::thread::sleep(Duration::from_millis(250));
            }
            if HOLD.load(Ordering::Relaxed)
                && (skip::asked() || (WAITING.load(Ordering::Relaxed) != 0 && pressure::expired()))
            {
                let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
                HOLD.store(false, Ordering::Relaxed);
                tracing::info!(
                    made,
                    left = WAITING.load(Ordering::Relaxed),
                    memory = pressure::expired(),
                    "pipelines: input resumed with work still queued"
                );
                warm_skip::hold_ended(made);
                drawn::queue_after_hold();
            }
            if WAITING.load(Ordering::Relaxed) != 0 {
                empty_since = None;
                continue;
            }
            let since = *empty_since.get_or_insert_with(Instant::now);
            if HOLD.load(Ordering::Relaxed) && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
                HOLD.store(false, Ordering::Relaxed);
                tracing::info!(made, "pipelines: every queued one is made, the title gets its input");
                warm_skip::hold_ended(made);
                drawn::queue_after_hold();
            }
            if !HOLD.load(Ordering::Relaxed) {
                batch_from = FINISHED.load(Ordering::Relaxed);
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        HOLD.store(false, Ordering::Relaxed);
    }
}

static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(super) fn created_counts() -> (u64, u64) {
    (CREATED[0].load(Ordering::Relaxed), CREATED[1].load(Ordering::Relaxed))
}

fn wait(p: &Arc<Pending>, frame: u64) {
    let _zone = kelvaroq_tracy::zone!("pipeline: wait in the frame's budget");
    static SPENT: Mutex<Budget> = Mutex::new(Budget::NONE);
    let (charged, left) = SPENT.lock().unwrap_or_else(|e| e.into_inner()).take(frame, one_budget());
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if p.computes() || !claim(p).is_some_and(|_permit| make_here(p)) {
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    SPENT.lock().unwrap_or_else(|e| e.into_inner()).give_back(charged, left - waited);
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(
        crate::diag::copy_counts::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

struct Budget {
    frame: Option<u64>,
    spent: Duration,
}

impl Budget {
    const NONE: Budget = Budget { frame: None, spent: Duration::ZERO };

    fn take(&mut self, frame: u64, one_budget: bool) -> (u64, Duration) {
        let newer = self.frame.is_none_or(|newest| frame > newest);
        if newer || (!one_budget && self.frame != Some(frame)) {
            (self.frame, self.spent) = (Some(frame), Duration::ZERO);
        }
        let left = WAIT_BUDGET.saturating_sub(self.spent);
        self.spent += left;
        (self.frame.unwrap_or(frame), left)
    }

    fn give_back(&mut self, charged: u64, unused: Duration) {
        if self.frame == Some(charged) {
            self.spent = self.spent.saturating_sub(unused);
        }
    }
}

fn one_budget() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PIPELINE_WAIT_ONE_BUDGET").is_none_or(|v| v.to_str().map(str::trim) != Some("0"));
        tracing::info!(
            on,
            "pipelines: a wait of an older frame takes from the newest frame's budget, never starts it over \
             (KELVAROQ_PIPELINE_WAIT_ONE_BUDGET=0: it starts one of its own, as before)"
        );
        on
    })
}

const NOT_QUEUED: u8 = 0;
const AHEAD: u8 = 1;
const QUEUED: u8 = 2;
const REQUESTED: u8 = 3;
const MAKING: u8 = 4;

struct Queue {
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    slow: std::collections::BTreeMap<(std::cmp::Reverse<u64>, u64), Arc<Pending>>,
    slow_seq: u64,
    ahead: VecDeque<Arc<Pending>>,
    nearby: VecDeque<Arc<Pending>>,
    ahead_now: usize,
    ahead_slow: std::collections::BTreeMap<(std::cmp::Reverse<u64>, u64), Arc<Pending>>,
    translating: std::collections::BTreeMap<usize, u32>,
}

const LOOK_PAST: usize = 256;

fn new_shaders(p: &Pending) -> impl Iterator<Item = usize> + '_ {
    p.shaders.iter().filter(|s| s.translated.get().is_none()).map(|s| Arc::as_ptr(s) as usize)
}

fn shader_spread() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PIPELINE_SHADER_SPREAD").is_none_or(|v| v.to_str().map(str::trim) != Some("0"));
        tracing::info!(
            on,
            "pipelines: a worker passes over a queued pipeline whose new shader another worker translates, for one of              the next {LOOK_PAST} that needs none (KELVAROQ_PIPELINE_SHADER_SPREAD=0: taken in their order, as before)"
        );
        on
    })
}

struct Translating(Vec<usize>);

impl Drop for Translating {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done_making(&self.0);
        }
    }
}

impl Queue {
    const fn new() -> Self {
        Self {
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            slow: std::collections::BTreeMap::new(),
            slow_seq: 0,
            ahead: VecDeque::new(),
            nearby: VecDeque::new(),
            ahead_now: 0,
            ahead_slow: std::collections::BTreeMap::new(),
            translating: std::collections::BTreeMap::new(),
        }
    }

    fn take_queued(&mut self) -> Option<Arc<Pending>> {
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        if !self.translating.is_empty() && shader_spread() {
            let free = self.queued.iter().take(LOOK_PAST).position(|p| {
                p.queue_state.load(Ordering::Relaxed) == QUEUED
                    && !new_shaders(p).any(|s| self.translating.contains_key(&s))
            });
            if let Some(at) = free {
                return self.queued.remove(at);
            }
        }
        self.queued.pop_front()
    }

    fn note_making(&mut self, p: &Pending) -> Translating {
        if !shader_spread() {
            return Translating(Vec::new());
        }
        let new: Vec<usize> = new_shaders(p).collect();
        for &s in &new {
            *self.translating.entry(s).or_insert(0) += 1;
        }
        Translating(new)
    }

    fn done_making(&mut self, shaders: &[usize]) {
        for s in shaders {
            if let Some(n) = self.translating.get_mut(s) {
                *n -= 1;
                if *n == 0 {
                    self.translating.remove(s);
                }
            }
        }
    }

    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else {
            self.queued.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED || prev == AHEAD)
    }

    fn push_slow(&mut self, p: &Arc<Pending>, ms: u64) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= REQUESTED {
            return None;
        }
        p.queue_state.store(REQUESTED, Ordering::Relaxed);
        self.slow_seq += 1;
        self.slow.insert((std::cmp::Reverse(ms), self.slow_seq), p.clone());
        Some(prev == NOT_QUEUED || prev == AHEAD)
    }

    fn push_ahead_slow(&mut self, p: &Arc<Pending>, ms: u64) -> bool {
        if p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED || p.finished() {
            return false;
        }
        p.ahead.store(true, Ordering::Relaxed);
        p.queue_state.store(AHEAD, Ordering::Relaxed);
        self.slow_seq += 1;
        self.ahead_slow.insert((std::cmp::Reverse(ms), self.slow_seq), p.clone());
        true
    }

    fn push_ahead(&mut self, p: &Arc<Pending>) -> bool {
        Self::push_background(&mut self.ahead, p)
    }

    fn push_background(jobs: &mut VecDeque<Arc<Pending>>, p: &Arc<Pending>) -> bool {
        if p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED || p.finished() {
            return false;
        }
        p.ahead.store(true, Ordering::Relaxed);
        p.queue_state.store(AHEAD, Ordering::Relaxed);
        jobs.push_back(p.clone());
        true
    }

    fn has_work(&self) -> bool {
        !(self.requested.is_empty()
            && self.slow.is_empty()
            && self.queued.is_empty()
            && self.nearby.is_empty()
            && self.ahead.is_empty()
            && self.ahead_slow.is_empty())
    }

    fn pop(&mut self) -> Option<(Arc<Pending>, bool)> {
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED)
            .or_else(|| {
                std::iter::from_fn(|| self.slow.pop_first().map(|(_, p)| p))
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED)
            });
        let p = requested.or_else(|| self.take_queued());
        if let Some(p) = p {
            p.queue_state.store(MAKING, Ordering::Relaxed);
            return Some((p, false));
        }
        if self.ahead_now >= background::at_once() {
            return None;
        }
        let p = std::iter::from_fn(|| self.nearby.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == AHEAD)
            .or_else(|| {
                std::iter::from_fn(|| self.ahead_slow.pop_first().map(|(_, p)| p))
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == AHEAD)
            })
            .or_else(|| {
                std::iter::from_fn(|| self.ahead.pop_front()).find(|p| p.queue_state.load(Ordering::Relaxed) == AHEAD)
            })?;
        p.queue_state.store(MAKING, Ordering::Relaxed);
        self.ahead_now += 1;
        Some((p, true))
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

fn put_back(p: &Arc<Pending>, ahead: bool) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if queue.restore(p, ahead) {
        PEAK.fetch_max(
            WAITING.fetch_add(1, Ordering::Relaxed) + 1,
            Ordering::Relaxed,
        );
    }
    AVAILABLE.notify_one();
}

impl Queue {
    fn restore(&mut self, p: &Arc<Pending>, ahead: bool) -> bool {
        if ahead {
            self.ahead_now -= 1;
        }
        let asked = p.asked.load(Ordering::Relaxed) != u64::MAX;
        if ahead && !asked {
            p.queue_state.store(AHEAD, Ordering::Relaxed);
            self.ahead.push_back(p.clone());
        } else if asked || p.slow.load(Ordering::Relaxed) {
            p.queue_state.store(REQUESTED, Ordering::Relaxed);
            self.requested.push_back(p.clone());
        } else {
            p.queue_state.store(QUEUED, Ordering::Relaxed);
            self.queued.push_back(p.clone());
        }
        ahead && asked
    }
}

fn without_workers(p: &Pending) {
    let Ok(Some(((), _permit))) = pressure::take(pressure::limit(), || {
        p.queue_state
            .compare_exchange(NOT_QUEUED, MAKING, Ordering::Relaxed, Ordering::Relaxed)
            .ok()
            .map(|_| ())
    }) else {
        return;
    };
    if !p.make() {
        p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        DONE.1.notify_all();
    }
}

fn start(p: &Arc<Pending>, priority: u8) {
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        without_workers(p);
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
            FIRST_QUEUED.get_or_init(Instant::now);
        }
        AVAILABLE.notify_one();
    }
}

pub(super) fn start_slow(p: &Arc<Pending>, ms: u64) {
    if !workers() {
        without_workers(p);
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push_slow(p, ms) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
            FIRST_QUEUED.get_or_init(Instant::now);
        }
        AVAILABLE.notify_one();
    }
}

static ALLOWED_NOW: AtomicUsize = AtomicUsize::new(usize::MAX);

enum Next {
    Take(Arc<Pending>, bool, Translating, pressure::Permit<'static>),
    Gate,
    Again,
    End,
}

fn next(worker: usize) -> Next {
    let turn = take::Turn { queue: &QUEUE, available: &AVAILABLE, allowed: &ALLOWED_NOW, poll: GATE_POLL };
    let ended = || {
        if STOPPING.load(Ordering::Acquire) {
            Some(take::Look::Stop)
        } else if leaving(worker) {
            Some(take::Look::End)
        } else {
            None
        }
    };
    let limit = pressure::limit();
    let pop = |queue: &mut Queue| {
        if !queue.has_work() {
            return None;
        }
        pressure::take(limit, || {
            let (p, made_ahead) = queue.pop()?;
            let translating = queue.note_making(&p);
            Some((p, made_ahead, translating))
        })
        .transpose()
    };
    match turn.look(worker, workers::take_recheck_on() || zones::active(), ended, pop, Queue::has_work) {
        take::Look::Take(Ok(((p, ahead, shaders), permit))) => Next::Take(p, ahead, shaders, permit),
        take::Look::Take(Err(pressure::Blocked::Refresh)) => Next::Again,
        take::Look::Take(Err(pressure::Blocked::Full)) => Next::Gate,
        take::Look::Gate => Next::Gate,
        take::Look::Again => Next::Again,
        take::Look::End => Next::End,
        take::Look::Stop => loop {
            std::thread::park();
        },
    }
}

fn leaving(worker: usize) -> bool {
    let plan = worker_plan();
    !plan.forced
        && background::phases_were_built()
        && workers::world_exit_on()
        && workers::leaves(worker, workers::steady(logical(), plan.most), true)
}

fn world_most(plan: Workers) -> usize {
    if !plan.forced && background::phases_were_built() && workers::world_exit_on() {
        workers::steady(logical(), plan.most)
    } else {
        plan.most
    }
}

fn memory_floor() -> bool {
    if !workers::floor_on() {
        return false;
    }
    static FLOOR: Mutex<(bool, Option<Instant>)> = Mutex::new((false, None));
    static SAID: AtomicU64 = AtomicU64::new(0);
    let mut floor = FLOOR.lock().unwrap_or_else(|e| e.into_inner());
    if floor.1.is_some_and(|at| at.elapsed() < FLOOR_EVERY) {
        return floor.0;
    }
    let available = workers_available_mb().unwrap_or(u64::MAX >> 20);
    let margin = crate::memory::commit::room().margin_mb;
    let held = workers::floor_holds(floor.0, available, margin);
    if held != floor.0 && SAID.fetch_add(1, Ordering::Relaxed) < 32 {
        if held {
            tracing::warn!(
                available_mb = available,
                commit_margin_mb = margin,
                "host pipeline workers: memory low; those past the least wait before taking a pipeline \
                 (KELVAROQ_PIPELINE_MEMORY_FLOOR)"
            );
        } else {
            tracing::info!(
                available_mb = available,
                commit_margin_mb = margin,
                "host pipeline workers: memory back; the workers at work grow again by the free memory"
            );
        }
    }
    *floor = (held, Some(Instant::now()));
    held
}

const FLOOR_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Workers {
    pub most: usize,
    pub start: usize,
    pub forced: bool,
}

pub(super) fn worker_plan() -> Workers {
    *PLAN.get_or_init(|| {
        let logical = crate::platform::processors::usable();
        let asked = std::env::var("KELVAROQ_PIPELINE_WORKERS").ok();
        if let Some(n) = forced_workers(asked.as_deref()) {
            let card_workers = super::guard::workers_for_card(n);
            let workers = pressure::workers(card_workers);
            let card = super::guard::card_cap();
            tracing::info!(
                workers,
                asked = n,
                logical,
                bound = if workers < card_workers { "memory" } else if workers < n { "card_cap" } else { "forced" },
                card_cap = card.map_or(0, |c| c.cap),
                card_vendor = card.map_or("none", |_| super::guard::CardCap::VENDOR),
                card_arch = card.map_or("none", |c| c.arch.name()),
                card_cap_reason = card.map_or("none", |c| c.reason()),
                "host pipeline workers: forced (KELVAROQ_PIPELINE_WORKERS), whatever the free memory"
            );
            return Workers { most: workers, start: workers, forced: true };
        }
        let available = workers_available_mb();
        let kept = workers_kept_mb();
        let by_memory = workers_within(logical, available, kept);
        let caps = crate::memory::commit::caps();
        let budget = caps.map(|c| c.worker_bound(kept));
        let most = pressure::workers(workers_of(logical, None));
        let automatic = Workers {
            most,
            start: within_commit(by_memory, commit_bound(IN_GAME, budget)).min(most),
            forced: false,
        };
        let ceiling = if env_workers(asked.as_deref()).is_some() { 0 } else { WORKER_SETTING.load(Ordering::Relaxed) };
        let plan = capped(automatic, ceiling);
        if plan != automatic {
            tracing::info!(
                ceiling,
                automatic_most = automatic.most,
                automatic_start = automatic.start,
                "host pipeline workers: held to graphics.json's pipeline_workers (the in-game shader compilers)"
            );
        }
        let card = super::guard::card_cap();
        tracing::info!(
            workers = plan.start,
            most = plan.most,
            logical,
            available_mb = available.unwrap_or(0),
            kept_mb = kept,
            emulated_mb = emulated_mb().unwrap_or(0),
            bound = bound_with_commit(
                plan.start,
                by_memory,
                plan.most,
                card.map(|c| c.cap),
                uncapped_most(logical),
                caps.zip(budget).is_some_and(|(c, (_, mb))| mb < c.room.margin_mb),
            ),
            card_cap = card.map_or(0, |c| c.cap),
            card_vendor = card.map_or("none", |_| super::guard::CardCap::VENDOR),
            card_arch = card.map_or("none", |c| c.arch.name()),
            card_cap_reason = card.map_or("none", |c| c.reason()),
            commit_margin_mb = caps.map_or(0, |c| c.room.margin_mb),
            commit_cap = budget.map_or(0, |b| b.0),
            worker_budget_mb = budget.map_or(0, |b| b.1),
            "host pipeline workers: the logical processors less two, no more than the free memory allows \
             ({MB_PER_WORKER} MB each beside the part kept free) nor the worker budget (one per {} MB, one at least; \
             commit_cap 0: no such bound), measured again every 2 s",
            crate::memory::commit::MB_PER_WORKER
        );
        plan
    })
}

fn workers_bound(allowed: usize, most: usize, card_cap: Option<usize>, uncapped: usize) -> &'static str {
    if allowed < most {
        "memory"
    } else if card_cap.is_some_and(|cap| most == cap && uncapped > cap) {
        "card_cap"
    } else {
        "cores"
    }
}

fn within_commit(by_memory: usize, by_commit: Option<usize>) -> usize {
    by_commit.map_or(by_memory, |c| by_memory.min(c.max(1)))
}

pub(super) const IN_GAME: usize = 0;
pub(super) const PREPARATION: usize = 1;
static COMMIT_HELD: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

pub(super) fn commit_bound(who: usize, caps: Option<(usize, u64)>) -> Option<usize> {
    let (plain, budget_mb) = caps?;
    if !workers::take_recheck_on() {
        return Some(plain);
    }
    let held = &COMMIT_HELD[who];
    let bound = workers::commit_bound(
        held.load(Ordering::Relaxed),
        plain,
        budget_mb,
        crate::memory::commit::MB_PER_WORKER,
    );
    held.store(bound, Ordering::Relaxed);
    Some(bound)
}

fn bound_with_commit(
    allowed: usize,
    by_memory: usize,
    most: usize,
    card_cap: Option<usize>,
    uncapped: usize,
    ram_binds: bool,
) -> &'static str {
    if allowed < by_memory && !ram_binds {
        "commit"
    } else {
        workers_bound(allowed, most, card_cap, uncapped)
    }
}

fn uncapped_most(logical: usize) -> usize {
    logical.saturating_sub(2).clamp(2, 32)
}

fn logical() -> usize {
    crate::platform::processors::usable()
}

pub(super) fn worker_count() -> usize {
    worker_plan().start
}

fn forced_workers(value: Option<&str>) -> Option<usize> {
    env_workers(value).filter(|&n| n > 0)
}

fn env_workers(value: Option<&str>) -> Option<usize> {
    value?.trim().parse::<usize>().ok().map(|n| n.min(32))
}

static PLAN: OnceLock<Workers> = OnceLock::new();

static WORKER_SETTING: AtomicUsize = AtomicUsize::new(0);

pub fn set_worker_setting(n: usize) {
    WORKER_SETTING.store(n, Ordering::Relaxed);
    if let Some(plan) = PLAN.get()
        && !plan.forced
        && capped(*plan, n) != *plan
    {
        tracing::info!(asked = n, most = plan.most, "host pipeline workers: started already; pipeline_workers waits for the next start");
    }
}

pub fn workers_forced() -> Option<usize> {
    env_workers(std::env::var("KELVAROQ_PIPELINE_WORKERS").ok().as_deref())
}

fn capped(plan: Workers, ceiling: usize) -> Workers {
    if ceiling == 0 || plan.forced {
        return plan;
    }
    Workers { most: plan.most.min(ceiling), start: plan.start.min(ceiling), forced: false }
}

pub(super) fn workers_of(logical: usize, available: Option<u64>) -> usize {
    workers_within(logical, available, MB_KEPT_FREE)
}

fn workers_within(logical: usize, available: Option<u64>, kept: u64) -> usize {
    let by_memory = available.map_or(usize::MAX, |mb| (mb.saturating_sub(kept) / MB_PER_WORKER) as usize);
    super::guard::workers_for_card(logical.saturating_sub(2).min(by_memory).clamp(2, 32))
}

pub(super) fn allowed_workers() -> usize {
    let allowed = zones::worker_limit(measure_allowed_workers());
    ALLOWED_NOW.store(allowed, Ordering::Release);
    allowed
}

fn measure_allowed_workers() -> usize {
    let plan = worker_plan();
    let floor = memory_floor();
    if plan.forced {
        return if floor { workers::under_floor(plan.most, plan.most) } else { plan.most };
    }
    let world = world_most(plan);
    static NOW: Mutex<Option<(Instant, usize)>> = Mutex::new(None);
    static SAID: Mutex<Option<Instant>> = Mutex::new(None);
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let (at, allowed) = *now.get_or_insert_with(|| (Instant::now(), plan.start));
    if floor {
        let mut held = workers::under_floor(allowed, plan.most);
        if held > 1
            && crate::memory::commit::physical_budgets_on()
            && let Some(c) = crate::memory::commit::caps()
        {
            held = held.min(c.worker_bound(workers_kept_mb()).0);
        }
        *now = Some((Instant::now(), held));
        return held.min(world);
    }
    if at.elapsed() < MEMORY_EVERY {
        return allowed.min(world);
    }
    let free = workers_available_mb().unwrap_or(u64::MAX >> 20);
    let kept = workers_kept_mb();
    let by_memory = next_workers(allowed, free, kept, MB_PER_WORKER, plan.most);
    let caps = crate::memory::commit::caps();
    let budget = caps.map(|c| c.worker_bound(kept));
    let next = within_commit(by_memory, commit_bound(IN_GAME, budget));
    if next != allowed {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            *said = Some(Instant::now());
            let bound = bound_with_commit(
                next,
                by_memory,
                plan.most,
                super::guard::card_cap().map(|c| c.cap),
                uncapped_most(logical()),
                caps.zip(budget)
                    .is_some_and(|(c, (_, mb))| mb < c.room.margin_mb),
            );
            tracing::info!(
                workers = next,
                before = allowed,
                most = plan.most,
                free_mb = free,
                commit_margin_mb = caps.map_or(0, |c| c.room.margin_mb),
                commit_cap = budget.map_or(0, |b| b.0),
                worker_budget_mb = budget.map_or(0, |b| b.1),
                bound,
                "host pipeline workers: the memory budget changed the workers at work (one per {} MB at most, \
                 KELVAROQ_COMMIT_MARGIN_CAPS; commit_cap 0: off)",
                crate::memory::commit::MB_PER_WORKER
            );
        }
    }
    *now = Some((Instant::now(), next));
    next.min(world)
}

const MEMORY_EVERY: Duration = Duration::from_secs(2);
const GATE_POLL: Duration = Duration::from_millis(200);

fn next_workers(allowed: usize, free_mb: u64, kept_mb: u64, per_mb: u64, most: usize) -> usize {
    let least = 2.min(most.max(1));
    let most = most.max(least);
    if free_mb < kept_mb {
        allowed.saturating_sub(1).clamp(least, most)
    } else if free_mb >= kept_mb + per_mb {
        (allowed + 1).clamp(least, most)
    } else {
        allowed.clamp(least, most)
    }
}

const MB_PER_WORKER: u64 = 256;
const MB_KEPT_FREE: u64 = 4096;
const MB_KEPT_FREE_SMALL: u64 = 3072;
pub(super) const SMALL_PC_MB: u64 = 16 * 1024 + 512;

fn kept_free(total_mb: u64) -> u64 {
    if total_mb > 0 && total_mb <= SMALL_PC_MB { MB_KEPT_FREE_SMALL } else { MB_KEPT_FREE }
}

pub(super) fn emulated_mb() -> Option<u64> {
    static N: OnceLock<Option<u64>> = OnceLock::new();
    *N.get_or_init(|| {
        let n = std::env::var("KELVAROQ_RAM_EMULATE_MB").ok()?.trim().parse::<u64>().ok()?;
        (n > 0).then_some(n)
    })
}

pub(super) const EMULATED_OTHERS_MB: u64 = 3584;

fn seen_available(real: Option<u64>, emulated: Option<u64>, working_set_mb: u64) -> Option<u64> {
    let Some(total) = emulated else { return real };
    let seen = total.saturating_sub(EMULATED_OTHERS_MB).saturating_sub(working_set_mb);
    Some(real.map_or(seen, |real| real.min(seen)))
}

fn workers_available_mb() -> Option<u64> {
    let emulated = emulated_mb();
    let working_set = if emulated.is_some() { working_set_mb() } else { 0 };
    seen_available(available_mb(), emulated, working_set)
}

fn workers_kept_mb() -> u64 {
    static KEPT: OnceLock<Option<u64>> = OnceLock::new();
    let set = *KEPT.get_or_init(|| kept_override(std::env::var("KELVAROQ_MENU_KEPT_MB").ok().as_deref()));
    set.unwrap_or_else(|| kept_free(workers_total_mb()))
}

fn kept_override(value: Option<&str>) -> Option<u64> {
    let n = value?.trim().parse::<u64>().ok()?;
    (n > 0).then(|| n.clamp(512, 16 * 1024))
}

fn workers_total_mb() -> u64 {
    emulated_mb().unwrap_or_else(total_mb)
}

fn working_set_mb() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    c.WorkingSetSize as u64 >> 20
}

pub(super) fn total_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 { m.ullTotalPhys >> 20 } else { 0 }
}

fn available_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullAvailPhys >> 20)
}

fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let workers = worker_plan().most;
        tracing::info!(workers, at_work = worker_count(), "host pipeline workers: started");
        for i in 0..workers {
            let spawned = std::thread::Builder::new()
                .name(format!("kelvaroq-pipelines-{i}"))
                .spawn(move || {
                    super::blobs::on_compiler_thread();
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    let mut asked = None;
                    loop {
                        if leaving(i) {
                            worker_ends(i);
                            return;
                        }
                        if i >= allowed_workers() {
                            std::thread::sleep(GATE_POLL);
                            continue;
                        }
                        let since = *asked.get_or_insert_with(Instant::now);
                        let (p, made_ahead, translating, permit) = match next(i) {
                            Next::Take(p, made_ahead, translating, permit) => (p, made_ahead, translating, permit),
                            Next::Gate => {
                                std::thread::sleep(GATE_POLL);
                                continue;
                            }
                            Next::Again => continue,
                            Next::End => {
                                worker_ends(i);
                                return;
                            }
                        };
                        asked = None;
                        let began = Instant::now();
                        let asked_for =
                            p.kept_drawn.load(Ordering::Relaxed) || p.asked.load(Ordering::Relaxed) != u64::MAX;
                        let class = busy::class_of(made_ahead, p.slow.load(Ordering::Relaxed), asked_for) as usize;
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        boost::worker_takes(&p);
                        placement::worker_takes(&p, asked_for);
                        let made = p.make();
                        drop(translating);
                        placement::worker_leaves(&p);
                        boost::worker_leaves(&p);
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        drop(permit);
                        if !made {
                            put_back(&p, made_ahead);
                            std::thread::sleep(GATE_POLL);
                            continue;
                        }
                        let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
                        WORKER_NS[0].fetch_add(ns(began - since), Ordering::Relaxed);
                        WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                        CLASS_NS[class].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                        CLASS_N[class].fetch_add(1, Ordering::Relaxed);
                        if made_ahead {
                            ahead::made();
                        } else {
                            start_made(&p, began.elapsed());
                            finished();
                        }
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "host pipeline workers: one not started");
            } else {
                WORKERS.fetch_add(1, Ordering::Relaxed);
                running = true;
            }
        }
        running
    })
}

fn worker_ends(index: usize) {
    let left = WORKERS.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!(
            index,
            staying = workers::steady(logical(), worker_plan().most),
            started = worker_plan().most,
            left_now = left,
            "host pipeline workers: the world runs; those past three quarters of the logical processors end \
             (KELVAROQ_PIPELINE_WORLD_EXIT)"
        );
    }
}

static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static PEAK: AtomicU64 = AtomicU64::new(0);

fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
    }
}

pub mod skip {
    use std::sync::OnceLock;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject};
    use windows::core::PCWSTR;

    pub fn event_name(pid: u32) -> String {
        format!("Local\\Kelvaroq-SkipShaders-{pid}")
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn event() -> Option<HANDLE> {
        static EVENT: OnceLock<Option<usize>> = OnceLock::new();
        EVENT
            .get_or_init(|| {
                let name = wide(&event_name(std::process::id()));
                unsafe { CreateEventW(None, true, false, PCWSTR(name.as_ptr())) }.ok().map(|h| h.0 as usize)
            })
            .map(|h| HANDLE(h as *mut _))
    }

    pub(crate) fn ready() {
        let _ = event();
    }

    pub(crate) fn asked() -> bool {
        event().is_some_and(|h| unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0)
    }

    pub fn signal(pid: u32) -> std::io::Result<bool> {
        let name = wide(&event_name(pid));
        unsafe {
            let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) else {
                return Ok(false);
            };
            let set = SetEvent(h);
            let _ = CloseHandle(h);
            set.map(|()| true).map_err(|e| std::io::Error::other(e.to_string()))
        }
    }
}

pub(super) mod warm_skip {
    mod journals;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Instant;

    use super::Pending;

    pub(in crate::pipeline) fn path() -> Option<std::path::PathBuf> {
        let dir = super::super::blobs::dir()?;
        Some(journals::path(dir, super::super::offline::context))
    }

    pub(in crate::pipeline) fn present() -> bool {
        path().is_some_and(|p| journals::present(&p))
    }

    static SKIPPED: AtomicU64 = AtomicU64::new(0);

    pub(super) fn skips(p: &Arc<Pending>) -> bool {
        if p.computes() || !super::super::offline::warm(&p.key) {
            return false;
        }
        p.warmed.store(true, Ordering::Relaxed);
        SKIPPED.fetch_add(1, Ordering::Relaxed);
        super::listed_ahead::candidate(p);
        true
    }

    static WRITER: Mutex<Option<std::fs::File>> = Mutex::new(None);
    static OPENED: AtomicBool = AtomicBool::new(false);

    pub(super) fn note(key: &str, blob: Option<&str>) {
        let Some(blob) = blob else {
            return;
        };
        let Some(host) = super::super::offline::context() else {
            return;
        };
        if super::super::offline::noted(key, blob) {
            return;
        }
        let mut w = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        if w.is_none() && !OPENED.swap(true, Ordering::Relaxed) {
            *w = path().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        }
        if let Some(f) = w.as_mut() {
            let _ = writeln!(f, "{key} {host} {blob}");
        }
    }

    static BEGAN: OnceLock<Instant> = OnceLock::new();

    pub(super) fn hold_began() {
        let _ = BEGAN.set(Instant::now());
    }

    pub(super) fn hold_ended(made: u64) {
        let s = BEGAN.get().map_or(0.0, |b| b.elapsed().as_secs_f64());
        tracing::info!(
            "pipelines: menu hold {s:.1} s, {made} made while it held, {} graphics pipelines left to their first draw",
            SKIPPED.load(Ordering::Relaxed)
        );
    }
}

mod drawn {
    use std::collections::{HashMap, HashSet};
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use super::{Pending, retention};

    struct History {
        order: Vec<String>,
        local: usize,
        set: HashSet<String>,
        mine: HashSet<String>,
    }

    fn path() -> Option<std::path::PathBuf> {
        super::super::blobs::dir().map(|d| d.join("drawn-keys.txt"))
    }

    fn known() -> &'static History {
        static KNOWN: OnceLock<History> = OnceLock::new();
        KNOWN.get_or_init(|| {
            let mut order = Vec::new();
            let mut set = HashSet::new();
            let mut take = |text: String| {
                for key in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    if set.insert(key.to_owned()) {
                        order.push(key.to_owned());
                    }
                }
            };
            let own = path();
            let own_text = own.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            let mine: HashSet<String> =
                own_text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
            take(own_text);
            let others = own.as_ref().and_then(|p| p.parent()?.parent()?.read_dir().ok());
            for entry in others.into_iter().flatten().flatten() {
                let file = entry.path().join("drawn-keys.txt");
                if own.as_deref() != Some(file.as_path())
                    && let Ok(text) = std::fs::read_to_string(&file)
                {
                    take(text);
                }
            }
            let local = order.len();
            if let Some(shipped) = super::super::manifest::play::in_play() {
                for key in &shipped.drawn {
                    if set.insert(key.clone()) {
                        order.push(key.clone());
                    }
                }
                tracing::info!(
                    earlier_runs = local,
                    manifest = shipped.drawn.len(),
                    added = order.len() - local,
                    "pipelines: the manifest's drawn pipelines join those of earlier runs, to be made and kept before \
                     their first draw"
                );
            }
            let local = if super::recent::enabled() {
                let (led_local, led) = super::recent::reorder(&mut order, local, super::recent::earlier());
                tracing::info!(
                    led,
                    earlier_runs = local,
                    now_local = led_local,
                    "pipelines: the drawn ones of the latest runs lead the others, to be made and kept before their \
                     first draw (KELVAROQ_KEEP_DRAWN_RECENT)"
                );
                led_local
            } else {
                local
            };
            History { order, local, set, mine }
        })
    }

    pub(super) fn knows(key: &str) -> bool {
        known().set.contains(key)
    }

    struct Later {
        waiting: Option<HashMap<String, Arc<Pending>>>,
        queued: bool,
    }

    static LATER: Mutex<Later> = Mutex::new(Later { waiting: None, queued: false });

    pub(super) fn claim_for_later(p: &Arc<Pending>) -> bool {
        if p.computes() || p.base.is_some() || !knows(&p.key) {
            return false;
        }
        let mut later = LATER.lock().unwrap_or_else(|e| e.into_inner());
        if !later.queued {
            later.waiting.get_or_insert_with(HashMap::new).insert(p.key.clone(), p.clone());
            return true;
        }
        drop(later);
        keep(p);
        true
    }

    static QUEUED: AtomicU64 = AtomicU64::new(0);
    static LEFT_TO_DRAW: AtomicU64 = AtomicU64::new(0);

    const KEPT_ON_A_SMALL_MACHINE: usize = 2_500;

    pub(super) fn most_kept() -> usize {
        static MOST: OnceLock<usize> = OnceLock::new();
        *MOST.get_or_init(|| {
            let asked = std::env::var("KELVAROQ_KEEP_DRAWN_MOST").ok();
            let small = crate::memory::commit::room().small(crate::memory::commit::physical_budgets_on());
            let most = most_of(asked.as_deref(), small);
            tracing::info!(
                most = if most == usize::MAX { "all".to_owned() } else { most.to_string() },
                small_machine = small,
                "pipelines: the most drawn in earlier runs kept before their first draw (KELVAROQ_KEEP_DRAWN_MOST: all, or a \
                 number; unset, {KEPT_ON_A_SMALL_MACHINE} on a small machine)"
            );
            most
        })
    }

    fn most_of(asked: Option<&str>, small: bool) -> usize {
        match asked.map(str::trim) {
            Some("all") => usize::MAX,
            Some(n) => n.parse().unwrap_or(if small { KEPT_ON_A_SMALL_MACHINE } else { usize::MAX }),
            None if small => KEPT_ON_A_SMALL_MACHINE,
            None => usize::MAX,
        }
    }

    fn keeps(queued: u64, most: usize) -> bool {
        usize::try_from(queued).is_ok_and(|q| q < most)
    }
    static KEPT: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());
    static DONE: AtomicBool = AtomicBool::new(false);

    static QUADS_QUEUED: AtomicU64 = AtomicU64::new(0);

    fn quads() -> &'static HashSet<String> {
        static QUADS: OnceLock<HashSet<String>> = OnceLock::new();
        QUADS.get_or_init(super::quads_known)
    }

    fn keep(p: &Arc<Pending>) {
        if !keeps(QUEUED.load(Ordering::Relaxed), most_kept()) {
            LEFT_TO_DRAW.fetch_add(1, Ordering::Relaxed);
            return;
        }
        keep_one(p);
        if p.base.is_none() && quads().contains(&p.key) {
            let quad = super::shared(Pending::quad_of(p));
            if keep_one(&quad) {
                QUADS_QUEUED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn keep_one(p: &Arc<Pending>) -> bool {
        if !super::zones::fallback(p) {
            return false;
        }
        if !retention::claim(&QUEUED, &p.asked, retention::limit(most_kept())) {
            if super::zones::trained() {
                super::zones::refund(p);
            }
            return false;
        }
        p.kept_drawn.store(true, Ordering::Relaxed);
        KEPT.lock().unwrap_or_else(|e| e.into_inner()).push(p.clone());
        if super::super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
            super::start(p, super::QUEUED);
        }
        true
    }

    pub(super) fn queued() -> bool {
        DONE.load(Ordering::Relaxed)
    }

    pub(super) fn queue_after_hold() {
        let later = {
            let mut later = LATER.lock().unwrap_or_else(|e| e.into_inner());
            later.queued = true;
            later.waiting.take()
        };
        let Some(mut later) = later else {
            DONE.store(true, Ordering::Relaxed);
            return;
        };
        let history = known();
        let repeated = retention::limit(most_kept())
            .and_then(|_| super::super::manifest::play::in_play())
            .map(|m| &m.recurrent);
        super::stalls::drain(
            &mut later,
            &super::stalls::previous(),
            &history.order,
            history.local,
            repeated,
            |p| keep(&p),
        );
        let n = QUEUED.load(Ordering::Relaxed);
        DONE.store(true, Ordering::Relaxed);
        tracing::info!(
            "pipelines: {n} drawn in earlier runs queued after the menu's hold, to be made and kept before their first draw; {} \
             left to their first draw by the bound (KELVAROQ_KEEP_DRAWN_MOST)",
            LEFT_TO_DRAW.load(Ordering::Relaxed)
        );
        tracing::info!(
            quad_mask_variants = QUADS_QUEUED.load(Ordering::Relaxed),
            bases_with_a_variant_drawn = quads().len(),
            "pipelines: of those queued after the hold, the quad mask variants an earlier run drew, each behind its pipeline"
        );
    }

    static WRITER: Mutex<Option<std::fs::File>> = Mutex::new(None);
    static OPENED: AtomicBool = AtomicBool::new(false);
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

    pub(super) fn note(p: &Pending) {
        if p.computes() || p.base.is_some() || known().mine.contains(&p.key) {
            return;
        }
        if !SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(p.key.clone()) {
            return;
        }
        let mut w = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        if w.is_none() && !OPENED.swap(true, Ordering::Relaxed) {
            *w = path().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        }
        if let Some(f) = w.as_mut() {
            let _ = writeln!(f, "{}", p.key);
        }
    }

    static HERE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    static WITHOUT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    pub(super) fn went_without(first: bool, kept: bool) {
        WITHOUT[0].fetch_add(1, Ordering::Relaxed);
        if first {
            WITHOUT[1].fetch_add(1, Ordering::Relaxed);
            if kept {
                WITHOUT[2].fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    static HERE_ALL: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    static HERE_KIND: [[AtomicU64; 2]; KINDS] = [const { [const { AtomicU64::new(0) }; 2] }; KINDS];
    const KINDS: usize = 5;

    fn kind_of(p: &Pending) -> usize {
        if p.kept_drawn.load(Ordering::Relaxed) {
            0
        } else if p.base.is_some() {
            1
        } else if p.computes() {
            2
        } else if knows(&p.key) {
            3
        } else {
            4
        }
    }

    pub(super) fn made_here(p: &Pending, took: Duration) {
        let us = took.as_micros() as u64;
        HERE[0].fetch_add(1, Ordering::Relaxed);
        HERE[1].fetch_add(us, Ordering::Relaxed);
        HERE[2].fetch_max(us, Ordering::Relaxed);
        HERE_ALL[0].fetch_add(1, Ordering::Relaxed);
        HERE_ALL[1].fetch_add(us, Ordering::Relaxed);
        if p.kept_drawn.load(Ordering::Relaxed) {
            HERE_ALL[2].fetch_add(1, Ordering::Relaxed);
            HERE_ALL[3].fetch_add(us, Ordering::Relaxed);
        }
        let kind = &HERE_KIND[kind_of(p)];
        kind[0].fetch_add(1, Ordering::Relaxed);
        kind[1].fetch_add(us, Ordering::Relaxed);
    }

    fn kept_line() {
        static SAID: Mutex<Option<(Instant, [u64; 5])>> = Mutex::new(None);
        let (queued, made, refused) = {
            let kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
            let made = kept.iter().filter(|p| p.resident() || matches!(p.made.get(), Some(Some(_)))).count() as u64;
            let refused = kept.iter().filter(|p| matches!(p.made.get(), Some(None))).count() as u64;
            (kept.len() as u64, made, refused)
        };
        let [here, here_us, late, late_us] = [0, 1, 2, 3].map(|i| HERE_ALL[i].load(Ordering::Relaxed));
        let now = [queued, made, refused, here, late];
        {
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            if said.as_ref().is_some_and(|(at, last)| *last == now || at.elapsed() < Duration::from_secs(30)) {
                return;
            }
            *said = Some((Instant::now(), now));
        }
        tracing::info!(
            "pipelines drawn in earlier runs: {queued} queued to be made and kept, {made} made and kept, {refused} not made, \
             {} still to make; since the start the title's threads made {here} pipelines at their first draw ({:.0} ms), \
             {late} of them queued to be kept and not made yet ({:.0} ms) (every 30 s at most when it changes)",
            queued.saturating_sub(made + refused),
            here_us as f64 / 1e3,
            late_us as f64 / 1e3,
        );
        let k = |i: usize| {
            let [n, us] = [0, 1].map(|j| HERE_KIND[i][j].load(Ordering::Relaxed));
            format!("{n} ({:.0} ms)", us as f64 / 1e3)
        };
        tracing::info!(
            "pipelines made by the title's threads at their first draw since the start, by kind: queued to be kept and \
             not made yet {}, quad mask variants not kept {}, compute {}, graphics an earlier run drew and not kept {}, \
             graphics no earlier run drew {} (with the line above)",
            k(0),
            k(1),
            k(2),
            k(3),
            k(4),
        );
    }

    pub(crate) fn line() {
        let [n, us, most] = [0, 1, 2].map(|i| HERE[i].swap(0, Ordering::Relaxed));
        tracing::info!(
            "pipelines made by the title's threads at their first draw since the last line: {n}, {:.1} ms, the longest {:.1} ms ({} queued after the hold)",
            us as f64 / 1e3,
            most as f64 / 1e3,
            QUEUED.load(Ordering::Relaxed)
        );
        if super::geometry_goes_on() {
            let [draws, pipelines, kept] = [0, 1, 2].map(|i| WITHOUT[i].swap(0, Ordering::Relaxed));
            tracing::info!(
                "pipelines: draws of depth-tested geometry dropped while their pipeline was made since the last line: \
                 {draws}, for {pipelines} pipelines, {kept} of them drawn in earlier runs (KELVAROQ_PIPELINE_GEOMETRY_AHEAD=1)"
            );
        }
        kept_line();
    }
}

mod ahead {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use super::{AVAILABLE, NOT_QUEUED, Pending, QUEUE};

    fn most() -> usize {
        static N: OnceLock<usize> = OnceLock::new();
        *N.get_or_init(|| {
            let n = most_from(std::env::var("KELVAROQ_PIPELINE_SIBLINGS").ok().as_deref());
            if n > 0 {
                tracing::info!(n, "pipelines: a graphics pipeline's first draw queues its siblings to be made ahead (KELVAROQ_PIPELINE_SIBLINGS)");
            }
            n
        })
    }

    fn most_from(asked: Option<&str>) -> usize {
        asked.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0).min(64)
    }

    pub(super) fn on() -> bool {
        most() > 0
    }

    pub(super) fn at_once() -> usize {
        (super::allowed_workers() / 4).max(1)
    }

    static FAMILIES: Mutex<Option<HashMap<u64, Vec<Arc<Pending>>>>> = Mutex::new(None);

    static COUNT_QUEUED: AtomicU64 = AtomicU64::new(0);
    static COUNT_MADE: AtomicU64 = AtomicU64::new(0);
    static COUNT_ASKED: AtomicU64 = AtomicU64::new(0);
    static COUNT_FOUND: AtomicU64 = AtomicU64::new(0);

    pub(super) fn note(p: &Arc<Pending>) {
        if !on() || p.shaders.is_empty() || p.computes() {
            return;
        }
        let mut families = FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
        families.get_or_insert_with(HashMap::new).entry(p.family).or_default().push(p.clone());
    }

    pub(super) fn first_ask(p: &Arc<Pending>) {
        if !on() {
            return;
        }
        if p.ahead.load(Ordering::Relaxed) {
            COUNT_ASKED.fetch_add(1, Ordering::Relaxed);
            if p.finished() {
                COUNT_FOUND.fetch_add(1, Ordering::Relaxed);
            }
        }
        if p.finished() || p.computes() || p.shaders.is_empty() || super::super::prepare::recording_only() {
            return;
        }
        warm(p);
    }

    fn siblings_of(p: &Arc<Pending>, family: &[Arc<Pending>], most: usize) -> Vec<Arc<Pending>> {
        family
            .iter()
            .filter(|q| {
                !Arc::ptr_eq(q, p)
                    && q.key != p.key
                    && q.queue_state.load(Ordering::Relaxed) == NOT_QUEUED
                    && !q.finished()
                    && super::super::skipped_shader(&q.shaders).is_none()
            })
            .take(most)
            .cloned()
            .collect()
    }

    fn warm(p: &Arc<Pending>) {
        if !super::workers() {
            return;
        }
        let siblings = {
            let families = FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
            let Some(family) = families.as_ref().and_then(|f| f.get(&p.family)) else {
                return;
            };
            siblings_of(p, family, most())
        };
        if siblings.is_empty() {
            return;
        }
        let queued = {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            siblings.iter().filter(|q| queue.push_ahead(q)).count() as u64
        };
        if queued > 0 {
            COUNT_QUEUED.fetch_add(queued, Ordering::Relaxed);
            AVAILABLE.notify_all();
        }
    }

    pub(super) fn made() {
        COUNT_MADE.fetch_add(1, Ordering::Relaxed);
        let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        queue.ahead_now = queue.ahead_now.saturating_sub(1);
        drop(queue);
        AVAILABLE.notify_one();
    }

    pub(super) fn line() {
        if !on() {
            return;
        }
        tracing::info!(
            "pipelines made ahead with a sibling's first draw since the start: {} queued, {} made by the workers, {} drawn since, {} of them found made (KELVAROQ_PIPELINE_SIBLINGS={})",
            COUNT_QUEUED.load(Ordering::Relaxed),
            COUNT_MADE.load(Ordering::Relaxed),
            COUNT_ASKED.load(Ordering::Relaxed),
            COUNT_FOUND.load(Ordering::Relaxed),
            most()
        );
    }
}

mod boost {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetCurrentThreadId, GetThreadPriority, OpenThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL, THREAD_SET_INFORMATION,
    };

    use super::Pending;

    fn applies(p: &Pending) -> bool {
        on() || p.slow.load(Ordering::Relaxed)
    }

    pub(super) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("KELVAROQ_PIPELINE_BOOST").is_some_and(|v| v == "1");
            if on {
                tracing::info!("pipelines: a worker making a pipeline a title thread waits for runs at that thread's priority meanwhile (KELVAROQ_PIPELINE_BOOST)");
            }
            on
        })
    }

    const ERROR_RETURN: i32 = i32::MAX;

    pub(super) fn raised_for(own: i32) -> i32 {
        if own == ERROR_RETURN { THREAD_PRIORITY_NORMAL } else { own.clamp(THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_HIGHEST) }
    }

    static WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    static WAITS_ALL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    pub(super) fn waits_since_start() -> [u64; 3] {
        [WAITS_ALL[0].load(Ordering::Relaxed), WAITS_ALL[1].load(Ordering::Relaxed), WAITS_ALL[2].swap(0, Ordering::Relaxed)]
    }
    static RAISED: AtomicU64 = AtomicU64::new(0);

    pub(super) fn worker_takes(p: &Pending) {
        if !applies(p) {
            return;
        }
        unsafe {
            p.maker.store(GetCurrentThreadId(), Ordering::SeqCst);
            let priority = if p.waiters.load(Ordering::SeqCst) > 0 {
                RAISED.fetch_add(1, Ordering::Relaxed);
                p.raised.load(Ordering::SeqCst).max(THREAD_PRIORITY_NORMAL)
            } else {
                THREAD_PRIORITY_BELOW_NORMAL
            };
            SetThreadPriority(GetCurrentThread(), priority);
        }
    }

    pub(super) fn worker_leaves(p: &Pending) {
        if applies(p) {
            p.maker.store(0, Ordering::SeqCst);
            if !on() {
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            }
        }
    }

    fn set_maker(p: &Pending, priority: i32) -> bool {
        let id = p.maker.load(Ordering::SeqCst);
        if id == 0 {
            return false;
        }
        unsafe {
            let thread = OpenThread(THREAD_SET_INFORMATION, 0, id);
            if thread.is_null() {
                return false;
            }
            let set = SetThreadPriority(thread, priority) != 0;
            CloseHandle(thread);
            set
        }
    }

    pub(super) struct Waiting<'a> {
        p: &'a Pending,
        began: Instant,
    }

    impl<'a> Waiting<'a> {
        pub(super) fn begin(p: &'a Pending) -> Waiting<'a> {
            super::placement::lift(p);
            if applies(p) {
                p.waiters.fetch_add(1, Ordering::SeqCst);
                let wanted = raised_for(unsafe { GetThreadPriority(GetCurrentThread()) });
                let priority = p.raised.fetch_max(wanted, Ordering::SeqCst).max(wanted);
                if set_maker(p, priority) {
                    RAISED.fetch_add(1, Ordering::Relaxed);
                }
            }
            Waiting { p, began: Instant::now() }
        }
    }

    impl Drop for Waiting<'_> {
        fn drop(&mut self) {
            let us = self.began.elapsed().as_micros() as u64;
            WAITS[0].fetch_add(1, Ordering::Relaxed);
            WAITS[1].fetch_add(us, Ordering::Relaxed);
            WAITS[2].fetch_max(us, Ordering::Relaxed);
            WAITS_ALL[0].fetch_add(1, Ordering::Relaxed);
            WAITS_ALL[1].fetch_add(us, Ordering::Relaxed);
            WAITS_ALL[2].fetch_max(us, Ordering::Relaxed);
            if applies(self.p) && self.p.waiters.fetch_sub(1, Ordering::SeqCst) == 1 && !self.p.finished() {
                self.p.raised.store(i32::MIN, Ordering::SeqCst);
                set_maker(self.p, THREAD_PRIORITY_BELOW_NORMAL);
            }
        }
    }

    pub(super) fn line() {
        let [n, us, most] = [0, 1, 2].map(|i| WAITS[i].swap(0, Ordering::Relaxed));
        tracing::info!(
            "title threads waited for pipelines they did not make since the last line: {n} waits, {:.1} ms, the longest {:.1} ms; workers raised for a wait since the start: {} (KELVAROQ_PIPELINE_BOOST={})",
            us as f64 / 1e3,
            most as f64 / 1e3,
            RAISED.load(Ordering::Relaxed),
            u8::from(on())
        );
    }
}

pub(crate) fn first_draw_line() {
    drawn::line();
    ahead::line();
    boost::line();
    busy_line();
}
