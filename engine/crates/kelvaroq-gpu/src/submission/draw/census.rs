// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::host::FastSet;
use crate::submission::tablefill::{self, Described};

#[derive(Clone, Copy)]
#[repr(usize)]
pub(super) enum C {
    BindsTransient,
    BindsPersistent,
    Stood,
    StoodWorked,
    Worked,
    BuiltFromBefore,
    BuiltWhole,
    BuiltPersistent,
    Retaken,
    LookedTransient,
    LookedPersistent,
    Carried,
    Bytes,
    Redone,
    Calls,
    CallsFast,
    CallsStaged,
    CallsConstant,
    CallsSingle,
    CallsNull,
    Sampled,
    SeenFrame,
    SeenList,
    Contents,
    ContentFrame,
    ContentList,
    WordsFound,
    WordsAnew,
    ListsLooked,
    ListsTaken,
    ListsKept,
    End,
}

const COUNT: usize = C::End as usize;

const SAMPLE: u64 = 8;

const KEYS_MOST: usize = 1 << 17;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_DESC_CENSUS").is_ok_and(|v| v.trim() == "1");
        let said = if on { "on" } else { "off" };
        tracing::info!("table lists' census (KELVAROQ_DESC_CENSUS): {said}");
        on
    })
}

struct Counts {
    counts: [Cell<u64>; COUNT],
    adds: Cell<u32>,
}

const FLUSH_EVERY: u32 = 256;

impl Counts {
    const fn new() -> Self {
        Counts {
            counts: [const { Cell::new(0) }; COUNT],
            adds: Cell::new(0),
        }
    }

    fn add(&self, c: C, by: u64, totals: &[AtomicU64; COUNT]) {
        let n = &self.counts[c as usize];
        n.set(n.get() + by);
        self.adds.set(self.adds.get() + 1);
        if self.adds.get() >= FLUSH_EVERY {
            self.flush(totals);
        }
    }

    fn flush(&self, totals: &[AtomicU64; COUNT]) {
        self.adds.set(0);
        for (total, mine) in totals.iter().zip(&self.counts) {
            let v = mine.replace(0);
            if v != 0 {
                total.fetch_add(v, Relaxed);
            }
        }
    }
}

static TOTALS: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];

thread_local! {
    static MINE: Counts = const { Counts::new() };
    static SIGHT: RefCell<Sight> = RefCell::new(Sight::default());
}

pub(super) fn add(c: C, by: u64) {
    if on() {
        MINE.with(|m| m.add(c, by, &TOTALS));
    }
}

pub(super) fn bound(persistent: bool) {
    add(
        if persistent {
            C::BindsPersistent
        } else {
            C::BindsTransient
        },
        1,
    );
}

fn record_key(record: &[u64; 4], class: u32) -> u64 {
    let mut h = Mix(u64::from(class).wrapping_add(0x51));
    for &w in record {
        h.word(w);
    }
    h.end()
}

fn sampled(key: u64) -> bool {
    key.is_multiple_of(SAMPLE)
}

fn content_start(layout: u64, count: u32) -> u64 {
    let mut h = Mix(0x7AB1E);
    h.word(layout);
    h.word(u64::from(count));
    h.0
}

fn content_word(at: u64, entry: u32, record: Option<&[u64; 4]>) -> u64 {
    let mut h = Mix(at);
    h.word(u64::from(entry));
    match record {
        Some(r) => r.iter().for_each(|&w| h.word(w)),
        None => h.word(u64::MAX),
    }
    h.0
}

fn content_key(at: u64) -> u64 {
    Mix(at).end()
}

struct Mix(u64);

impl Mix {
    fn word(&mut self, x: u64) {
        let h = (self.0 ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 31);
    }

