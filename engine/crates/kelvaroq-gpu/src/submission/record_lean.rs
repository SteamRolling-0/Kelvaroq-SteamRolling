// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Piece {
    Subrender = 0,
    Constants = 1,
    Flights = 2,
    Mesh = 3,
    Heap = 4,
    State = 5,
}

const PIECES: [&str; 6] = ["SUBRENDER", "CONSTANTS", "FLIGHTS", "MESH", "HEAP", "STATE"];

static SWITCHES: AtomicU8 = AtomicU8::new(0);
const READ: u8 = 0x80;

#[inline]
pub fn on(piece: Piece) -> bool {
    let mut bits = SWITCHES.load(Ordering::Relaxed);
    if bits & READ == 0 {
        bits = read_switches();
    }
    bits & (1 << piece as u8) != 0
}

#[cold]
fn read_switches() -> u8 {
    static ONCE: OnceLock<u8> = OnceLock::new();
    *ONCE.get_or_init(|| {
        let bits = switches_from(|name| std::env::var_os(name));
        SWITCHES.store(bits, Ordering::Relaxed);
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "recording without contention: {}",
            pieces_said(bits)
        );
        bits
    })
}

fn switches_from(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> u8 {
    let set = |name: &str| var(name).is_none_or(|v| v != "0");
    let mut bits = READ;
    if set("KELVAROQ_RECORD_LEAN") {
        for (i, name) in PIECES.iter().enumerate() {
            if set(&format!("KELVAROQ_RECORD_LEAN_{name}")) {
                bits |= 1 << i;
            }
        }
    }
    bits
}

fn pieces_said(bits: u8) -> String {
    if bits & 0x3f == 0 {
        return "every piece off".into();
    }
    let named = |on: bool| {
        PIECES
            .iter()
            .enumerate()
            .filter(|&(i, _)| (bits & (1 << i) != 0) == on)
            .map(|(_, name)| name.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let off = named(false);
    if off.is_empty() {
        format!("on: {}", named(true))
    } else {
        format!("on: {}; off: {off}", named(true))
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum Count {
    SubrenderHit,
    SubrenderMiss,
    FlightsFree,
    FlightsLocked,
    StateSent,
    StateFiltered,
    StateReplays,
    ConstantsFree,
    HeapSame,
    HeapChanged,
    HeapSpansKept,
    HeapSpansMade,
}

const COUNTS: usize = 12;
const LINES: usize = 16;

#[repr(align(128))]
struct Line([AtomicU64; COUNTS]);

static COUNTED: [Line; LINES] = [const { Line([const { AtomicU64::new(0) }; COUNTS]) }; LINES];

static NEXT_LINE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static MY_LINE: Cell<usize> = const { Cell::new(usize::MAX) };
}

#[inline]
pub fn count(c: Count, n: u64) {
    let line = MY_LINE.with(|mine| {
        let mut line = mine.get();
        if line == usize::MAX {
            line = NEXT_LINE.fetch_add(1, Ordering::Relaxed) % LINES;
            mine.set(line);
        }
        line
    });
    COUNTED[line].0[c as usize].fetch_add(n, Ordering::Relaxed);
}

fn take() -> [u64; COUNTS] {
    let mut sums = [0u64; COUNTS];
    for line in &COUNTED {
        for (sum, c) in sums.iter_mut().zip(&line.0) {
            *sum += c.swap(0, Ordering::Relaxed);
        }
    }
    sums
}

type Summed = (Option<std::time::Instant>, f64, [u64; COUNTS]);

static SUMMED: Mutex<Summed> = Mutex::new((None, 0.0, [0; COUNTS]));

pub(crate) fn line(frames: f64) {
    let mut s = SUMMED.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let since = *s.0.get_or_insert(now);
    s.1 += frames;
    for (sum, v) in s.2.iter_mut().zip(take()) {
        *sum += v;
    }
    if now - since < std::time::Duration::from_secs(5) || s.1 < 1.0 {
        return;
    }
    let frames = s.1;
    let per = s.2.map(|v| v as f64 / frames);
    let at = |c: Count| per[c as usize];
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "recording without contention, per frame over {frames:.0} frames: side tables {:.0} cached, \
         {:.1} from the table; writes in flight {:.0} without the lock, {:.1} with it; fixed states \
         {:.0} sent, {:.0} filtered, {:.1} replays; heap slots {:.0} same, {:.1} changed, spans \
         {:.2} kept, {:.2} made; constant names {:.1} without the lock ({})",
        at(Count::SubrenderHit),
        at(Count::SubrenderMiss),
        at(Count::FlightsFree),
        at(Count::FlightsLocked),
        at(Count::StateSent),
        at(Count::StateFiltered),
        at(Count::StateReplays),
        at(Count::HeapSame),
        at(Count::HeapChanged),
        at(Count::HeapSpansKept),
        at(Count::HeapSpansMade),
        at(Count::ConstantsFree),
        pieces_said(SWITCHES.load(Ordering::Relaxed))
    );
    *s = (Some(now), 0.0, [0; COUNTS]);
}
