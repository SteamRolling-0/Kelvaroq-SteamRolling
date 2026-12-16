// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

use super::lanes::Batch;
mod borrowed;
pub(super) mod replay;

pub(crate) const KEPT_MOST: usize = 4096;
pub(crate) const KEPT_CAP: usize = 4 << 20;
pub(crate) const HOLE_MOST: u64 = 512;
const SEND_MOST: u64 = 4 << 20;
const PAGES: u64 = 1 << 16;
const PAGE_SHIFT: u32 = 12;
const INDEX_BITS: u32 = 20;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
pub(crate) const JOB_BYTES: u64 = 64 << 10;
const SCRATCH_KEPT: usize = 1 << 20;

pub(crate) type Spread<'s> = &'s dyn for<'a> Fn(Vec<Box<dyn FnOnce() + Send + 'a>>);

thread_local! {
    static SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Write {
    at: u64,
    from: u32,
    len: u32,
}

impl Write {
    fn end(&self) -> u64 {
        self.at + u64::from(self.len)
    }
}

#[derive(Clone, Copy, Debug)]
struct Range {
    start: u64,
    end: u64,
    first: usize,
    count: usize,
    crossed: bool,
    offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) at: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct Holes<'a> {
    pub(crate) start: usize,
    pub(crate) cards_own: &'a [(usize, usize)],
}

impl Holes<'_> {
    fn meets_own(&self, from: u64, to: u64) -> bool {
        let (a, b) = (self.start + from as usize, self.start + to as usize);
        let i = self.cards_own.partition_point(|&(_, end)| end <= a);
        self.cards_own.get(i).is_some_and(|&(begin, _)| begin < b)
    }
}

pub(crate) struct Kept {
    bytes: Vec<u8>,
    borrowed: usize,
    writes: Vec<Write>,
    lo: u64,
    hi: u64,
    pages: [u64; (PAGES / 64) as usize],
    order: Vec<u32>,
    keys: Vec<u64>,
    ranges: Vec<Range>,
    joined: Vec<u8>,
}

