// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) fn now_ms() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

static TICK_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn tick() {
    TICK_MS.fetch_max(now_ms(), Ordering::Relaxed);
}

pub(crate) fn moment() -> u64 {
    let ms = match TICK_MS.load(Ordering::Relaxed) {
        0 => now_ms(),
        ms => ms,
    };
    (crate::submission::frame::current() << 32) | ((ms / 100) & 0xffff_ffff)
}

pub(crate) fn note_used(used: &std::sync::atomic::AtomicU64) {
    let now = moment();
    if used.load(Ordering::Relaxed) != now {
        used.store(now, Ordering::Relaxed);
    }
}

pub(crate) fn long_ago(moment: u64, ms: u64, frames: u64) -> bool {
    let now = self::moment();
    let tenths = (now & 0xffff_ffff).saturating_sub(moment & 0xffff_ffff);
    (now >> 32).saturating_sub(moment >> 32) >= frames && tenths * 100 >= ms
}

pub(crate) fn now_us() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

static GPU_CLOCK_US: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

static SUBMITTER_WORK: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(super) fn working(on: bool) -> bool {
    let now = now_us() + 1;
    let since = SUBMITTER_WORK[1].swap(if on { now } else { 0 }, Ordering::Relaxed);
    if since != 0 {
        SUBMITTER_WORK[0].fetch_add(now.saturating_sub(since), Ordering::Relaxed);
    }
    since != 0
}

fn worked() -> u64 {
    let since = SUBMITTER_WORK[1].load(Ordering::Relaxed);
    let now = if since != 0 { (now_us() + 1).saturating_sub(since) } else { 0 };
    SUBMITTER_WORK[0].load(Ordering::Relaxed) + now
}

pub(super) fn stood(since: std::time::Instant) {
    GPU_CLOCK_US[2].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
}

pub(super) struct GpuClock {
    fences: [ID3D12Fence; 2],
    host: [ID3D12Fence; 2],
    pub(super) state: Mutex<GpuClockState>,
    sent: [std::sync::Condvar; 2],
    pub(super) waits: [std::sync::Condvar; 2],
}

pub(super) struct GpuClockState {
    pub(super) sent: [u64; 2],
    idle: [Option<std::time::Instant>; 2],
    none: Option<(std::time::Instant, u64)>,
    pub(super) waits: [std::collections::VecDeque<(u64, u64)>; 2],
    held: [Option<std::time::Instant>; 2],
    both: Option<std::time::Instant>,
}

