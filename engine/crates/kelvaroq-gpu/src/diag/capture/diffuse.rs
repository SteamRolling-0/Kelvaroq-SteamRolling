// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::submission::draw::{Via, ViewFacts};

pub(crate) const WATCHED: [(&str, &str); 2] = [
    ("e6d8226a6870f577", "radiance cache"),
    ("34fb51b8a0312e82", "diffuse resolve"),
];

const EVERY: u64 = 300;

const WRITTEN_KEPT: usize = 16;

pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_DIFFUSE_TRACE").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!(every = EVERY, "diffuse trace: enabled");
        }
        on
    })
}

pub(crate) fn traced_frame() -> Option<u64> {
    if !on() {
        return None;
    }
    let frame = crate::submission::queue::presented() + 1;
    (frame.is_multiple_of(EVERY) || super::wants_full_dump(frame)).then_some(frame)
}

pub(crate) fn watched(hash: &str) -> Option<usize> {
    WATCHED
        .iter()
        .position(|(h, _)| hash.eq_ignore_ascii_case(h))
}

#[derive(Clone, Copy)]
struct Written {
    object: usize,
    address: u64,
    host: usize,
    frame: u64,
    by: usize,
}

#[derive(Default)]
struct Counts {
    producers: [u64; 2],
    pixel: u64,
    compute: u64,
    via: [u64; 4],
    other_host: u64,
    history: u64,
    other_stage: u64,
    unexpected: u64,
    entries: Vec<((u8, u32), u64)>,
}

#[derive(Default)]
struct Trace {
    frame: u64,
    written: Vec<Written>,
    said: Vec<(String, ViewFacts, usize)>,
    counts: Counts,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);

static ANY_WRITTEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn any_written() -> bool {
    ANY_WRITTEN.load(Relaxed)
}

fn via_index(via: Via) -> usize {
    match via {
        Via::Direct => 0,
        Via::Cast => 1,
        Via::Alias => 2,
        Via::Nothing => 3,
    }
}

fn view_text(f: &ViewFacts) -> String {
    format!(
        "s{}+{} {} {:?} object {:#x} host {:#x} at {:#x} {}x{} f{} (texture f{}) mip {} plane {}{}",
        f.slot,
        f.entry * 8,
        if f.written { "uav" } else { "srv" },
        f.via,
        f.object,
        f.host,
        f.address,
        f.size[0],
        f.size[1],
        f.format,
        f.texture_format,
        f.mip,
        f.plane,
        if f.flat {
            ""
        } else {
            " (not a single 2D texture)"
        }
    )
}

fn with_frame<R>(frame: u64, then: impl FnOnce(&mut Trace) -> R) -> R {
    let mut guard = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    let trace = guard.get_or_insert_with(Trace::default);
    if trace.frame != frame {
        if trace.frame != 0 {
            summary(trace);
        }
        trace.frame = frame;
        trace.said.clear();
        trace.counts = Counts::default();
    }
    then(trace)
}

pub(crate) fn finish(frame: u64) {
    if !on() {
        return;
    }
    let mut guard = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = guard.as_mut()
        && t.frame == frame
    {
        summary(t);
        t.frame = 0;
    }
}

fn summary(t: &Trace) {
    let c = &t.counts;
    let mut entries = c.entries.clone();
    entries.sort_by_key(|e| std::cmp::Reverse(e.1));
    let entries: Vec<String> = entries
        .iter()
        .take(6)
        .map(|((s, e), n)| format!("s{s}+{}: {n}", e * 8))
        .collect();
    tracing::info!(
        frame = t.frame,
        radiance_cache = c.producers[0],
        diffuse_resolve = c.producers[1],
        readers_pixel = c.pixel,
        readers_compute = c.compute,
        readers_other = c.other_stage,
        unexpected = c.unexpected,
        direct = c.via[0],
        cast = c.via[1],
        alias = c.via[2],
        nothing = c.via[3],
        other_host = c.other_host,
        history = c.history,
        entries = %entries.join(", "),
        "diffuse trace: frame summary (distinct diffuse bindings)"
    );
}

fn output(by: usize, f: &ViewFacts) -> bool {
    f.written && f.slot == 1 && matches!((by, f.entry), (0, 2) | (1, 22 | 23))
}

fn same_host(w: &Written, f: &ViewFacts) -> bool {
    w.host != 0 && w.host == f.host && f.via != Via::Nothing
}