impl Kept {
    pub(crate) const fn new() -> Kept {
        Kept {
            bytes: Vec::new(),
            borrowed: 0,
            writes: Vec::new(),
            lo: u64::MAX,
            hi: 0,
            pages: [0; (PAGES / 64) as usize],
            order: Vec::new(),
            keys: Vec::new(),
            ranges: Vec::new(),
            joined: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.writes.is_empty()
    }

    pub(crate) fn held(&self) -> usize {
        self.bytes.len() + self.borrowed + self.writes.len() * size_of::<Write>()
    }

    pub(crate) fn room(&self, len: usize) -> bool {
        self.held() + len + size_of::<Write>() <= KEPT_CAP
    }

    pub(crate) fn keep(&mut self, at: u64, len: usize) -> &mut [u8] {
        debug_assert!(len > 0 && len <= KEPT_MOST);
        let end = at + len as u64;
        self.mark(at, end);
        let tail = self.bytes.len();
        let place = match self.writes.last_mut() {
            Some(last) if last.at <= at && at <= last.end() => {
                debug_assert_eq!(last.from as usize + last.len as usize, tail);
                let grown = end.max(last.end()) - last.at;
                last.len = grown as u32;
                self.bytes.resize(last.from as usize + grown as usize, 0);
                last.from as usize + (at - last.at) as usize
            }
            _ => {
                self.writes.push(Write {
                    at,
                    from: tail as u32,
                    len: len as u32,
                });
                self.bytes.resize(tail + len, 0);
                tail
            }
        };
        &mut self.bytes[place..place + len]
    }

    fn mark(&mut self, at: u64, end: u64) {
        self.lo = self.lo.min(at);
        self.hi = self.hi.max(end);
        for page in at >> PAGE_SHIFT..=(end - 1) >> PAGE_SHIFT {
            let bit = page % PAGES;
            self.pages[(bit / 64) as usize] |= 1 << (bit % 64);
        }
    }

    fn page(&self, page: u64) -> bool {
        let bit = page % PAGES;
        self.pages[(bit / 64) as usize] & (1 << (bit % 64)) != 0
    }

    pub(crate) fn meets(&self, from: u64, to: u64, pad: u64) -> bool {
        let (lo, hi) = (
            from.saturating_sub(pad).max(self.lo),
            to.saturating_add(pad).min(self.hi),
        );
        if lo >= hi {
            return false;
        }
        let (first, last) = (lo >> PAGE_SHIFT, (hi - 1) >> PAGE_SHIFT);
        let pages = last - first + 1;
        if pages <= PAGES
            && pages <= self.writes.len() as u64
            && !(first..=last).any(|p| self.page(p))
        {
            return false;
        }
        self.writes.iter().any(|w| w.at < hi && lo < w.end())
    }

    pub(crate) fn plan(&mut self, holes: Option<Holes<'_>>) -> u64 {
        let Kept { writes, order, .. } = self;
        order.clear();
        order.extend(0..writes.len() as u32);
        order.sort_unstable_by_key(|&i| (writes[i as usize].at, i));
        self.ranges_in_order(holes)
    }

    pub(crate) fn plan_packed(&mut self, holes: Option<Holes<'_>>) -> u64 {
        let packs = self.writes.len() as u64 <= INDEX_MASK && self.hi < 1 << (64 - INDEX_BITS);
        if !packs {
            return self.plan(holes);
        }
        let Kept {
            writes, order, keys, ..
        } = self;
        keys.clear();
        keys.extend(
            writes
                .iter()
                .enumerate()
                .map(|(i, w)| w.at << INDEX_BITS | i as u64),
        );
        keys.sort_unstable();
        order.clear();
        order.extend(keys.iter().map(|k| (k & INDEX_MASK) as u32));
        self.ranges_in_order(holes)
    }

    fn ranges_in_order(&mut self, holes: Option<Holes<'_>>) -> u64 {
        let Kept {
            writes,
            order,
            ranges,
            ..
        } = self;
        ranges.clear();
        for (k, &i) in order.iter().enumerate() {
            let w = writes[i as usize];
            match ranges.last_mut() {
                Some(r) if w.at <= r.end => {
                    r.crossed |= w.at < r.end;
                    r.end = r.end.max(w.end());
                    r.count += 1;
                }
                _ => ranges.push(Range {
                    start: w.at,
                    end: w.end(),
                    first: k,
                    count: 1,
                    crossed: false,
                    offset: 0,
                }),
            }
        }
        if let Some(holes) = holes {
            bridge(ranges, holes);
        }
        let mut offset = 0;
        for r in ranges.iter_mut() {
            r.offset = offset;
            offset += r.end - r.start;
        }
        offset
    }

    pub(crate) fn write(
        &mut self,
        out: &mut [u8],
        mut hole: impl FnMut(u64, &mut [u8]),
        mut each: impl FnMut(Span),
    ) -> u64 {
        let Kept {
            bytes,
            writes,
            order,
            ranges,
            joined,
            ..
        } = self;
        let mut holes = 0;
        for r in ranges.iter() {
            let len = (r.end - r.start) as usize;
            let ids = &mut order[r.first..r.first + r.count];
            let into = &mut out[r.offset as usize..r.offset as usize + len];
            if r.crossed {
                joined.clear();
                joined.resize(len, 0);
                holes += fill_holes(r.start, ids, writes, joined, &mut hole);
                ids.sort_unstable();
                for &i in ids.iter() {
                    put(writes[i as usize], bytes, r.start, joined);
                }
                into.copy_from_slice(joined);
            } else {
                holes += fill_holes(r.start, ids, writes, into, &mut hole);
                for &i in ids.iter() {
                    put(writes[i as usize], bytes, r.start, into);
                }
            }
            each(Span {
                at: r.start,
                offset: r.offset,
                len: len as u64,
            });
        }
        holes
    }

    pub(super) fn write_split(
        &mut self,
        out: &mut [u8],
        hole: &(dyn Fn(u64, &mut [u8]) + Sync),
        mut each: impl FnMut(Span),
        spread: Option<Spread<'_>>,
        job_bytes: u64,
        lanes: &[Batch],
    ) -> (u64, u64) {
        let Kept {
            bytes,
            writes,
            order,
            ranges,
            ..
        } = self;
        let (bytes, writes, ranges) = (&bytes[..], &writes[..], &ranges[..]);
        let sources = borrowed::Sources { bytes, lanes };
        let holes = AtomicU64::new(0);
        let mut jobs = 0;
        let cuts = if spread.is_some() {
            runs(ranges, job_bytes)
        } else {
            Vec::new()
        };
        match spread {
            Some(spread) if cuts.len() > 2 => {
                let mut work: Vec<Box<dyn FnOnce() + Send + '_>> = Vec::with_capacity(cuts.len() - 1);
                let (mut ids_left, mut piece_left) = (&mut order[..], &mut out[..]);
                for cut in cuts.windows(2) {
                    let run = &ranges[cut[0]..cut[1]];
                    let ids_len: usize = run.iter().map(|r| r.count).sum();
                    let piece_len: usize = run.iter().map(|r| (r.end - r.start) as usize).sum();
                    let (ids, rest) = std::mem::take(&mut ids_left).split_at_mut(ids_len);
                    ids_left = rest;
                    let (piece, rest) = std::mem::take(&mut piece_left).split_at_mut(piece_len);
                    piece_left = rest;
                    let holes = &holes;
                    work.push(Box::new(move || {
                        let read = write_run(run, ids, piece, writes, sources, hole);
                        holes.fetch_add(read, Ordering::Relaxed);
                    }));
                }
                jobs = work.len() as u64;
                spread(work);
            }
            _ => {
                let read = write_run(ranges, &mut order[..], out, writes, sources, hole);
                holes.fetch_add(read, Ordering::Relaxed);
            }
        }
        for r in ranges {
            each(Span {
                at: r.start,
                offset: r.offset,
                len: r.end - r.start,
            });
        }
        (holes.into_inner(), jobs)
    }

    pub(crate) fn clear(&mut self) {
        self.borrowed = 0;
        self.bytes.clear();
        self.writes.clear();
        self.lo = u64::MAX;
        self.hi = 0;
        self.pages = [0; (PAGES / 64) as usize];
        if self.bytes.capacity() > KEPT_CAP {
            self.bytes.shrink_to(KEPT_CAP / 4);
        }
        if self.joined.capacity() > 16 * KEPT_MOST {
            self.joined = Vec::new();
        }
    }
}

fn bridge(ranges: &mut Vec<Range>, holes: Holes<'_>) {
    let sent: u64 = ranges.iter().map(|r| r.end - r.start).sum();
    let mut room = SEND_MOST.saturating_sub(sent);
    ranges.dedup_by(|r, last| {
        let gap = r.start - last.end;
        let join = gap <= HOLE_MOST && gap <= room && !holes.meets_own(last.end, r.start);
        if join {
            room -= gap;
            last.end = r.end;
            last.count += r.count;
            last.crossed |= r.crossed;
        }
        join
    });
}

fn fill_holes(
    start: u64,
    ids: &[u32],
    writes: &[Write],
    into: &mut [u8],
    hole: &mut impl FnMut(u64, &mut [u8]),
) -> u64 {
    let (mut reach, mut read) = (start, 0);
    for &i in ids {
        let w = writes[i as usize];
        if w.at > reach {
            hole(
                reach,
                &mut into[(reach - start) as usize..(w.at - start) as usize],
            );
            read += w.at - reach;
        }
        reach = reach.max(w.end());
    }
    read
}

fn put(w: Write, bytes: &[u8], start: u64, into: &mut [u8]) {
    let (at, from, len) = ((w.at - start) as usize, w.from as usize, w.len as usize);
    into[at..at + len].copy_from_slice(&bytes[from..from + len]);
}

fn runs(ranges: &[Range], job_bytes: u64) -> Vec<usize> {
    let mut cuts = vec![0];
    let mut held = 0;
    for (k, r) in ranges.iter().enumerate() {
        if held >= job_bytes {
            cuts.push(k);
            held = 0;
        }
        held += r.end - r.start;
    }
    if !ranges.is_empty() {
        cuts.push(ranges.len());
    }
    cuts
}

fn write_run(
    run: &[Range],
    ids: &mut [u32],
    piece: &mut [u8],
    writes: &[Write],
    sources: borrowed::Sources<'_>,
    hole: &(dyn Fn(u64, &mut [u8]) + Sync),
) -> u64 {
    if sources.lanes.is_empty() {
        write_from(run, ids, piece, writes, hole, |w, start, into| {
            put(w, sources.bytes, start, into)
        })
    } else {
        write_from(run, ids, piece, writes, hole, |w, start, into| {
            sources.put(w, start, into)
        })
    }
}

fn write_from(
    run: &[Range],
    ids: &mut [u32],
    piece: &mut [u8],
    writes: &[Write],
    hole: &dyn Fn(u64, &mut [u8]),
    copy: impl Fn(Write, u64, &mut [u8]),
) -> u64 {
    let Some(first) = run.first() else { return 0 };
    let (first_id, first_offset) = (first.first, first.offset);
    let mut read_holes = |at: u64, into: &mut [u8]| hole(at, into);
    SCRATCH.with_borrow_mut(|scratch| {
        let mut read = 0;
        for r in run {
            let len = (r.end - r.start) as usize;
            let ids = &mut ids[r.first - first_id..r.first - first_id + r.count];
            let at = (r.offset - first_offset) as usize;
            let into = &mut piece[at..at + len];
            if r.count == 1 {
                copy(writes[ids[0] as usize], r.start, into);
                continue;
            }
            scratch.clear();
            scratch.resize(len, 0);
            let whole = &mut scratch[..];
            read += fill_holes(r.start, ids, writes, whole, &mut read_holes);
            if r.crossed {
                ids.sort_unstable();
            }
            for &i in ids.iter() {
                copy(writes[i as usize], r.start, whole);
            }
            into.copy_from_slice(whole);
        }
        if scratch.capacity() > SCRATCH_KEPT {
            *scratch = Vec::new();
        }
        read
    })
}
