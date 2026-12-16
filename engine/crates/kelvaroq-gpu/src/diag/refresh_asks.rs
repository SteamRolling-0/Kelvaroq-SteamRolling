// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub(crate) enum Who {
    RootSrvSized,
    RootSrv,
    RootCbv,
    RootUav,
    Vertex,
    Index,
    TableSrv,
    TableUav,
    TableCbv,
    TableOther,
    HeapViews,
    Indirect,
    CopySource,
    CopyDest,
    Fill,
    RtRange,
    RtWhole,
}

#[cfg(feature = "diagnostics")]
const REQUESTER_COUNT: usize = 17;
#[cfg(feature = "diagnostics")]
const REQUESTER_LABELS: [&str; REQUESTER_COUNT] = [
    "root SRV with an engine size",
    "root SRV without a size",
    "root CBV",
    "root UAV",
    "vertex buffer",
    "index buffer",
    "table SRV",
    "table UAV",
    "table CBV",
    "table view of another kind",
    "view heap picked by index (declared: the span of the copy's views)",
    "indirect arguments",
    "title copy source",
    "title copy destination",
    "fill or copy on the card",
    "ray-tracing builder range",
    "ray-tracing whole copy",
];

#[derive(Clone, Copy)]
pub(crate) struct Ask {
    #[cfg(feature = "diagnostics")]
    who: Who,
    #[cfg(feature = "diagnostics")]
    declared: u64,
}

impl Ask {
    #[cfg(feature = "diagnostics")]
    #[inline]
    pub(crate) fn new(who: Who, declared: Option<u64>) -> Ask {
        Ask { who, declared: declared.unwrap_or(u64::MAX) }
    }

    #[cfg(not(feature = "diagnostics"))]
    #[inline]
    pub(crate) fn new(who: Who, declared: Option<u64>) -> Ask {
        let _ = (who, declared);
        Ask {}
    }

    #[inline]
    pub(crate) fn sized(who: Who, bytes: u64) -> Ask {
        Ask::new(who, Some(bytes))
    }

    #[inline]
    pub(crate) fn sizeless(who: Who) -> Ask {
        Ask::new(who, None)
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn who_words(&self) -> &'static str {
        REQUESTER_LABELS[self.who as usize]
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) use on::*;

#[cfg(feature = "diagnostics")]
mod on {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, OnceLock};

    use super::{Ask, REQUESTER_LABELS, REQUESTER_COUNT, Who};

