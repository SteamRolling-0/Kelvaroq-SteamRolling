// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use kelvaroq_game::hooks::StickGestures;

use super::super::driving::{Memory, Title};

pub const READ_EVERY: Duration = Duration::from_millis(30);
const MAX_GROUPS: u32 = 4096;
const MAX_MAPPINGS: u32 = 256;
pub(super) const MAX_CONTROLS: u32 = 16_384;
pub(super) const RESCAN_READS: u32 = 33;
pub(super) const RESCANS: u32 = 30;
pub const MOST_SEEN: usize = 64;

pub const HELD_RANGE: f32 = 400.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    stick: [f32; 2],
}

impl Held {
    pub fn update(&mut self, delta: [i32; 2], factor: f32, invert_y: bool) -> [f32; 2] {
        let push = |counts: i32| counts as f32 * factor / HELD_RANGE;
        let up = if invert_y { delta[1] } else { -delta[1] };
        let (x, y) = (self.stick[0] + push(delta[0]), self.stick[1] + push(up));
        let length = x.hypot(y);
        self.stick = if length > 1.0 {
            [x / length, y / length]
        } else {
            [x, y]
        };
        self.stick
    }
}

struct Placed {
    base: u64,
    layout: StickGestures,
    first: bool,
}

static PLACED: OnceLock<Placed> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);

