use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::super::{Failure, failure::Phase as FailurePhase, report_io_error};
use super::{HRESULT, S_OK};
use crate::modules::storage::dstorage;

fn requested(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

fn enabled() -> bool {
    #[cfg(test)]
    if let Some(value) = super::tests::setting() {
        return requested(value.map(OsStr::new));
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var_os("KELVAROQ_SAVE_PUBLISH_ORDER").as_deref()))
}

pub(super) struct Watch {
    created: Instant,
    submitted: AtomicBool,
}

impl Watch {
    pub(super) fn new() -> Option<Self> {
        enabled().then(|| Self {
            created: Instant::now(),
            submitted: AtomicBool::new(false),
        })
    }

    fn sample(&self, phase: Phase) -> Sample {
        Sample {
            phase,
            age_ms: ms(self.created.elapsed()),
            status_ms: dstorage::recent_status_delay().map(ms),
            ..Sample::default()
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if !self.submitted.load(Relaxed) {
            self.sample(Phase::Discarded).emit();
        }
    }
}

pub(super) fn rejected(watch: Option<&Watch>, hr: HRESULT) -> HRESULT {
    if let Some(watch) = watch {
        let mut sample = watch.sample(Phase::Rejected);
        sample.save_hr = Some(hr);
        sample.emit();
    }
    hr
}

fn ms(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Phase {
    Discarded,
    Rejected,
    #[default]
    Lock,
    Inspect,
    Capacity,
    Write,
    Flush,
    Close,
    Confirmed,
    Published,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sample {
    pub phase: Phase,
    pub age_ms: u64,
    pub status_ms: Option<u64>,
    pub lock_ms: u64,
    pub inspected_ms: u64,
    pub confirmed_ms: Option<u64>,
    pub published_ms: Option<u64>,
    pub submit_ms: u64,
    pub announced_at: Option<Phase>,
    pub error: Option<io::ErrorKind>,
    pub os_error: Option<i32>,
    pub save_hr: Option<HRESULT>,
    pub async_hr: Option<HRESULT>,
}

impl Sample {
    fn emit(self) {
        #[cfg(test)]
        super::tests::capture(self);

        static DISCARDS: AtomicU32 = AtomicU32::new(16);
        static REJECTIONS: AtomicU32 = AtomicU32::new(16);
        static FAILURES: AtomicU32 = AtomicU32::new(32);
        static SLOW: AtomicU32 = AtomicU32::new(32);
        static FAST: AtomicU32 = AtomicU32::new(16);
        let budget = match self.phase {
            Phase::Discarded => &DISCARDS,
            Phase::Rejected => &REJECTIONS,
            _ if self.save_hr != Some(S_OK) || self.async_hr != Some(S_OK) => &FAILURES,
            _ if self.submit_ms >= 100 || self.status_ms.is_some_and(|ms| ms >= 100) => &SLOW,
            _ => &FAST,
        };
        if reserve(budget) {
            tracing::info!(
                phase = ?self.phase, age_ms = self.age_ms, status_ms = ?self.status_ms,
                lock_ms = self.lock_ms, inspected_ms = self.inspected_ms,
                confirmed_ms = ?self.confirmed_ms, published_ms = ?self.published_ms,
                submit_ms = self.submit_ms, announced_at = ?self.announced_at,
                error = ?self.error, os_error = ?self.os_error,
                save_hr = ?self.save_hr, async_hr = ?self.async_hr,
                "save publish order"
            );
        }
    }
}

pub(super) fn reserve(budget: &AtomicU32) -> bool {
    budget
        .fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1))
        .is_ok()
}

#[derive(Default)]
pub(super) struct Attempt(Option<(Instant, Sample)>);

impl Attempt {
    pub(super) fn begin(watch: Option<&Watch>) -> Self {
        Self(watch.map(|watch| {
            watch.submitted.store(true, Relaxed);
            let sample = watch.sample(Phase::Lock);
            (Instant::now(), sample)
        }))
    }

    pub(super) fn enter(&mut self, phase: Phase) {
        if let Some((start, sample)) = &mut self.0 {
            sample.phase = phase;
            match phase {
                Phase::Inspect => sample.lock_ms = ms(start.elapsed()),
                Phase::Capacity => sample.inspected_ms = ms(start.elapsed()),
                Phase::Confirmed => sample.confirmed_ms = Some(ms(start.elapsed())),
                Phase::Published => sample.published_ms = Some(ms(start.elapsed())),
                _ => {}
            }
            #[cfg(test)]
            super::tests::milestone(phase);
        }
    }

    pub(super) fn io_error(&mut self, phase: FailurePhase, dir: &Path, error: &io::Error) -> Failure {
        if let Some((_, sample)) = &mut self.0 {
            sample.error = Some(error.kind());
            sample.os_error = error.raw_os_error();
            Failure::io(phase, error)
        } else {
            report_io_error(phase, dir, error)
        }
    }

    pub(super) fn announced(&mut self) {
        if let Some((_, sample)) = &mut self.0 {
            sample.announced_at = Some(sample.phase);
        }
    }

    pub(super) fn submitted(&mut self) {
        if let Some((start, sample)) = &mut self.0 {
            sample.submit_ms = ms(start.elapsed());
        }
    }

    pub(super) fn finish(self, hr: HRESULT, result: HRESULT) {
        if let Some((_, mut sample)) = self.0 {
            sample.save_hr = Some(hr);
            sample.async_hr = Some(result);
            sample.emit();
        }
    }
}
