// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::host::{FastMap, HostList, Reuse};
use crate::submission::descriptor::host::HostHeap;
use crate::submission::descriptor::stage;
use crate::submission::tablefill;

use super::super::State;
use super::super::census::{self, C};
use super::{Built, Counts, LASTS_SHIFT, Lasts, OWED, Own, Pending, TEXTURE, entry_kind};

const LISTS_MOST: usize = 1 << 11;
const ENTRIES_MOST: usize = 1 << 13;
const WORDS_MOST: usize = 1 << 15;

const SHAPE: u32 = tablefill::INDEX | 3 << tablefill::CLASS_SHIFT;

pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_DESC_LIST_REUSE").is_ok_and(|v| v.trim() == "0");
        let said = if on { "on" } else { "off" };
        tracing::info!("table lists kept by content (KELVAROQ_DESC_LIST_REUSE): {said}");
        on
    })
}

#[derive(Default)]
pub(in crate::submission::draw) struct KeptLists {
    under: (u64, u64, u64, usize, u64),
    heads: FastMap<u64, u32>,
    lists: Vec<Kept>,
    words: Vec<u32>,
    at: Vec<u16>,
    entries: Vec<u32>,
    records: Vec<[u64; 4]>,
    bytes: Vec<u32>,
    looked: Vec<[u64; 4]>,
}

#[derive(Clone, Copy)]
struct Kept {
    layout: u64,
    count: u32,
    next: u32,
    words: u32,
    entries: u32,
    n: u32,
    bytes: u32,
    n_bytes: u32,
    chunk: usize,
    offset: u64,
}

const NONE: u32 = u32::MAX;

impl KeptLists {
    fn under(&mut self, under: (u64, u64, u64, usize, u64)) {
        if self.under != under {
            self.under = under;
            self.forget();
        }
    }

    fn forget(&mut self) {
        self.heads.reuse();
        self.lists.reuse();
        self.words.reuse();
        self.at.reuse();
        self.entries.reuse();
        self.records.reuse();
        self.bytes.reuse();
    }

    pub(in crate::submission::draw) fn clear(&mut self) {
        self.under = (0, 0, 0, 0, 0);
        self.forget();
        self.looked.reuse();
    }

    pub(in crate::submission::draw) fn let_room_go(&mut self) {
        *self = KeptLists::default();
    }

    unsafe fn read(&mut self, table: u64, entries: &[u32], layout: u64, count: u32) -> u64 {
        self.looked.clear();
        let mut key = Key::new(layout, count, entries.len());
        for &e in entries {
            let k = e & tablefill::INDEX;
            let record =
                unsafe { ((table + u64::from(k) * 32) as *const [u64; 4]).read_unaligned() };
            key.entry(e & SHAPE, &record);
            self.looked.push(record);
        }
        key.end()
    }

    pub(super) fn current_record(&self, index: usize) -> [u64; 4] {
        self.looked[index]
    }

    fn find(&self, key: u64, layout: u64, count: u32, entries: &[u32]) -> Option<u32> {
        let mut at = *self.heads.get(&key)?;
        while at != NONE {
            let kept = self.lists[at as usize];
            if kept.layout == layout && kept.count == count && kept.n as usize == entries.len() {
                let from = kept.entries as usize;
                let kept_entries = &self.entries[from..from + entries.len()];
                let shape = kept_entries
                    .iter()
                    .zip(entries)
                    .all(|(a, b)| (a ^ b) & SHAPE == 0);
                if shape && self.records[from..from + entries.len()] == self.looked[..] {
                    return Some(at);
                }
            }
            at = kept.next;
        }
        None
    }

    fn keep(&mut self, key: u64, built: &Built, null: u32) -> bool {
        let n = built.entries.len();
        let carries = |&e: &u32| carried(e, built.words[(e & tablefill::INDEX) as usize], null);
        if self.looked.len() != n
            || self.lists.len() >= LISTS_MOST
            || self.entries.len() + n > ENTRIES_MOST
            || self.words.len() + built.words.len() > WORDS_MOST
            || !built.entries.iter().all(carries)
        {
            return false;
        }
        let at = self.lists.len() as u32;
        let next = self.heads.insert(key, at).unwrap_or(NONE);
        self.lists.push(Kept {
            layout: built.layout,
            count: built.count,
            next,
            words: self.words.len() as u32,
            entries: self.entries.len() as u32,
            n: n as u32,
            bytes: self.bytes.len() as u32,
            n_bytes: built.bytes.len() as u32,
            chunk: built.chunk,
            offset: built.offset,
        });
        self.words.extend_from_slice(&built.words);
        self.at.extend_from_slice(&built.at);
        self.entries.extend_from_slice(&built.entries);
        self.records.extend_from_slice(&self.looked);
        self.bytes.extend_from_slice(&built.bytes);
        true
    }

