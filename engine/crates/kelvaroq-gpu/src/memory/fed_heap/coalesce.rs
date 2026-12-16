// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::kept::{HOLE_MOST, Holes, JOB_BYTES, KEPT_MOST, Kept, Span};
use super::{FILLED_MET, Feed, QUEUED, Queued, fill_count, no_upload_memory, take};
use crate::memory::staging::{Made, Piece, Want};

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FEED_COALESCE").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "the fed graphics heap: small ranges kept until the send"
        );
        on
    })
}

pub(super) fn gaps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let coalescing = on();
        let on = coalescing && gaps_wanted(std::env::var_os("KELVAROQ_FEED_COALESCE_GAPS").as_deref());
        if coalescing {
            tracing::info!(
                on,
                "the fed graphics heap: holes between kept ranges read at the send"
            );
        }
        on
    })
}

fn gaps_wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Split {
    Off,
    Serial,
    Wide,
}

pub(super) const WIDE_FROM: u64 = 16 * JOB_BYTES;

fn split_of(value: Option<&std::ffi::OsStr>) -> Split {
    match value.and_then(|v| v.to_str()).map(str::trim) {
        Some("0") => Split::Off,
        Some("serial") => Split::Serial,
        _ => Split::Wide,
    }
}

pub(super) fn split() -> Split {
    static MODE: OnceLock<Split> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = split_of(std::env::var_os("KELVAROQ_FEED_REPLAY_SPLIT").as_deref());
        tracing::info!(
            ?mode,
            "the fed graphics heap: a send of the kept ranges merges the lanes by ticket, plans with packed keys and \
             writes each range whole, a send of {} KB or more in jobs of {} KB on the wide pool; the same copies and \
             bytes (KELVAROQ_FEED_REPLAY_SPLIT=0: as before, serial: never on the wide pool)",
            WIDE_FROM >> 10,
            JOB_BYTES >> 10,
        );
        mode
    })
}

static SPLIT_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
const RANGES: usize = 0;
const SPANS: usize = 1;
const LARGER: usize = 2;
const CAPPED: usize = 3;
const HOLES: usize = 4;
const HIGH: usize = 5;

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

pub(super) fn replayed(ranges: u64, larger: u64, capped: u64, high: u64) {
    count(RANGES, ranges);
    count(LARGER, larger);
    count(CAPPED, capped);
    COUNTS[HIGH].fetch_max(high, Ordering::Relaxed);
}

struct Summed {
    since: Option<Instant>,
    frames: f64,
    counts: [u64; 6],
}

static SUMMED: Mutex<Summed> = Mutex::new(Summed {
    since: None,
    frames: 0.0,
    counts: [0; 6],
});

pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    super::lanes::line(frames);
    let mut s = SUMMED.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let since = *s.since.get_or_insert(now);
    s.frames += frames;
    for (i, c) in COUNTS.iter().enumerate() {
        let v = c.swap(0, Ordering::Relaxed);
        s.counts[i] = if i == HIGH {
            s.counts[i].max(v)
        } else {
            s.counts[i] + v
        };
    }
    if now - since < Duration::from_secs(5) || s.frames < 1.0 {
        return;
    }
    let f = s.frames;
    let [kept, spans, larger, capped, holes, _] = s.counts.map(|v| v as f64 / f);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the fed heap's small ranges per frame over {f:.0} frames: {kept:.0} kept, sent as \
         {spans:.0} copies ({:.0} copies saved), {larger:.2} sends ahead of a larger range, \
         {capped:.3} at the cap, {holes:.0} bytes of holes read; at most {:.0} KB kept at once",
        (kept - spans).max(0.0),
        s.counts[HIGH] as f64 / 1024.0,
    );
    let [wide, jobs, wide_bytes, here] = SPLIT_COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if split() != Split::Off {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "the fed heap's sends of kept ranges per frame over {f:.0} frames: {:.2} written on the wide pool in {:.1} \
             jobs ({:.0} KB), {:.2} written whole on the sending thread (KELVAROQ_FEED_REPLAY_SPLIT)",
            wide as f64 / f,
            jobs as f64 / f,
            wide_bytes as f64 / 1024.0 / f,
            here as f64 / f,
        );
    }
    *s = Summed {
        since: Some(now),
        frames: 0.0,
        counts: [0; 6],
    };
}

pub(super) fn locked_for_send(made: &mut Option<Made>) -> MutexGuard<'static, Feed> {
    loop {
        let mut feed = super::feed();
        let own = std::mem::take(&mut feed.cards_own);
        let sent = feed.send_kept(made, &own);
        feed.cards_own = own;
        let Err(want) = sent else { return feed };
        drop(feed);
        drop(made.take());
        let Some(m) = want.make() else {
            no_upload_memory();
            return super::feed();
        };
        *made = Some(m);
    }
}

