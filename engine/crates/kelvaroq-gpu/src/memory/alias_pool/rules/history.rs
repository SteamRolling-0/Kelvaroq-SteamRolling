// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::super::Facts;
use super::{Key, Member, Touch};

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::switch("KELVAROQ_ALIAS_HISTORY");
        tracing::info!(on, "alias pool colour histories (KELVAROQ_ALIAS_HISTORY)");
        on
    })
}

fn candidate(touch: Touch, key: Key) -> bool {
    const DEPTH: u64 = 2;
    const UAV: u64 = 4;
    let [width, height, _, levels, _, flags] = key.shape;
    if flags & (DEPTH | UAV) != UAV {
        return false;
    }
    match touch {
        Touch::Unordered | Touch::UnorderedDiscarded | Touch::Unknown | Touch::Read => true,
        Touch::Target | Touch::Write => levels > 1 || (levels == 0 && width.max(height) > 1),
    }
}

pub(super) fn member(
    touch: Touch,
    facts: Option<Facts>,
    key: Option<Key>,
    enabled: bool,
) -> Member<'static> {
    let history = enabled
        && facts.is_none_or(|f| f.partners != 0)
        && key.is_some_and(|k| candidate(touch, k));
    Member {
        touch: Some(touch),
        facts,
        history,
        ..Member::default()
    }
}

#[derive(Default)]
pub(crate) struct Footprint {
    live: AtomicU64,
    peak: AtomicU64,
}

pub(crate) static CARD: Footprint = Footprint {
    live: AtomicU64::new(0),
    peak: AtomicU64::new(0),
};

impl Footprint {
    pub(crate) fn add(&self, bytes: u64) {
        let live = self.live.fetch_add(bytes, Relaxed) + bytes;
        self.peak.fetch_max(live, Relaxed);
    }

    pub(crate) fn remove(&self, bytes: u64) {
        self.live.fetch_sub(bytes, Relaxed);
    }

    pub(super) fn line(&self) -> String {
        let live = self.live.load(Relaxed);
        let peak = self.peak.load(Relaxed);
        if peak == 0 {
            return String::new();
        }
        format!("; colour history on card: {live} bytes live, {peak} bytes peak")
    }
}