    fn end(self) -> u64 {
        let h = (self.0 ^ (self.0 >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^ (h >> 29)
    }
}

#[derive(Default)]
struct Sight {
    frame: u64,
    records: FastSet<u64>,
    list_records: FastSet<u64>,
    contents: FastSet<u64>,
    list_contents: FastSet<u64>,
}

impl Sight {
    fn at(&mut self, frame: u64) {
        if self.frame != frame {
            self.frame = frame;
            for set in [
                &mut self.records,
                &mut self.list_records,
                &mut self.contents,
                &mut self.list_contents,
            ] {
                set.clear();
            }
        }
    }

    fn record(&mut self, frame: u64, list: u64, key: u64) -> (bool, bool) {
        self.at(frame);
        seen(&mut self.records, &mut self.list_records, list, key)
    }

    fn content(&mut self, frame: u64, list: u64, key: u64) -> (bool, bool) {
        self.at(frame);
        seen(&mut self.contents, &mut self.list_contents, list, key)
    }
}

fn seen(frame: &mut FastSet<u64>, listed: &mut FastSet<u64>, list: u64, key: u64) -> (bool, bool) {
    for set in [&mut *frame, &mut *listed] {
        if set.len() >= KEYS_MOST {
            set.clear();
        }
    }
    let mut with = Mix(key);
    with.word(list);
    (!frame.insert(key), !listed.insert(with.end()))
}

fn content(list: u64, key: u64) {
    let frame = crate::submission::frame::current();
    let (in_frame, in_list) = SIGHT.with_borrow_mut(|s| s.content(frame, list, key));
    MINE.with(|m| {
        m.add(C::Contents, 1, &TOTALS);
        m.add(C::ContentFrame, u64::from(in_frame), &TOTALS);
        m.add(C::ContentList, u64::from(in_list), &TOTALS);
    });
}

pub(super) struct Build {
    on: bool,
    content: u64,
    looked: u64,
    bytes: u64,
    others: u64,
}

impl Build {
    pub(super) fn start(layout: u64, count: u32) -> Self {
        let on = on();
        let content = if on { content_start(layout, count) } else { 0 };
        Build {
            on,
            content,
            looked: 0,
            bytes: 0,
            others: 0,
        }
    }

    pub(super) fn entry(&mut self, shape: u32, record: Option<&[u64; 4]>) {
        if self.on {
            self.looked += 1;
            self.content = content_word(self.content, shape, record);
        }
    }

    pub(super) fn not_carried(&self, list: u64, record: Option<&[u64; 4]>, entry: u32) {
        let Some(record) = record.filter(|_| self.on) else {
            return;
        };
        let key = record_key(record, entry >> tablefill::CLASS_SHIFT & 3);
        if !sampled(key) {
            return;
        }
        let frame = crate::submission::frame::current();
        let (in_frame, in_list) = SIGHT.with_borrow_mut(|s| s.record(frame, list, key));
        MINE.with(|m| {
            m.add(C::Sampled, 1, &TOTALS);
            m.add(C::SeenFrame, u64::from(in_frame), &TOTALS);
            m.add(C::SeenList, u64::from(in_list), &TOTALS);
        });
    }

    pub(super) fn found(&mut self, bytes: bool) {
        if bytes {
            self.bytes += 1;
        } else {
            self.others += 1;
        }
    }

    pub(super) fn built(self, list: u64, described: Described, from_before: bool, carried: u64) {
        if !self.on {
            return;
        }
        let persistent = matches!(described, Described::Persistent(_));
        let (built, looked) = match (persistent, from_before) {
            (true, _) => (C::BuiltPersistent, C::LookedPersistent),
            (false, true) => (C::BuiltFromBefore, C::LookedTransient),
            (false, false) => (C::BuiltWhole, C::LookedTransient),
        };
        add(built, 1);
        add(looked, self.looked);
        add(C::Carried, carried);
        add(C::Bytes, self.bytes);
        add(C::Redone, self.others);
        if !persistent {
            content(list, content_key(self.content));
        }
    }

    pub(super) fn taken(self, list: u64) {
        add(C::ListsTaken, 1);
        if self.on {
            content(list, content_key(self.content));
        }
    }
}

pub(super) fn called(entry: Option<&super::tables::Entry>, null: u32) {
    use super::tables::Own;
    if !on() {
        return;
    }
    MINE.with(|m| {
        m.add(C::Calls, 1, &TOTALS);
        let Some(e) = entry else { return };
        let c = match e.own {
            Own::None if e.word == null => C::CallsNull,
            Own::None => C::CallsStaged,
            Own::Place => C::CallsConstant,
            Own::View | Own::Refused => C::CallsSingle,
        };
        m.add(c, 1, &TOTALS);
    });
}

static LAST: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];

pub(crate) fn line() {
    if !on() {
        return;
    }
    MINE.with(|m| m.flush(&TOTALS));
    let frame = crate::submission::frame::current();
    let moved = crate::submission::descriptor::stage::moved();
    let was = [LAST[0].swap(frame, Relaxed), LAST[1].swap(moved, Relaxed)];
    let counts: [u64; COUNT] = std::array::from_fn(|i| TOTALS[i].swap(0, Relaxed));
    if was[0] == u64::MAX || frame <= was[0] {
        return;
    }
    if let Some(text) = format_line(&counts, frame - was[0], moved.wrapping_sub(was[1])) {
        tracing::info!("{text}");
    }
}

fn format_line(counts: &[u64; COUNT], frames: u64, moved: u64) -> Option<String> {
    let at = |c: C| counts[c as usize] as f64 / frames as f64;
    let share = |part: C, whole: C| {
        let whole = counts[whole as usize];
        if whole == 0 {
            0.0
        } else {
            100.0 * counts[part as usize] as f64 / whole as f64
        }
    };
    let binds = counts[C::BindsTransient as usize] + counts[C::BindsPersistent as usize];
    if binds == 0 || frames == 0 {
        return None;
    }
    let transient = 100.0 * counts[C::BindsTransient as usize] as f64 / binds as f64;
    let looked = at(C::LookedTransient) + at(C::LookedPersistent);
    let staged = at(C::CallsStaged);
    let fast = at(C::CallsFast).min(staged);
    Some(format!(
        "table lists' census per frame over {frames} frames: binds {binds:.0} ({transient:.1}% \
         transient); standing lists {stood:.0} idle, {stood_worked:.0} working {worked:.0} \
         entries; built {from_before:.0} from the fill before, {whole:.0} whole, \
         {built_persistent:.0} persistent, {retaken:.1} walked again; entries looked at \
         {looked:.0} ({looked_transient:.0} transient, {looked_persistent:.0} persistent): \
         {carried:.0} carried, {bytes:.0} by their bytes, {redone:.0} found; list_entry \
         {calls:.0}: {staged:.0} staged ({fast:.0} fast, {taken:.0} taken), {constant:.0} \
         constants, {single:.0} single, {null:.0} null; records seen again {seen_frame:.1}% in \
         the frame, {seen_list:.1}% in the host list ({sampled:.0} sampled, 1 in {SAMPLE}); \
         contents built again {content_frame:.1}% in the frame, {content_list:.1}% in the host \
         list; staged slots moved {moved:.1}; words by record {words_found:.0} found, \
         {words_anew:.0} anew; kept lists {lists_taken:.0} taken of {lists_looked:.0} looked \
         up, {lists_kept:.0} kept",
        binds = binds as f64 / frames as f64,
        stood = at(C::Stood),
        stood_worked = at(C::StoodWorked),
        worked = at(C::Worked),
        from_before = at(C::BuiltFromBefore),
        whole = at(C::BuiltWhole),
        built_persistent = at(C::BuiltPersistent),
        retaken = at(C::Retaken),
        looked_transient = at(C::LookedTransient),
        looked_persistent = at(C::LookedPersistent),
        carried = at(C::Carried),
        bytes = at(C::Bytes),
        redone = at(C::Redone),
        calls = at(C::Calls),
        taken = staged - fast,
        constant = at(C::CallsConstant),
        single = at(C::CallsSingle),
        null = at(C::CallsNull),
        seen_frame = share(C::SeenFrame, C::Sampled),
        seen_list = share(C::SeenList, C::Sampled),
        sampled = at(C::Sampled),
        content_frame = share(C::ContentFrame, C::Contents),
        content_list = share(C::ContentList, C::Contents),
        moved = moved as f64 / frames as f64,
        words_found = at(C::WordsFound),
        words_anew = at(C::WordsAnew),
        lists_taken = at(C::ListsTaken),
        lists_looked = at(C::ListsLooked),
        lists_kept = at(C::ListsKept),
    ))
}