impl Feed {
    pub(super) fn coalesce(
        &mut self,
        range: (usize, usize, usize),
        made: &mut Option<Made>,
        own: &[(usize, usize)],
    ) -> (bool, Result<(), Want>) {
        let (_, from, to) = range;
        if on() && to - from <= KEPT_MOST {
            (true, self.keep(range, made, own))
        } else {
            (false, self.kept_before(range, made, own))
        }
    }

    fn keep(
        &mut self,
        (start, from, to): (usize, usize, usize),
        made: &mut Option<Made>,
        own: &[(usize, usize)],
    ) -> Result<(), Want> {
        if !self.kept.room(to - from) {
            self.send_kept(made, own)?;
            count(CAPPED, 1);
        }
        let mut waited = false;
        for g in self.filling.iter().filter(|g| g.from < to && from < g.to) {
            waited |= g.filler.wait(g.ticket);
        }
        if waited {
            fill_count(FILLED_MET, 1);
        }
        let into = self.kept.keep((from - start) as u64, to - from);
        take(from, into.as_mut_ptr(), into.len());
        count(RANGES, 1);
        COUNTS[HIGH].fetch_max(self.kept.held() as u64, Ordering::Relaxed);
        QUEUED.store(true, Ordering::Release);
        Ok(())
    }

    fn kept_before(
        &mut self,
        (start, from, to): (usize, usize, usize),
        made: &mut Option<Made>,
        own: &[(usize, usize)],
    ) -> Result<(), Want> {
        if self.kept.is_empty() {
            return Ok(());
        }
        let (at, end) = ((from - start) as u64, (to - start) as u64);
        let pad = if gaps() { HOLE_MOST } else { 0 };
        if self.kept.meets(at, end, pad) {
            self.send_kept(made, own)?;
            count(LARGER, 1);
        }
        Ok(())
    }

    pub(super) fn send_kept(
        &mut self,
        made: &mut Option<Made>,
        own: &[(usize, usize)],
    ) -> Result<(), Want> {
        if self.kept.is_empty() {
            return Ok(());
        }
        let Some(heap) = &self.heap else {
            self.kept.clear();
            return Ok(());
        };
        let start = heap.start;
        let Feed {
            kept,
            staging,
            queued,
            ..
        } = self;
        send_kept_into(
            kept,
            holes(start, own),
            |at, into| crate::memory::census_paths::kept(|| take(start + at as usize, into.as_mut_ptr(), into.len())),
            |len| -> Result<(*mut u8, Piece), Want> {
                staging.cut_from(len, made).map(|piece| (piece.data, piece))
            },
            |piece, span, first| queued.push(copy_of(piece, span, first)),
        )
    }
}

pub(super) fn holes(start: usize, own: &[(usize, usize)]) -> Option<Holes<'_>> {
    (gaps() && !own.is_empty()).then_some(Holes {
        start,
        cards_own: own,
    })
}

pub(super) fn copy_of(piece: &Piece, span: Span, first: bool) -> Queued {
    Queued {
        buffer: piece.buffer.clone(),
        offset: piece.offset + span.offset,
        arena: piece.arena,
        at: span.at,
        len: span.len,
        fill: None,
        cut: first,
        order: 0,
    }
}

/// # Safety
/// The mapping must grant the job exclusive write access to `len` bytes until it runs.
pub(super) unsafe fn send_ahead(
    credit: crate::host::ahead::Credit,
    kept: &mut Kept,
    start: usize,
    piece: Piece,
    len: u64,
    out: &mut Vec<Queued>,
) {
    let before = out.len();
    let replay = super::kept::replay::capture(
        kept,
        |at, into| crate::memory::census_paths::kept(|| take(start + at as usize, into.as_mut_ptr(), into.len())),
        |span| out.push(copy_of(&piece, span, out.len() == before)),
    );
    count(SPANS, (out.len() - before) as u64);
    count(HOLES, replay.holes());
    let upload = Upload(piece);
    credit.submit(move |_| upload.fill(replay, len));
}

