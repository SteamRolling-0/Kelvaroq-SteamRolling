// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Rgba8,
    Bgra8,
    Rgb10a2,
    Rgba16f,
}

impl Layout {
    pub fn bytes(self) -> usize {
        if self == Layout::Rgba16f { 8 } else { 4 }
    }
}

pub fn rgb(layout: Layout, width: u32, height: u32, pitch: usize, rows: &[u8]) -> Option<Rgb> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pitch < w * layout.bytes() || rows.len() < pitch * (h - 1) + w * layout.bytes() {
        return None;
    }
    let mut data = vec![0u8; w * h * 3];
    let half = (layout == Layout::Rgba16f).then(half_curve);
    for y in 0..h {
        let row = &rows[y * pitch..y * pitch + w * layout.bytes()];
        let out = &mut data[y * w * 3..(y + 1) * w * 3];
        match layout {
            Layout::Rgba8 => {
                for (p, o) in row.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o.copy_from_slice(&p[..3]);
                }
            }
            Layout::Bgra8 => {
                for (p, o) in row.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o[0] = p[2];
                    o[1] = p[1];
                    o[2] = p[0];
                }
            }
            Layout::Rgb10a2 => {
                for (p, o) in row.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                    for (c, o) in o.iter_mut().enumerate() {
                        *o = (((v >> (10 * c)) & 0x3ff) * 255 + 511).div_euclid(1023) as u8;
                    }
                }
            }
            Layout::Rgba16f => {
                let curve = half.as_deref().unwrap_or(&[]);
                for (p, o) in row.chunks_exact(8).zip(out.chunks_exact_mut(3)) {
                    for (c, o) in o.iter_mut().enumerate() {
                        *o = curve.get(usize::from(u16::from_le_bytes([p[2 * c], p[2 * c + 1]]))).copied().unwrap_or(0);
                    }
                }
            }
        }
    }
    Some(Rgb { width, height, data })
}

fn half_curve() -> Vec<u8> {
    (0..=u16::MAX)
        .map(|bits| {
            let v = half(bits);
            let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
            let e = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            (e * 255.0 + 0.5) as u8
        })
        .collect()
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((bits >> 10) & 0x1f);
    let frac = f32::from(bits & 0x3ff);
    sign * match exp {
        0 => frac * 2f32.powi(-24),
        31 => {
            if frac == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    }
}

pub fn scaled(picture: &Rgb, widest: u32) -> Rgb {
    if picture.width <= widest || widest == 0 {
        return picture.clone();
    }
    let (w, h) = (picture.width as usize, picture.height as usize);
    let ow = widest as usize;
    let oh = ((u64::from(picture.height) * u64::from(widest) + u64::from(picture.width) / 2) / u64::from(picture.width)).max(1) as usize;
    let across = spans(w, ow);
    let down = spans(h, oh);
    let mut data = vec![0u8; ow * oh * 3];
    let mut across_row = vec![0f32; ow * 3];
    let mut sums = vec![0f32; oh * 3 * ow];
    let mut weights_down = vec![Vec::new(); h];
    for (y, span) in down.iter().enumerate() {
        for &(r, wt) in span {
            weights_down[r].push((y, wt));
        }
    }
    for r in 0..h {
        if weights_down[r].is_empty() {
            continue;
        }
        let src = &picture.data[r * w * 3..(r + 1) * w * 3];
        for (x, span) in across.iter().enumerate() {
            let (mut a, mut b, mut c) = (0f32, 0f32, 0f32);
            for &(s, wt) in span {
                a += wt * f32::from(src[s * 3]);
                b += wt * f32::from(src[s * 3 + 1]);
                c += wt * f32::from(src[s * 3 + 2]);
            }
            across_row[x * 3] = a;
            across_row[x * 3 + 1] = b;
            across_row[x * 3 + 2] = c;
        }
        for &(y, wt) in &weights_down[r] {
            let sum = &mut sums[y * ow * 3..(y + 1) * ow * 3];
            for (s, v) in sum.iter_mut().zip(&across_row) {
                *s += wt * v;
            }
        }
    }
    for (o, s) in data.iter_mut().zip(&sums) {
        *o = (s + 0.5).clamp(0.0, 255.0) as u8;
    }
    Rgb { width: ow as u32, height: oh as u32, data }
}

fn spans(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (lo, hi) = (i as f64 * step, ((i + 1) as f64 * step).min(from as f64));
            let first = lo.floor() as usize;
            let last = (hi.ceil() as usize).clamp(first + 1, from);
            (first..last)
                .map(|s| (s, ((hi.min(s as f64 + 1.0) - lo.max(s as f64)).max(0.0) / (hi - lo)) as f32))
                .filter(|&(_, wt)| wt > 0.0)
                .collect()
        })
        .collect()
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57,
    50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37,
    56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_SYMBOLS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_SYMBOLS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1,
    0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56,
    0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85,
    0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa,
    0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6,
    0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9,
    0xfa,
];
const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_SYMBOLS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42,
    0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19,
    0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55,
    0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83,
    0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8,
    0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4,
    0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9,
    0xfa,
];