fn update_both_busy(state: &mut GpuClockState) {
    let on = (0..2).all(|q| state.idle[q].is_none() && state.held[q].is_none());
    if on {
        state.both.get_or_insert_with(std::time::Instant::now);
    } else if let Some(since) = state.both.take() {
        GPU_CLOCK_US[3].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

fn run_wait_timer(clock: &'static GpuClock, queue: usize) {
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let reached = |fence: &ID3D12Fence, value: u64| {
        unsafe {
            if fence.GetCompletedValue() < value && fence.SetEventOnCompletion(value, event).is_ok() {
                WaitForSingleObject(event, INFINITE);
            }
        }
    };
    let other = crate::submission::queue::host_queues::other(queue);
    loop {
        let (before, value) = {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
            loop {
                if let Some(wait) = state.waits[queue].pop_front() {
                    break wait;
                }
                state = clock.waits[queue].wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        reached(&clock.fences[queue], before);
        if unsafe { clock.host[other].GetCompletedValue() } >= value {
            continue;
        }
        {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            state.held[queue] = Some(std::time::Instant::now());
            update_both_busy(&mut state);
        }
        reached(&clock.host[other], value);
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(since) = state.held[queue].take() {
            GPU_CLOCK_US[4 + queue].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        update_both_busy(&mut state);
    }
}

unsafe impl Send for GpuClock {}
unsafe impl Sync for GpuClock {}

fn run_idle_timer(clock: &'static GpuClock, queue: usize) {
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let other = crate::submission::queue::host_queues::other(queue);
    let mut seen = 0;
    loop {
        let target = {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
            while state.sent[queue] == seen {
                state = clock.sent[queue].wait(state).unwrap_or_else(|e| e.into_inner());
            }
            state.sent[queue]
        };
        unsafe {
            if clock.fences[queue].SetEventOnCompletion(target, event).is_ok() {
                WaitForSingleObject(event, INFINITE);
            }
        }
        seen = target;
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.sent[queue] == target && state.idle[queue].is_none() {
            let now = std::time::Instant::now();
            state.idle[queue] = Some(now);
            update_both_busy(&mut state);
            if state.idle[other].is_some() {
                state.none = Some((now, worked()));
            }
        }
    }
}

pub(super) fn card_clock_line(frames: f64, ms: f64) -> f64 {
    let [idle, behind, stood, both, graphics, compute] =
        GPU_CLOCK_US.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / 1000.0 / frames);
    let busy = if ms > 0.0 { (100.0 * (1.0 - idle / ms)).clamp(0.0, 100.0) } else { 0.0 };
    tracing::debug!(
        target: "kelvaroq_gpu::host",
        "the card's clock per frame: nothing of ours queued {idle:.1} ms (the card about {:.0}% busy by this count), \
         {behind:.1} ms of that while the submitting thread was working (the card idle behind us), the rest while the title \
         had not submitted; the submitting thread stood waiting for the card {stood:.1} ms; both host queues had \
         something of ours to run, neither standing at a wait for the other, {both:.1} ms; standing at a wait for \
         the other queue: the graphics queue {graphics:.1} ms, the compute queue {compute:.1} ms",
        busy
    );
    busy
}

impl Host {
    pub(super) fn ensure_gpu_clock(&self) -> Option<&'static GpuClock> {
        static GPU_CLOCK: OnceLock<Option<GpuClock>> = OnceLock::new();
        static CLOCK_THREADS: std::sync::Once = std::sync::Once::new();
        let clock = GPU_CLOCK
            .get_or_init(|| {
                let fence = || unsafe { self.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok();
                let now = std::time::Instant::now();
                Some(GpuClock {
                    fences: [fence()?, fence()?],
                    host: self.fences.clone(),
                    state: Mutex::new(GpuClockState {
                        sent: [0; 2],
                        idle: [Some(now); 2],
                        none: None,
                        waits: Default::default(),
                        held: [None; 2],
                        both: None,
                    }),
                    sent: [std::sync::Condvar::new(), std::sync::Condvar::new()],
                    waits: [std::sync::Condvar::new(), std::sync::Condvar::new()],
                })
            })
            .as_ref()?;
        CLOCK_THREADS.call_once(|| {
            for queue in [crate::submission::queue::host_queues::GRAPHICS, crate::submission::queue::host_queues::COMPUTE] {
                let name = format!("kelvaroq-card-clock-{}", crate::submission::queue::host_queues::name(queue));
                if let Err(e) = std::thread::Builder::new().name(name).spawn(move || run_idle_timer(clock, queue)) {
                    tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "card's clock: no thread; its idle times stay 0");
                }
                let name = format!("kelvaroq-card-clock-{}-held", crate::submission::queue::host_queues::name(queue));
                if let Err(e) = std::thread::Builder::new().name(name).spawn(move || run_wait_timer(clock, queue)) {
                    tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "card's clock: no thread; its held times stay 0");
                }
            }
        });
        Some(clock)
    }

    pub(super) fn card_sent(&self, queue: usize) {
        super::issue::put(self, super::issue::Call::CardSent(queue));
    }

    pub(super) fn card_sent_now(&self, queue: usize) {
        let Some(clock) = self.ensure_gpu_clock() else {
            return;
        };
        let _host = crate::diag::submit_zones::enter_inner_zone(crate::diag::submit_zones::Kind::Host);
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        state.sent[queue] += 1;
        let _ = unsafe { self.queues[queue].Signal(&clock.fences[queue], state.sent[queue]) };
        if state.idle[queue].take().is_some() {
            if let Some((since, worked_then)) = state.none.take() {
                GPU_CLOCK_US[0].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
                GPU_CLOCK_US[1].fetch_add(worked().saturating_sub(worked_then), Ordering::Relaxed);
            }
            update_both_busy(&mut state);
        }
        drop(state);
        clock.sent[queue].notify_one();
    }

    pub(crate) fn queue_clock(&self, queue: usize) -> Option<(u64, u64)> {
        let (mut card, mut ours) = (0, 0);
        unsafe {
            self.queues[queue].GetClockCalibration(&mut card, &mut ours).ok()?;
            Some((card, self.queues[queue].GetTimestampFrequency().ok()?))
        }
    }
}
