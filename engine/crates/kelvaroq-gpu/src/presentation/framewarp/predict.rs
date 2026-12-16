// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use super::camera::{Pose, clamp_turn, turn_between};
use super::input::Mark;

const CUT_ANGLE: f64 = 0.6;
const CUT_MOVE: f64 = 6.0;
const CUT_FOV: f64 = 0.12;

const MOST_GAP: Duration = Duration::from_millis(120);

const MOST_AGE: Duration = Duration::from_millis(60);

const STICK_REST: f32 = 0.12;

const WIDE_FOV: f64 = 0.95;

const SLOW: [f64; 2] = [1.0, 4.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Mouse,
    Stick,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Prediction {
    pub(crate) turn: [f64; 2],
    pub(crate) wanted: [f64; 2],
    pub(crate) source: Option<Source>,
    pub(crate) age: Duration,
    pub(crate) cut: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub(crate) reach: f64,
    pub(crate) stick_pitch: bool,
    pub(crate) stick_guard: bool,
}

#[derive(Default)]
pub(crate) struct Predictor {
    last: Option<(Pose, Instant)>,
    rate: [f64; 2],
    eased: [f64; 2],
    stick_before: Option<[f32; 2]>,
    held_back: [f64; 2],
    span: f64,
}

fn length(v: [f32; 2]) -> f32 {
    v[0].hypot(v[1])
}

impl Predictor {
    pub(crate) fn predict(
        &mut self,
        rendered: &Pose,
        frame: &Mark,
        now: &Mark,
        reset: bool,
        limits: Limits,
    ) -> Prediction {
        let age = now.at.saturating_duration_since(frame.at);
        let last = self.last.replace((*rendered, frame.at));
        let stick_before = std::mem::replace(&mut self.stick_before, frame.stick);
        let cut = reset
            || last.is_some_and(|(before, at)| {
                let t = turn_between(&before, rendered);
                let gap = frame.at.saturating_duration_since(at);
                t.angle() > CUT_ANGLE
                    || t.moved > CUT_MOVE
                    || (before.fov - rendered.fov).abs() > CUT_FOV
                    || gap > MOST_GAP
            });
        if cut {
            self.rate = [0.0; 2];
            self.eased = [0.0; 2];
            self.held_back = [0.0; 2];
            self.span = 0.0;
            return Prediction {
                age,
                cut: true,
                ..Default::default()
            };
        }
        if let Some((before, at)) = last {
            let sticks = limits.stick_guard.then_some((stick_before, frame.stick));
            self.measure(&before, at, rendered, frame.at, sticks);
        }
        let seconds = self.stick_seconds(age, limits.stick_guard);
        let zoom = (rendered.fov / WIDE_FOV).clamp(0.45, 1.0);
        let limit = limits.reach * zoom;
        if let Some(turn) = mouse_turn(frame, now) {
            self.eased = [0.0; 2];
            return Prediction {
                turn: clamp_turn(turn, limit),
                wanted: turn,
                source: Some(Source::Mouse),
                age,
                cut: false,
            };
        }
        let goal = self.stick_turn(frame, now, seconds, limits.stick_pitch);
        for (eased, goal) in self.eased.iter_mut().zip(goal) {
            let weight = if goal == 0.0 || goal * *eased < 0.0 {
                1.0
            } else {
                0.6
            };
            *eased += (goal - *eased) * weight;
        }
        let source = (goal != [0.0; 2]).then_some(Source::Stick);
        Prediction {
            turn: clamp_turn(self.eased, limit),
            wanted: goal,
            source,
            age,
            cut: false,
        }
    }

    fn measure(
        &mut self,
        before: &Pose,
        at: Instant,
        rendered: &Pose,
        now: Instant,
        sticks: Option<(Option<[f32; 2]>, Option<[f32; 2]>)>,
    ) {
        let dt = now.saturating_duration_since(at).as_secs_f64();
        if dt < 0.002 {
            return;
        }
        let t = turn_between(before, rendered);
        let raw = [t.heading / dt, t.pitch / dt];
        let speed = raw[0].hypot(raw[1]).to_degrees();
        let tau = 0.25 - (0.25 - 0.04) * ((speed - 20.0) / 100.0).clamp(0.0, 1.0);
        let alpha = 1.0 - (-dt / tau).exp();
        for (axis, raw) in raw.into_iter().enumerate() {
            let axis_of = |stick: Option<[f32; 2]>| stick.map(|s| s[axis]);
            let set = sticks
                .is_some_and(|(then, held)| self.reversal(axis, raw, axis_of(then), axis_of(held)));
            if !set {
                self.rate[axis] += (raw - self.rate[axis]) * alpha;
            }
        }
    }

    fn reversal(&mut self, axis: usize, seen: f64, then: Option<f32>, held: Option<f32>) -> bool {
        let pushed_back = matches!((then, held), (Some(a), Some(b)) if a * b < 0.0);
        let let_go = held.is_none_or(|v| v.abs() <= STICK_REST);
        let way = &mut self.held_back[axis];
        let rate = &mut self.rate[axis];
        if *way != 0.0 {
            if let_go || pushed_back {
                *way = 0.0;
            } else if seen * *way > 0.0 {
                *rate = 0.0;
                return true;
            } else {
                *way = 0.0;
                *rate = seen;
                return true;
            }
        }
        if *rate * seen < 0.0 {
            *rate = seen;
            return true;
        }
        if pushed_back {
            *way = [*rate, seen]
                .into_iter()
                .find(|&r| r != 0.0)
                .map_or(0.0, f64::signum);
            *rate = 0.0;
            return true;
        }
        false
    }

    fn stick_seconds(&mut self, age: Duration, guard: bool) -> f64 {
        let seconds = age.as_secs_f64();
        if !guard {
            return seconds;
        }
        if seconds > 0.002 && seconds < 0.1 {
            self.span = if self.span == 0.0 {
                seconds
            } else {
                self.span + (seconds - self.span) * 0.08
            };
        }
        if self.span > 0.0 { self.span } else { seconds }
    }

    fn stick_turn(&self, frame: &Mark, now: &Mark, seconds: f64, pitch: bool) -> [f64; 2] {
        let (Some(held), Some(then)) = (now.stick, frame.stick) else {
            return [0.0; 2];
        };
        if length(held) <= STICK_REST
            || length(then) <= STICK_REST
            || held[0] * then[0] + held[1] * then[1] <= 0.0
        {
            return [0.0; 2];
        }
        let ratio = f64::from(length(held) / length(then)).clamp(0.0, 1.25);
        let speed = self.rate[0].hypot(self.rate[1]).to_degrees();
        let fade = ((speed - SLOW[0]) / (SLOW[1] - SLOW[0])).clamp(0.0, 1.0);
        let seconds = seconds.min(MOST_AGE.as_secs_f64()) * ratio * fade;
        [
            self.rate[0] * seconds,
            if pitch { self.rate[1] * seconds } else { 0.0 },
        ]
    }
}

fn mouse_turn(frame: &Mark, now: &Mark) -> Option<[f64; 2]> {
    let (then, held) = (frame.mouse?, now.mouse?);
    if !then.live || !held.live {
        return None;
    }
    let later = [held.taken[0] - then.taken[0], held.taken[1] - then.taken[1]];
    if later.iter().any(|&c| c < 0) {
        return None;
    }
    let counts = [
        later[0] + i64::from(held.pending[0]),
        later[1] + i64::from(held.pending[1]),
    ];
    if counts == [0, 0] {
        return None;
    }
    Some([
        counts[0] as f64 * f64::from(held.per_count[0]),
        counts[1] as f64 * f64::from(held.per_count[1]),
    ])
}
