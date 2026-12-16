// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::f32::consts::TAU;

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 4;
pub const LEFT: usize = 2;
pub const RIGHT: usize = 3;

struct Pitch {
    lowest: f32,
    highest: f32,
}

const HEAVY: Pitch = Pitch {
    lowest: 30.0,
    highest: 55.0,
};
const LIGHT: Pitch = Pitch {
    lowest: 75.0,
    highest: 130.0,
};

pub const OWN: f32 = 0.75;

pub const PEAK: f32 = 0.9;

pub const RAMP: u32 = 384;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wave {
    phase: [f32; 2],
    size: [f32; 2],
}

impl Wave {
    pub fn fill(&mut self, levels: [f32; 2], out: &mut [f32]) {
        let target = levels.map(|level| {
            if level.is_nan() {
                0.0
            } else {
                level.clamp(0.0, 1.0)
            }
        });
        let step = 1.0 / RAMP as f32;
        for frame in out.chunks_exact_mut(CHANNELS) {
            let mut tone = [0.0f32; 2];
            for (m, pitch) in [HEAVY, LIGHT].iter().enumerate() {
                let size = &mut self.size[m];
                *size = if target[m] > *size {
                    (*size + step).min(target[m])
                } else {
                    (*size - step).max(target[m])
                };
                if *size == 0.0 {
                    self.phase[m] = 0.0;
                    continue;
                }
                tone[m] = *size * (TAU * self.phase[m]).sin();
                let hz = pitch.lowest + (pitch.highest - pitch.lowest) * *size;
                self.phase[m] = (self.phase[m] + hz / RATE as f32).fract();
            }
            frame.fill(0.0);
            frame[LEFT] = PEAK * (OWN * tone[0] + (1.0 - OWN) * tone[1]);
            frame[RIGHT] = PEAK * (OWN * tone[1] + (1.0 - OWN) * tone[0]);
        }
    }
}
