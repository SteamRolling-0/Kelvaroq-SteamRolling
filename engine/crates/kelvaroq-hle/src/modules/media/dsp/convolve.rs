// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const N: usize = 2048;
const B: usize = 1024;
const TRAILER: u32 = 0xFFFF_ACE1;

struct Fft {
    rev: Vec<u16>,
    cos: Vec<f32>,
    sin: [Vec<f32>; 2],
}

fn fft() -> &'static Fft {
    static FFT: std::sync::OnceLock<Fft> = std::sync::OnceLock::new();
    FFT.get_or_init(|| {
        let bits = N.trailing_zeros();
        let rev = (0..N)
            .map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16)
            .collect();
        let mut cos = vec![0f32; N - 1];
        let mut sin = [vec![0f32; N - 1], vec![0f32; N - 1]];
        let mut half = 1;
        while half < N {
            let step = N / (2 * half);
            for k in 0..half {
                let a = -2.0 * std::f64::consts::PI * (k * step) as f64 / N as f64;
                cos[half - 1 + k] = a.cos() as f32;
                sin[0][half - 1 + k] = a.sin() as f32;
                sin[1][half - 1 + k] = -(a.sin() as f32);
            }
            half *= 2;
        }
        Fft { rev, cos, sin }
    })
}

impl Fft {
    fn run(&self, re: &mut [f32; N], im: &mut [f32; N], inverse: bool) {
        for i in 0..N {
            let j = self.rev[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sin = &self.sin[usize::from(inverse)];
        let mut half = 1;
        while half < N {
            let len = 2 * half;
            let (wr, wi) = (&self.cos[half - 1..len - 1], &sin[half - 1..len - 1]);
            for (re, im) in re.chunks_exact_mut(len).zip(im.chunks_exact_mut(len)) {
                let (ar, br) = re.split_at_mut(half);
                let (ai, bi) = im.split_at_mut(half);
                for k in 0..half {
                    let (tr, ti) = (br[k] * wr[k] - bi[k] * wi[k], br[k] * wi[k] + bi[k] * wr[k]);
                    br[k] = ar[k] - tr;
                    bi[k] = ai[k] - ti;
                    ar[k] += tr;
                    ai[k] += ti;
                }
            }
            half = len;
        }
    }
}

pub(super) struct Convolver {
    h_re: Vec<f32>,
    h_im: Vec<f32>,
    parts: usize,
    x_re: Vec<f32>,
    x_im: Vec<f32>,
    head: usize,
    quiet: usize,
}

impl Convolver {
    pub(super) fn new(ir: &[f32]) -> Option<Self> {
        if ir.is_empty() || !ir.len().is_multiple_of(N) {
            return None;
        }
        let mut blocks = ir.len() / N;
        if ir[(blocks - 1) * N].to_bits() == TRAILER {
            blocks -= 1;
        }
        while blocks > 0 && ir[(blocks - 1) * N..blocks * N].iter().all(|&v| v == 0.0) {
            blocks -= 1;
        }
        let parts = blocks.max(1);
        let mut h_re = vec![0f32; parts * B];
        let mut h_im = vec![0f32; parts * B];
        for k in 0..blocks {
            let block = &ir[k * N..(k + 1) * N];
            for bin in 0..B {
                let (r, i) = (block[2 * bin], block[2 * bin + 1]);
                h_re[k * B + bin] = if r.is_finite() { r } else { 0.0 };
                h_im[k * B + bin] = if i.is_finite() { i } else { 0.0 };
            }
        }
        Some(Self {
            h_re,
            h_im,
            parts,
            x_re: vec![0f32; parts * B],
            x_im: vec![0f32; parts * B],
            head: 0,
            quiet: usize::MAX,
        })
    }

    pub(super) fn parts(&self) -> usize {
        self.parts
    }

    pub(super) fn process(&mut self, input: &[f32], output: &mut [f32], gain: f32) {
        let silent = input.iter().all(|&v| v == 0.0 || !v.is_finite());
        self.quiet = if silent { self.quiet.saturating_add(1) } else { 0 };
        self.head = (self.head + 1) % self.parts;
        let slot = self.head * B;
        if silent {
            self.x_re[slot..slot + B].fill(0.0);
            self.x_im[slot..slot + B].fill(0.0);
            if self.quiet >= self.parts {
                output.fill(0.0);
                return;
            }
        } else {
            let mut re = [0f32; N];
            let mut im = [0f32; N];
            for (r, &v) in re.iter_mut().zip(input) {
                *r = if v.is_finite() { v } else { 0.0 };
            }
            fft().run(&mut re, &mut im, false);
            self.x_re[slot..slot + B].copy_from_slice(&re[..B]);
            self.x_im[slot..slot + B].copy_from_slice(&im[..B]);
        }
        let mut yr = [0f32; N];
        let mut yi = [0f32; N];
        for k in 0..self.parts {
            let x = ((self.head + self.parts - k) % self.parts) * B;
            let h = k * B;
            let (xr, xi) = (&self.x_re[x..x + B], &self.x_im[x..x + B]);
            let (hr, hi) = (&self.h_re[h..h + B], &self.h_im[h..h + B]);
            let (ar, ai) = (&mut yr[..B], &mut yi[..B]);
            for bin in 0..B {
                ar[bin] += xr[bin] * hr[bin] - xi[bin] * hi[bin];
                ai[bin] += xr[bin] * hi[bin] + xi[bin] * hr[bin];
            }
        }
        for bin in 1..B {
            yr[N - bin] = yr[bin];
            yi[N - bin] = -yi[bin];
        }
        yi[0] = 0.0;
        fft().run(&mut yr, &mut yi, true);
        let scale = gain / N as f32;
        let n = output.len().min(B);
        for (o, &y) in output[..n].iter_mut().zip(&yr[B..B + n]) {
            *o = y * scale;
        }
    }
}
