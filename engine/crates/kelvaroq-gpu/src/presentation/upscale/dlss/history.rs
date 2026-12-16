// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

use super::{FFX_AUTO_EXPOSURE, FFX_DEPTH_INVERTED, FFX_HDR, Kind, succeeded};
use crate::presentation::framegen::dlssfg::{Camera, Dispatched};
use crate::presentation::upscale::rr;

fn enabled(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off")
    )
}

pub(super) fn requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = enabled(
            std::env::var("KELVAROQ_DLSS_CONTINUOUS_HISTORY")
                .ok()
                .as_deref(),
        );
        tracing::info!(
            on,
            "DLSS: continuous history on by default (KELVAROQ_DLSS_CONTINUOUS_HISTORY=0 turns it off)"
        );
        on
    })
}

pub(super) struct History(Option<Mutex<Option<Sample>>>);

pub(super) fn eligible(
    flags: u32,
    reset: u8,
    pre_exposure: f32,
    optional: [bool; 3],
    generating: bool,
) -> bool {
    reset == 1 && standard_dispatch(flags, pre_exposure, optional, generating)
}

pub(super) fn standard_dispatch(
    flags: u32,
    pre_exposure: f32,
    optional: [bool; 3],
    generating: bool,
) -> bool {
    flags == 0 && pre_exposure == 1.0 && !optional.contains(&true) && !generating
}

const WARMUP: u64 = 3;

impl History {
    pub(super) fn new(kind: Kind, flags: u32, negated: bool) -> Self {
        Self::for_feature(requested(), kind, flags, negated)
    }

    fn for_feature(on: bool, kind: Kind, flags: u32, negated: bool) -> Self {
        let active = on
            && kind == Kind::Super
            && flags == (FFX_HDR | FFX_DEPTH_INVERTED | FFX_AUTO_EXPOSURE)
            && !negated;
        tracing::info!(active, "DLSS: continuous history for repeated resets");
        Self(active.then(|| Mutex::new(None)))
    }

    pub(super) fn evaluate(
        &self,
        reset: bool,
        swapped: bool,
        sample: impl FnOnce() -> Option<Sample>,
        evaluate: impl FnOnce(bool) -> u32,
    ) -> u32 {
        let Some(slot) = &self.0 else {
            return evaluate(reset || swapped);
        };
        let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = if reset && !swapped { sample() } else { None };
        if let Some(now) = &mut next {
            now.extend(last.as_ref());
        }
        let keep = next.as_ref().is_some_and(|s| s.run > WARMUP);
        let result = evaluate((reset || swapped) && !keep);
        if !succeeded(result) {
            next = None;
        }
        if let Some(before) = &*last
            && before.run > WARMUP
            && next.as_ref().is_none_or(|s| s.run == 1)
        {
            tracing::info!(
                frame = before.frame,
                kept = before.run - WARMUP,
                "DLSS: last frame accumulated through repeated resets"
            );
        }
        *last = next;
        result
    }
}

#[derive(Clone)]
pub(super) struct Sample {
    frame: u64,
    resources: [usize; 4],
    render: [u32; 2],
    phases: u32,
    phase: u32,
    pub(super) jitter: [f32; 2],
    camera: Camera,
    projection: rr::Matrices,
    run: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Reprojection {
    pub jitter: [f32; 2],
    pub depth: [f32; 2],
    pub rows: [[f32; 4]; 3],
}

pub(super) enum MotionStep {
    Wait,
    Seed,
    Project(Reprojection),
}

pub(super) fn phase_of(d: &Dispatched) -> Option<(u32, u32)> {
    if d.render.contains(&0) {
        return None;
    }
    let phases = if d.render == d.upscale {
        8
    } else if d.render.map(|v| u64::from(v) * 3) == d.upscale.map(|v| u64::from(v) * 2) {
        18
    } else {
        return None;
    };
    let phase = (0..phases).find(|&i| {
        let at = |step: f32| 0.5 - step.mul_add(i as f32, 0.5).fract();
        d.jitter
            == [
                at(f32::from_bits(0x3f41_3fa9)),
                at(f32::from_bits(0x3f11_e10d)),
            ]
    })?;
    Some((phase, phases))
}

impl Sample {
    pub(super) fn new(
        frame: u64,
        resources: [usize; 4],
        d: &Dispatched,
        frame_ms: f32,
        camera: Camera,
    ) -> Option<Self> {
        if frame == 0
            || !(frame_ms > 0.0 && frame_ms <= 100.0)
            || !d.depth_inverted
            || d.vectors_at_output
            || d.vectors_jittered
            || d.vectors_scale != [1.0; 2]
            || d.render.contains(&0)
            || !camera.near.is_finite()
            || !camera.far.is_finite()
            || !d.planes.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let projection = rr::matrices(&camera, d.planes, d.fov, d.depth_inverted)?;
        let (phase, phases) = phase_of(d)?;
        Some(Self {
            frame,
            resources,
            render: d.render,
            phases,
            phase,
            jitter: d.jitter,
            camera,
            projection,
            run: 1,
        })
    }

    fn follows(&self, before: &Self) -> bool {
        self.continuous(before, true)
    }

    fn extend(&mut self, previous: Option<&Self>) {
        self.run = match previous {
            Some(before) if self.follows(before) => before.run.saturating_add(1),
            _ => 1,
        };
    }

    pub(super) fn motion_step(&mut self, previous: Option<&Self>) -> MotionStep {
        self.extend(previous);
        let Some(before) = previous.filter(|_| self.run >= WARMUP) else {
            return MotionStep::Wait;
        };
        if self.run == WARMUP {
            return MotionStep::Seed;
        }
        let p = &self.projection;
        let clip = p.view_to_clip;
        let offset = std::array::from_fn(|i| self.camera.matrix[3][i] - before.camera.matrix[3][i]);
        let row = |axis: usize, scale: f32| {
            let a = before.camera.matrix[axis];
            [p.right, p.up, p.forward, offset]
                .map(|v| scale * (a[0] * v[0] + a[1] * v[1] + a[2] * v[2]))
        };
        MotionStep::Project(Reprojection {
            jitter: self.jitter,
            depth: [clip[2][2], clip[3][2]],
            rows: [row(0, clip[0][0]), row(1, clip[1][1]), row(2, -1.0)],
        })
    }

    pub(super) fn adjacent(&self, before: &Self) -> bool {
        self.continuous(before, false)
    }

    fn continuous(&self, before: &Self, moving: bool) -> bool {
        let (a, b) = (&self.camera, &before.camera);
        if before.frame.checked_add(1) != Some(self.frame)
            || self.resources != before.resources
            || self.render != before.render
            || self.phases != before.phases
            || self.phase != (before.phase + 1) % self.phases
            || [a.near, a.far, a.fov_degrees, a.aspect] != [b.near, b.far, b.fov_degrees, b.aspect]
        {
            return false;
        }
        let distance_squared = |i: usize| {
            (0..3)
                .map(|j| (a.matrix[i][j] - b.matrix[i][j]).powi(2))
                .sum::<f32>()
        };
        let translation = distance_squared(3);
        let rotation = (0..3).map(distance_squared).sum::<f32>() * 0.5;
        let chord = 2.0 * 2.5_f32.to_radians().sin();
        (!moving || translation > 0.0 || rotation > 0.0)
            && translation <= 9.0
            && rotation <= chord * chord
    }
}
