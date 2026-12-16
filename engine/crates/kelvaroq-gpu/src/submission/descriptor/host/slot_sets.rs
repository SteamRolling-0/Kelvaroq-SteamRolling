// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Release, SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock};

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_SLOT_BITSETS").map_or(true, |v| v.trim() != "0");
        let how = if on {
            "bits with no lock"
        } else {
            "two locked sets, one inside the other"
        };
        tracing::info!("view heaps: buffer slots kept as {how} (KELVAROQ_SLOT_BITSETS)");
        on
    })
}

fn lock<T>(set: &Mutex<T>) -> MutexGuard<'_, T> {
    set.lock().unwrap_or_else(|e| e.into_inner())
}

fn push_bits(out: &mut Vec<u32>, k: usize, mut bits: u64, most: usize) {
    while bits != 0 && out.len() < most {
        out.push((k * 64) as u32 + bits.trailing_zeros());
        bits &= bits - 1;
    }
}

pub(super) struct SlotBits {
    words: Box<[AtomicU64]>,
    slots: u32,
}

impl SlotBits {
    pub(super) fn new(slots: u32) -> Self {
        let words = (slots as usize).div_ceil(64);
        SlotBits {
            words: (0..words).map(|_| AtomicU64::new(0)).collect(),
            slots,
        }
    }

    fn at(&self, index: u32) -> Option<(&AtomicU64, u64)> {
        (index < self.slots).then(|| (&self.words[index as usize / 64], 1 << (index % 64)))
    }

    pub(super) fn insert(&self, index: u32) -> bool {
        self.at(index)
            .is_some_and(|(word, bit)| word.fetch_or(bit, AcqRel) & bit == 0)
    }

    pub(super) fn remove(&self, index: u32) -> bool {
        self.at(index)
            .is_some_and(|(word, bit)| word.fetch_and(!bit, AcqRel) & bit != 0)
    }

    pub(super) fn contains(&self, index: u32) -> bool {
        self.at(index)
            .is_some_and(|(word, bit)| word.load(Acquire) & bit != 0)
    }

    pub(super) fn listed_from(&self, from: u32, most: usize) -> Vec<u32> {
        let mut out = Vec::new();
        if from >= self.slots {
            return out;
        }
        let first = from as usize / 64;
        for (k, word) in self.words.iter().enumerate().skip(first) {
            let mut bits = word.load(Acquire);
            if k == first {
                bits &= !0u64 << (from % 64);
            }
            push_bits(&mut out, k, bits, most);
            if out.len() >= most {
                break;
            }
        }
        out
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn count(&self) -> usize {
        self.words
            .iter()
            .map(|w| w.load(Acquire).count_ones() as usize)
            .sum()
    }
}

pub(super) struct ChangeBits {
    slots: SlotBits,
    summary: Box<[AtomicU64]>,
}

impl ChangeBits {
    pub(super) fn new(slots: u32) -> Self {
        let words = (slots as usize).div_ceil(64);
        ChangeBits {
            slots: SlotBits::new(slots),
            summary: (0..words.div_ceil(64)).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    pub(super) fn insert(&self, index: u32) {
        let Some((word, bit)) = self.slots.at(index) else {
            return;
        };
        word.fetch_or(bit, SeqCst);
        let k = index as usize / 64;
        let (summary, mark) = (&self.summary[k / 64], 1u64 << (k % 64));
        if summary.load(SeqCst) & mark == 0 {
            summary.fetch_or(mark, Release);
        }
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn contains(&self, index: u32) -> bool {
        self.slots.contains(index)
    }

    pub(super) fn take(&self) -> Vec<u32> {
        self.take_with(|_| ())
    }

    pub(super) fn take_with(&self, mut after_word: impl FnMut(usize)) -> Vec<u32> {
        let mut out = Vec::new();
        for (s, summary) in self.summary.iter().enumerate() {
            if summary.load(Acquire) == 0 {
                continue;
            }
            let mut named = summary.swap(0, SeqCst);
            while named != 0 {
                let k = s * 64 + named.trailing_zeros() as usize;
                named &= named - 1;
                let bits = self.slots.words[k].swap(0, SeqCst);
                push_bits(&mut out, k, bits, usize::MAX);
                after_word(k);
            }
        }
        out
    }
}

pub(super) enum BufferSets {
    Bits {
        buffers: SlotBits,
        changed: ChangeBits,
    },
    Locked {
        buffers: Mutex<BTreeSet<u32>>,
        changed: Mutex<HashSet<u32>>,
    },
}

impl BufferSets {
    pub(super) fn new(slots: u32) -> Self {
        Self::with(slots, on())
    }

    pub(super) fn with(slots: u32, bits: bool) -> Self {
        if bits {
            BufferSets::Bits {
                buffers: SlotBits::new(slots),
                changed: ChangeBits::new(slots),
            }
        } else {
            BufferSets::Locked {
                buffers: Mutex::default(),
                changed: Mutex::default(),
            }
        }
    }

    pub(super) fn track(&self, index: u32, buffer: bool) {
        match self {
            BufferSets::Bits { buffers, changed } => {
                let was = if buffer {
                    buffers.insert(index);
                    true
                } else {
                    buffers.remove(index)
                };
                if was {
                    changed.insert(index);
                }
            }
            BufferSets::Locked { buffers, changed } => {
                let mut buffers = lock(buffers);
                let was = if buffer {
                    buffers.insert(index);
                    true
                } else {
                    buffers.remove(&index)
                };
                if was {
                    lock(changed).insert(index);
                }
            }
        }
    }

    pub(super) fn holds(&self, index: u32) -> bool {
        match self {
            BufferSets::Bits { buffers, .. } => buffers.contains(index),
            BufferSets::Locked { buffers, .. } => lock(buffers).contains(&index),
        }
    }

    pub(super) fn written(&self, index: u32) {
        match self {
            BufferSets::Bits { changed, .. } => changed.insert(index),
            BufferSets::Locked { changed, .. } => {
                lock(changed).insert(index);
            }
        }
    }

    pub(super) fn slots(&self) -> Vec<u32> {
        self.slots_from(0, usize::MAX)
    }

    pub(super) fn slots_from(&self, from: u32, most: usize) -> Vec<u32> {
        match self {
            BufferSets::Bits { buffers, .. } => buffers.listed_from(from, most),
            BufferSets::Locked { buffers, .. } => {
                lock(buffers).range(from..).take(most).copied().collect()
            }
        }
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn count(&self) -> usize {
        match self {
            BufferSets::Bits { buffers, .. } => buffers.count(),
            BufferSets::Locked { buffers, .. } => lock(buffers).len(),
        }
    }

    pub(super) fn take_written(&self) -> Vec<u32> {
        match self {
            BufferSets::Bits { changed, .. } => changed.take(),
            BufferSets::Locked { changed, .. } => {
                std::mem::take(&mut *lock(changed)).into_iter().collect()
            }
        }
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn is_written(&self, index: u32) -> bool {
        match self {
            BufferSets::Bits { changed, .. } => changed.contains(index),
            BufferSets::Locked { changed, .. } => lock(changed).contains(&index),
        }
    }
}
