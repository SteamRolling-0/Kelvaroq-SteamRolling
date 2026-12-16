// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::super::design::dark;
use super::super::kit::{self, Surface};
use super::super::menu::font::{Font, Style};
use super::super::menu::icon::{self, Icon};
use super::super::panel::draw::{DrawList, Rect, Rgba, Vertex};
use super::super::panel::gpu::Buffer;
use super::super::panel::{Fonts, PAINTER, painter};
use super::{LOOK, Look, OUTPUT, REVISION, number, settings_lines};

const WIDTH: f32 = 440.0;

static FONT: Mutex<Option<Arc<Font>>> = Mutex::new(None);
static PREPARED: Mutex<Option<Arc<Prepared>>> = Mutex::new(None);
pub(super) static DRAWN: AtomicU32 = AtomicU32::new(0);

struct Prepared {
    revision: u64,
    size: [u32; 2],
    font: Arc<Font>,
    verts: Vec<Vertex>,
    quads: usize,
}

struct Laid {
    revision: u64,
    size: [u32; 2],
    font: Arc<Font>,
    buffer: Arc<Buffer>,
    quads: usize,
}

struct Drawing {
    fonts: Fonts,
    laid: Option<Laid>,
    out: DrawList,
    given: Option<Arc<Font>>,
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);

pub(super) type LaidFrom = Option<(u64, [u32; 2], usize)>;

fn scale_for(height: u32) -> f32 {
    ((height as f32 / 1080.0 * 4.0).round() / 4.0).clamp(0.5, 4.0)
}

pub(super) fn shows(look: &Look) -> bool {
    look.results.is_some()
}

pub(super) fn prepare(from: &mut LaidFrom, layout: &mut DrawList, look: Option<&Arc<Look>>) {
    let Some(look) = look.filter(|l| shows(l)) else {
        return;
    };
    let Some(font) = FONT.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return;
    };
    let o = OUTPUT.load(Ordering::Relaxed);
    let size = [(o >> 32) as u32, (o & 0xffff_ffff) as u32];
    let revision = REVISION.load(Ordering::Acquire);
    let now = (revision, size, Arc::as_ptr(&font) as usize);
    if size[0] == 0 || size[1] == 0 || *from == Some(now) {
        return;
    }
    layout.clear();
    card(layout, &font, look, size);
    let quads = layout.quads();
    let verts = std::mem::take(&mut layout.verts);
    let prepared = Arc::new(Prepared {
        revision,
        size,
        font,
        verts,
        quads,
    });
    let old = PREPARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(prepared);
    drop(old);
    *from = Some(now);
}

