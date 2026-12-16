// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Store;
use crate::memory::card_budget::{self, Figures};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

const MAX_BYTES: u64 = 16 << 20;
const MAX_TEXTURES: usize = 256;
const MAX_AGE: Duration = Duration::from_secs(1);

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_MIP_REUSE_GRACE").ok().as_deref());
        if on {
            tracing::info!("mip store: short reuse window on active heaps below budget");
        }
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

fn allowance(f: &Figures, free: u64, want: u64, recover: u64, commit_near: bool) -> u64 {
    if want != 0 || recover != 0 || commit_near || free < f.reserve() / 2 {
        return 0;
    }
    MAX_BYTES.min(f.budget.saturating_sub(f.used))
}

fn suffix(
    newest: impl Iterator<Item = Option<(u64, Duration, u64)>>,
    mut room: u64,
) -> Option<u64> {
    let mut first = None;
    for (since, age, bytes) in newest.take(MAX_TEXTURES).map_while(|item| item) {
        if age >= MAX_AGE || bytes == 0 || bytes > room {
            break;
        }
        room -= bytes;
        first = Some(since);
    }
    first
}

impl Store {
    pub(super) fn grace_start(
        &self,
        f: &Figures,
        free: u64,
        want: u64,
        recover: u64,
    ) -> Option<u64> {
        let room = allowance(f, free, want, recover, card_budget::pressure::commit_near());
        if room == 0 || !card_budget::tiers_on() {
            return None;
        }
        let mixed = crate::textures::heap::mixed_pieces();
        let newest = self.kept.iter().rev().map(|(&since, name)| {
            let s = self.by_name.get(name)?;
            let bytes = mixed(s.hosted.made()?)?;
            Some((since, s.kept_at.elapsed(), bytes.max(s.bytes)))
        });
        suffix(newest, room)
    }
}

static PASSES: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);

pub(super) fn spared(count: usize) {
    PASSES.fetch_add(1, Relaxed);
    PEAK.fetch_max(count as u64, Relaxed);
}

pub(super) fn reused() {
    HITS.fetch_add(1, Relaxed);
}

pub(crate) fn report() {
    let passes = PASSES.load(Relaxed);
    if passes > 0 {
        tracing::info!(
            passes,
            peak = PEAK.load(Relaxed),
            hits = HITS.load(Relaxed),
            "mip store: age passes with a reuse window since start"
        );
    }
}