    fn lend(&self, at: u32, built: &mut Built) {
        let kept = self.lists[at as usize];
        let words = kept.words as usize..kept.words as usize + kept.count.max(1) as usize;
        let entries = kept.entries as usize..(kept.entries + kept.n) as usize;
        let bytes = kept.bytes as usize..(kept.bytes + kept.n_bytes) as usize;
        built.words.clear();
        built.words.extend_from_slice(&self.words[words.clone()]);
        built.at.clear();
        built.at.extend_from_slice(&self.at[words]);
        built.entries.clear();
        built
            .entries
            .extend_from_slice(&self.entries[entries.clone()]);
        built.records.clear();
        built
            .records
            .extend(self.records[entries].iter().copied().map(Some));
        built.bytes.clear();
        built.bytes.extend_from_slice(&self.bytes[bytes]);
        (built.chunk, built.offset) = (kept.chunk, kept.offset);
        (built.layout, built.count) = (kept.layout, kept.count);
    }
}

fn carried(entry: u32, word: u32, null: u32) -> bool {
    match Own::of(entry) {
        Own::None => word != null,
        Own::Place => word & kelvaroq_shader::emit::BYTES_IN_HEAP != 0,
        Own::View | Own::Refused => false,
    }
}

struct Key(u64);

impl Key {
    fn new(layout: u64, count: u32, n: usize) -> Self {
        let mut key = Key(0x6C69_7374);
        key.word(layout);
        key.word(u64::from(count) << 32 | n as u64);
        key
    }

    fn entry(&mut self, shape: u32, record: &[u64; 4]) {
        self.word(u64::from(shape));
        record.iter().for_each(|&w| self.word(w));
    }

    fn word(&mut self, x: u64) {
        let h = (self.0 ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 31);
    }

    fn end(self) -> u64 {
        let h = (self.0 ^ (self.0 >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^ (h >> 29)
    }
}

impl State {
    /// # Safety
    /// The table's first `in_heap` entries lie in its view heap.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn kept_key(
        &mut self,
        list: &HostList,
        heap_key: usize,
        staged_here: bool,
        (table, in_heap): (u64, u32),
        (layout, count): (u64, u32),
        moved: u64,
        entries: &[u32],
    ) -> Option<u64> {
        if layout == 0 || !staged_here || in_heap < count || !on() {
            return None;
        }
        let serial = self.live.serial();
        self.kept_lists
            .under((self.part, list.id(), serial, heap_key, moved));
        census::add(C::ListsLooked, 1);
        Some(unsafe { self.kept_lists.read(table, entries, layout, count) })
    }

    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
    pub(super) fn take_kept<const DIRECT: bool>(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        heap_key: usize,
        key: u64,
        (table, first, layout, count): (u64, u32, u64, u32),
        now: Counts,
        built: &mut Built,
    ) -> bool {
        if stage::moved() != now.moved {
            return false;
        }
        let Some(at) = self.kept_lists.find(key, layout, count, &built.entries) else {
            return false;
        };
        self.kept_lists.lend(at, built);
        let null = host.title_null();
        let mut pending =
            Pending::<DIRECT>::begin(&mut built.owing, &mut built.shaped, built.words.len());
        for i in 0..built.entries.len() {
            let e = built.entries[i];
            let word = built.words[(e & tablefill::INDEX) as usize];
            let lasts = match Own::of(e) {
                Own::None if word != null => {
                    self.named_ready(list, word, entry_kind(e), e & TEXTURE != 0)
                }
                _ => Some(Lasts::List),
            };
            let owes = match lasts {
                Some(lasts) => (lasts as u32) << LASTS_SHIFT,
                None => OWED | (Lasts::Counts as u32) << LASTS_SHIFT,
            };
            built.entries[i] = e & !(OWED | 3 << LASTS_SHIFT) | owes;
            pending.entry(built.entries[i]);
        }
        built.owed = pending.finish(&built.entries);
        built.found.clear();
        (built.part, built.list, built.live) = (self.part, list.id(), self.live.serial());
        (built.heap, built.writes, built.counts, built.made) = (heap_key, 0, now, true);
        let mut counted = census::Build::start(layout, count);
        for (e, record) in built.entries.iter().zip(&built.records) {
            counted.entry(e & SHAPE, record.as_ref());
        }
        counted.taken(list.id());
        #[cfg(feature = "diagnostics")]
        for i in 0..built.entries.len() {
            let e = built.entries[i];
            let k = e & tablefill::INDEX;
            let (word, was_bytes) = (built.words[k as usize], built.bytes.contains(&k));
            let handle = table + u64::from(k) * 32;
            self.carry_checked(
                list,
                Some(first + k),
                host,
                heap_key,
                true,
                handle,
                e,
                word,
                was_bytes,
            );
        }
        true
    }

    pub(super) fn keep_built(&mut self, key: u64, moved: u64, null: u32, built: &Built) {
        if stage::moved() == moved && self.kept_lists.keep(key, built, null) {
            census::add(C::ListsKept, 1);
        }
    }
}
