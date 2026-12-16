use super::Locked;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const STREAMING_PAUSE: u8 = 1 << 1;
const EXTRA: u64 = 64 << 20;
const NO_LOAN: u64 = u64::MAX;

#[derive(Debug)]
pub struct StreamingPause {
    address: usize,
    saved: AtomicU64,
}

impl StreamingPause {
    pub fn new(address: usize) -> Self {
        let enabled = std::env::var("KELVAROQ_STREAM_PAUSE_LOAN")
            .ok()
            .is_none_or(|s| s.trim() != "0");
        Self::at(if enabled { address } else { 0 })
    }

    pub(super) fn at(address: usize) -> Self {
        Self {
            address,
            saved: AtomicU64::new(NO_LOAN),
        }
    }

    fn active(&self) -> bool {
        self.address != 0
            && unsafe { (self.address as *const u8).read_volatile() } & STREAMING_PAUSE != 0
    }
}

impl Locked {
    fn write_budget(&self, bytes: u64) {
        unsafe { (self.0.budget as *mut u64).write_volatile(bytes) };
    }

    pub(super) fn replace_budget(&self, bytes: u64) {
        self.0.pause.saved.store(NO_LOAN, Relaxed);
        self.write_budget(bytes);
    }

    pub(super) fn pause_ceiling(&self, ceiling: u64, own: u64, emergency: fn() -> bool) -> u64 {
        if own > ceiling && self.0.pause.active() && !emergency() {
            own
        } else {
            ceiling
        }
    }

    pub(super) fn lend(&self, need: u64, own: u64) {
        let pause = &self.0.pause;
        if pause.saved.load(Relaxed) == NO_LOAN {
            pause.saved.store(self.budget(), Relaxed);
        }
        self.write_budget(need.saturating_add(EXTRA).min(own));
    }

    pub(super) fn regular_budget(&self) -> u64 {
        let current = self.current_budget();
        self.0.pause.saved.load(Relaxed).min(current)
    }

    pub(super) fn current_budget(&self) -> u64 {
        let pause = &self.0.pause;
        let saved = pause.saved.load(Relaxed);
        let current = self.budget();
        if saved == NO_LOAN || pause.active() {
            return current;
        }
        let next = saved.max(self.used()).min(current);
        self.write_budget(next);
        if next == saved {
            pause.saved.store(NO_LOAN, Relaxed);
        }
        next
    }
}