pub(in crate::overlay) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Option<Vec<Arc<Buffer>>> {
    if size[0] == 0 || size[1] == 0 {
        return None;
    }
    OUTPUT.store(
        (u64::from(size[0]) << 32) | u64::from(size[1]),
        Ordering::Relaxed,
    );
    let look = LOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|l| shows(l))?;
    let revision = REVISION.load(Ordering::Acquire);
    let mut drawing = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = drawing.get_or_insert_with(|| Drawing {
        fonts: Fonts::default(),
        laid: None,
        out: DrawList::new(),
        given: None,
    });
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    let (font, atlas) = d.fonts.at(scale_for(size[1]))?;
    if !d.given.as_ref().is_some_and(|f| Arc::ptr_eq(f, &font)) {
        *FONT.lock().unwrap_or_else(|e| e.into_inner()) = Some(font.clone());
        d.given = Some(font.clone());
    }
    let same = |l: &Laid, revision: u64| {
        l.revision == revision && l.size == size && Arc::ptr_eq(&l.font, &font)
    };
    let prepared = PREPARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|p| p.size == size && Arc::ptr_eq(&p.font, &font));
    if let Some(p) = prepared {
        if !d.laid.as_ref().is_some_and(|l| same(l, p.revision)) {
            d.laid = painter.upload(host, &p.verts).map(|buffer| Laid {
                revision: p.revision,
                size,
                font: font.clone(),
                buffer,
                quads: p.quads,
            });
        }
    } else if !d.laid.as_ref().is_some_and(|l| same(l, revision)) {
        let out = &mut d.out;
        out.clear();
        card(out, &font, &look, size);
        d.laid = painter.upload(host, &out.verts).map(|buffer| Laid {
            revision,
            size,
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
    DRAWN.fetch_add(1, Ordering::Relaxed);
    Some(vec![atlas, laid.buffer.clone()])
}

fn c(t: super::super::design::Tone, a: f32) -> Rgba {
    kit::ink(t, a)
}

fn settings_text(
    out: &mut DrawList,
    font: &Font,
    settings: &str,
    x: f32,
    top: f32,
    width: f32,
) -> f32 {
    let small = font.face(Style::Small);
    let pitch = (small.cap * 1.9).round();
    let lines = settings_lines(font, Style::Small, settings, width);
    for (k, line) in lines.iter().enumerate() {
        out.text(
            font,
            Style::Small,
            x,
            top + small.cap + pitch * k as f32,
            line,
            c(dark::FAINT, 1.0),
            0.0,
        );
    }
    top + small.cap + pitch * lines.len().saturating_sub(1) as f32
}

fn card(out: &mut DrawList, font: &Font, look: &Look, size: [u32; 2]) {
    let Some(r) = &look.results else { return };
    let s = font.scale;
    let w = (WIDTH * s).round();
    let pad = 24.0 * s;
    let inner = w - 2.0 * pad;
    let start = out.verts.len();
    out.fade = look.card;
    let (x, mut y) = (pad, pad + 6.0 * s);
    let mid = y + 6.0 * s;
    let e = kit::eyebrow(
        out,
        font,
        x,
        mid,
        &look.said.results,
        s,
        c(dark::MUTED, 1.0),
        c(dark::ACCENT, 1.0),
    );
    let pixel = font.face(Style::Pixel);
    let flown = r.zones.iter().filter(|z| z.is_some()).count();
    let e = out.text(
        font,
        Style::Pixel,
        e + 12.0 * s,
        mid + pixel.cap / 2.0,
        &format!("{flown:02}"),
        c(dark::ACCENT, 1.0),
        0.0,
    );
    out.text(
        font,
        Style::Caps,
        e + 4.0 * s,
        mid + font.face(Style::Caps).cap / 2.0,
        &format!("/ {:02}", look.zones),
        c(dark::FAINT, 1.0),
        0.0,
    );
    if !r.complete {
        let tw =
            font.measure(Style::Caps, &look.said.incomplete.to_uppercase(), 0.6 * s) + 12.0 * s;
        kit::tag(
            out,
            font,
            &look.said.incomplete,
            x + inner - tw,
            mid,
            s,
            dark::AMBER,
        );
    }
    y += 12.0 * s + 20.0 * s;
    let big = font.face(Style::Big);
    let base = (y + big.cap).round();
    let mean = r
        .headline(super::unified_metrics())
        .map_or_else(|| "\u{2013}".to_owned(), |m| number(m, 1, look.comma));
    let e = out.text(
        font,
        Style::Big,
        x - 1.0 * s,
        base,
        &mean,
        c(dark::INK, 1.0),
        0.0,
    );
    out.text(
        font,
        Style::Caps,
        e + 6.0 * s,
        base,
        &look.said.fps,
        c(dark::MUTED, 1.0),
        1.0 * s,
    );
    let small = font.face(Style::Small);
    y = base + 8.0 * s;
    let what = match r.series {
        Some(series) => {
            let runs = look.said.series.replace("{0}", &series.done.to_string());
            match series.spread {
                Some(spread) => format!("{runs} \u{b7} \u{b1} {}", number(spread, 1, look.comma)),
                None => runs,
            }
        }
        None => look.said.mean.clone(),
    };
    out.text(
        font,
        Style::Small,
        x,
        y + small.cap,
        &what,
        c(dark::MUTED, 1.0),
        0.0,
    );
    y += small.cap + 18.0 * s;
    if super::unified_metrics()
        && let Some(stats) = r.overall
    {
        let mut values = Vec::new();
        if stats.generated
            && let Some(rate) = stats.displayed
        {
            values.push(format!(
                "{} {} {}",
                number(rate, 1, look.comma),
                look.said.fps,
                look.said.shown
            ));
        }
        for (label, low) in look.said.lows.iter().zip([stats.low1, stats.low01]) {
            if let Some(rate) = low {
                values.push(format!(
                    "{label} {} {}",
                    number(rate, 1, look.comma),
                    look.said.fps
                ));
            }
        }
        if !values.is_empty() {
            y = settings_text(out, font, &values.join(" · "), x, y, inner) + 10.0 * s;
        }
    }
    let half = inner / 2.0;
    let caps = font.face(Style::Caps);
    let mono = font.face(Style::Mono);
    for (k, (label, v)) in [
        ("P95", r.overall.map(|o| o.p95)),
        ("P99", r.overall.map(|o| o.p99)),
    ]
    .into_iter()
    .enumerate()
    {
        let cx = x + half * k as f32;
        kit::caps(
            out,
            font,
            cx,
            y + caps.cap / 2.0,
            label,
            s,
            c(dark::FAINT, 1.0),
        );
        let value = v.map_or_else(|| "\u{2013}".to_owned(), |v| number(v, 1, look.comma));
        let vb = y + caps.cap + 8.0 * s + mono.cap;
        let e = out.text(font, Style::Mono, cx, vb, &value, c(dark::INK, 1.0), 0.0);
        if v.is_some() {
            out.text(
                font,
                Style::Small,
                e + 3.0 * s,
                vb,
                "ms",
                c(dark::MUTED, 1.0),
                0.0,
            );
        }
    }
    y += caps.cap + 8.0 * s + mono.cap + 18.0 * s;
    let mid = y + 8.0 * s;
    let isize = (15.0 * s).round();
    icon::draw(
        out,
        Icon::Flag,
        x.round(),
        (mid - isize / 2.0).round(),
        isize,
        c(dark::AMBER, 1.0),
    );
    let strong = font.face(Style::Strong);
    let e = out.text(
        font,
        Style::Small,
        x + isize + 8.0 * s,
        mid + small.cap / 2.0,
        &look.said.slowest,
        c(dark::MUTED, 1.0),
        0.0,
    );
    if let Some((zone, fps)) = r.slowest() {
        let name = look
            .said
            .zone
            .replace("{0}", &zone.to_string())
            .replace("{1}", &look.zones.to_string());
        let text = format!(
            "{name} \u{b7} {} {}",
            number(fps, 1, look.comma),
            look.said.fps
        );
        out.text(
            font,
            Style::Strong,
            e + 10.0 * s,
            mid + strong.cap / 2.0,
            &text,
            c(dark::INK, 1.0),
            0.0,
        );
    }
    y += 16.0 * s + 14.0 * s;
    if !look.shaders.is_empty() {
        out.text(
            font,
            Style::Small,
            x,
            y + small.cap,
            &look.shaders,
            c(dark::MUTED, 1.0),
            0.0,
        );
        y += small.cap + 14.0 * s;
    }
    out.rect(
        Rect::new(x.round(), y.round(), inner.round(), s.max(1.0).round()),
        c(dark::EDGE, 1.0),
    );
    y += 12.0 * s;
    y = settings_text(out, font, &look.settings, x, y, inner) + pad;
    let height = y.ceil();
    let ox = ((size[0] as f32 - w) / 2.0).round();
    let oy = ((size[1] as f32 - height) / 2.0 + (1.0 - look.card) * 14.0 * s).round();
    out.shift(start, ox, oy);
    kit::body(
        out,
        start,
        Rect::new(ox, oy, w, height),
        s,
        dark::GLASS.alpha,
        look.card,
        &Surface::DIALOG,
    );
    out.fade = 1.0;
}
