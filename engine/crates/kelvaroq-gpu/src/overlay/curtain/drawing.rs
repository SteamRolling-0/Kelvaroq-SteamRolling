use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{PENDING, PIPELINES_LEFT, preparation::View};
use crate::overlay;
use crate::overlay::design::{dark, tokens};
use crate::overlay::kit;
use crate::overlay::menu::font::{Font, Mark, Style};
use crate::overlay::panel::draw::{DrawList, Rect};
use crate::overlay::panel::gpu::Buffer;
use crate::overlay::panel::{Fonts, PAINTER, painter};

struct Drawing {
    fonts: Fonts,
    list: DrawList,
    since: Option<Instant>,
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);

pub(in crate::overlay) fn record_curtain(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Option<Vec<Arc<Buffer>>> {
    record_view(
        host,
        list,
        back,
        format,
        size,
        super::preparation::current(),
        None,
    )
}

pub(in crate::overlay) fn record_view(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
    view: View,
    caption: Option<&str>,
) -> Option<Vec<Arc<Buffer>>> {
    let alpha = f32::from(view.opacity) / 255.0;
    let mut held = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = held.get_or_insert_with(|| Drawing {
        fonts: Fonts::default(),
        list: DrawList::new(),
        since: None,
    });
    let (w, h) = (size[0] as f32, size[1] as f32);
    let scale = ((h / 1080.0 * 4.0).round() / 4.0).clamp(0.5, 4.0);
    let glyphs = d.fonts.at(scale);
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    if alpha <= 0.0 {
        d.since = None;
        return None;
    }
    let t = d
        .since
        .get_or_insert_with(Instant::now)
        .elapsed()
        .as_secs_f32();
    let out = &mut d.list;
    out.clear();
    out.fade = alpha;
    let (font, atlas) = glyphs?;
    #[cfg(feature = "menu-captures")]
    if caption.is_some() && font.script != crate::presentation::window::script() {
        return None;
    }
    let words = caption
        .map(str::to_owned)
        .unwrap_or_else(|| crate::overlay::perf::translated("world.preparing"));
    let words = if words == "world.preparing" {
        "Preparing the world\u{2026}".to_owned()
    } else {
        words
    };
    match view.percent {
        Some(percent) => badge(out, &font, &words, size, percent, bottom_right()),
        None => fullscreen(out, &font, &words, w, h, t),
    }
    if out.verts.is_empty() {
        return None;
    }
    let buffer = painter.upload(host, &out.verts)?;
    let quads = out.quads();
    painter.draw(
        host,
        list,
        back,
        format,
        size,
        &pipeline,
        &atlas,
        font.width,
        &[(&*buffer, quads)],
    );
    Some(vec![atlas, buffer])
}

fn fullscreen(out: &mut DrawList, font: &Font, words: &str, w: f32, h: f32, t: f32) {
    out.rect(Rect::new(0.0, 0.0, w, h), kit::ink(dark::BASE, 1.0));
    {
        use tokens::gradient::sky::{glows_0 as a, glows_1 as b, glows_2 as c};
        for (color, strength, centre, radius) in [
            (a::COLOR, a::ALPHA, a::CENTER, a::RADIUS),
            (b::COLOR, b::ALPHA, b::CENTER, b::RADIUS),
            (c::COLOR, c::ALPHA, c::CENTER, c::RADIUS),
        ] {
            out.glow(
                [centre[0] * w, centre[1] * h],
                [radius[0] * w, radius[1] * h],
                kit::ink(color, strength),
            );
        }
    }
    let pending = PENDING.load(Ordering::Relaxed);
    let s = font.scale;
    let cx = w / 2.0;
    let mark = *font.mark(Mark::Large);
    let top = h / 2.0 - mark.height as f32 - 18.0 * s;
    out.mark(
        font,
        Mark::Large,
        (cx - mark.advance / 2.0).round(),
        top.round(),
        kit::ink(dark::ACCENT, 1.0),
    );
    let title = h / 2.0 + 22.0 * s;
    out.text_centred(
        font,
        Style::Title,
        cx,
        title,
        words,
        kit::ink(dark::INK, 1.0),
    );
    let bar = Rect::new(
        (cx - 140.0 * s).round(),
        (title + 22.0 * s).round(),
        (280.0 * s).round(),
        (3.0 * s).max(2.0).round(),
    );
    let x = (t / 1.8).fract();
    let e = x * x * (3.0 - 2.0 * x);
    kit::progress(out, bar, (e * 1.3 - 0.3).max(0.0), (e * 1.3).min(1.0));
    if pending > PIPELINES_LEFT {
        let left = crate::overlay::perf::translated("world.preparing_left");
        let left = if left == "world.preparing_left" {
            "Preparing the world\u{2026} {0} left".to_owned()
        } else {
            left
        };
        let tail = left
            .split_once("{0}")
            .map_or_else(String::new, |(_, after)| format!("{{0}}{after}"));
        let n = pending.to_string();
        let width = kit::sentence_width(font, Style::Small, &tail, &n);
        let base = bar.bottom() + 22.0 * s;
        kit::sentence(
            out,
            font,
            Style::Small,
            cx - width / 2.0,
            base,
            &tail,
            &n,
            kit::ink(dark::MUTED, 1.0),
            kit::ink(dark::ACCENT, 1.0),
        );
    }
}

fn bottom_right() -> bool {
    if overlay::SHOWN[overlay::Place::Bench as usize].load(Ordering::Acquire) {
        overlay::BENCH_PLACE.load(Ordering::Relaxed) == 1
    } else {
        overlay::corner_shown() && overlay::CORNER.load(Ordering::Relaxed) == 1
    }
}

fn badge(out: &mut DrawList, font: &Font, words: &str, size: [u32; 2], percent: u8, bottom: bool) {
    let scale = font.scale;
    let margin = (18.0 * scale).round();
    let pad = (14.0 * scale).round();
    let height = (30.0 * scale).round();
    let right = size[0] as f32 - margin;
    let number = format!("{percent}%");
    let digits = font.measure(Style::Mono, "100%", 0.0);
    let label = font.measure(Style::Small, words, 0.0);
    let width = (label + digits + 3.0 * pad).ceil();
    if width + 2.0 * margin > size[0] as f32 || height + 2.0 * margin > size[1] as f32 {
        return;
    }
    let y = if bottom {
        size[1] as f32 - margin - height
    } else {
        margin
    };
    let rect = Rect::new(right - width, y, width, height);
    let fade = out.fade;
    let surface = kit::Surface {
        shadow: [10.0, 3.0, 0.4],
        ..kit::Surface::TOAST
    };
    kit::body(out, 0, rect, scale, 0.82, fade, &surface);
    let mid = y + height / 2.0;
    out.text(
        font,
        Style::Small,
        rect.x + pad,
        mid + font.face(Style::Small).cap / 2.0,
        words,
        kit::ink(dark::INK, 1.0),
        0.0,
    );
    out.text_right(
        font,
        Style::Mono,
        right - pad,
        mid + font.face(Style::Mono).cap / 2.0,
        &number,
        kit::ink(dark::ACCENT, 1.0),
        0.0,
    );
}
