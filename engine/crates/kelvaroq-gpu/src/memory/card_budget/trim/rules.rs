// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Tier {
    Calm = 0,
    Steady,
    Expected,
    Critical,
    Over,
}

impl Tier {
    pub(crate) const ALL: [Tier; 5] = [
        Tier::Calm,
        Tier::Steady,
        Tier::Expected,
        Tier::Critical,
        Tier::Over,
    ];

    pub(crate) fn of(level: u8) -> Tier {
        Tier::ALL[usize::from(level).min(Tier::ALL.len() - 1)]
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tier::Calm => "calm",
            Tier::Steady => "steady",
            Tier::Expected => "expected",
            Tier::Critical => "critical",
            Tier::Over => "over the budget",
        }
    }

    pub(crate) const fn entry(self) -> u64 {
        match self {
            Tier::Calm => 0,
            Tier::Steady => 70,
            Tier::Expected => 80,
            Tier::Critical => 88,
            Tier::Over => 100,
        }
    }

    pub(crate) const fn pass(self) -> Pass {
        const MB: u64 = 1 << 20;
        match self {
            Tier::Calm => Pass {
                idle_ms: 300_000,
                idle_frames: 9_000,
                most: 4,
                most_bytes: 64 * MB,
                every: 4,
            },
            Tier::Steady => Pass {
                idle_ms: 60_000,
                idle_frames: 1_800,
                most: 8,
                most_bytes: 64 * MB,
                every: 4,
            },
            Tier::Expected => Pass {
                idle_ms: 20_000,
                idle_frames: 600,
                most: 16,
                most_bytes: 128 * MB,
                every: 2,
            },
            Tier::Critical => Pass {
                idle_ms: 5_000,
                idle_frames: 150,
                most: 32,
                most_bytes: 256 * MB,
                every: 1,
            },
            Tier::Over => Pass {
                idle_ms: 2_000,
                idle_frames: 60,
                most: 64,
                most_bytes: 512 * MB,
                every: 1,
            },
        }
    }

    pub(crate) fn pass_for(self, small_card: bool) -> Pass {
        const SMALL_CARD_BYTES_MOST: u64 = 512 << 20;
        let mut pass = self.pass();
        if small_card && self != Tier::Calm {
            pass.most = pass.most.saturating_mul(2);
            pass.most_bytes = pass.most_bytes.saturating_mul(2).min(SMALL_CARD_BYTES_MOST);
        }
        pass
    }
}

pub(crate) const GAP: u64 = 4;

pub(crate) const TICK_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pass {
    pub(crate) idle_ms: u64,
    pub(crate) idle_frames: u64,
    pub(crate) most: usize,
    pub(crate) most_bytes: u64,
    pub(crate) every: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Load {
    pub(crate) used: u64,
    pub(crate) kept: u64,
    pub(crate) budget: u64,
}

impl Load {
    pub(crate) fn demand(&self) -> u64 {
        self.used.saturating_sub(self.kept)
    }

    pub(crate) fn demand_pct(&self) -> u64 {
        self.demand().saturating_mul(100) / self.budget.max(1)
    }
}

pub(crate) fn tier(load: &Load, was: Tier) -> Tier {
    if load.budget == 0 {
        return Tier::Calm;
    }
    let ceiling = super::super::rules::ceiling(load.budget);
    if load.used >= load.budget || (was == Tier::Over && load.used > ceiling) {
        return Tier::Over;
    }
    let pct = load.demand_pct();
    let reached = [Tier::Critical, Tier::Expected, Tier::Steady]
        .into_iter()
        .find(|t| pct >= t.entry())
        .unwrap_or(Tier::Calm);
    let held = was.min(Tier::Critical);
    if reached < held && pct + GAP >= held.entry() {
        held
    } else {
        reached
    }
}

pub(crate) fn goal(load: &Load, tier: Tier) -> u64 {
    let line = |pct: u64| load.demand().saturating_sub(load.budget / 100 * pct);
    match tier {
        Tier::Calm | Tier::Steady => u64::MAX,
        Tier::Expected | Tier::Critical => line(tier.entry() - GAP),
        Tier::Over => load
            .used
            .saturating_sub(super::super::rules::ceiling(load.budget))
            .max(line(Tier::Critical.entry() - GAP)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum Kind {
    Texture = 0,
    Buffer,
    KeptHeap,
}

impl Kind {
    pub(crate) const ALL: [Kind; 3] = [Kind::Texture, Kind::Buffer, Kind::KeptHeap];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Texture => "title textures' host copies",
            Kind::Buffer => "title buffers' copies on the card",
            Kind::KeptHeap => "streamed heaps of kept mip textures alone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) kind: Kind,
    pub(crate) key: [u64; 2],
    pub(crate) used: u64,
    pub(crate) bytes: u64,
    pub(crate) held: bool,
    pub(crate) back: bool,
}

pub(crate) const PROTECT_MS: u64 = 60_000;
pub(crate) const PROTECT_FRAMES: u64 = 1_800;

pub(crate) const KEPT_FLOOR_MS: u64 = 10_000;

pub(crate) fn idle(now: u64, used: u64, ms: u64, frames: u64) -> bool {
    let tenths = (now & 0xffff_ffff).saturating_sub(used & 0xffff_ffff);
    (now >> 32).saturating_sub(used >> 32) >= frames && tenths.saturating_mul(100) >= ms
}

pub(crate) fn choose(
    offered: &[Candidate],
    now: u64,
    tier: Tier,
    stretch: u64,
    goal: u64,
) -> Vec<Candidate> {
    let pass = tier.pass_for(crate::memory::ballast::small_card());
    let over = tier == Tier::Over;
    let stretch = if over {
        1
    } else {
        stretch.clamp(1, STRETCH_MOST)
    };
    let (ms, frames) = (pass.idle_ms * stretch, pass.idle_frames * stretch);
    let mut eligible: Vec<Candidate> = offered
        .iter()
        .copied()
        .filter(|c| {
            !c.held
                && idle(now, c.used, ms, frames)
                && (over || !c.back || idle(now, c.used, PROTECT_MS, PROTECT_FRAMES))
                && (over || c.kind != Kind::KeptHeap || idle(now, c.used, KEPT_FLOOR_MS, 0))
        })
        .collect();
    eligible.sort_by(|a, b| a.used.cmp(&b.used).then(b.bytes.cmp(&a.bytes)));
    let (mut chosen, mut bytes) = (Vec::new(), 0u64);
    for c in eligible {
        if bytes >= goal || bytes >= pass.most_bytes || chosen.len() >= pass.most {
            break;
        }
        bytes += c.bytes;
        chosen.push(c);
    }
    chosen
}

pub(crate) const STRETCH_MOST: u64 = 8;
pub(crate) const SOON_MS: u64 = 30_000;
pub(crate) const WINDOW_S: usize = 10;
pub(crate) const EASE_S: u64 = 30;

pub(crate) fn stretch(was: u64, let_go: u64, back: u64, quiet_s: u64) -> u64 {
    let was = was.clamp(1, STRETCH_MOST);
    if back >= 4 && back.saturating_mul(4) >= let_go {
        (was * 2).min(STRETCH_MOST)
    } else if quiet_s >= EASE_S {
        (was / 2).max(1)
    } else {
        was
    }
}