pub(crate) fn producer(
    frame: u64,
    list: u64,
    hash: &str,
    by: usize,
    facts: &[ViewFacts],
    constants: &[u32],
) {
    with_frame(frame, |t| {
        t.counts.producers[by] += 1;
        let views: Vec<String> = facts.iter().map(view_text).collect();
        tracing::info!(
            frame,
            list,
            program = hash,
            role = WATCHED[by].1,
            constants = ?constants,
            "diffuse trace: {}",
            views.join(" | ")
        );
        for f in facts.iter().filter(|f| !f.written) {
            if let Some(w) = t.written.iter().rev().find(|w| matches_written(w, f)) {
                t.counts.history += u64::from(w.frame < frame);
                tracing::info!(
                    frame,
                    program = hash,
                    entry = format_args!("s{}+{}", f.slot, f.entry * 8),
                    written_frame = w.frame,
                    same_host = same_host(w, f),
                    "diffuse trace: a watched program reads what {} wrote",
                    WATCHED[w.by].1
                );
            }
        }
        for f in facts.iter().filter(|f| output(by, f) && f.object != 0) {
            t.written.retain(|w| w.object != f.object);
            t.written.push(Written {
                object: f.object,
                address: f.address,
                host: f.host,
                frame,
                by,
            });
            if t.written.len() > WRITTEN_KEPT {
                t.written.remove(0);
            }
            ANY_WRITTEN.store(true, Relaxed);
        }
    });
}

fn matches_written(w: &Written, f: &ViewFacts) -> bool {
    (f.object != 0 && f.object == w.object) || (w.address != 0 && f.address == w.address)
}

pub(crate) fn readers(frame: u64, list: u64, hash: &str, stage: &str, facts: &[ViewFacts]) {
    with_frame(frame, |t| {
        for f in facts.iter().filter(|f| !f.written) {
            let writer = t.written.iter().rev().find(|w| matches_written(w, f));
            let expected = stage == "pixel" && (f.slot, f.entry) == (0, 126) && f.format == 67;
            if writer.is_none() && !expected {
                continue;
            }
            let host = writer.map_or(0, |w| w.host);
            if t.said
                .iter()
                .any(|(h, view, written)| h == hash && view == f && *written == host)
            {
                continue;
            }
            t.said.push((hash.to_owned(), *f, host));
            let c = &mut t.counts;
            if expected && writer.is_none_or(|w| w.by != 1 || w.frame != frame) {
                c.unexpected += 1;
            }
            if let Some(w) = writer.filter(|w| w.by == 1) {
                match stage {
                    "compute" => c.compute += 1,
                    "pixel" => c.pixel += 1,
                    _ => c.other_stage += 1,
                }
                c.via[via_index(f.via)] += 1;
                c.other_host += u64::from(!same_host(w, f));
                match c.entries.iter_mut().find(|(k, _)| *k == (f.slot, f.entry)) {
                    Some((_, n)) => *n += 1,
                    None => c.entries.push(((f.slot, f.entry), 1)),
                }
            }
            tracing::info!(
                frame,
                list,
                program = hash,
                stage,
                written_by = writer.map_or("unknown", |w| WATCHED[w.by].1),
                written_frame = writer.map_or(0, |w| w.frame),
                same_host = writer.is_some_and(|w| same_host(w, f)),
                "diffuse trace: read {}",
                view_text(f)
            );
        }
    });
}

pub(crate) fn dispatched(hash: &str, groups: [u32; 3], how: &str) {
    let Some(frame) = traced_frame() else { return };
    if let Some(by) = watched(hash) {
        tracing::info!(
            frame,
            program = hash,
            role = WATCHED[by].1,
            ?groups,
            how,
            "diffuse trace: dispatch"
        );
    }
}

pub(crate) fn rgb9e5(word: u32) -> [f32; 3] {
    let scale = 2f32.powi((word >> 27) as i32 - 24);
    [0, 1, 2].map(|k| (word >> (9 * k) & 0x1ff) as f32 * scale)
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

const GRID: (usize, usize) = (16, 9);

pub(crate) fn packed_light(
    name: &str,
    (width, height): (usize, usize),
    pitch: usize,
    rows: &[u8],
) -> Option<Vec<u8>> {
    if !on()
        || width == 0
        || height == 0
        || pitch < width.checked_mul(4)?
        || rows.len() < pitch.checked_mul(height)?
    {
        return None;
    }
    let word = |x: usize, y: usize| {
        let at = y * pitch + x * 4;
        u32::from_le_bytes([rows[at], rows[at + 1], rows[at + 2], rows[at + 3]])
    };
    let mut cells = vec![(0f64, 0u32); GRID.0 * GRID.1];
    let mut lums = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let l = luminance(rgb9e5(word(x, y)));
            let cell = &mut cells[(y * GRID.1 / height) * GRID.0 + x * GRID.0 / width];
            cell.0 += f64::from(l);
            cell.1 += 1;
            lums.push(l);
        }
    }
    let grid: Vec<String> = cells
        .chunks(GRID.0)
        .map(|row| {
            row.iter()
                .map(|&(s, n)| format!("{:.4}", s / f64::from(n.max(1))))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    tracing::info!(copy = name, rows = %grid.join(" / "), "diffuse trace: a copy read as packed light, mean luminance by cell");
    lums.sort_by(f32::total_cmp);
    let high = lums[(lums.len() - 1) * 99 / 100].max(1e-6);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let c = rgb9e5(word(x, y));
            for v in c {
                rgba.push(((v / high).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8);
            }
            rgba.push(255);
        }
    }
    Some(rgba)
}