    #[inline]
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("KELVAROQ_ASK_WHY").is_some_and(|v| v == "1");
            if on {
                tracing::debug!(
                    "why refreshes ask (KELVAROQ_ASK_WHY=1): every refresh of a host copy is classified by who asked \
                     for it, its declared bytes and the title's events over the bytes it asks about (diagnostics)"
                );
            }
            on
        })
    }

    #[derive(Default)]
    struct UnitRecord {
        open: bool,
        asked: Vec<(usize, usize)>,
        ask_us: u64,
        said: u64,
        whole: u64,
        busy: u64,
        finals: u64,
    }

    thread_local! {
        static OPEN_UNIT: RefCell<UnitRecord> = RefCell::new(UnitRecord::default());
    }

    fn update_open_unit(f: impl FnOnce(&mut UnitRecord)) {
        OPEN_UNIT.with(|r| {
            let mut r = r.borrow_mut();
            if r.open {
                f(&mut r);
            }
        });
    }

    pub(crate) fn open_unit() {
        OPEN_UNIT.with(|r| {
            let mut r = r.borrow_mut();
            r.asked.clear();
            (r.ask_us, r.said, r.whole, r.busy, r.finals) = (0, 0, 0, 0, 0);
            r.open = true;
        });
    }

    pub(crate) fn asked(first: usize, last: usize, us: u64) {
        if on() {
            update_open_unit(|r| {
                r.asked.push((first, last));
                r.ask_us += us;
            });
        }
    }

    pub(crate) fn said(bytes: usize) {
        if on() {
            update_open_unit(|r| r.said += bytes as u64);
        }
    }

    pub(crate) fn whole(bytes: usize) {
        if on() {
            update_open_unit(|r| r.whole += bytes as u64);
        }
    }

    pub(crate) fn busy(bytes: usize) {
        if on() {
            update_open_unit(|r| r.busy += bytes as u64);
        }
    }

    pub(crate) fn finals(bytes: usize) {
        if on() {
            update_open_unit(|r| r.finals += bytes as u64);
        }
    }

    fn union(mut v: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        v.retain(|r| r.0 < r.1);
        v.sort_unstable();
        let mut out: Vec<(usize, usize)> = Vec::with_capacity(v.len());
        for (a, b) in v {
            match out.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    fn subtract_ranges(a: &[(usize, usize)], b: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for &(x, y) in a {
            let mut at = x;
            for &(p, q) in b.iter().skip_while(|r| r.1 <= x).take_while(|r| r.0 < y) {
                if p > at {
                    out.push((at, p));
                }
                at = at.max(q);
            }
            if at < y {
                out.push((at, y));
            }
        }
        out
    }

    fn count_covered(v: &[(usize, usize)], a: usize, b: usize) -> u64 {
        let first = v.partition_point(|r| r.1 <= a);
        v[first..].iter().take_while(|r| r.0 < b).map(|r| (r.1.min(b) - r.0.max(a)) as u64).sum()
    }

    use crate::memory::wc_heap::final_ranges::{meeting, registry as buffers};

    const CLASS_COUNT: usize = 17;
    const WC_UNWRITTEN_GPU_BIND: usize = 0;
    const WC_UNWRITTEN: usize = 1;
    const WC_INITIAL_ONLY: usize = 2;
    const WC_INITIAL_ENGINE_WRITTEN: usize = 3;
    const WC_LOCK_OPEN: usize = 4;
    const WC_SEALED: usize = 5;
    const WC_LOCKED_ENGINE_WRITTEN: usize = 6;
    const WC_LOCKED_OTHER: usize = 7;
    const WC_NO_BUFFER: usize = 8;
    const OTHER_MEMORY: usize = 9;
    const COHERENT_OBJECT_IN_CLASS: usize = 10;
    const COHERENT_OBJECT_LEFT: usize = 11;
    const COHERENT_GPU_WRITE_BIND: usize = 12;
    const COHERENT_READBACK_FLAG: usize = 13;
    const COHERENT_OTHER_CREATION: usize = 14;
    const COHERENT_NO_CREATION: usize = 15;
    const COHERENT_READBACK_OBJECT: usize = 16;
    const CLASS_LABELS: [&str; CLASS_COUNT] = [
        "no CPU write since creation, GPU-write bind",
        "no CPU write since creation",
        "initial data only",
        "initial data only, ended by a write of ours",
        "inside an open lock",
        "final",
        "write-locked, ended by a write of ours",
        "write-locked, other",
        "in no heap buffer the creation hook saw",
        "elsewhere",
        "coherent heap, in a buffer object of the class",
        "coherent heap, in a buffer object that left the class",
        "coherent heap, in a creation left out for a GPU-write bind",
        "coherent heap, in a creation left out for the readback mark",
        "coherent heap, in another creation",
        "coherent heap, in no creation seen",
        "coherent heap, in a readback object",
    ];

    fn classify_coherent(d: Option<&crate::memory::buffer_objects::seen::Desc>) -> usize {
        use crate::memory::buffer_objects::Out;
        use crate::memory::buffer_objects::seen::Verdict;
        match d.map(|d| (d.verdict, d.start, d.len)) {
            None => COHERENT_NO_CREATION,
            Some((Verdict::Registered(_), start, len)) => match crate::memory::buffer_objects::at(start).filter(|o| o.len == len) {
                Some(o) if o.in_class() => COHERENT_OBJECT_IN_CLASS,
                Some(_) => COHERENT_OBJECT_LEFT,
                None => COHERENT_OTHER_CREATION,
            },
            Some((Verdict::Out(Out::GpuWrite), ..)) => COHERENT_GPU_WRITE_BIND,
            Some((Verdict::Out(Out::Readback), ..)) => COHERENT_READBACK_FLAG,
            Some((Verdict::Out(Out::ReadbackObject), ..)) => COHERENT_READBACK_OBJECT,
            Some(_) => COHERENT_OTHER_CREATION,
        }
    }

    fn classify_range(a: usize, b: usize, out: &mut [u64; CLASS_COUNT]) {
        let wc = crate::memory::regions::wc_heap_parts(a, b);
        let in_wc: usize = wc.iter().map(|r| r.1 - r.0).sum();
        let rest = (b - a - in_wc) as u64;
        if rest > 0 {
            let others = subtract_ranges(&[(a, b)], &wc);
            let coherent: Vec<(usize, usize)> =
                others.into_iter().filter(|&(p, q)| crate::memory::regions::in_coherent(p, q - p)).collect();
            if !coherent.is_empty() {
                let mut in_coherent = 0;
                for &(p, q) in &coherent {
                    for (x, y, d) in crate::memory::buffer_objects::seen::pieces(p, q) {
                        out[classify_coherent(d.as_ref())] += (y - x) as u64;
                        in_coherent += (y - x) as u64;
                    }
                }
                out[OTHER_MEMORY] += rest - in_coherent.min(rest);
            } else {
                out[OTHER_MEMORY] += rest;
            }
        }
        if wc.is_empty() {
            return;
        }
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        let mut kinds: Vec<u8> = Vec::new();
        {
            let map = buffers();
            for &(x, y) in &wc {
                let mut at = x;
                for (m, buf) in meeting(&map, x, y) {
                    let (p, q) = (m.max(x), (m + buf.len).min(y));
                    if p > at {
                        pieces.push((at, p));
                        kinds.push(0);
                    }
                    pieces.push((p, q));
                    kinds.push(match (buf.write_locks, buf.initial_data) {
                        (0, false) if buf.bind & 0x80 != 0 => 1,
                        (0, false) => 2,
                        (0, true) => 3,
                        _ => 4,
                    });
                    at = q;
                }
                if at < y {
                    pieces.push((at, y));
                    kinds.push(0);
                }
            }
        }
        let states = crate::memory::wc_heap::final_ranges::states(&pieces);
        for ((&(p, q), kind), [fin, open, ours]) in pieces.iter().zip(kinds).zip(states) {
            let n = (q - p) as u64;
            let (fin, open, ours) = (fin as u64, open as u64, ours as u64);
            match kind {
                0 => out[WC_NO_BUFFER] += n,
                1 => out[WC_UNWRITTEN_GPU_BIND] += n,
                2 => out[WC_UNWRITTEN] += n,
                3 => {
                    let ours = ours.min(n);
                    out[WC_INITIAL_ENGINE_WRITTEN] += ours;
                    out[WC_INITIAL_ONLY] += n - ours;
                }
                _ => {
                    let open = open.min(n);
                    let fin = fin.min(n - open);
                    let ours = ours.min(n - open - fin);
                    out[WC_LOCK_OPEN] += open;
                    out[WC_SEALED] += fin;
                    out[WC_LOCKED_ENGINE_WRITTEN] += ours;
                    out[WC_LOCKED_OTHER] += n - open - fin - ours;
                }
            }
        }
    }

    const NO_QUERY_REASON_COUNT: usize = 8;
    const NO_QUERY_LABELS: [&str; NO_QUERY_REASON_COUNT] = [
        "owned by the GPU",
        "by size (copied whole)",
        "nothing of the copy",
        "not watched (copied whole)",
        "wholly final",
        "wholly under shader writes",
        "final and under shader writes",
        "other",
    ];

    const QUERY_CAUSE_COUNT: usize = 6;
    const QUERY_CAUSE_LABELS: [&str; QUERY_CAUSE_COUNT] = [
        "only beyond its declared bytes",
        "only buffers with no CPU write seen since creation",
        "only bytes ended by a write of ours",
        "only bytes in no known buffer or chunk",
        "only inside an open lock",
        "mixed",
    ];
    const MIX: usize = 6;
    const MIXED_CAUSE_LABELS: [&str; MIX] =
        ["beyond declared", "no CPU write", "ended by ours", "no buffer or chunk", "open lock", "other"];

    #[derive(Default)]
    struct Row {
        units: u64,
        asking: u64,
        askings: u64,
        ask_us: u64,
        refreshed: u64,
        declared: u64,
        unknown_units: u64,
        asked: [u64; 4],
        repeats: u64,
        repeats_asked: u64,
        repeats_nothing: u64,
        merged: u64,
        merged_mixed: u64,
    }

    #[derive(Default)]
    struct Res {
        units: u64,
        copies: u64,
        nones: [u64; NO_QUERY_REASON_COUNT],
        events: [u64; CLASS_COUNT],
        reasons: [u64; QUERY_CAUSE_COUNT],
        mix: [u64; MIX],
    }

    #[derive(Default)]
    struct MirrorTally {
        start: u64,
        len: u64,
        window: bool,
        base: usize,
        units: u64,
        askings: u64,
        ranges: u64,
        asked: u64,
        said: u64,
        who: [u64; REQUESTER_COUNT],
        events: [u64; CLASS_COUNT],
        at_start: Option<Option<crate::memory::buffer_objects::seen::Desc>>,
        creations: usize,
    }

    #[derive(Default)]
    struct RefreshTally {
        rows: HashMap<(usize, Who), Row>,
        res: HashMap<usize, Res>,
        copies: HashMap<u64, MirrorTally>,
        frame: u64,
        ranges: HashSet<(u64, usize, usize)>,
        seen: HashSet<(usize, u64)>,
        ever: [u64; 6],
    }

    static REFRESH_TALLY: Mutex<Option<RefreshTally>> = Mutex::new(None);

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum RefreshPath {
        Update,
        Exact,
    }

    pub(crate) fn end(shadow: &crate::memory::shadow::Shadow, from: usize, to: usize, members: &[(usize, usize, Ask)], unit: RefreshPath) {
        let record = if unit == RefreshPath::Update {
            OPEN_UNIT.with(|r| {
                let mut r = r.borrow_mut();
                r.open = false;
                std::mem::take(&mut *r)
            })
        } else {
            UnitRecord::default()
        };
        let (start, len) = shadow.span();
        let (from, to) = (from.max(start as usize), to.min((start + len) as usize));
        let Some(first) = members.first() else { return };
        let who = first.2.who;
        let base = crate::memory::regions::base_of(from);
        let known: Vec<(usize, usize)> = union(
            members
                .iter()
                .filter(|m| m.2.declared != u64::MAX)
                .map(|m| (m.0, m.0.saturating_add(m.2.declared.min(usize::MAX as u64) as usize)))
                .collect(),
        );
        let unknown: Vec<(usize, usize)> =
            union(members.iter().filter(|m| m.2.declared == u64::MAX).map(|m| (m.0, m.0 + m.1)).collect());
        let unknown = subtract_ranges(&unknown, &known);
        let all = union(members.iter().map(|m| (m.0, m.0 + m.1)).chain(known.iter().copied()).collect());
        let mut split = [0u64; 4];
        let mut by_event = [0u64; CLASS_COUNT];
        let mut asked_bytes = 0u64;
        for &(a, b) in &record.asked {
            let n = (b - a) as u64;
            asked_bytes += n;
            let inside = count_covered(&known, a, b);
            let sizeless = count_covered(&unknown, a, b);
            let between = n - count_covered(&all, a, b).min(n);
            split[0] += inside;
            split[1] += sizeless;
            split[3] += between;
            split[2] += n.saturating_sub(inside + sizeless + between);
            classify_range(a, b, &mut by_event);
        }
        let asked = !record.asked.is_empty();
        let none = (!asked).then(|| {
            if shadow.owned() {
                0
            } else if unit == RefreshPath::Exact {
                1
            } else if from >= to {
                2
            } else if record.whole > 0 {
                3
            } else if record.finals > 0 && record.busy > 0 {
                6
            } else if record.finals > 0 {
                4
            } else if record.busy > 0 {
                5
            } else {
                7
            }
        });
        let reason = asked.then(|| {
            let beyond = split[2] + split[3];
            let never = by_event[WC_UNWRITTEN_GPU_BIND] + by_event[WC_UNWRITTEN];
            let ours = by_event[WC_INITIAL_ENGINE_WRITTEN] + by_event[WC_LOCKED_ENGINE_WRITTEN];
            let nothing = by_event[WC_NO_BUFFER] + by_event[COHERENT_NO_CREATION];
            let open = by_event[WC_LOCK_OPEN];
            let other = asked_bytes.saturating_sub(never + ours + nothing + open);
            let all = asked_bytes;
            let only = [beyond, never, ours, nothing, open].iter().position(|&v| v >= all && all > 0);
            (only.unwrap_or(5), [beyond, never, ours, nothing, open, other].map(|v| v > 0))
        });
        let merged = members.len() > 1;
        let mixed = members.iter().any(|m| m.2.who != who);
        let declared = count_covered(&known, from, to);
        let unknown_size = members.iter().any(|m| m.2.declared == u64::MAX);
        let frame = crate::submission::queue::presented();
        let mut stats = REFRESH_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        let s = stats.get_or_insert_with(RefreshTally::default);
        if s.frame != frame {
            s.frame = frame;
            s.ranges.clear();
            s.seen.clear();
        }
        let repeat = !s.ranges.insert((shadow.id(), from, to));
        let new_copy = s.seen.insert((base, shadow.id()));
        let row = s.rows.entry((base, who)).or_default();
        row.units += 1;
        row.asking += u64::from(asked);
        row.askings += record.asked.len() as u64;
        row.ask_us += record.ask_us;
        row.refreshed += to.saturating_sub(from) as u64;
        row.declared += declared;
        row.unknown_units += u64::from(unknown_size);
        for (r, v) in row.asked.iter_mut().zip(split) {
            *r += v;
        }
        if repeat {
            row.repeats += 1;
            if asked {
                row.repeats_asked += 1;
                if record.said == 0 {
                    row.repeats_nothing += 1;
                    s.ever[5] += 1;
                }
            }
        }
        row.merged += u64::from(merged);
        row.merged_mixed += u64::from(mixed);
        let res = s.res.entry(base).or_default();
        res.units += 1;
        res.copies += u64::from(new_copy);
        if let Some(n) = none {
            res.nones[n] += 1;
        }
        for (r, v) in res.events.iter_mut().zip(by_event) {
            *r += v;
        }
        if let Some((reason, mix)) = reason {
            res.reasons[reason] += 1;
            if reason == 5 {
                for (r, m) in res.mix.iter_mut().zip(mix) {
                    *r += u64::from(m);
                }
            }
        }
        let c = s.copies.entry(shadow.id()).or_default();
        (c.start, c.len, c.window, c.base) = (start, len, shadow.window(), base);
        if c.at_start.is_none() {
            let (s0, e0) = (start as usize, (start + len) as usize);
            c.at_start = Some(crate::memory::buffer_objects::seen::holding(s0));
            c.creations = crate::memory::buffer_objects::seen::meeting(s0, e0, 0).1;
        }
        for (e, v) in c.events.iter_mut().zip(by_event) {
            *e += v;
        }
        c.units += 1;
        c.askings += record.asked.len() as u64;
        c.ranges += u64::from(!repeat);
        c.asked += asked_bytes;
        c.said += record.said;
        c.who[who as usize] += 1;
        for (e, v) in s.ever.iter_mut().zip([1, u64::from(asked), record.asked.len() as u64, record.ask_us, asked_bytes]) {
            *e += v;
        }
    }

    fn mb(bytes: u64, frames: f64) -> f64 {
        bytes as f64 / 1e6 / frames
    }

    pub(crate) fn log_refresh_queries(frames: f64) {
        if !on() {
            return;
        }
        let taken = {
            let mut stats = REFRESH_TALLY.lock().unwrap_or_else(|e| e.into_inner());
            let s = stats.get_or_insert_with(RefreshTally::default);
            (std::mem::take(&mut s.rows), std::mem::take(&mut s.res), std::mem::take(&mut s.copies), s.ever)
        };
        let (rows, res, copies, ever) = taken;
        let per = |n: u64| n as f64 / frames;
        let units: u64 = res.values().map(|r| r.units).sum();
        let distinct: u64 = res.values().map(|r| r.copies).sum();
        let sum = |f: fn(&Row) -> u64| rows.values().map(f).sum::<u64>();
        tracing::debug!(
            "  why refreshes ask (KELVAROQ_ASK_WHY), per frame: {:.0} refreshes (calls of Shadow::update and take_exact, \
             each the merged steps of one copy) of {:.0} distinct host copies ({:.1} a copy), {:.0} asked what was \
             written in {:.0} askings, {:.1} ms, about {:.1} MB; {:.0} repeat a (copy, range) refreshed earlier in the \
             frame, {:.0} of those asked, {:.0} of those found nothing written (asked for nothing); since the start \
             {} refreshes, {} that asked, {} askings in {:.0} ms about {:.0} MB, {} repeats asked for nothing",
            per(units),
            per(distinct),
            if distinct > 0 { units as f64 / distinct as f64 } else { 0.0 },
            per(sum(|r| r.asking)),
            per(sum(|r| r.askings)),
            sum(|r| r.ask_us) as f64 / 1e3 / frames,
            mb(sum(|r| r.asked.iter().sum()), frames),
            per(sum(|r| r.repeats)),
            per(sum(|r| r.repeats_asked)),
            per(sum(|r| r.repeats_nothing)),
            ever[0],
            ever[1],
            ever[2],
            ever[3] as f64 / 1e3,
            ever[4] as f64 / 1e6,
            ever[5],
        );
        if !crate::memory::wc_heap::final_ranges::any_buffer() {
            tracing::debug!(
                "  why refreshes ask: no creation of a write-combined heap buffer was seen (the hooks may not be placed \
                 for this build): its bytes count as in no buffer"
            );
        }
        let mut rows: Vec<((usize, Who), Row)> = rows.into_iter().collect();
        rows.sort_by(|a, b| b.1.ask_us.cmp(&a.1.ask_us).then(b.1.units.cmp(&a.1.units)));
        let mut names: HashMap<usize, String> = HashMap::new();
        let mut name = |base: usize| names.entry(base).or_insert_with(|| crate::memory::regions::describe(base)).clone();
        for ((base, who), r) in &rows {
            tracing::debug!(
                "  ask-why {} | {}: {:.1} refreshes, {:.1} asking ({:.1} askings, {:.2} ms); {:.2} MB refreshed, {:.2} MB \
                 declared, {:.1} with a size unknown; asked about {:.2} MB inside the declared, {:.2} MB beyond it in \
                 its refreshes, {:.2} MB between merged refreshes, {:.2} MB with the size unknown; {:.1} repeats in the \
                 frame ({:.1} asked, {:.1} for nothing); {:.1} merged from several refreshes ({:.1} with other askers)",
                name(*base),
                REQUESTER_LABELS[*who as usize],
                per(r.units),
                per(r.asking),
                per(r.askings),
                r.ask_us as f64 / 1e3 / frames,
                mb(r.refreshed, frames),
                mb(r.declared, frames),
                per(r.unknown_units),
                mb(r.asked[0], frames),
                mb(r.asked[2], frames),
                mb(r.asked[3], frames),
                mb(r.asked[1], frames),
                per(r.repeats),
                per(r.repeats_asked),
                per(r.repeats_nothing),
                per(r.merged),
                per(r.merged_mixed),
            );
        }
        let mut res: Vec<(usize, Res)> = res.into_iter().collect();
        res.sort_by(|a, b| b.1.units.cmp(&a.1.units));
        let list = |words: &[&str], v: &[u64]| -> String {
            let parts: Vec<String> =
                words.iter().zip(v).filter(|(_, n)| **n > 0).map(|(w, n)| format!("{w} {:.1}", per(*n))).collect();
            if parts.is_empty() { "none".to_owned() } else { parts.join(", ") }
        };
        for (base, r) in &res {
            let e = |i: usize| mb(r.events[i], frames);
            tracing::debug!(
                "  ask-why {}: {:.1} refreshes of {:.1} distinct copies a frame; asked nothing: {}; the one reason of \
                 those that asked: {}{}",
                name(*base),
                per(r.units),
                per(r.copies),
                list(&NO_QUERY_LABELS, &r.nones),
                list(&QUERY_CAUSE_LABELS, &r.reasons),
                if r.reasons[5] > 0 { format!(" (mixed holding: {})", list(&MIXED_CAUSE_LABELS, &r.mix)) } else { String::new() },
            );
            if r.events.iter().any(|&n| n > 0) {
                tracing::debug!(
                    "  ask-why {}: MB asked about by the title's events: write-combined heap: no CPU write since \
                     creation, GPU-write bind {:.2}, without it {:.2}; initial data only, never locked {:.2} (and ended \
                     by a write of ours {:.2}); write-locked: inside an open lock {:.2}, final {:.2}, ended by a write \
                     of ours {:.2}, other {:.2}; in no buffer the creation hook saw {:.2}; coherent heap: in a buffer \
                     object of the class {:.2}, in one that \
                     left it {:.2}, in a creation left out for a GPU-write bind {:.2}, for the readback mark {:.2}, in a \
                     readback object {:.2}, in another creation {:.2}, in no creation seen {:.2}; elsewhere {:.2}",
                    name(*base),
                    e(WC_UNWRITTEN_GPU_BIND),
                    e(WC_UNWRITTEN),
                    e(WC_INITIAL_ONLY),
                    e(WC_INITIAL_ENGINE_WRITTEN),
                    e(WC_LOCK_OPEN),
                    e(WC_SEALED),
                    e(WC_LOCKED_ENGINE_WRITTEN),
                    e(WC_LOCKED_OTHER),
                    e(WC_NO_BUFFER),
                    e(COHERENT_OBJECT_IN_CLASS),
                    e(COHERENT_OBJECT_LEFT),
                    e(COHERENT_GPU_WRITE_BIND),
                    e(COHERENT_READBACK_FLAG),
                    e(COHERENT_READBACK_OBJECT),
                    e(COHERENT_OTHER_CREATION),
                    e(COHERENT_NO_CREATION),
                    e(OTHER_MEMORY),
                );
            }
        }
        use crate::memory::buffer_objects::seen::{Desc, Kind};
        let class_words = |v: &[u64; CLASS_COUNT]| -> String {
            let parts: Vec<String> = CLASS_LABELS
                .iter()
                .zip(v)
                .filter(|(_, n)| **n > 0)
                .map(|(w, n)| format!("{w} {:.3}", mb(*n, frames)))
                .collect();
            if parts.is_empty() { "none".to_owned() } else { parts.join(", ") }
        };
        let object_words = |d: &Desc| -> String {
            match crate::memory::buffer_objects::at(d.start).filter(|o| o.len == d.len) {
                None => String::new(),
                Some(o) => match o.left_words() {
                    None => "; a buffer object in the class".to_owned(),
                    Some(why) => format!("; a buffer object that left the class by {why}"),
                },
            }
        };
        let mut copies: Vec<(u64, MirrorTally)> = copies.into_iter().filter(|c| c.1.askings > 0).collect();
        copies.sort_by(|a, b| b.1.asked.cmp(&a.1.asked).then(b.1.askings.cmp(&a.1.askings)));
        let listed = copies.iter().filter(|c| mb(c.1.asked, frames) >= 0.1).count();
        tracing::debug!(
            "  ask-why copies: {} host copies asked; the {listed} that asked about 0.1 MB a frame or more follow, then \
             every copy that asked by the creation at its start",
            copies.len()
        );
        let map = buffers();
        for (id, c) in copies.iter().take(listed) {
            let (top, n) = c.who.iter().enumerate().max_by_key(|(_, n)| **n).map_or((0, 0), |(i, n)| (i, *n));
            let start = c.start as usize;
            let creation = match c.at_start.flatten() {
                Some(d) => format!(
                    "; the creation at its start: {}{}{}",
                    d.words(),
                    object_words(&d),
                    match meeting(&map, start, start + 1).next() {
                        Some((m, b)) if m == d.start => format!(
                            "; in the heap's registry: initial data {}, {} write locks{}",
                            if b.initial_data { "yes" } else { "no" },
                            b.write_locks,
                            if b.taken { format!(", the GPU's ({} sent up at unlocks)", b.lock_uploads) } else { String::new() },
                        ),
                        _ => String::new(),
                    },
                ),
                None => "; no creation seen at its start".to_owned(),
            };
            tracing::debug!(
                "  ask-why copy {id} {:#x}+{:#x} ({}, in {}): per frame {:.1} refreshes, {:.1} askings, {:.1} distinct \
                 ranges, {:.2} MB asked about, {:.3} MB said written; asked for most by {} ({:.0}%); MB asked about by \
                 class: {}{creation}; {} creations meet the copy",
                c.start,
                c.len,
                if c.window { "a window outside buffers" } else { "a buffer" },
                name(c.base),
                per(c.units),
                per(c.askings),
                per(c.ranges),
                mb(c.asked, frames),
                mb(c.said, frames),
                REQUESTER_LABELS[top],
                if c.units > 0 { n as f64 * 100.0 / c.units as f64 } else { 0.0 },
                class_words(&c.events),
                c.creations,
            );
        }
        drop(map);
        #[derive(Default)]
        struct CreationGroup {
            copies: u64,
            units: u64,
            askings: u64,
            asked: u64,
            said: u64,
            events: [u64; CLASS_COUNT],
            who: [u64; REQUESTER_COUNT],
            len: (u64, u64),
            wider: u64,
            in_class: u64,
            left: std::collections::BTreeMap<&'static str, u64>,
        }
        let mut groups: HashMap<(usize, Option<Kind>), CreationGroup> = HashMap::new();
        for (_, c) in &copies {
            let d = c.at_start.flatten();
            let g = groups.entry((c.base, d.map(|d| d.kind()))).or_default();
            if g.copies == 0 {
                g.len = (u64::MAX, 0);
            }
            g.copies += 1;
            g.units += c.units;
            g.askings += c.askings;
            g.asked += c.asked;
            g.said += c.said;
            for (e, v) in g.events.iter_mut().zip(c.events) {
                *e += v;
            }
            for (e, v) in g.who.iter_mut().zip(c.who) {
                *e += v;
            }
            g.len = (g.len.0.min(c.len), g.len.1.max(c.len));
            if let Some(d) = d {
                g.wider += u64::from(c.start < d.start as u64 || c.start + c.len > (d.start + d.len) as u64);
                if let Some(o) = crate::memory::buffer_objects::at(d.start).filter(|o| o.len == d.len) {
                    match o.left_words() {
                        None => g.in_class += 1,
                        Some(why) => *g.left.entry(why).or_default() += 1,
                    }
                }
            }
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by(|a, b| b.1.askings.cmp(&a.1.askings).then(b.1.asked.cmp(&a.1.asked)));
        for ((base, kind), g) in &groups {
            let (top, n) = g.who.iter().enumerate().max_by_key(|(_, n)| **n).map_or((0, 0), |(i, n)| (i, *n));
            let objects = if g.in_class + g.left.values().sum::<u64>() == 0 {
                String::new()
            } else {
                let left: Vec<String> = g.left.iter().map(|(w, n)| format!("{n} that left it by {w}")).collect();
                format!(
                    "; buffer objects: {} in the class{}{}",
                    g.in_class,
                    if left.is_empty() { "" } else { ", " },
                    left.join(", ")
                )
            };
            tracing::debug!(
                "  ask-why by creation, in {}: {} copies of {} asked, per frame {:.1} refreshes, {:.1} askings, {:.2} MB \
                 asked about, {:.3} MB said written; asked for most by {} ({:.0}%); MB asked about by class: {}; {}{} \
                 ({} copies span more than it)",
                name(*base),
                g.copies,
                if g.len.0 == g.len.1 { format!("{} B", g.len.0) } else { format!("{} to {} B", g.len.0, g.len.1) },
                per(g.units),
                per(g.askings),
                mb(g.asked, frames),
                mb(g.said, frames),
                REQUESTER_LABELS[top],
                if g.units > 0 { n as f64 * 100.0 / g.units as f64 } else { 0.0 },
                class_words(&g.events),
                match kind {
                    Some(kind) => format!("the creation at their start: {}", Desc::kind_words(kind)),
                    None => "no creation seen at their start".to_owned(),
                },
                objects,
                g.wider,
            );
        }
    }
}
