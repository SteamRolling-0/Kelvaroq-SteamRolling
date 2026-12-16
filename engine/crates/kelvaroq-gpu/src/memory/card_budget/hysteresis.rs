use std::sync::LazyLock;
use std::time::{Duration, Instant};

use super::{Figures, cap_source::Source};

pub(crate) static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    let on = hysteresis_on(std::env::var("KELVAROQ_VRAM_HYSTERESIS").ok().as_deref());
    tracing::info!(
        on,
        "card memory: budget hysteresis on by default (KELVAROQ_VRAM_HYSTERESIS=0 turns it off)"
    );
    on
});

pub(super) static PULSE: LazyLock<bool> =
    LazyLock::new(|| pulse_on(std::env::var("KELVAROQ_VRAM_PULSE").ok().as_deref()));

fn hysteresis_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn pulse_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

const GRACE: Duration = Duration::from_secs(3);
const STEP: u64 = 512 << 20;
const INTERVAL: Duration = Duration::from_secs(1);

pub(super) static DXGI_GUARD: LazyLock<bool> =
    LazyLock::new(|| guard_on(std::env::var("KELVAROQ_VRAM_DXGI_GUARD").ok().as_deref()));

fn guard_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn pulse(at: Duration, budget: u64) -> u64 {
    match at.as_secs() % 48 {
        6..8 | 16..40 => budget.min(8 << 30),
        10..12 => budget.min(10 << 30),
        _ => budget,
    }
}

#[derive(Default)]
pub(super) struct History {
    start: Option<Instant>,
    last: Option<Instant>,
    next: Option<(Instant, u64)>,
    effective: u64,
    logged: Option<(Source, u64, u64)>,
}

impl History {
    pub(super) fn input(&mut self, now: Instant, system: u64) -> u64 {
        if *PULSE {
            pulse(now.duration_since(*self.start.get_or_insert(now)), system)
        } else {
            system
        }
    }

    pub(super) fn interrupted(&mut self, now: Instant) -> bool {
        self.next = None;
        self.last.is_some_and(|at| now.duration_since(at) < GRACE)
    }

    pub(super) fn observe_local(
        &mut self,
        now: Instant,
        raw: u64,
        hard: u64,
        [local, used]: [u64; 2],
        emergency: bool,
        guard: bool,
    ) -> u64 {
        let tight = guard && used >= super::rules::ceiling(local);
        self.observe(now, raw, hard, !emergency && !tight)
    }

    fn observe(&mut self, now: Instant, raw: u64, hard: u64, filter: bool) -> u64 {
        let previous = self.last.replace(now);
        if previous.is_some_and(|at| now.duration_since(at) > Duration::from_millis(1500)) {
            self.next = None;
        }
        self.effective = self.effective.min(hard);
        if !filter || raw >= self.effective {
            self.effective = raw;
            self.next = None;
        } else {
            let (due, peak) = self.next.get_or_insert((now + GRACE, raw));
            *peak = (*peak).max(raw);
            if now >= *due {
                self.effective = (*peak).max(self.effective.saturating_sub(STEP));
                self.next = (self.effective > raw).then_some((now + INTERVAL, raw));
            }
        }
        self.effective
    }

    pub(super) fn record(&mut self, source: Source, groups: [u64; 4], raw: u64, f: Figures) {
        let changed = self.logged.is_none_or(|(last, bound, effective)| {
            last != source
                || (raw == f.budget) != (bound == effective)
                || raw.abs_diff(bound) >= 128 << 20
                || f.budget.abs_diff(effective) >= 128 << 20
        });
        if !changed {
            return;
        }
        self.logged = Some((source, raw, f.budget));
        let [local, used, nonlocal, shared] = groups.map(|v| v >> 20);
        let room = crate::memory::commit::room();
        let other_mb = super::physical::others_mb();
        tracing::info!(
            source = source.word(),
            local,
            used,
            nonlocal,
            shared,
            other_mb = ?other_mb,
            margin = room.margin_mb,
            limit = room.limit_mb,
            pulse = *PULSE,
            input = f.system >> 20,
            admission = raw >> 20,
            effective = f.budget >> 20,
            "card memory: budget stages (MiB)"
        );
    }
}

pub(super) fn sample_time(
    filter: bool,
    pulse: bool,
    clock: impl FnOnce() -> Instant,
) -> Option<Instant> {
    (filter || pulse).then(clock)
}

#[derive(Default)]
pub(crate) struct LowMargin(Option<Instant>);

impl LowMargin {
    pub(crate) const fn new() -> Self {
        Self(None)
    }

    pub(crate) fn sustained(&mut self, now: Instant, low: bool, emergency: bool) -> bool {
        if !low {
            self.0 = None;
            return false;
        }
        let since = *self.0.get_or_insert(now);
        emergency || now.duration_since(since) >= GRACE
    }
}
