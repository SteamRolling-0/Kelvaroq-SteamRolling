// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const AFTER: Duration = Duration::from_millis(70);
const EVERY: Duration = Duration::from_micros(16_667);
const SIGN_AFTER: Duration = Duration::from_millis(400);
const SIGN_FADE: Duration = Duration::from_millis(250);
const MOST: Duration = Duration::from_secs(15);
const LIGHT_DRAWS: u64 = 500;
pub(crate) const LET_GO: Duration = Duration::from_secs(10);
const SAID_STRETCHES: u64 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    Title,
    Generated,
    KeepAlive,
}

impl By {
    fn name(self) -> &'static str {
        match self {
            By::Title => "the title's",
            By::Generated => "a generated one",
            By::KeepAlive => "the keep-alive's",
        }
    }
}

pub(crate) enum Showing {
    Shown,
    Busy,
    Nothing,
    Failed,
}

fn base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

fn stamp(at: Instant) -> u64 {
    (at.duration_since(base()).as_nanos() as u64).max(1)
}

fn since(stamp: u64) -> Duration {
    Instant::now().duration_since(base()).saturating_sub(Duration::from_nanos(stamp))
}

static TITLE_AT: AtomicU64 = AtomicU64::new(0);
static LIGHT: AtomicBool = AtomicBool::new(false);
static STRETCH: AtomicU64 = AtomicU64::new(0);
static STRETCHES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn frame(draws: u64) {
    LIGHT.store(draws < LIGHT_DRAWS, Relaxed);
}

pub(crate) fn wanted() -> bool {
    if !LIGHT.load(Relaxed) || crate::presentation::splash::showing() {
        return false;
    }
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Relaxed) {
        let spawned = std::thread::Builder::new().name("kelvaroq-keep-alive".into()).spawn(run);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "keep-alive: no thread; the title's long frames show its last picture still");
        }
    }
    true
}

pub(crate) fn title_presented() {
    let now = Instant::now();
    let before = TITLE_AT.swap(stamp(now), Relaxed);
    let shown = STRETCH.swap(0, Relaxed);
    let longest = std::mem::take(&mut SHOWN.lock().unwrap_or_else(|e| e.into_inner()).since_title);
    if shown == 0 || before == 0 {
        return;
    }
    let n = STRETCHES.fetch_add(1, Relaxed) + 1;
    if n <= SAID_STRETCHES {
        let silence = now.duration_since(base()).saturating_sub(Duration::from_nanos(before));
        tracing::info!(
            silence_ms = format_args!("{:.0}", silence.as_secs_f64() * 1e3),
            shown,
            longest_ms = format_args!("{:.1}", longest.as_secs_f64() * 1e3),
            "keep-alive: the title presented again after {:.0} ms without a present; its last picture was shown again {shown} \
             times meanwhile, the longest time between two pictures shown {:.1} ms{}",
            silence.as_secs_f64() * 1e3,
            longest.as_secs_f64() * 1e3,
            if n == SAID_STRETCHES { " (the later stretches are counted in the \"pictures shown\" line)" } else { "" }
        );
    }
}

struct Shown {
    since: Option<Instant>,
    last: Option<(Instant, By)>,
    pictures: u64,
    kept: u64,
    longest: Option<(Duration, Instant, By, By)>,
    since_title: Duration,
}

static SHOWN: Mutex<Shown> =
    Mutex::new(Shown { since: None, last: None, pictures: 0, kept: 0, longest: None, since_title: Duration::ZERO });

pub(crate) fn shown(by: By) {
    let now = Instant::now();
    let mut s = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    s.since.get_or_insert(now);
    if let Some((last, before)) = s.last.replace((now, by)) {
        let step = now.duration_since(last);
        if s.longest.is_none_or(|(most, ..)| step > most) {
            s.longest = Some((step, now, before, by));
        }
        s.since_title = s.since_title.max(step);
    }
    s.pictures += 1;
    s.kept += u64::from(by == By::KeepAlive);
}

pub(crate) fn line() {
    let now = Instant::now();
    let mut s = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(since) = s.since.replace(now) else { return };
    let (longest, ago, before, after) = match s.longest {
        Some((step, at, before, after)) => (step, now.duration_since(at), before.name(), after.name()),
        None => (Duration::ZERO, Duration::ZERO, "-", "-"),
    };
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "pictures shown: {} over {:.1} s, {} of them the title's last picture shown again (keep-alive, {} stretches since the start); \
         the longest time between two {:.1} ms, ending {:.2} s before this line, from {before} picture to {after}",
        s.pictures,
        now.duration_since(since).as_secs_f64(),
        s.kept,
        STRETCHES.load(Relaxed),
        longest.as_secs_f64() * 1e3,
        ago.as_secs_f64(),
    );
    (s.pictures, s.kept, s.longest) = (0, 0, None);
}

fn sign(silent: Duration) -> f32 {
    (silent.saturating_sub(SIGN_AFTER).as_secs_f32() / SIGN_FADE.as_secs_f32()).clamp(0.0, 1.0)
}

fn run() {
    crate::host::frame_thread();
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    }
    let Some(host) = crate::host::host() else { return };
    let mut nothing_after = 0u64;
    let mut next: Option<Instant> = None;
    let mut said_most = 0u64;
    loop {
        let title = TITLE_AT.load(Relaxed);
        let silent = if title == 0 { Duration::ZERO } else { since(title) };
        if silent < AFTER {
            next = None;
            std::thread::sleep((AFTER - silent).clamp(Duration::from_millis(1), Duration::from_millis(50)));
            continue;
        }
        if title == nothing_after {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if silent >= MOST {
            if said_most != title {
                said_most = title;
                tracing::info!(
                    "keep-alive: the title has presented nothing for {} s; its last picture is no longer shown again",
                    MOST.as_secs()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let now = Instant::now();
        if let Some(at) = next
            && now < at
        {
            std::thread::sleep(at - now);
            continue;
        }
        match host.show_kept(sign(silent), silent.as_secs_f32()) {
            Showing::Shown => {
                STRETCH.fetch_add(1, Relaxed);
                shown(By::KeepAlive);
                next = Some(now + EVERY);
            }
            Showing::Busy => std::thread::sleep(Duration::from_millis(1)),
            Showing::Nothing => nothing_after = title,
            Showing::Failed => {
                tracing::warn!("keep-alive: a picture of ours could not be shown; the keep-alive stops for this run");
                return;
            }
        }
    }
}
