// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::kit;
use super::panel::draw::{DrawList, Rect};
use super::panel::{Fonts, PAINTER, painter};

struct Drawing {
    fonts: Fonts,
    list: DrawList,
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);

pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
    alpha: f32,
    clock: f32,
) -> Option<super::Kept> {
    let mut held = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = held.get_or_insert_with(|| Drawing { fonts: Fonts::default(), list: DrawList::new() });
    let (w, h) = (size[0] as f32, size[1] as f32);
    let s = ((h / 1080.0 * 4.0).round() / 4.0).clamp(0.5, 4.0);
    let glyphs = d.fonts.at(s);
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    let (font, atlas) = glyphs?;
    let out = &mut d.list;
    out.clear();
    out.fade = alpha.clamp(0.0, 1.0);
    let bar = Rect::new((w / 2.0 - 90.0 * s).round(), (h - 64.0 * s).round(), (180.0 * s).round(), (3.0 * s).max(2.0).round());
    let x = (clock / 1.8).fract();
    let e = x * x * (3.0 - 2.0 * x);
    kit::progress(out, bar, (e * 1.3 - 0.3).max(0.0), (e * 1.3).min(1.0));
    let buffer = painter.upload(host, &out.verts)?;
    let quads = out.quads();
    painter.draw(host, list, back, format, size, &pipeline, &atlas, font.width, &[(&*buffer, quads)]);
    Some(super::Kept { _buffers: vec![atlas, buffer] })
}