fn table(base: &[u16; 64], quality: u8) -> [u16; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    base.map(|b| ((u32::from(b) * scale + 50) / 100).clamp(1, 255) as u16)
}

struct Codes {
    code: [u16; 256],
    size: [u8; 256],
}

fn codes(bits: &[u8; 16], symbols: &[u8]) -> Codes {
    let mut out = Codes { code: [0; 256], size: [0; 256] };
    let (mut code, mut k) = (0u16, 0usize);
    for (length, &count) in bits.iter().enumerate() {
        for _ in 0..count {
            out.code[usize::from(symbols[k])] = code;
            out.size[usize::from(symbols[k])] = length as u8 + 1;
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    out
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u16, size: u8) {
        if size == 0 {
            return;
        }
        self.acc = (self.acc << size) | (u32::from(value) & ((1u32 << size) - 1));
        self.count += u32::from(size);
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.acc >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
        self.acc &= (1u32 << self.count) - 1;
    }

    fn finish(&mut self) {
        if self.count > 0 {
            let pad = 8 - self.count as u8;
            self.put((1u16 << pad) - 1, pad);
        }
    }
}

fn cosines() -> [[f32; 8]; 8] {
    let mut c = [[0f32; 8]; 8];
    for (u, row) in c.iter_mut().enumerate() {
        let cu = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
        for (x, v) in row.iter_mut().enumerate() {
            *v = (cu / 2.0 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()) as f32;
        }
    }
    c
}

fn transform(block: &[f32; 64], cos: &[[f32; 8]; 8], divide: &[f32; 64]) -> [i32; 64] {
    let mut rows = [0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0f32;
            for x in 0..8 {
                s += cos[u][x] * block[y * 8 + x];
            }
            rows[y * 8 + u] = s;
        }
    }
    let mut natural = [0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut s = 0f32;
            for y in 0..8 {
                s += cos[v][y] * rows[y * 8 + u];
            }
            natural[v * 8 + u] = s;
        }
    }
    let mut out = [0i32; 64];
    for (k, &n) in ZIGZAG.iter().enumerate() {
        out[k] = (natural[n] * divide[n]).round() as i32;
    }
    out
}

fn category(v: i32) -> (u8, u16) {
    let size = (32 - v.unsigned_abs().leading_zeros()) as u8;
    let bits = if v < 0 { (v - 1) as u16 } else { v as u16 };
    (size, bits)
}

fn block(bits: &mut Bits, coefficients: &[i32; 64], last_dc: &mut i32, dc: &Codes, ac: &Codes) {
    let (size, value) = category(coefficients[0] - *last_dc);
    *last_dc = coefficients[0];
    bits.put(dc.code[usize::from(size)], dc.size[usize::from(size)]);
    bits.put(value, size);
    let mut run = 0usize;
    for &c in &coefficients[1..] {
        if c == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            bits.put(ac.code[0xf0], ac.size[0xf0]);
            run -= 16;
        }
        let (size, value) = category(c);
        let symbol = (run << 4) | usize::from(size);
        bits.put(ac.code[symbol], ac.size[symbol]);
        bits.put(value, size);
        run = 0;
    }
    if run > 0 {
        bits.put(ac.code[0], ac.size[0]);
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend_from_slice(&[0xff, marker]);
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(body);
}

