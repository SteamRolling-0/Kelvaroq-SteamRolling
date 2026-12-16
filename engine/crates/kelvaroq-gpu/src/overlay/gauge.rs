// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::design::dark;
use super::kit::{self, Surface};
use super::menu::font::{Font, Style};
use super::panel::draw::{DrawList, Rect};
use super::panel::gpu::Buffer;
use super::panel::{Fonts, PAINTER, painter};

static LEVEL: AtomicU32 = AtomicU32::new(CLOSED);
const CLOSED: u32 = u32::MAX;
const OPACITY: f32 = 0.86;
const MARGIN: f32 = 64.0;
const WIDTH: f32 = 260.0;
const HEIGHT: f32 = 44.0;
const WORDS: &str = "Pressure";

pub fn set(level: Option<f32>) {
    let value = level.map_or(CLOSED, |l| (l.clamp(0.0, 1.0) * 1000.0).round() as u32);
    if LEVEL.swap(value, Ordering::Relaxed) != value {
        super::set_shown(super::Place::Gauge, value != CLOSED);
    }
}

fn words() -> String {
    let words = super::perf::translated("native.pressure.gauge");
    if words == "native.pressure.gauge" {
        WORDS.to_owned()
    } else {
        words
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    size: [u32; 2],
    scale: u32,
    text: String,
    level: u32,
}

struct Laid {
    key: Key,
    font: Arc<Font>,
    buffer: Arc<Buffer>,
    quads: usize,
}

struct Drawing {
    fonts: Fonts,
    laid: Option<Laid>,
    out: DrawList,
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);

fn scale_for(height: u32) -> f32 {
    ((height as f32 / 1080.0 * 4.0).round() / 4.0).clamp(0.5, 4.0)
}

pub(super) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Option<Vec<Arc<Buffer>>> {
    let level = LEVEL.load(Ordering::Relaxed);
    if level == CLOSED || size[0] == 0 || size[1] == 0 {
        return None;
    }
    let mut drawing = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = drawing.get_or_insert_with(|| Drawing {
        fonts: Fonts::default(),
        laid: None,
        out: DrawList::new(),
    });
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    let (font, atlas) = d.fonts.at(scale_for(size[1]))?;
    let key = Key {
        size,
        scale: font.scale.to_bits(),
        text: words(),
        level,
    };
    let fresh = d
        .laid
        .as_ref()
        .is_some_and(|l| l.key == key && Arc::ptr_eq(&l.font, &font));
    if !fresh {
        let out = &mut d.out;
        out.clear();
        lay_out(out, &font, &key.text, level, size);
        d.laid = painter.upload(host, &out.verts).map(|buffer| Laid {
            key,
            font: font.clone(),
            buffer,
            quads: out.quads(),
        });
    }
    let laid = d.laid.as_ref()?;
    painter.draw(
        host,
        list,
        back,
        format,
        size,
        &pipeline,
        &atlas,
        font.width,
        &[(&*laid.buffer, laid.quads)],
    );
    Some(vec![atlas, laid.buffer.clone()])
}

fn lay_out(out: &mut DrawList, font: &Font, text: &str, level: u32, size: [u32; 2]) {
    let s = font.scale;
    let small = font.face(Style::Small);
    let (w, h) = ((WIDTH * s).round(), (HEIGHT * s).round());
    let bar = (super::design::tokens::shape::TOAST_BAR * s)
        .max(2.0)
        .round();
    let pad = 12.0 * s;
    let x = ((size[0] as f32 - w) / 2.0).round();
    let y = (size[1] as f32 - MARGIN * s - h).round();
    let start = out.verts.len();
    let percent = format!("{} %", (level + 5) / 10);
    let base = y + pad + small.cap;
    out.text(
        font,
        Style::Small,
        x + bar + pad,
        base,
        text,
        kit::ink(dark::INK, 0.95),
        0.0,
    );
    out.text_right(
        font,
        Style::Mono,
        x + w - pad,
        base,
        &percent,
        kit::ink(dark::INK, 1.0),
        0.0,
    );
    let track = Rect::new(
        x + bar + pad,
        (y + h - pad - 4.0 * s).round(),
        w - bar - 2.0 * pad,
        (4.0 * s).round().max(2.0),
    );
    kit::progress(out, track, 0.0, level as f32 / 1000.0);
    let look = Surface {
        bar: Some(dark::ACCENT_LINE),
        shadow: [12.0, 4.0, 0.4],
        ..Surface::TOAST
    };
    kit::body(out, start, Rect::new(x, y, w, h), s, OPACITY, 1.0, &look);
}