#[cfg(test)]
pub(crate) fn queue_picture(
    upload: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    pixels: &[u8],
) {
    use crate::host::ahead;
    let mut kept = Kept::new();
    for (row, bytes) in pixels.chunks(256).enumerate() {
        kept.keep((row * 256) as u64, bytes.len()).copy_from_slice(bytes);
    }
    let len = kept.plan_packed(None);
    assert_eq!(len as usize, pixels.len());
    let mut ptr = std::ptr::null_mut();
    unsafe { upload.Map(0, None, Some(&mut ptr)) }.unwrap();
    let piece = Piece { buffer: upload.clone(), data: ptr.cast(), offset: 0, arena: None };
    let mut queued = Vec::new();
    let credit = ahead::try_reserve().expect("a credit");
    unsafe { send_ahead(credit, &mut kept, 0, piece, len, &mut queued) };
    ahead::observe(ahead::Observe::Read);
    unsafe { upload.Unmap(0, None) };
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].len, len);
}

#[cfg(test)]
pub(crate) fn check_queued_upload() {
    use crate::host::ahead;
    use crate::memory::host_pools::Pool;
    let mut guest = vec![0x51u8; 8192];
    let start = guest.as_ptr() as usize;
    let mut kept = Kept::new();
    kept.keep(0, 4096).fill(0xa6);
    kept.keep(4112, 4080).fill(0x35);
    let len = kept.plan_packed(Some(Holes { start, cards_own: &[] }));
    assert_eq!(len, guest.len() as u64);
    let (buffer, data) = crate::host::host().unwrap().upload_buffer(Pool::Diagnostics, len).unwrap();
    let piece = Piece { buffer, offset: 0, data, arena: None };
    let (release, wait) = std::sync::mpsc::channel();
    ahead::try_reserve().expect("a credit").submit(move |_| wait.recv().unwrap());
    let mut queued = Vec::new();
    let credit = ahead::try_reserve().expect("a credit");
    unsafe { send_ahead(credit, &mut kept, start, piece, len, &mut queued) };
    guest.fill(0xee);
    release.send(()).unwrap();
    ahead::observe(ahead::Observe::Read);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].len, len);
    let sent = unsafe { std::slice::from_raw_parts(data, len as usize) };
    assert_eq!(&sent[..4096], &[0xa6; 4096]);
    assert_eq!(&sent[4096..4112], &[0x51; 16]);
    assert_eq!(&sent[4112..], &[0x35; 4080]);
}

struct Upload(Piece);

unsafe impl Send for Upload {}

impl Upload {
    fn fill(self, replay: super::kept::replay::Replay, len: u64) {
        let into = unsafe { std::slice::from_raw_parts_mut(self.0.data, len as usize) };
        replay.write(into);
    }
}

pub(super) fn send_kept_into<P, W>(
    kept: &mut Kept,
    holes: Option<Holes<'_>>,
    hole: impl Fn(u64, &mut [u8]) + Sync,
    cut: impl FnOnce(u64) -> Result<(*mut u8, P), W>,
    push: impl FnMut(&P, Span, bool),
) -> Result<(), W> {
    send_kept_as(split(), kept, &[], holes, hole, cut, push)
}

pub(super) fn send_kept_as<P, W>(
    mode: Split,
    kept: &mut Kept,
    lanes: &[super::lanes::Batch],
    holes: Option<Holes<'_>>,
    hole: impl Fn(u64, &mut [u8]) + Sync,
    cut: impl FnOnce(u64) -> Result<(*mut u8, P), W>,
    mut push: impl FnMut(&P, Span, bool),
) -> Result<(), W> {
    if kept.is_empty() {
        return Ok(());
    }
    let len = if mode == Split::Off {
        kept.plan(holes)
    } else {
        kept.plan_packed(holes)
    };
    let (data, piece) = cut(len)?;
    let out = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
    let (mut first, mut spans) = (true, 0);
    let mut tell = |span| {
        push(&piece, span, first);
        first = false;
        spans += 1;
    };
    let filled = if mode == Split::Off {
        kept.write(out, &hole, &mut tell)
    } else {
        let spread: Option<super::kept::Spread<'_>> = if mode == Split::Wide && len >= WIDE_FROM {
            Some(&crate::memory::shadow::wide_scoped)
        } else {
            None
        };
        let (filled, jobs) = kept.write_split(out, &hole, &mut tell, spread, JOB_BYTES, lanes);
        if jobs > 0 {
            SPLIT_COUNTS[0].fetch_add(1, Ordering::Relaxed);
            SPLIT_COUNTS[1].fetch_add(jobs, Ordering::Relaxed);
            SPLIT_COUNTS[2].fetch_add(len, Ordering::Relaxed);
        } else {
            SPLIT_COUNTS[3].fetch_add(1, Ordering::Relaxed);
        }
        filled
    };
    kept.clear();
    count(SPANS, spans);
    count(HOLES, filled);
    Ok(())
}
