// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;
const PNG: &[u8] = include_bytes!("../../../../../assets/launcher/mark.png");

struct Mask {
    pixels: Vec<u8>,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    stride: usize,
}
static MASK: LazyLock<Mask> = LazyLock::new(|| {
    let n = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().expect("PNG length")) as usize;
    let (w, h) = (n(&PNG[16..20]), n(&PNG[20..24]));
    assert_eq!(&PNG[24..29], &[8, 6, 0, 0, 0]);
    let mut compressed = Vec::new();
    let mut chunks = &PNG[8..];
    while chunks.len() >= 12 {
        let size = n(&chunks[..4]);
        if &chunks[4..8] == b"IDAT" {
            compressed.extend_from_slice(&chunks[8..8 + size]);
        }
        chunks = &chunks[12 + size..];
    }
    let stride = 4 * w + 1;
    let mut scan = vec![0; stride * h];
    let (rows, _) = zlib_rs::decompress_slice(&mut scan, &compressed, Default::default());
    assert_eq!(rows.len(), stride * h);
    let mut pixels = Vec::with_capacity(w * h);
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (y, row) in rows.chunks_exact(stride).enumerate() {
        assert_eq!(row[0], 0);
        for (x, p) in row[1..].chunks_exact(4).enumerate() {
            pixels.push(p[3]);
            if p[3] != 0 {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    Mask {
        pixels,
        x: left,
        y: top,
        w: right - left + 1,
        h: bottom - top + 1,
        stride: w,
    }
});

pub(super) fn raster(height: f32) -> (u32, u32, Vec<u8>) {
    let m = &*MASK;
    let h = height.max(1.).round() as u32;
    let w = ((h as f32 * m.w as f32 / m.h as f32).round() as u32).max(1);
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..4 {
                for dx in 0..4 {
                    let sx = m.x + ((x * 8 + dx * 2 + 1) as usize * m.w) / (8 * w as usize);
                    let sy = m.y + ((y * 8 + dy * 2 + 1) as usize * m.h) / (8 * h as usize);
                    sum += u32::from(m.pixels[sy * m.stride + sx]);
                }
            }
            out.push((sum / 16) as u8);
        }
    }
    (w, h, out)
}