pub fn install(base: usize, layout: StickGestures) {
    let first = !super::off("KELVAROQ_MOUSE_GESTURE_FIRST");
    let placed = Placed {
        base: base as u64,
        layout,
        first,
    };
    if PLACED.set(placed).is_ok() {
        tracing::info!(
            first,
            "mouse: the title's right-stick gestures take the mouse's motion \
             (first: the first gesture of a run counts, KELVAROQ_MOUSE_GESTURE_FIRST)"
        );
    }
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn poll(now: Instant) {
    type State = (Option<Instant>, Reader, Settle);
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    let Some(p) = PLACED.get() else { return };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (last, reader, settle) =
        guard.get_or_insert_with(|| (None, Reader::new(p.first), Settle::default()));
    if last.is_some_and(|at| now.saturating_duration_since(at) < READ_EVERY) {
        return;
    }
    *last = Some(now);
    let read = reader.read(&Title, p.base, &p.layout);
    let on = if p.first { settle.step(read) } else { read };
    say(reader, &p.layout);
    if ON.swap(on, Ordering::Relaxed) != on {
        tracing::info!(
            on,
            "mouse: a gesture of the title on the right stick (on: the mouse moves that stick)"
        );
    }
}

fn say(reader: &mut Reader, l: &StickGestures) {
    if !reader.first {
        return;
    }
    if reader.controls.len() != reader.said_controls {
        reader.said_controls = reader.controls.len();
        tracing::info!(
            found = reader.said_controls,
            of = l.gestures.len(),
            controls = reader.count,
            "mouse: the title's gesture controls found among its controls"
        );
    }
    let both = reader.records.iter().all(Option::is_some);
    if both && !reader.said_records {
        reader.said_records = true;
        tracing::info!("mouse: the right stick's two records found in the title's sources");
    }
    for seen in reader.news.drain(..) {
        let hash = match seen.hash {
            Some(h) => format!("{h:#010x}"),
            None => "?".to_owned(),
        };
        tracing::info!(
            control = seen.index,
            hash = %hash,
            gesture = seen.gesture,
            "mouse: a control of the title reads the right stick (first time this run)"
        );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Settle {
    last: bool,
    given: bool,
}

impl Settle {
    fn step(&mut self, read: bool) -> bool {
        if read == self.last {
            self.given = read;
        }
        self.last = read;
        self.given
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) at: u64,
    pub(super) tag: u64,
    pub(super) map: (u32, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    index: u16,
    hash: Option<u32>,
    gesture: bool,
}

#[derive(Debug)]
struct Reader {
    first: bool,
    count: u32,
    array: u64,
    controls: Vec<u16>,
    since_scan: u32,
    rescans: u32,
    armed: Vec<u16>,
    records: [Option<Record>; 2],
    seen: Vec<u16>,
    news: Vec<Seen>,
    said_controls: usize,
    said_records: bool,
}

impl Reader {
    const fn new(first: bool) -> Reader {
        Reader {
            first,
            count: 0,
            array: 0,
            controls: Vec::new(),
            since_scan: 0,
            rescans: 0,
            armed: Vec::new(),
            records: [None; 2],
            seen: Vec::new(),
            news: Vec::new(),
            said_controls: 0,
            said_records: false,
        }
    }

    fn read(&mut self, m: &impl Memory, base: u64, l: &StickGestures) -> bool {
        self.find_controls(m, base, l);
        if self.controls.is_empty() {
            return false;
        }
        let map = if self.first { header(m, base, l) } else { None };
        let mut on = false;
        let mut both = true;
        let mut active: Vec<u16> = Vec::new();
        for (k, &source) in l.right_stick.iter().enumerate() {
            let known = self.records[k].filter(|r| self.still(m, r, source, map));
            let Some(record) = known.or_else(|| find_record(m, base, l, source)) else {
                self.records[k] = None;
                both = false;
                continue;
            };
            self.records[k] = Some(record);
            for (control, is_active) in mappings(m, l, record.at) {
                if is_active && !active.contains(&control) {
                    active.push(control);
                }
                if !self.controls.contains(&control) {
                    continue;
                }
                if !is_active {
                    arm(&mut self.armed, control);
                } else if self.armed.contains(&control) {
                    on = true;
                }
            }
        }
        if self.first {
            if both {
                for &control in &self.controls {
                    if !active.contains(&control) {
                        arm(&mut self.armed, control);
                    }
                }
            }
            self.note_seen(m, l, &active);
        }
        on
    }

    fn still(&self, m: &impl Memory, r: &Record, source: u32, map: Option<(u32, u64)>) -> bool {
        if m.u32(r.at) != Some(source) {
            return false;
        }
        !self.first || (map == Some(r.map) && m.u8(r.tag).is_some_and(|tag| tag < 0x80))
    }

    fn find_controls(&mut self, m: &impl Memory, base: u64, l: &StickGestures) {
        let count = m.u32(base + l.controls_count as u64).unwrap_or(0);
        let array = if self.first {
            m.object(base + l.controls as u64).unwrap_or(0)
        } else {
            0
        };
        let changed = count != self.count || array != self.array;
        let missing = !changed && self.first && self.controls.len() < l.gestures.len();
        if missing {
            self.since_scan += 1;
        }
        let again = missing && self.rescans > 0 && self.since_scan >= RESCAN_READS;
        if !changed && !again {
            return;
        }
        let Some(at) = m.object(base + l.controls as u64) else {
            return;
        };
        self.rescans = if changed { RESCANS } else { self.rescans - 1 };
        self.since_scan = 0;
        self.count = count;
        self.array = array;
        self.controls.clear();
        if count > MAX_CONTROLS {
            return;
        }
        for index in 0..count {
            let hash = m.u32(at + u64::from(index) * l.control_size + l.control_hash_at);
            if hash.is_some_and(|hash| l.gestures.contains(&hash)) {
                self.controls.push(index as u16);
            }
        }
        let controls = &self.controls;
        self.armed.retain(|c| controls.contains(c));
    }

    fn note_seen(&mut self, m: &impl Memory, l: &StickGestures, active: &[u16]) {
        for &index in active {
            if self.seen.len() >= MOST_SEEN || self.seen.contains(&index) {
                continue;
            }
            self.seen.push(index);
            let at = self.array + u64::from(index) * l.control_size + l.control_hash_at;
            let hash = if self.array == 0 { None } else { m.u32(at) };
            let gesture = self.controls.contains(&index);
            self.news.push(Seen {
                index,
                hash,
                gesture,
            });
        }
    }
}

pub(super) fn arm(armed: &mut Vec<u16>, control: u16) {
    if !armed.contains(&control) {
        armed.push(control);
    }
}

pub(super) fn header(m: &impl Memory, base: u64, l: &StickGestures) -> Option<(u32, u64)> {
    let groups = m.u32(base + l.sources as u64)? & 0x0FFF_FFFF;
    let first = m.object(base + l.sources as u64 + 8)?;
    Some((groups, first))
}

pub(super) fn find_record(
    m: &impl Memory,
    base: u64,
    l: &StickGestures,
    source: u32,
) -> Option<Record> {
    let map = header(m, base, l)?;
    let (groups, first) = map;
    for group in 0..groups.min(MAX_GROUPS) {
        let at = first + u64::from(group) * l.group_size;
        let Some(tags) = m.bytes::<16>(at) else {
            continue;
        };
        for (slot, _) in tags.iter().enumerate().filter(|&(_, &tag)| tag < 0x80) {
            let record = at + l.records_at + slot as u64 * l.record_size;
            if m.u32(record) == Some(source) {
                return Some(Record {
                    at: record,
                    tag: at + slot as u64,
                    map,
                });
            }
        }
    }
    None
}

pub(super) fn mappings(m: &impl Memory, l: &StickGestures, record: u64) -> Vec<(u16, bool)> {
    let mut out = Vec::new();
    for (count_at, list_at) in l.lists_at {
        let count = m.u32(record + count_at).unwrap_or(0);
        let Some(list) = m.object(record + list_at) else {
            continue;
        };
        for k in 0..count.min(MAX_MAPPINGS) {
            let Some(mapping) = m.object(list + 8 * u64::from(k)) else {
                continue;
            };
            let control = m.u16(mapping + l.mapping_control_at);
            let active = m.u8(mapping + l.mapping_active_at);
            if let (Some(control), Some(active)) = (control, active) {
                out.push((control, active == 1));
            }
        }
    }
    out
}
