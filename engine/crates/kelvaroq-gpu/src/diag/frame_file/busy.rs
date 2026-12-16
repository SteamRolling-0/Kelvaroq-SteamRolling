// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::time::Instant;

const FRAMES_MOST: usize = 32;
const LINES_MOST: usize = 4;
const LINE_WAIT_ENDS: u64 = 4;
const CARD_WAIT_ENDS: u64 = 24;

pub(crate) type CardWait = (u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Card {
    Waiting,
    Known(Option<u32>, Option<CardWait>),
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    timed: Option<u64>,
    end: u64,
    line: Option<u64>,
    cpu_us: Option<u32>,
    card: Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Figures {
    pub(crate) line: u64,
    pub(crate) gpu_us: Option<u32>,
    pub(crate) cpu_us: Option<u32>,
    pub(crate) wait: Option<CardWait>,
}

#[derive(Debug)]
pub(crate) struct Pairing {
    frames: VecDeque<Frame>,
    lines: VecDeque<u64>,
    ends: u64,
}

impl Pairing {
    pub(crate) const fn new() -> Pairing {
        Pairing {
            frames: VecDeque::new(),
            lines: VecDeque::new(),
            ends: 0,
        }
    }

    pub(crate) fn reserve(&mut self) {
        if self.frames.capacity() < FRAMES_MOST {
            self.frames.reserve_exact(FRAMES_MOST);
            self.lines.reserve_exact(LINES_MOST);
        }
    }

    pub(crate) fn line(&mut self, line: u64) {
        if let Some(frame) = self.frames.iter_mut().find(|f| f.line.is_none()) {
            frame.line = Some(line);
            return;
        }
        if self.lines.len() == LINES_MOST {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub(crate) fn ended(
        &mut self,
        timed: Option<u64>,
        cpu_us: Option<u32>,
        recording: bool,
        shown_later: bool,
    ) {
        self.ends += 1;
        let ends = self.ends;
        self.frames
            .retain(|f| f.line.is_some() || f.end + LINE_WAIT_ENDS >= ends);
        let line = self.lines.pop_back();
        self.lines.clear();
        if !recording || (line.is_none() && !shown_later) {
            return;
        }
        if self.frames.len() == FRAMES_MOST {
            self.frames.pop_front();
        }
        let card = if timed.is_some() {
            Card::Waiting
        } else {
            Card::Known(None, None)
        };
        self.frames.push_back(Frame {
            timed,
            end: ends,
            line,
            cpu_us,
            card,
        });
    }

    pub(crate) fn card(&mut self, timed: u64, gpu_us: Option<u32>, wait: Option<CardWait>) {
        if let Some(frame) = self.frames.iter_mut().find(|f| f.timed == Some(timed)) {
            frame.card = Card::Known(gpu_us, wait);
        }
    }

    pub(crate) fn take(&mut self, mut out: impl FnMut(Figures)) {
        while let Some(frame) = self.frames.front() {
            let Some(line) = frame.line else { break };
            let (gpu_us, wait) = match frame.card {
                Card::Known(us, wait) => (us, wait),
                Card::Waiting if frame.end + CARD_WAIT_ENDS < self.ends => (None, None),
                Card::Waiting => break,
            };
            out(Figures {
                line,
                gpu_us,
                cpu_us: frame.cpu_us,
                wait,
            });
            self.frames.pop_front();
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ThreadReading {
    pub(crate) thread: u32,
    pub(crate) cycles: u64,
    pub(crate) tsc: u64,
    pub(crate) at: Instant,
    pub(crate) spun: u64,
}

const SHARE_MOST: f64 = 1.02;

pub(crate) fn cpu_us(before: &ThreadReading, now: &ThreadReading) -> Option<u32> {
    if before.thread != now.thread {
        return None;
    }
    let ticks = now.tsc.checked_sub(before.tsc).filter(|&t| t > 0)?;
    let spun = now.spun.saturating_sub(before.spun);
    let cycles = now.cycles.checked_sub(before.cycles)?.saturating_sub(spun);
    let share = cycles as f64 / ticks as f64;
    if share > SHARE_MOST {
        return None;
    }
    let wall = now.at.checked_duration_since(before.at)?;
    u32::try_from((share.min(1.0) * wall.as_micros() as f64).round() as u64).ok()
}
