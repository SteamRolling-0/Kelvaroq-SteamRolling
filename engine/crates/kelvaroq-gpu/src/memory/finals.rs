// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Class {
    Streamed = 0,
    WcHeap = 1,
}

#[cfg(feature = "diagnostics")]
pub(crate) const CLASSES: usize = 2;

pub(crate) struct Final {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) generation: u64,
    pub(crate) class: Class,
    pub(crate) origin: usize,
}

static FINALS: RwLock<BTreeMap<usize, Arc<Final>>> = RwLock::new(BTreeMap::new());
static SPAN: [AtomicUsize; 2] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)];
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn finals() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Final>>> {
    FINALS.read().unwrap_or_else(|e| e.into_inner())
}

fn finals_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Final>>> {
    FINALS.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub(crate) fn touches(from: usize, to: usize) -> bool {
    from < to && from < SPAN[1].load(Relaxed) && to > SPAN[0].load(Relaxed)
}

fn overlapping(map: &BTreeMap<usize, Arc<Final>>, from: usize, to: usize) -> Vec<Arc<Final>> {
    let mut v: Vec<Arc<Final>> =
        map.range(..to).rev().take_while(|(_, f)| f.end > from).map(|(_, f)| f.clone()).collect();
    v.reverse();
    v
}

pub(crate) fn in_class(class: Class, at: usize) -> bool {
    touches(at, at + 1) && overlapping(&finals(), at, at + 1).iter().any(|f| f.class == class)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn meeting(from: usize, to: usize) -> Vec<Arc<Final>> {
    if !touches(from, to) {
        return Vec::new();
    }
    overlapping(&finals(), from, to)
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Ended {
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    Replaced,
    Released,
    ReleasedInMap,
    CopiedBack,
    Written,
    LockOpened,
    BufferReleased,
    Allocated,
}

#[cfg(feature = "diagnostics")]
pub(crate) const ENDS: usize = 8;

fn end_in(map: &mut BTreeMap<usize, Arc<Final>>, from: usize, to: usize, why: Ended) {
    let gone = overlapping(map, from, to);
    for f in &gone {
        map.remove(&f.start);
    }
    gone_for(&gone, why);
}

fn gone_for(gone: &[Arc<Final>], why: Ended) {
    #[cfg(feature = "diagnostics")]
    for f in gone {
        counts::gone(f.class, f.end - f.start);
        counts::ended(f.class, why);
        if f.class == Class::WcHeap && matches!(why, Ended::CopiedBack | Ended::Written) {
            crate::memory::wc_heap::final_ranges::ended_by_us(f);
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (gone, why);
}

pub(crate) fn end(from: usize, to: usize, why: Ended) {
    if !touches(from, to) {
        return;
    }
    if overlapping(&finals(), from, to).is_empty() {
        return;
    }
    end_in(&mut finals_mut(), from, to, why);
}

pub(crate) fn end_origin(class: Class, origin: usize, why: Ended) {
    if !touches(origin, usize::MAX) {
        return;
    }
    let mine = |map: &BTreeMap<usize, Arc<Final>>| -> Vec<usize> {
        map.range(origin..)
            .take_while(|(_, f)| f.class == class && f.origin == origin)
            .map(|(&start, _)| start)
            .collect()
    };
    if mine(&*finals()).is_empty() {
        return;
    }
    let mut map = finals_mut();
    let starts = mine(&*map);
    let gone: Vec<Arc<Final>> = starts.iter().filter_map(|s| map.remove(s)).collect();
    drop(map);
    gone_for(&gone, why);
}

pub(crate) fn make(class: Class, start: usize, end: usize, origin: usize) -> u64 {
    let generation = GENERATION.fetch_add(1, Relaxed);
    let mut map = finals_mut();
    end_in(&mut map, start, end, Ended::Replaced);
    #[cfg(feature = "diagnostics")]
    counts::made(class, end - start);
    map.insert(start, Arc::new(Final { start, end, generation, class, origin }));
    SPAN[0].fetch_min(start, Relaxed);
    SPAN[1].fetch_max(end, Relaxed);
    generation
}

pub(crate) fn written(at: usize, len: usize, copy_back: bool) {
    if len == 0 {
        return;
    }
    let why = if copy_back { Ended::CopiedBack } else { Ended::Written };
    let to = at.saturating_add(len);
    end(at, to, why);
    if let Some(bound) = crate::memory::streamed::chunks::alias(at) {
        end(bound, bound.saturating_add(len), why);
    }
}

pub(crate) fn remapped(at: usize, len: usize) {
    #[cfg(feature = "diagnostics")]
    if touches(at, at.saturating_add(len)) {
        for f in overlapping(&finals(), at, at.saturating_add(len)) {
            counts::add(f.class, counts::REMAPS, 1);
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (at, len);
}

#[derive(Default)]
pub(crate) struct Held(Mutex<BTreeMap<usize, (u64, Vec<(usize, usize)>)>>);

impl Held {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, (u64, Vec<(usize, usize)>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn mark(&self, f: &Final, a: usize, b: usize) {
        let mut held = self.lock();
        let entry = held.entry(f.start).or_insert_with(|| (f.generation, Vec::new()));
        if entry.0 != f.generation {
            return;
        }
        let parts = &mut entry.1;
        parts.push((a, b));
        parts.sort_unstable();
        let mut joined: Vec<(usize, usize)> = Vec::with_capacity(parts.len());
        for &(x, y) in parts.iter() {
            match joined.last_mut() {
                Some(last) if x <= last.1 => last.1 = last.1.max(y),
                _ => joined.push((x, y)),
            }
        }
        *parts = joined;
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn holds(&self, f: &Final, a: usize, b: usize) -> usize {
        let held = self.lock();
        match held.get(&f.start) {
            Some((generation, parts)) if *generation == f.generation => {
                (b - a) - missing(parts, a, b).iter().map(|r| r.1 - r.0).sum::<usize>()
            }
            _ => 0,
        }
    }
}

fn missing(parts: &[(usize, usize)], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = a;
    for &(x, y) in parts {
        if y <= at {
            continue;
        }
        if x >= b {
            break;
        }
        if x > at {
            out.push((at, x));
        }
        at = at.max(y);
        if at >= b {
            break;
        }
    }
    if at < b {
        out.push((at, b));
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum Path {
    Refresh,
    BySize,
}

pub(crate) fn refresh(
    held: &Held,
    from: usize,
    to: usize,
    path: Path,
    mut copy: impl FnMut(usize, usize) -> usize,
) -> Option<(Vec<(usize, usize)>, usize)> {
    if !touches(from, to) {
        return None;
    }
    let finals = overlapping(&finals(), from, to);
    if finals.is_empty() {
        return None;
    }
    let mut plain = Vec::new();
    let mut upload: Vec<(usize, usize, &Arc<Final>)> = Vec::new();
    #[cfg(feature = "diagnostics")]
    let mut skipped = [0usize; CLASSES];
    {
        let mut h = held.lock();
        h.retain(|&start, (generation, _)| {
            !(from <= start && start < to)
                || finals.iter().any(|f| f.start == start && f.generation == *generation)
        });
        let mut at = from;
        for f in &finals {
            let (a, b) = (f.start.max(from), f.end.min(to));
            if at < a {
                plain.push((at, a));
            }
            let entry = h.entry(f.start).or_insert_with(|| (f.generation, Vec::new()));
            if entry.0 != f.generation {
                *entry = (f.generation, Vec::new());
            }
            let wanted = missing(&entry.1, a, b);
            #[cfg(feature = "diagnostics")]
            {
                let taking: usize = wanted.iter().map(|r| r.1 - r.0).sum();
                if taking < b - a {
                    skipped[f.class as usize] += b - a - taking;
                }
            }
            upload.extend(wanted.into_iter().map(|(x, y)| (x, y, f)));
            at = b;
        }
        if at < to {
            plain.push((at, to));
        }
    }
    let mut copied = 0;
    for &(a, b, f) in &upload {
        copied += copy(a, b);
        held.mark(f, a, b);
        #[cfg(feature = "diagnostics")]
        counts::uploaded(f.class, path, b - a);
    }
    #[cfg(feature = "diagnostics")]
    {
        let nothing_else = upload.is_empty() && plain.is_empty();
        let mut met = [false; CLASSES];
        for f in &finals {
            met[f.class as usize] = true;
        }
        for class in [Class::Streamed, Class::WcHeap] {
            if met[class as usize] {
                counts::skipped(class, path, skipped[class as usize], nothing_else);
            }
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = path;
    Some((plain, copied))
}

#[cfg(feature = "diagnostics")]
pub(crate) fn view_bound(at: usize, len: usize) {
    let end = at.saturating_add(len.max(1));
    let over: Vec<Arc<Final>> = if touches(at, end) {
        overlapping(&finals(), at, end).into_iter().filter(|f| f.class == Class::Streamed).collect()
    } else {
        Vec::new()
    };
    let which = match over.as_slice() {
        [] => counts::VIEWS_OUTSIDE,
        [f] if f.start <= at && end <= f.end => counts::VIEWS_INSIDE,
        _ => counts::VIEWS_PARTLY,
    };
    counts::add(Class::Streamed, which, 1);
}

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Reader {
    Other = 0,
    Refresh,
    BySize,
    Once,
    Check,
}

#[cfg(feature = "diagnostics")]
pub(crate) const READERS: usize = 5;

#[cfg(feature = "diagnostics")]
thread_local! {
    static READING: std::cell::Cell<Reader> = const { std::cell::Cell::new(Reader::Other) };
}

#[cfg(feature = "diagnostics")]
pub(crate) fn reading(reader: Reader) {
    READING.set(reader);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn read(from: usize, len: usize) {
    let reader = READING.replace(Reader::Other);
    let to = from.saturating_add(len);
    if !touches(from, to) {
        return;
    }
    for f in overlapping(&finals(), from, to) {
        counts::add(f.class, counts::READ_INSIDE + reader as usize, (f.end.min(to) - f.start.max(from)) as u64);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) mod counts {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::{CLASSES, Class, ENDS, Ended, Path, READERS};

    static NOW: [[AtomicU64; 2]; CLASSES] = [const { [const { AtomicU64::new(0) }; 2] }; CLASSES];

    pub(crate) const MADE: usize = 0;
    pub(crate) const MADE_BYTES: usize = 1;
    pub(crate) const ENDED: usize = 2;
    pub(crate) const REMAPS: usize = ENDED + ENDS;
    pub(crate) const SKIPS: usize = REMAPS + 1;
    pub(crate) const SKIP_BYTES: usize = SKIPS + 2;
    pub(crate) const SKIPPED_WHOLE: usize = SKIP_BYTES + 2;
    pub(crate) const UPLOADS: usize = SKIPPED_WHOLE + 2;
    pub(crate) const UPLOAD_BYTES: usize = UPLOADS + 2;
    pub(crate) const VIEWS_INSIDE: usize = UPLOAD_BYTES + 2;
    pub(crate) const VIEWS_PARTLY: usize = VIEWS_INSIDE + 1;
    pub(crate) const VIEWS_OUTSIDE: usize = VIEWS_PARTLY + 1;
    pub(crate) const READ_INSIDE: usize = VIEWS_OUTSIDE + 1;
    pub(crate) const N: usize = READ_INSIDE + READERS;

    static FRAME: [[AtomicU64; N]; CLASSES] = [const { [const { AtomicU64::new(0) }; N] }; CLASSES];
    static EVER: [[AtomicU64; 1]; CLASSES] = [const { [const { AtomicU64::new(0) }; 1] }; CLASSES];
    pub(crate) const EVER_COPIED_BACK: usize = 0;

    pub(crate) fn add(class: Class, what: usize, n: u64) {
        FRAME[class as usize][what].fetch_add(n, Relaxed);
    }

    pub(crate) fn take(class: Class) -> [u64; N] {
        std::array::from_fn(|i| FRAME[class as usize][i].swap(0, Relaxed))
    }

    pub(crate) fn now(class: Class) -> (u64, u64) {
        (NOW[class as usize][0].load(Relaxed), NOW[class as usize][1].load(Relaxed))
    }

    pub(crate) fn ever(class: Class, what: usize) -> u64 {
        EVER[class as usize][what].load(Relaxed)
    }

    fn ever_add(class: Class, what: usize) {
        EVER[class as usize][what].fetch_add(1, Relaxed);
    }

    pub(super) fn made(class: Class, size: usize) {
        add(class, MADE, 1);
        add(class, MADE_BYTES, size as u64);
        NOW[class as usize][0].fetch_add(1, Relaxed);
        NOW[class as usize][1].fetch_add(size as u64, Relaxed);
    }

    pub(super) fn gone(class: Class, size: usize) {
        NOW[class as usize][0].fetch_sub(1, Relaxed);
        NOW[class as usize][1].fetch_sub(size as u64, Relaxed);
    }

    pub(super) fn ended(class: Class, why: Ended) {
        add(class, ENDED + why as usize, 1);
        if matches!(why, Ended::CopiedBack) {
            ever_add(class, EVER_COPIED_BACK);
        }
    }

    pub(super) fn skipped(class: Class, path: Path, bytes: usize, whole: bool) {
        if bytes > 0 {
            add(class, SKIPS + path as usize, 1);
            add(class, SKIP_BYTES + path as usize, bytes as u64);
        }
        if whole {
            add(class, SKIPPED_WHOLE + path as usize, 1);
        }
    }

    pub(super) fn uploaded(class: Class, path: Path, bytes: usize) {
        add(class, UPLOADS + path as usize, 1);
        add(class, UPLOAD_BYTES + path as usize, bytes as u64);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    crate::memory::streamed::chunks::report(frames);
    crate::memory::wc_heap::final_ranges::report(frames);
}
