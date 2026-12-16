// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MENU: u32 = 0x1;
pub const VIEW: u32 = 0x2;
pub const GUIDE: u32 = 0x4000;
const PAIR: u32 = VIEW | MENU;

pub const GUIDE_HOLD: Duration = Duration::from_millis(500);
pub const PAIR_HOLD: Duration = Duration::from_secs(1);
pub const PAIR_WINDOW: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ways {
    pub guide: bool,
    pub pair: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fired {
    Guide,
    Pair,
}

impl Fired {
    pub fn name(self) -> &'static str {
        match self {
            Fired::Guide => "the guide button held 0.5 s",
            Fired::Pair => "View and Menu held together 1 s",
        }
    }
}

#[derive(Debug)]
pub struct Gesture {
    guide: Option<(Instant, bool)>,
    down: u32,
    since: [Option<Instant>; 2],
    line: VecDeque<(Instant, u32, bool)>,
    given: u32,
    kept: u32,
    pair: Option<(Instant, bool)>,
}

impl Default for Gesture {
    fn default() -> Self {
        Gesture::new()
    }
}

impl Gesture {
    pub const fn new() -> Gesture {
        Gesture { guide: None, down: 0, since: [None; 2], line: VecDeque::new(), given: 0, kept: 0, pair: None }
    }

    pub fn step(&mut self, now: Instant, buttons: u32, ways: Ways) -> (u32, Option<Fired>) {
        let mut fired = None;
        if ways.guide && buttons & GUIDE != 0 {
            let (at, done) = self.guide.get_or_insert((now, false));
            if !*done && now.saturating_duration_since(*at) >= GUIDE_HOLD {
                *done = true;
                fired = Some(Fired::Guide);
            }
        } else {
            self.guide = None;
        }
        let rest = buttons & !(GUIDE | PAIR);
        if !ways.pair {
            *self = Gesture { guide: self.guide, ..Gesture::new() };
            return (rest | buttons & PAIR, fired);
        }
        let down = buttons & PAIR;
        let (pressed, released) = (down & !self.down, self.down & !down);
        self.down = down;
        for (i, bit) in [VIEW, MENU].into_iter().enumerate() {
            if released & bit != 0 {
                self.since[i] = None;
                if self.kept & bit != 0 {
                    self.kept &= !bit;
                } else {
                    self.line.push_back((now, bit, false));
                }
            }
        }
        for (i, bit) in [VIEW, MENU].into_iter().enumerate() {
            if pressed & bit == 0 {
                continue;
            }
            self.since[i] = Some(now);
            let other = PAIR & !bit;
            let partner = down & other != 0
                && self.kept & other == 0
                && self.since[1 - i].is_some_and(|at| now.saturating_duration_since(at) < PAIR_WINDOW);
            if partner {
                if let Some(at) = self.line.iter().rposition(|&(_, b, is_down)| b == other && is_down) {
                    self.line.remove(at);
                }
                self.kept |= PAIR;
                self.pair = Some((now, false));
            } else {
                self.line.push_back((now, bit, true));
            }
        }
        if down != PAIR {
            self.pair = None;
        }
        if let Some((at, done)) = self.pair.as_mut()
            && !*done
            && now.saturating_duration_since(*at) >= PAIR_HOLD
        {
            *done = true;
            fired = fired.or(Some(Fired::Pair));
        }
        while let Some(&(at, bit, is_down)) = self.line.front() {
            if now.saturating_duration_since(at) < PAIR_WINDOW {
                break;
            }
            self.line.pop_front();
            if is_down {
                self.given |= bit;
            } else {
                self.given &= !bit;
            }
        }
        (rest | self.given, fired)
    }
}
