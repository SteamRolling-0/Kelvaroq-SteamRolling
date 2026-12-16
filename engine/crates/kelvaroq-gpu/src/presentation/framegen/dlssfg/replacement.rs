use std::sync::LazyLock;
use std::time::{Duration, Instant};

use super::{Ahead, Generator, Made, Presenting, Work, drain};

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("KELVAROQ_FG_NGX_STABLE")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    });
    *ON
}

pub(super) fn cancel(ahead: &mut Option<Ahead>) {
    match ahead {
        Some(Ahead::Making(m)) if m.generator == Generator::Dlss => *ahead = Some(Ahead::Cancelled),
        Some(Ahead::Made(f)) if f.made_for.generator == Generator::Dlss => *ahead = None,
        _ => {}
    }
}

pub(super) fn room(live: u64) -> bool {
    live < 2
}

#[derive(Default)]
pub(super) struct Sizes {
    wanted: Option<Made>,
    changed: Option<Instant>,
}

impl Sizes {
    fn stable(&mut self, wanted: Made, now: Instant) -> bool {
        if wanted.generator != Generator::Dlss {
            *self = Self::default();
            return true;
        }
        if self.wanted.replace(wanted).is_some_and(|old| old != wanted) {
            self.changed = Some(now);
        }
        self.changed
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(1))
    }
}

impl Presenting {
    pub(super) fn ready_for(&mut self, wanted: Made, now: Instant) -> bool {
        if !enabled() {
            return true;
        }
        if self
            .feature
            .as_ref()
            .is_some_and(|f| f.made_for.generator == Generator::Dlss && f.made_for != wanted)
            && let Some(old) = self.feature.take()
        {
            self.retire(drain::boxed(Work::Replacement, old));
            self.let_go_run();
            self.anew = true;
            self.earlier = None;
        }
        self.sizes.stable(wanted, now)
    }
}
