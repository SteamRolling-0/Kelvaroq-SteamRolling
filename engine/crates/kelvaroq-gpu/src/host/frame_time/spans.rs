// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::wait::{Call, Origin, Wait, measure};

pub(crate) const SLOTS: usize = 4;

pub(crate) const TIMED_CALLS_MAX: u32 = 512;

pub(crate) const SLOT_TIMESTAMPS: u32 = 2 * TIMED_CALLS_MAX;

const GIVE_UP_FRAMES: u64 = 4 * SLOTS as u64;

#[derive(Clone, Copy, Debug)]
struct RecordingFrame {
    frame: u64,
    place: Option<usize>,
    used: u32,
    short: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sent {
    pub frame: u64,
    pub fence: u64,
    pub count: u32,
    pub whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    Read { frame: u64, place: usize, count: u32, whole: bool },
    Missed { frame: u64 },
}

#[derive(Debug, Default)]
pub(crate) struct TimestampRing {
    open: Option<RecordingFrame>,
    places: [Option<Sent>; SLOTS],
}

impl TimestampRing {
    pub(crate) fn stamp(&mut self, frame: u64) -> Option<(usize, u32)> {
        let places = &self.places;
        let open = self.open.get_or_insert_with(|| {
            let place = (frame % SLOTS as u64) as usize;
            RecordingFrame { frame, place: places[place].is_none().then_some(place), used: 0, short: false }
        });
        let place = open.place?;
        if open.used + 2 > SLOT_TIMESTAMPS {
            open.short = true;
            return None;
        }
        let first = open.used;
        open.used += 2;
        Some((place, first))
    }

    pub(crate) fn spoil(&mut self) {
        if let Some(open) = &mut self.open {
            open.short = true;
        }
    }

    pub(crate) fn close(&mut self) -> Option<Closed> {
        let open = self.open.take()?;
        Some(match open.place {
            Some(place) if open.used > 0 => Closed::Read { frame: open.frame, place, count: open.used, whole: !open.short },
            _ => Closed::Missed { frame: open.frame },
        })
    }

    pub(crate) fn sent(&mut self, place: usize, frame: u64, fence: Option<u64>, count: u32, whole: bool) {
        self.places[place] = Some(Sent { frame, fence: fence.unwrap_or(u64::MAX), count, whole: whole && fence.is_some() });
    }

    pub(crate) fn landed(&mut self, done: u64, mut read: impl FnMut(usize, Sent)) {
        if done == u64::MAX {
            return;
        }
        for (place, slot) in self.places.iter_mut().enumerate() {
            if let Some(sent) = *slot
                && sent.fence <= done
            {
                *slot = None;
                read(place, sent);
            }
        }
    }
}

#[derive(Debug)]
struct PendingFrame {
    frame: u64,
    expect: u8,
    read: u8,
    whole: bool,
    spans: Vec<Call>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameResult {
    Measured { frame: u64, busy: u64, span: u64, wait: Wait, joined: bool },
    Missed { frame: u64 },
}

#[derive(Debug, Default)]
pub(crate) struct FrameLedger {
    waiting: VecDeque<PendingFrame>,
    last_end: Option<(u64, u64)>,
}

impl FrameLedger {
    fn at(&mut self, frame: u64) -> &mut PendingFrame {
        let i = match self.waiting.iter().position(|w| w.frame == frame) {
            Some(i) => i,
            None => {
                self.waiting.push_back(PendingFrame { frame, expect: 0, read: 0, whole: true, spans: Vec::new() });
                self.waiting.len() - 1
            }
        };
        &mut self.waiting[i]
    }

    pub(crate) fn closed(&mut self, queue: usize, closed: Closed) {
        match closed {
            Closed::Read { frame, whole, .. } => {
                let w = self.at(frame);
                w.expect |= 1 << queue;
                w.whole &= whole;
            }
            Closed::Missed { frame } => self.at(frame).whole = false,
        }
    }

    pub(crate) fn read(
        &mut self,
        queue: usize,
        frame: u64,
        whole: bool,
        stamps: &[u64],
        longest: u64,
        sent: &[Option<(u64, Origin)>],
    ) {
        let Some(w) = self.waiting.iter_mut().find(|w| w.frame == frame) else {
            return;
        };
        w.read |= 1 << queue;
        w.whole &= whole && stamps.len().is_multiple_of(2);
        for (i, pair) in stamps.chunks_exact(2).enumerate() {
            let (start, end) = (pair[0], pair[1]);
            if start == 0 || end < start || end - start > longest {
                w.whole = false;
            } else {
                w.spans.push(Call { start, end, sent: sent.get(i).copied().flatten() });
            }
        }
    }

    pub(crate) fn done(&mut self, ended: u64, mut out: impl FnMut(FrameResult)) {
        let last_end = &mut self.last_end;
        self.waiting.retain_mut(|w| {
            let stale = w.frame.saturating_add(GIVE_UP_FRAMES) < ended;
            if w.read != w.expect && !stale {
                return true;
            }
            let idle_since = last_end.filter(|&(frame, _)| frame.checked_add(1) == Some(w.frame)).map(|(_, end)| end);
            let measured = if w.whole && w.read == w.expect { measure(&mut w.spans, idle_since) } else { None };
            out(match measured {
                Some(m) => {
                    *last_end = Some((w.frame, m.end));
                    let joined = idle_since.is_some_and(|end| end <= m.end - m.span);
                    FrameResult::Measured { frame: w.frame, busy: m.busy, span: m.span, wait: m.wait, joined }
                }
                None => FrameResult::Missed { frame: w.frame },
            });
            false
        });
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.waiting.len()
    }
}

pub(crate) const HALF: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
pub(crate) struct Window {
    since: Option<Instant>,
    sum: [f64; 2],
    measured: u32,
}

impl Window {
    pub(crate) fn measured(&mut self, busy_ms: f64, span_ms: f64) {
        self.sum[0] += busy_ms;
        self.sum[1] += span_ms;
        self.measured += 1;
    }

    pub(crate) fn frame(&mut self, now: Instant) -> Option<Option<[f32; 2]>> {
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) < HALF {
            return None;
        }
        let n = f64::from(self.measured);
        let mean = (self.measured > 0).then(|| self.sum.map(|s| (s / n) as f32));
        *self = Window { since: Some(now), ..Window::default() };
        Some(mean)
    }
}
