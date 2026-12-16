// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct CameraSample {
    pub position: [f32; 3],
    pub fov_degrees: f32,
}

static POSITION: OnceLock<fn() -> Option<CameraSample>> = OnceLock::new();
static STORAGE: OnceLock<fn() -> String> = OnceLock::new();

pub fn set_position_source(source: fn() -> Option<CameraSample>) {
    let _ = POSITION.set(source);
}

pub fn set_storage_source(source: fn() -> String) {
    let _ = STORAGE.set(source);
}

fn limit() -> Option<f32> {
    static JUMP_LIMIT: OnceLock<Option<f32>> = OnceLock::new();
    *JUMP_LIMIT.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_TELEPORT_WATCH").ok();
        let limit = match asked.as_deref().map(str::trim) {
            None | Some("" | "1" | "on") => Some(DEFAULT_LIMIT),
            Some("0" | "off") => None,
            Some(n) => match n.parse::<f32>() {
                Ok(m) if m.is_finite() && m > 0.0 => Some(m),
                _ => {
                    tracing::warn!("teleport watch: KELVAROQ_TELEPORT_WATCH={n} is neither 0, off, on nor metres; {DEFAULT_LIMIT} m is used");
                    Some(DEFAULT_LIMIT)
                }
            },
        };
        match limit {
            Some(m) => tracing::info!(
                "teleport watch: on: a line for each frame the title's camera moves more than {m} m plus three \
                 times what its speed allows (KELVAROQ_TELEPORT_WATCH=0 turns it off){}",
                if POSITION.get().is_some() { "" } else { "; no camera is read for this build of the title, so none is seen" }
            ),
            None => tracing::info!("teleport watch: off (KELVAROQ_TELEPORT_WATCH)"),
        }
        limit
    })
}

const DEFAULT_LIMIT: f32 = 10.0;
const TIMES: usize = 160;
const CONTEXT_SPAN: Duration = Duration::from_secs(2);
const QUIET: Duration = Duration::from_millis(250);
const SPEED_FRAME: f32 = 0.25;

struct CameraFrame {
    seen: CameraSample,
    at: Instant,
}

struct PendingJump {
    from: CameraSample,
    to: CameraSample,
    distance: f32,
    dt: f32,
    allowed: f32,
    speed: f32,
    qpc: i64,
    context: String,
}

struct TeleportDetector {
    last: Option<CameraFrame>,
    speed: f32,
    times: VecDeque<(Instant, f32)>,
    pending: Option<PendingJump>,
    jumps: u64,
    said_at: Option<Instant>,
    held_back: u64,
    marks: [(Instant, [u64; crate::memory::card_budget::COUNTS]); 2],
}

static TELEPORT_DETECTOR: Mutex<Option<TeleportDetector>> = Mutex::new(None);

pub(crate) fn observe_camera() {
    let limit = limit();
    if limit.is_none() && !crate::pipeline::zones::observing() {
        return;
    }
    let Some(read) = POSITION.get() else { return };
    let sample = read().filter(|s| s.position.iter().all(|v| v.is_finite()));
    crate::pipeline::zones::camera(sample.map(|s| s.position));
    let Some(limit) = limit else { return };
    let Ok(mut watch) = TELEPORT_DETECTOR.try_lock() else { return };
    let now = Instant::now();
    let watch = watch.get_or_insert_with(|| {
        let counts = crate::memory::card_budget::totals();
        TeleportDetector {
            last: None,
            speed: 0.0,
            times: VecDeque::with_capacity(TIMES),
            pending: None,
            jumps: 0,
            said_at: None,
            held_back: 0,
            marks: [(now, counts), (now, counts)],
        }
    });
    let Some(seen) = sample else {
        watch.last = None;
        return;
    };
    if now.duration_since(watch.marks[1].0) >= Duration::from_secs(1) {
        watch.marks = [watch.marks[1], (now, crate::memory::card_budget::totals())];
    }
    let Some(last) = watch.last.replace(CameraFrame { seen, at: now }) else { return };
    let dt = now.duration_since(last.at).as_secs_f32();
    if watch.times.len() == TIMES {
        watch.times.pop_front();
    }
    watch.times.push_back((now, dt * 1000.0));
    let distance = distance_between(last.seen.position, seen.position);
    if let Some(p) = watch.pending.take() {
        let next = if distance_between(seen.position, p.to.position) <= limit + 3.0 * p.speed * dt {
            "stays"
        } else if distance_between(seen.position, p.from.position) <= limit + 3.0 * p.speed * dt {
            "back"
        } else {
            "moves on"
        };
        say(watch, &p, next);
    }
    let allowed = limit + 3.0 * watch.speed * dt;
    if distance > allowed {
        watch.jumps += 1;
        let mut qpc = 0i64;
        unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut qpc) };
        watch.pending = Some(PendingJump {
            from: last.seen,
            to: seen,
            distance,
            dt,
            allowed,
            speed: watch.speed,
            qpc,
            context: gather_jump_context(watch, now),
        });
    } else if dt > 0.0 && dt <= SPEED_FRAME {
        watch.speed = 0.8 * watch.speed + 0.2 * distance / dt;
    }
}

