// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use kelvaroq_game::hooks::{StickGestures, StickZoom};

use super::super::driving::{Memory, Title};
use super::gestures::{
    MAX_CONTROLS, RESCAN_READS, RESCANS, Record, arm, find_record, header, mappings,
};

pub const READ_EVERY: Duration = Duration::from_millis(30);
pub const NOTCH_MS: u64 = 100;
pub const MOST_MS: u64 = 1_000;
pub const MOST_SEEN: usize = 32;

fn forced() -> Option<bool> {
    static F: LazyLock<Option<bool>> = LazyLock::new(|| {
        let v = std::env::var("KELVAROQ_WHEEL_ZOOM").ok()?;
        match v.trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" => Some(true),
            "0" | "off" | "false" => Some(false),
            _ => None,
        }
    });
    if cfg!(test) { None } else { *F }
}

pub(crate) fn forced_by_switch() -> bool {
    forced().is_some()
}

pub fn enabled() -> bool {
    forced().unwrap_or_else(|| crate::settings::profile::current().mouse.wheel_zoom)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Push {
    rest: i32,
    way: i8,
    waiting: u32,
    until: Option<u64>,
}

impl Push {
    pub fn scroll(&mut self, delta: i32) {
        if delta != 0 && self.rest != 0 && (delta < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest = self.rest.saturating_add(delta);
        let way = if self.rest > 0 { 1 } else { -1 };
        let notches = (self.rest / super::WHEEL_DELTA).unsigned_abs();
        self.rest %= super::WHEEL_DELTA;
        if notches == 0 {
            return;
        }
        if way != self.way {
            *self = Push {
                rest: self.rest,
                way,
                ..Push::default()
            };
        }
        self.waiting = self.waiting.saturating_add(notches);
    }

    pub fn poll(&mut self, ms: u64) -> f32 {
        if self.waiting > 0 {
            let from = self.until.map_or(ms, |end| end.max(ms));
            let end = from.saturating_add(u64::from(self.waiting) * NOTCH_MS);
            self.until = Some(end.min(ms.saturating_add(MOST_MS)));
            self.waiting = 0;
        }
        match self.until {
            Some(end) if ms < end => f32::from(self.way),
            _ => {
                self.until = None;
                0.0
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Notches {
    keys: super::Wheel,
    push: Push,
    zoom: bool,
}

impl Notches {
    pub fn scroll(&mut self, delta: i32) {
        if self.zoom {
            self.push.scroll(delta);
        } else {
            self.keys.scroll(delta);
        }
    }

    pub fn poll(&mut self, live: bool, ms: u64) -> (Option<u8>, f32) {
        if self.zoom != live {
            *self = Notches {
                zoom: live,
                ..Notches::default()
            };
        }
        (self.keys.poll(ms), self.push.poll(ms))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    last: bool,
    given: bool,
}

impl Gate {
    pub fn step(&mut self, read: bool) -> bool {
        self.given = read && (self.last || self.given);
        self.last = read;
        self.given
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    index: u16,
    hash: Option<u32>,
}

#[derive(Debug, Default)]
struct Reader {
    count: u32,
    array: u64,
    zoom: Vec<u16>,
    movement: Vec<u16>,
    since_scan: u32,
    rescans: u32,
    armed: Vec<u16>,
    record: Option<Record>,
    seen: Vec<u16>,
    news: Vec<Seen>,
}

impl Reader {
    fn read(&mut self, m: &impl Memory, base: u64, l: &StickGestures, z: &StickZoom) -> bool {
        self.find_controls(m, base, l, z);
        if self.zoom.is_empty() {
            return false;
        }
        let map = header(m, base, l);
        let known = self.record.filter(|r| still(m, r, z.source, map));
        let Some(record) = known.or_else(|| find_record(m, base, l, z.source)) else {
            self.record = None;
            return false;
        };
        self.record = Some(record);
        let mut live: Vec<u16> = Vec::new();
        for (control, active) in mappings(m, l, record.at) {
            if active {
                if !live.contains(&control) {
                    live.push(control);
                }
            } else if self.zoom.contains(&control) {
                arm(&mut self.armed, control);
            }
        }
        let zooming = live
            .iter()
            .any(|c| self.zoom.contains(c) && self.armed.contains(c));
        let moving = live.iter().any(|c| self.movement.contains(c));
        for &control in &self.zoom {
            if !live.contains(&control) {
                arm(&mut self.armed, control);
            }
        }
        self.note_seen(m, l, &live);
        zooming && !moving
    }

    fn find_controls(&mut self, m: &impl Memory, base: u64, l: &StickGestures, z: &StickZoom) {
        let count = m.u32(base + l.controls_count as u64).unwrap_or(0);
        let array = m.object(base + l.controls as u64).unwrap_or(0);
        let changed = count != self.count || array != self.array;
        let missing = !changed && self.zoom.len() < z.zoom.len();
        if missing {
            self.since_scan += 1;
        }
        let again = missing && self.rescans > 0 && self.since_scan >= RESCAN_READS;
        if !changed && !again {
            return;
        }
        if array == 0 {
            return;
        }
        self.rescans = if changed { RESCANS } else { self.rescans - 1 };
        self.since_scan = 0;
        self.count = count;
        self.array = array;
        self.zoom.clear();
        self.movement.clear();
        if count > MAX_CONTROLS {
            return;
        }
        for index in 0..count {
            let Some(hash) = m.u32(array + u64::from(index) * l.control_size + l.control_hash_at)
            else {
                continue;
            };
            if z.zoom.contains(&hash) {
                self.zoom.push(index as u16);
            } else if z.movement.contains(&hash) {
                self.movement.push(index as u16);
            }
        }
        let zoom = &self.zoom;
        self.armed.retain(|c| zoom.contains(c));
    }

    fn note_seen(&mut self, m: &impl Memory, l: &StickGestures, live: &[u16]) {
        for &index in live {
            if self.seen.len() >= MOST_SEEN || self.seen.contains(&index) {
                continue;
            }
            self.seen.push(index);
            let at = self.array + u64::from(index) * l.control_size + l.control_hash_at;
            self.news.push(Seen {
                index,
                hash: m.u32(at),
            });
        }
    }
}

fn still(m: &impl Memory, r: &Record, source: u32, map: Option<(u32, u64)>) -> bool {
    m.u32(r.at) == Some(source) && map == Some(r.map) && m.u8(r.tag).is_some_and(|tag| tag < 0x80)
}

struct Placed {
    base: u64,
    system: StickGestures,
    zoom: StickZoom,
}

static PLACED: OnceLock<Placed> = OnceLock::new();
static LIVE: AtomicBool = AtomicBool::new(false);

pub fn install(base: usize, system: StickGestures, zoom: Option<StickZoom>) {
    let Some(zoom) = zoom else {
        tracing::info!("mouse: no scope zoom for this build: the wheel presses its keys there too");
        return;
    };
    if PLACED
        .set(Placed {
            base: base as u64,
            system,
            zoom,
        })
        .is_ok()
    {
        tracing::info!(
            on = enabled(),
            "mouse: the wheel zooms a scope or binoculars while the title reads that zoom \
             (KELVAROQ_WHEEL_ZOOM, [mouse] wheel_zoom)"
        );
    }
}

pub fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

pub fn poll(now: Instant) -> bool {
    type State = (Option<Instant>, Reader, Gate);
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    let Some(p) = PLACED.get() else { return false };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (last, reader, gate) = guard.get_or_insert_with(Default::default);
    if !enabled() {
        *gate = Gate::default();
        set_live(false);
        return false;
    }
    if last.is_some_and(|at| now.saturating_duration_since(at) < READ_EVERY) {
        return live();
    }
    *last = Some(now);
    let read = reader.read(&Title, p.base, &p.system, &p.zoom);
    let on = gate.step(read);
    for seen in reader.news.drain(..) {
        let hash = seen
            .hash
            .map_or_else(|| "?".to_owned(), |h| format!("{h:#010x}"));
        tracing::info!(
            control = seen.index,
            hash = %hash,
            zoom = reader.zoom.contains(&seen.index),
            "mouse: a control of the title reads the left stick's y (first time this run)"
        );
    }
    set_live(on);
    on
}

fn set_live(on: bool) {
    if LIVE.swap(on, Ordering::Relaxed) != on {
        tracing::info!(
            on,
            "mouse: the wheel zooms (on: a scope or binoculars read the zoom)"
        );
    }
}
