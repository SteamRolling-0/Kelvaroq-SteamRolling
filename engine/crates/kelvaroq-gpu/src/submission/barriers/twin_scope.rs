// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{LAYOUT_COMMON, LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS, WHOLE};

const DISCARD: u32 = 0x1;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = scoped_of(std::env::var("KELVAROQ_TWIN_SCOPED").ok().as_deref());
        if on {
            tracing::info!(
                "depth twins: a title barrier orders a depth texture's colour twin with a global \
                 barrier only where one of its layouts allows unordered access; no copy between \
                 the two at a discard, none where the list made them equal already \
                 (KELVAROQ_TWIN_SCOPED=0: as before)"
            );
        } else {
            tracing::info!(
                "depth twins: every title barrier on a depth texture with a colour twin orders \
                 the twin with a global barrier, and every copy between the two is made \
                 (KELVAROQ_TWIN_SCOPED=0)"
            );
        }
        on
    })
}

fn scoped_of(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(crate) fn touches_twin(layout: u32) -> bool {
    matches!(
        layout,
        LAYOUT_COMMON | LAYOUT_UNORDERED_ACCESS | 18 | 20 | 24 | 26
    )
}

pub(crate) fn discards(layout: [u32; 2], flags: u32) -> bool {
    flags & DISCARD != 0 || layout.contains(&LAYOUT_UNDEFINED)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Actions {
    pub(crate) global: bool,
    pub(crate) copy: Option<bool>,
}

pub(crate) fn actions(from: u32, to: u32, flags: u32, scoped: bool) -> Actions {
    let carried = !scoped || flags & DISCARD == 0;
    let elsewhere = |layout: u32| !matches!(layout, LAYOUT_UNORDERED_ACCESS | LAYOUT_UNDEFINED);
    let copy = if to == LAYOUT_UNORDERED_ACCESS && elsewhere(from) {
        carried.then_some(true)
    } else if from == LAYOUT_UNORDERED_ACCESS && elsewhere(to) {
        carried.then_some(false)
    } else {
        None
    };
    let global = !scoped || touches_twin(from) || touches_twin(to);
    Actions { global, copy }
}

pub(crate) fn decide(layout: [u32; 2], flags: u32) -> Actions {
    let scoped = on();
    let [from, to] = layout;
    let chosen = actions(from, to, flags, scoped);
    seen(if chosen.global {
        Seen::Global
    } else {
        Seen::GlobalLeft
    });
    if chosen.copy.is_none() && scoped && actions(from, to, flags, false).copy.is_some() {
        seen(Seen::LeftDiscard);
    }
    chosen
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    start: u32,
    end: u32,
}

impl Run {
    fn upto(count: u32) -> Self {
        Self {
            start: 0,
            end: count,
        }
    }

    fn single(at: u32) -> Self {
        Self {
            start: at,
            end: at + 1,
        }
    }

    fn within(start: u32, count: u32, limit: u32) -> Option<Self> {
        let end = start.checked_add(count)?;
        (count > 0 && end <= limit).then_some(Self { start, end })
    }

    fn count(self) -> u32 {
        self.end - self.start
    }

    fn holds(self, inner: Self) -> bool {
        self.start <= inner.start && inner.end <= self.end
    }

    fn grown_by(self, more: Self) -> Option<(Self, Self)> {
        let touches = more.start <= self.end && self.start <= more.end;
        match (more.start < self.start, self.end < more.end) {
            (false, true) if touches => {
                let past = Self {
                    start: self.end,
                    end: more.end,
                };
                Some((
                    Self {
                        end: more.end,
                        ..self
                    },
                    past,
                ))
            }
            (true, false) if touches => {
                let past = Self {
                    start: more.start,
                    end: self.start,
                };
                Some((
                    Self {
                        start: more.start,
                        ..self
                    },
                    past,
                ))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Proof {
    pair: (usize, usize),
    mips: Run,
    slices: Run,
}

impl Proof {
    pub(crate) fn of_copy(
        pair: (usize, usize),
        sub: [u32; 6],
        shape: [u32; 3],
        plane_pass: bool,
    ) -> Option<Self> {
        let [mip_total, slice_total, planes] = shape;
        if plane_pass || mip_total == 0 || slice_total == 0 {
            return None;
        }
        let (mips, slices) = match sub {
            WHOLE => (Run::upto(mip_total), Run::upto(slice_total)),
            _ if planes != 1 => return None,
            [index, 0, ..] => {
                let slice = index / mip_total;
                if slice >= slice_total {
                    return None;
                }
                (Run::single(index % mip_total), Run::single(slice))
            }
            [mip, mip_count, slice, slice_count, 0, 1] => (
                Run::within(mip, mip_count, mip_total)?,
                Run::within(slice, slice_count, slice_total)?,
            ),
            _ => return None,
        };
        Some(Self { pair, mips, slices })
    }

    fn covers(self, other: Self) -> bool {
        self.pair == other.pair && self.mips.holds(other.mips) && self.slices.holds(other.slices)
    }

    fn extend(self, next: Self) -> Option<(Self, [u32; 6])> {
        if self.pair != next.pair {
            return None;
        }
        let (both, past) = if self.mips == next.mips {
            let (slices, part) = self.slices.grown_by(next.slices)?;
            (
                Self { slices, ..self },
                Self {
                    slices: part,
                    ..next
                },
            )
        } else if self.slices == next.slices {
            let (mips, part) = self.mips.grown_by(next.mips)?;
            (Self { mips, ..self }, Self { mips: part, ..next })
        } else {
            return None;
        };
        let (mips, slices) = (past.mips, past.slices);
        let range = [mips.start, mips.count(), slices.start, slices.count(), 0, 1];
        Some((both, range))
    }

    pub(crate) fn is_whole(self, [mips, slices, planes]: [u32; 3]) -> bool {
        planes == 1 && self.mips == Run::upto(mips) && self.slices == Run::upto(slices)
    }
}

#[derive(Default, Debug)]
pub(crate) struct Proofs {
    held: Vec<Proof>,
}

impl Proofs {
    pub(crate) const MOST: usize = 8;

    pub(crate) fn clear(&mut self) {
        self.held.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub(crate) fn covers(&self, next: Proof) -> bool {
        self.held.iter().any(|p| p.covers(next))
    }

    pub(crate) fn extend(&self, next: Proof) -> Option<(Proof, [u32; 6])> {
        self.held.iter().find_map(|p| p.extend(next))
    }

    pub(crate) fn record(&mut self, proof: Proof) {
        match self.held.iter().position(|p| p.pair == proof.pair) {
            Some(at) => self.held[at] = proof,
            None => {
                if self.held.len() == Self::MOST {
                    self.held.remove(0);
                }
                self.held.push(proof);
            }
        }
    }

    pub(crate) fn forget(&mut self, texture: usize) {
        self.held
            .retain(|p| p.pair.0 != texture && p.pair.1 != texture);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Seen {
    Global = 0,
    GlobalLeft = 1,
    Copy = 2,
    LeftDiscard = 3,
    LeftEqual = 4,
    Strip = 5,
}

static COUNT: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub(crate) fn seen(what: Seen) {
    COUNT[what as usize].fetch_add(1, Relaxed);
}

pub(crate) fn second() {
    static SECONDS: AtomicU64 = AtomicU64::new(0);
    if SECONDS.fetch_add(1, Relaxed) % 60 != 59 {
        return;
    }
    let c: [u64; 6] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    tracing::info!(
        "depth twins (KELVAROQ_TWIN_SCOPED={}), since the start: global barriers for title \
         entries on depth textures with a twin {} recorded, {} left out (no layout with unordered \
         access); copies between a depth texture and its twin {} made, {} left out for a \
         discard, {} left out as the list made the pair equal already, {} trimmed to a strip",
        u8::from(on()),
        c[Seen::Global as usize],
        c[Seen::GlobalLeft as usize],
        c[Seen::Copy as usize],
        c[Seen::LeftDiscard as usize],
        c[Seen::LeftEqual as usize],
        c[Seen::Strip as usize],
    );
}
