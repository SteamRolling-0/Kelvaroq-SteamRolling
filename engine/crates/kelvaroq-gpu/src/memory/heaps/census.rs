// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::submission::frame;

pub(in crate::memory) const CLASSES: usize = 16;

pub(in crate::memory) enum Source {
    Owned,
    Uploaded,
    Hash,
    Shared,
    Card,
}

pub(in crate::memory) fn class(bytes: u64) -> Option<usize> {
    (1..=CLASSES as u64 * super::STEP)
        .contains(&bytes)
        .then(|| ((bytes - 1) / super::STEP) as usize)
}

fn age(frames: u64) -> usize {
    match frames {
        0..2 => 0,
        2..10 => 1,
        10..60 => 2,
        _ => 3,
    }
}

#[derive(Default)]
struct Demand {
    turned: std::sync::atomic::AtomicBool,
    live: AtomicU64,
    peak: AtomicU64,
    burst: AtomicU64,
    frame_peak: AtomicU64,
}

impl Demand {
    fn open(&self, frame: u64) {
        self.peak
            .fetch_max(self.live.fetch_add(1, Relaxed) + 1, Relaxed);
        let key = frame << 32;
        let old = self.burst.fetch_update(Relaxed, Relaxed, |old| {
            (old >> 32 <= frame).then(|| old.max(key) + 1)
        });
        if let Ok(old) = old {
            self.frame_peak
                .fetch_max(old.saturating_sub(key) + 1, Relaxed);
        }
    }

    fn close(&self) {
        self.turned.store(true, Relaxed);
        self.live.fetch_sub(1, Relaxed);
    }

    fn take_peak(&self) -> u64 {
        let peak = self.peak.swap(0, Relaxed);
        let live = self.live.load(Relaxed);
        self.peak.fetch_max(live, Relaxed);
        peak.max(live)
    }
}

pub(super) fn turned(place: usize, class: usize) -> bool {
    DEMAND[place][class].turned.load(Relaxed)
}

type Bins = [AtomicU64; CLASSES];
static MADE: [Bins; 5] = [const { [const { AtomicU64::new(0) }; CLASSES] }; 5];
static AGES: [Bins; 4] = [const { [const { AtomicU64::new(0) }; CLASSES] }; 4];
static DEMAND: std::sync::LazyLock<[[Demand; CLASSES]; 2]> =
    std::sync::LazyLock::new(Default::default);

pub(in crate::memory) struct Life {
    born: u64,
    slot: u8,
    index: u8,
}

impl Life {
    pub(in crate::memory) fn begin(source: Source, bytes: u64) -> Option<Self> {
        let index = class(bytes)?;
        let born = frame::current();
        let slot = usize::from(matches!(source, Source::Shared));
        MADE[source as usize][index].fetch_add(1, Relaxed);
        DEMAND[slot][index].open(born);
        Some(Self {
            born,
            slot: slot as u8,
            index: index as u8,
        })
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        DEMAND[self.slot as usize][self.index as usize].close();
        let bucket = age(frame::current().saturating_sub(self.born));
        AGES[bucket][self.index as usize].fetch_add(1, Relaxed);
    }
}

pub(super) fn line() -> String {
    use std::fmt::Write;
    let mut line = String::from("classes_64k");
    for (name, counts) in ["owned", "uploaded", "hash", "shared", "card"]
        .into_iter()
        .zip(&MADE)
        .chain(
            ["age_0_1", "age_2_9", "age_10_59", "age_60_plus"]
                .into_iter()
                .zip(&AGES),
        )
    {
        let _ = write!(
            line,
            " {name}={:?}",
            counts.each_ref().map(|n| n.swap(0, Relaxed))
        );
    }
    for (place, demand) in ["card", "pc"].into_iter().zip(DEMAND.iter()) {
        let peak = demand.each_ref().map(Demand::take_peak);
        let burst = demand.each_ref().map(|d| d.frame_peak.swap(0, Relaxed));
        let _ = write!(line, " {place}_peak={peak:?} {place}_burst={burst:?}");
    }
    line
}
