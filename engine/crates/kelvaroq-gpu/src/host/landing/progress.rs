// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::WaitForSingleObject;

use super::{Host, Late, Line, count_retirable, fence_state};
use crate::host::{copy_queue, issue, submit};

const SLICE_MS: u32 = 250;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Retire(usize),
    Lost,
    Stopped,
}

#[derive(Default)]
struct Counter {
    last: Option<(u64, Instant)>,
    requested: u64,
}

impl Counter {
    fn record(&mut self, done: u64, requested: u64, now: Instant) {
        self.requested = requested;
        if done != u64::MAX && self.last.is_none_or(|(value, _)| done != value) {
            self.last = Some((done, now));
        }
    }

    fn describe(&self, now: Instant) -> String {
        match self.last {
            Some((done, since)) => format!(
                "{done}/{} (+{} ms)",
                self.requested,
                now.saturating_duration_since(since).as_millis()
            ),
            None => format!("?/{}", self.requested),
        }
    }
}

#[derive(Default)]
pub(super) struct Progress {
    host: [Counter; 2],
    copy: Counter,
    scatter: Counter,
    calls: Counter,
    submissions: Counter,
    sampled: Option<Instant>,
    head: Option<(u64, usize, u64)>,
    removed: [bool; 2],
    armed: Option<Instant>,
    warned: bool,
    stopped: bool,
}

impl Progress {
    pub(super) fn from_env() -> Option<Self> {
        let value = std::env::var("KELVAROQ_FENCE_PROGRESS_CHECK").ok();
        Self::configured(value.as_deref(), fence_state::on())
    }

    fn configured(value: Option<&str>, confirms_loss: bool) -> Option<Self> {
        (value == Some("1") && confirms_loss).then(Self::default)
    }

    pub(super) fn check(
        &mut self,
        host: &Host,
        line: &Line,
        fences: &[Option<(usize, u64)>],
        completed: [Option<u64>; 2],
    ) -> Decision {
        self.head = match line.line.first() {
            Some(Late::Run(f)) => Some((f.number, f.queue, f.fence)),
            _ => None,
        };
        let now = Instant::now();
        let (started, finished) = submit::submissions();
        self.submissions.record(finished, started, now);
        let (ran, lined) = issue::call_counts();
        self.calls.record(ran, lined, now);
        let sent = host.signalled.each_ref().map(|s| s.load(Ordering::Acquire));
        let decision = self.observe(fences, completed, sent, fence_state::lost(), now);
        if !self.stopped {
            let sent = host.copy_sent.load(Ordering::Acquire);
            self.copy
                .record(unsafe { host.copy_fence.GetCompletedValue() }, sent, now);
            if let Some((done, sent)) = copy_queue::scatter_progress() {
                self.scatter.record(done, sent, now);
            }
        }
        decision
    }

    fn observe(
        &mut self,
        fences: &[Option<(usize, u64)>],
        completed: [Option<u64>; 2],
        sent: [u64; 2],
        cancelled: bool,
        now: Instant,
    ) -> Decision {
        if self.stopped {
            return Decision::Stopped;
        }
        let [Some(graphics), Some(compute)] = completed else {
            self.removed = completed.map(|value| value.is_none());
            self.stopped = true;
            return Decision::Lost;
        };
        if cancelled {
            self.stopped = true;
            return Decision::Stopped;
        }
        self.sampled = Some(now);
        self.host[0].record(graphics, sent[0], now);
        self.host[1].record(compute, sent[1], now);
        Decision::Retire(count_retirable(fences, [graphics, compute]))
    }

    pub(super) fn wait(
        &mut self,
        fence: &ID3D12Fence,
        target: u64,
        event: HANDLE,
    ) -> windows::core::Result<()> {
        self.wait_once(
            || unsafe { fence.SetEventOnCompletion(target, event) },
            |ms| {
                let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::CardWait, 0);
                unsafe { WaitForSingleObject(event, ms) == WAIT_TIMEOUT }
            },
        )
    }

    fn wait_once(
        &mut self,
        arm: impl FnOnce() -> windows::core::Result<()>,
        timed_out: impl FnOnce(u32) -> bool,
    ) -> windows::core::Result<()> {
        if self.stopped || fence_state::lost() {
            return Ok(());
        }
        let since = match self.armed {
            Some(since) => since,
            None => {
                arm()?;
                Instant::now()
            }
        };
        self.armed = timed_out(SLICE_MS).then_some(since);
        if self.armed.is_some() && !self.warned && since.elapsed() >= Duration::from_secs(1) {
            self.warned = true;
            tracing::warn!(target: "kelvaroq_gpu::host", "relay still waiting, {}", self.summary());
        }
        Ok(())
    }

    fn summary(&self) -> String {
        let now = Instant::now();
        let age = self.sampled.map(|t| now.duration_since(t).as_millis());
        format!(
            "fence progress: head (submission, queue, target) {:?}, lost (graphics, compute) {:?}, \
             last valid pair ms ago {age:?}, \
             observed/requested (age since change): graphics {}, compute {}, copy {}, scatter {}, \
             worker calls {}, submissions {}",
            self.head,
            self.removed,
            self.host[0].describe(now),
            self.host[1].describe(now),
            self.copy.describe(now),
            self.scatter.describe(now),
            self.calls.describe(now),
            self.submissions.describe(now)
        )
    }

    pub(super) fn report(&self) -> ! {
        fence_state::stop(&format!(
            "the relay's look at the host queues, {}",
            self.summary()
        ))
    }
}
