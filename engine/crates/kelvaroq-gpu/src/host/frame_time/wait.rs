// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Origin {
    #[default]
    Title = 0,
    Texture,
    Small,
    Object,
    Copies,
    ReadNow,
    Other,
}

pub(crate) const ORIGINS: usize = 7;

impl Origin {
    pub(crate) const ALL: [Origin; ORIGINS] =
        [Origin::Title, Origin::Texture, Origin::Small, Origin::Object, Origin::Copies, Origin::ReadNow, Origin::Other];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Origin::Title => "title",
            Origin::Texture => "textures",
            Origin::Small => "small",
            Origin::Object => "objects",
            Origin::Copies => "copies",
            Origin::ReadNow => "reads",
            Origin::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sent {
    pub counter: i64,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Calibration {
    card: u64,
    counter: i64,
    card_hz: u64,
    counter_hz: i64,
}

impl Calibration {
    pub(crate) fn new(card: u64, counter: i64, card_hz: u64, counter_hz: i64) -> Option<Calibration> {
        (card_hz > 0 && counter_hz > 0).then_some(Calibration { card, counter, card_hz, counter_hz })
    }

    pub(crate) fn card_ticks(&self, counter: i64) -> u64 {
        let moved = (i128::from(counter) - i128::from(self.counter)) * i128::from(self.card_hz) / i128::from(self.counter_hz);
        (i128::from(self.card) + moved).clamp(0, i128::from(u64::MAX)) as u64
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Call {
    pub start: u64,
    pub end: u64,
    pub sent: Option<(u64, Origin)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wait {
    pub from_previous: bool,
    pub unsent: u64,
    pub sent: u64,
    pub unknown: u64,
    pub by: [[u64; 2]; ORIGINS],
}

impl Wait {
    pub(crate) fn columns_us(&self, card_hz: u64) -> Option<(u32, u32)> {
        if self.unknown != 0 || card_hz == 0 {
            return None;
        }
        let us = |ticks: u64| u32::try_from((u128::from(ticks) * 1_000_000 / u128::from(card_hz)).min(u128::from(u32::MAX - 1))).unwrap_or(u32::MAX - 1);
        Some((us(self.unsent), us(self.sent)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Measure {
    pub busy: u64,
    pub span: u64,
    pub end: u64,
    pub wait: Wait,
}

pub(crate) fn measure(calls: &mut [Call], idle_since: Option<u64>) -> Option<Measure> {
    calls.sort_unstable_by_key(|c| (c.start, c.end));
    let first = calls.first()?.start;
    let (mut from, mut to) = (first, first);
    let (mut busy, mut last) = (0, 0);
    let mut edge = idle_since.map_or(first, |e| e.min(first));
    let mut wait = Wait {
        from_previous: idle_since.is_some_and(|end| end <= first),
        ..Wait::default()
    };
    for call in calls.iter() {
        last = last.max(call.end);
        if call.start > to {
            busy += to - from;
            (from, to) = (call.start, call.end);
        } else {
            to = to.max(call.end);
        }
        if call.start > edge {
            let gap = call.start - edge;
            match call.sent {
                Some((at, origin)) => {
                    let unsent = at.saturating_sub(edge).min(gap);
                    wait.unsent += unsent;
                    wait.sent += gap - unsent;
                    wait.by[origin as usize][0] += unsent;
                    wait.by[origin as usize][1] += gap - unsent;
                }
                None => wait.unknown += gap,
            }
        }
        edge = edge.max(call.end);
    }
    busy += to - from;
    Some(Measure { busy, span: last - first, end: last, wait })
}

pub(crate) const PERIOD: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub(crate) struct Totals {
    since: Option<Instant>,
    frames: u32,
    unsent: f64,
    sent: f64,
    unknown: f64,
    busy: f64,
    by: [[f64; 2]; ORIGINS],
}

impl Totals {
    pub(crate) fn add(&mut self, busy: u64, w: &Wait, ms: f64) {
        self.frames += 1;
        self.unsent += w.unsent as f64 * ms;
        self.sent += w.sent as f64 * ms;
        self.unknown += w.unknown as f64 * ms;
        self.busy += busy as f64 * ms;
        for (total, by) in self.by.iter_mut().zip(&w.by) {
            total[0] += by[0] as f64 * ms;
            total[1] += by[1] as f64 * ms;
        }
    }

    pub(crate) fn line(&mut self, now: Instant) -> Option<String> {
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) < PERIOD {
            return None;
        }
        let done = std::mem::take(self);
        self.since = Some(now);
        if done.frames == 0 {
            return None;
        }
        let n = f64::from(done.frames);
        let causes = |which: usize| {
            Origin::ALL
                .iter()
                .filter(|o| done.by[**o as usize][which] / n >= 0.005)
                .map(|o| format!("{} {:.2}", o.name(), done.by[*o as usize][which] / n))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Some(format!(
            "the card's wait by cause per frame over {} frames: {:.2} ms not yet sent ({}), {:.2} ms sent and not started \
             ({}), {:.2} ms of unknown cause; {:.2} ms busy",
            done.frames,
            done.unsent / n,
            causes(0),
            done.sent / n,
            causes(1),
            done.unknown / n,
            done.busy / n,
        ))
    }
}