fn distance_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (x * x + y * y + z * z).sqrt()
}

fn say(watch: &mut TeleportDetector, p: &PendingJump, next: &str) {
    let now = Instant::now();
    if watch.said_at.is_some_and(|at| now.duration_since(at) < QUIET) {
        watch.held_back += 1;
        return;
    }
    watch.said_at = Some(now);
    let held_back = std::mem::take(&mut watch.held_back);
    let [a, b] = [p.from.position, p.to.position];
    tracing::info!(
        "teleport watch: jump {} of the run: {:.1} m in one frame ({next}), from ({:.1}, {:.1}, {:.1}) to ({:.1}, {:.1}, \
         {:.1}), {:.1} ms since the frame before, speed before {:.1} m/s ({:.1} m allowed), field of view {:.1} -> {:.1}; \
         qpc {}{}; {}",
        watch.jumps,
        p.distance,
        a[0],
        a[1],
        a[2],
        b[0],
        b[1],
        b[2],
        p.dt * 1000.0,
        p.speed,
        p.allowed,
        p.from.fov_degrees,
        p.to.fov_degrees,
        p.qpc,
        if held_back > 0 { format!(" ({held_back} jumps held back since the last line)") } else { String::new() },
        p.context,
    );
}

fn gather_jump_context(watch: &TeleportDetector, now: Instant) -> String {
    let mut out = String::new();
    let recent: Vec<f32> = watch.times.iter().filter(|(at, _)| now.duration_since(*at) <= CONTEXT_SPAN).map(|t| t.1).collect();
    if !recent.is_empty() {
        let longest = recent.iter().copied().fold(0.0f32, f32::max);
        let mean = recent.iter().sum::<f32>() / recent.len() as f32;
        let _ = write!(out, "frames in the last 2 s: {}, mean {mean:.1} ms, longest {longest:.1} ms", recent.len());
    }
    let storage = STORAGE.get().map_or_else(|| "no storage queue made".to_owned(), |read| read());
    let _ = write!(out, "; storage: {storage}");
    let mb = |b: u64| b >> 20;
    match crate::memory::card_budget::figures() {
        Some(f) => {
            let _ = write!(
                out,
                "; card: {} MB used of a {} MB budget (target {} MB, the system's {} MB{})",
                mb(f.used),
                mb(f.budget),
                mb(f.target()),
                mb(f.system),
                match crate::memory::ballast::emulated() {
                    0 => String::new(),
                    n => format!(", an emulated card of {} MB", mb(n)),
                }
            );
        }
        None => out.push_str("; card: the system reports no figures"),
    }
    let (then, before) = watch.marks[0];
    let counts = crate::memory::card_budget::totals();
    let d = |i: usize| counts[i].saturating_sub(before[i]);
    use crate::memory::card_budget as c;
    let _ = write!(
        out,
        "; in the last {:.1} s: {} kept textures dropped ({} MB), {} textures placed past the target, {} in a heap of \
         their own, {} of {} looks at the card over the target",
        now.duration_since(then).as_secs_f32(),
        d(c::KEPT_DROPPED),
        mb(d(c::KEPT_DROPPED_BYTES)),
        d(c::PAST_TARGET),
        d(c::OWN_HEAP),
        d(c::LOOKS_OVER),
        d(c::LOOKS),
    );
    out
}
