// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::ResourceType;

use crate::host::{FastMap, HostList, Reuse};
use crate::submission::descriptor::host::HostHeap;
use crate::submission::descriptor::{Record, stage, staged_record};

use super::super::State;
use super::super::census::{self, C};
use super::super::record_census::{Cause, Timer};
use super::super::tables::{Entry, Own};
use super::bytes_word_of;

#[derive(Default)]
pub(in crate::submission::draw) struct RecordWords {
    under: (u64, u64, usize, u64),
    words: FastMap<RecordKey, u64>,
    first: Vec<(RecordKey, u64)>,
    occupied: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct RecordKey(u64, u64, u64, u64);

impl RecordKey {
    fn line(self) -> usize {
        ((self.0 ^ (self.0 >> 32) ^ self.1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as usize
    }

    fn of(r: &Record) -> Self {
        let pair = |a: u32, b: u32| u64::from(a) | u64::from(b) << 32;
        let c = &r.carried;
        RecordKey(
            pair(r.i, r.generation),
            pair(c[0], c[1]),
            pair(c[2], c[3]),
            u64::from(c[4]),
        )
    }
}

const WORD_TEXTURE: u64 = 1 << 32;
const WORD_BYTES: u64 = 1 << 33;
const RECORD_WORDS_MOST: usize = 1 << 14;

impl RecordWords {
    fn under(&mut self, under: (u64, u64, usize, u64)) {
        if self.under != under {
            self.under = under;
            self.occupied = 0;
            self.words.reuse();
        }
    }

    fn find(&self, r: &Record) -> Option<u64> {
        let key = RecordKey::of(r);
        if self.occupied != 0 {
            let line = key.line();
            if self.occupied & (1 << line) != 0 {
                let (stored, value) = self.first[line];
                if key == stored {
                    return Some(value);
                }
            } else {
                return None;
            }
        }
        self.words.get(&key).copied()
    }

    fn put(&mut self, r: &Record, value: u64) {
        self.insert(RecordKey::of(r), value, super::super::stand_enabled());
    }

    fn insert(&mut self, key: RecordKey, value: u64, direct: bool) {
        if self.words.len() + self.occupied.count_ones() as usize >= RECORD_WORDS_MOST {
            return;
        }
        if direct {
            if self.first.is_empty() {
                self.first.resize(64, Default::default());
            }
            let line = key.line();
            if self.occupied & (1 << line) == 0 || self.first[line].0 == key {
                self.occupied |= 1 << line;
                self.first[line] = (key, value);
                return;
            }
        }
        self.words.insert(key, value);
    }

    pub(in crate::submission::draw) fn clear(&mut self) {
        self.under = (0, 0, 0, 0);
        self.occupied = 0;
        self.words.reuse();
    }

    pub(in crate::submission::draw) fn let_room_go(&mut self) {
        *self = RecordWords::default();
    }
}

pub(in crate::submission::draw) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_DESC_MEMO").is_ok_and(|v| v.trim() == "0");
        let said = if on { "on" } else { "off" };
        tracing::info!("table lists' words by record (KELVAROQ_DESC_MEMO): {said}");
        on
    })
}

impl State {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::submission::draw) fn entry_by_record(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &HostHeap,
        heap_key: usize,
        handle: u64,
        kind: ResourceType,
        read: bool,
        snapshot: Option<&[u64; 4]>,
    ) -> Option<(Entry, bool)> {
        let time = Timer::start();
        let record = title.and_then(|_| match snapshot {
            Some(words) => from_fill(*words),
            None => staged_record(handle),
        });
        let Some(record) = record else {
            let entry = self.entry_found(
                list, title, host, heap_key, true, handle, None, kind, read, None,
            );
            census::called(entry.as_ref(), host.title_null());
            time.end(Cause::Translate);
            return entry.map(|e| (e, false));
        };
        let moved = stage::moved();
        self.record_words
            .under((list.id(), self.live.serial(), heap_key, moved));
        if let Some(value) = self.record_words.find(&record) {
            let word = value as u32;
            if value & WORD_BYTES != 0 {
                census::add(C::WordsFound, 1);
                time.end(Cause::Record);
                return Some((Entry::lasting(word, Own::Place), true));
            }
            let texture = value & WORD_TEXTURE != 0;
            if let Some(n) = stage::numbered(word)
                && self.seen.named.test(n)
            {
                let ready = self.seen.ready(list, n, kind, texture);
                if ready.is_some() || !read {
                    census::add(C::WordsFound, 1);
                    time.end(Cause::Record);
                    return Some((Entry::staged(word, ready, texture), false));
                }
            }
        }
        census::add(C::WordsAnew, 1);
        if let Some(word) = bytes_word_of(list, host, &record) {
            self.record_words.put(&record, u64::from(word) | WORD_BYTES);
            time.end(Cause::Translate);
            return Some((Entry::lasting(word, Own::Place), true));
        }
        let entry = self.entry_found(
            list,
            title,
            host,
            heap_key,
            true,
            handle,
            Some(record),
            kind,
            read,
            None,
        );
        census::called(entry.as_ref(), host.title_null());
        let entry = entry?;
        if entry.own == Own::None
            && entry.word != host.title_null()
            && stage::numbered(entry.word).is_some_and(|n| self.seen.named.test(n))
            && stage::moved() == moved
        {
            let texture = if entry.texture { WORD_TEXTURE } else { 0 };
            self.record_words
                .put(&record, u64::from(entry.word) | texture);
        }
        time.end(Cause::Translate);
        Some((entry, false))
    }
}

fn from_fill(words: [u64; 4]) -> Option<Record> {
    let [[a, b], [c, d], [e, f], [g, h]] = words.map(|w| [w as u32, (w >> 32) as u32]);
    crate::submission::descriptor::staged_words([a, b, c, d, e, f, g, h])
}