pub fn encode(picture: &Rgb, quality: u8) -> Vec<u8> {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 || w > 65535 || h > 65535 || picture.data.len() < w * h * 3 {
        return Vec::new();
    }
    let (luma, chroma) = (table(&LUMA, quality), table(&CHROMA, quality));
    let mut out = Vec::with_capacity(w * h / 4 + 1024);
    out.extend_from_slice(&[0xff, 0xd8]);
    segment(&mut out, 0xe0, &[b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    let mut dqt = Vec::with_capacity(130);
    for (id, t) in [(0u8, &luma), (1, &chroma)] {
        dqt.push(id);
        dqt.extend(ZIGZAG.iter().map(|&n| t[n] as u8));
    }
    segment(&mut out, 0xdb, &dqt);
    let [hh, hl] = (h as u16).to_be_bytes();
    let [wh, wl] = (w as u16).to_be_bytes();
    segment(&mut out, 0xc0, &[8, hh, hl, wh, wl, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    let mut dht = Vec::with_capacity(420);
    for (class, bits, symbols) in [
        (0x00u8, &DC_LUMA_BITS, &DC_SYMBOLS[..]),
        (0x10, &AC_LUMA_BITS, &AC_LUMA_SYMBOLS[..]),
        (0x01, &DC_CHROMA_BITS, &DC_SYMBOLS[..]),
        (0x11, &AC_CHROMA_BITS, &AC_CHROMA_SYMBOLS[..]),
    ] {
        dht.push(class);
        dht.extend_from_slice(bits);
        dht.extend_from_slice(symbols);
    }
    segment(&mut out, 0xc4, &dht);
    segment(&mut out, 0xda, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let cos = cosines();
    let divide = |t: &[u16; 64]| t.map(|q| 1.0 / f32::from(q));
    let (luma_div, chroma_div) = (divide(&luma), divide(&chroma));
    let (dc_l, ac_l) = (codes(&DC_LUMA_BITS, &DC_SYMBOLS), codes(&AC_LUMA_BITS, &AC_LUMA_SYMBOLS));
    let (dc_c, ac_c) = (codes(&DC_CHROMA_BITS, &DC_SYMBOLS), codes(&AC_CHROMA_BITS, &AC_CHROMA_SYMBOLS));
    let mut bits = Bits { out, acc: 0, count: 0 };
    let (mut last_y, mut last_cb, mut last_cr) = (0i32, 0i32, 0i32);
    let pixel = |x: usize, y: usize| {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 3;
        let (r, g, b) = (f32::from(picture.data[i]), f32::from(picture.data[i + 1]), f32::from(picture.data[i + 2]));
        (
            0.299 * r + 0.587 * g + 0.114 * b - 128.0,
            -0.168_736 * r - 0.331_264 * g + 0.5 * b,
            0.5 * r - 0.418_688 * g - 0.081_312 * b,
        )
    };
    let mut ys = [[0f32; 64]; 4];
    let (mut cb, mut cr) = ([0f32; 64], [0f32; 64]);
    for my in (0..h).step_by(16) {
        for mx in (0..w).step_by(16) {
            cb.fill(0.0);
            cr.fill(0.0);
            for dy in 0..16 {
                for dx in 0..16 {
                    let (y, u, v) = pixel(mx + dx, my + dy);
                    ys[(dy / 8) * 2 + dx / 8][(dy % 8) * 8 + dx % 8] = y;
                    let c = (dy / 2) * 8 + dx / 2;
                    cb[c] += u * 0.25;
                    cr[c] += v * 0.25;
                }
            }
            for y in &ys {
                block(&mut bits, &transform(y, &cos, &luma_div), &mut last_y, &dc_l, &ac_l);
            }
            block(&mut bits, &transform(&cb, &cos, &chroma_div), &mut last_cb, &dc_c, &ac_c);
            block(&mut bits, &transform(&cr, &cos, &chroma_div), &mut last_cr, &dc_c, &ac_c);
        }
    }
    bits.finish();
    let mut out = bits.out;
    out.extend_from_slice(&[0xff, 0xd9]);
    out
}
