// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::f64::consts::PI;
use std::hint::black_box;

const LENGTHS: [usize; 3] = [128, 256, 512];
pub(super) const MAX_POINTS: usize = 256;
const GAIN_EXPONENTS: usize = 2048;
const LOWEST_EXPONENT: i32 = -1024;

pub(super) struct Spectrum {
    entry: Vec<(f64, f64)>,
    exit: Vec<(f64, f64)>,
    twiddles: Vec<[f64; 2]>,
    windows: Vec<f32>,
    gains: Vec<f32>,
}

fn rotation_at(n: usize) -> usize {
    n / 2 - LENGTHS[0] / 2
}

fn window_at(n: usize) -> usize {
    n - LENGTHS[0]
}

fn sin_cos(angle: f64) -> (f64, f64) {
    black_box(angle).sin_cos()
}

fn band_gain(exponent: i32) -> f32 {
    10.0f32.powf(black_box(exponent) as f32 / 20.0)
}

impl Spectrum {
    pub(super) fn build() -> Spectrum {
        let mut entry = Vec::new();
        let mut exit = Vec::new();
        let mut windows = Vec::new();
        for n in LENGTHS {
            let size = n as f64;
            for k in 0..n / 2 {
                entry.push(sin_cos(-PI * k as f64 / size));
                exit.push(sin_cos(-PI * (4 * k + 1) as f64 / (4 * n) as f64));
            }
            for i in 0..n {
                let phase = (i as f64 + 0.5) * PI / (2.0 * size);
                windows.push(black_box(phase).sin() as f32);
            }
        }
        let mut twiddles = Vec::with_capacity(MAX_POINTS - 1);
        let mut span = 2;
        while span <= MAX_POINTS {
            let (sin, cos) = sin_cos(-2.0 * PI / span as f64);
            let mut factor = [1.0f64, 0.0];
            for _ in 0..span / 2 {
                twiddles.push(factor);
                factor = [
                    factor[0] * cos - factor[1] * sin,
                    factor[0] * sin + factor[1] * cos,
                ];
            }
            span *= 2;
        }
        let gains = (0..GAIN_EXPONENTS as i32)
            .map(|k| band_gain(LOWEST_EXPONENT + k))
            .collect();
        Spectrum {
            entry,
            exit,
            twiddles,
            windows,
            gains,
        }
    }

    #[inline]
    pub(super) fn gain(&self, exponent: i32) -> f32 {
        let index = exponent.wrapping_sub(LOWEST_EXPONENT) as u32 as usize;
        match self.gains.get(index) {
            Some(&gain) => gain,
            None => band_gain(exponent),
        }
    }

    pub(super) fn inverse_transform(
        &self,
        input: &[f32],
        output: &mut [f32],
        scale: f32,
        points: &mut [[f64; 2]; MAX_POINTS],
    ) {
        let n = input.len();
        let half = n / 2;
        let points = &mut points[..half];
        let entry = &self.entry[rotation_at(n)..][..half];
        for (k, (point, &(sin, cos))) in points.iter_mut().zip(entry).enumerate() {
            let a = f64::from(input[2 * k]);
            let b = f64::from(input[n - 1 - 2 * k]);
            *point = [a * cos - b * sin, a * sin + b * cos];
        }
        fft(points, &self.twiddles);
        let exit = &self.exit[rotation_at(n)..][..half];
        for (k, (&[re, im], &(sin, cos))) in points.iter().zip(exit).enumerate() {
            let real = re * cos - im * sin;
            let imaginary = re * sin + im * cos;
            output[n - 1 - 2 * k] = (real as f32) * scale;
            output[2 * k] = (-(imaginary as f32)) * scale;
        }
    }

    pub(super) fn overlap(&self, block: &mut [f32]) {
        let width = block.len();
        let window = &self.windows[window_at(width)..][..width];
        let (front, back) = block.split_at_mut(width / 2);
        for (k, (early, late)) in front.iter_mut().zip(back.iter_mut().rev()).enumerate() {
            let (rise, fall) = (window[k], window[width - 1 - k]);
            let (first, second) = (*early, *late);
            *early = first * fall - second * rise;
            *late = first * rise + second * fall;
        }
    }
}

fn fft(points: &mut [[f64; 2]], twiddles: &[[f64; 2]]) {
    let count = points.len();
    let bits = count.trailing_zeros();
    for i in 0..count {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            points.swap(i, j);
        }
    }
    let mut span = 2;
    while span <= count {
        let half = span / 2;
        let factors = &twiddles[half - 1..][..half];
        for group in points.chunks_exact_mut(span) {
            let (low, high) = group.split_at_mut(half);
            for ((a, b), w) in low.iter_mut().zip(high.iter_mut()).zip(factors) {
                let u = [b[0] * w[0] - b[1] * w[1], b[0] * w[1] + b[1] * w[0]];
                *b = [a[0] - u[0], a[1] - u[1]];
                *a = [a[0] + u[0], a[1] + u[1]];
            }
        }
        span *= 2;
    }
}
