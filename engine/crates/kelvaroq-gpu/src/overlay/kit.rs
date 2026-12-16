// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::too_many_arguments)]

use super::design::{Corner, Tone, dark, tokens};
use super::menu::font::{Font, Style};
use super::menu::icon::{self, Icon};
use super::panel::draw::{DrawList, Rect, Rgba};

pub(super) fn ink(t: Tone, a: f32) -> Rgba {
    Rgba::hex(t.rgb, t.alpha * a)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Surface {
    pub cut: f32,
    pub corners: Corner,
    pub tab: f32,
    pub bar: Option<Tone>,
    pub shadow: [f32; 3],
}

impl Surface {
    pub const CARD: Surface = Surface {
        cut: tokens::shape::cut::CARD,
        corners: super::design::cut::CARD,
        tab: tokens::shape::tab::WIDTH,
        bar: None,
        shadow: [tokens::shadow::dialog::BLUR / 2.0, tokens::shadow::dialog::DEPTH / 2.0, tokens::shadow::dialog::OPACITY],
    };
    pub const DIALOG: Surface = Surface {
        cut: tokens::shape::cut::DIALOG,
        corners: super::design::cut::DIALOG,
        tab: tokens::shape::tab::WIDTH,
        bar: None,
        shadow: [tokens::shadow::dialog::BLUR, tokens::shadow::dialog::DEPTH, tokens::shadow::dialog::OPACITY],
    };
    pub const TOAST: Surface = Surface {
        cut: tokens::shape::cut::TOAST,
        corners: super::design::cut::TOAST,
        tab: 0.0,
        bar: Some(dark::ACCENT),
        shadow: [tokens::shadow::toast::BLUR, tokens::shadow::toast::DEPTH, tokens::shadow::toast::OPACITY],
    };
}

pub(super) fn body(out: &mut DrawList, start: usize, r: Rect, s: f32, opacity: f32, fade: f32, look: &Surface) {
    let mut back = DrawList::new();
    back.fade = fade;
    let cut = (look.cut * s).round();
    let [blur, depth, shadow] = look.shadow;
    let dark_factor = tokens::shadow::DARK_FACTOR;
    back.shadow(Rect::new(r.x, r.y + depth * s, r.w, r.h), 0.0, blur * s * 0.5, ink(dark::SHADOW, shadow * dark_factor * opacity));
    back.cut(r, cut, look.corners, ink(dark::SURFACE, opacity));
    let edge = (tokens::shape::EDGE_WIDTH * s).max(1.0).round();
    back.cut_outline(r, cut, look.corners, edge, ink(dark::EDGE, 1.0));
    if look.tab > 0.0 {
        let h = (tokens::shape::tab::HEIGHT * s).max(2.0).round();
        let w = (look.tab * s).min(r.w * 0.4).round();
        back.cut(Rect::new(r.x, r.y, w, h), h, Corner::BOTTOM_RIGHT, ink(dark::ACCENT, 1.0));
    }
    if let Some(bar) = look.bar {
        let w = (tokens::shape::TOAST_BAR * s).max(2.0).round();
        back.rect(Rect::new(r.x, r.y, w, r.h), ink(bar, 1.0));
    }
    out.verts.splice(start..start, back.verts);
}

pub(super) fn slant(out: &mut DrawList, x: f32, mid: f32, s: f32, color: Rgba) -> f32 {
    let (w, h) = ((tokens::shape::slant::WIDTH * s).round(), (tokens::shape::slant::HEIGHT * s).max(3.0).round());
    let r = Rect::new(x.round(), (mid - h / 2.0).round(), w, h);
    out.cut(r, h, Corner::TOP_LEFT.with(Corner::BOTTOM_RIGHT), color);
    r.right()
}

pub(super) fn eyebrow(out: &mut DrawList, font: &Font, x: f32, mid: f32, text: &str, s: f32, color: Rgba, bar: Rgba) -> f32 {
    let end = slant(out, x, mid, s, bar);
    caps(out, font, end + 8.0 * s, mid, text, s, color)
}

pub(super) fn caps(out: &mut DrawList, font: &Font, x: f32, mid: f32, text: &str, s: f32, color: Rgba) -> f32 {
    let face = font.face(Style::Caps);
    let upper = text.to_uppercase();
    out.text(font, Style::Caps, x, mid + face.cap / 2.0, &upper, color, 0.6 * s)
}

pub(super) fn key_width(font: &Font, key: &str, s: f32) -> f32 {
    let face = font.face(Style::Caps);
    let size = (face.cap * 1.7).round();
    let inner: f32 = key
        .chars()
        .map(|c| if Icon::symbol(c).is_some() { size } else { face.glyph(c).map_or(0.0, |g| g.advance) })
        .sum();
    (inner + 14.0 * s).round()
}

pub(super) fn key(out: &mut DrawList, font: &Font, key: &str, x: f32, mid: f32, s: f32, color: Rgba) -> Rect {
    let face = font.face(Style::Caps);
    let h = (20.0 * s).round();
    let w = key_width(font, key, s);
    let r = Rect::new(x.round(), (mid - h / 2.0).round(), w, h);
    out.rect(r, ink(dark::FIELD, 0.85));
    out.cut_outline(r, 0.0, Corner::NONE, (s).max(1.0).round(), ink(dark::EDGE_STRONG, 1.0));
    let size = (face.cap * 1.7).round();
    let base = mid + face.cap / 2.0;
    let mut pen = r.x + 7.0 * s;
    let mut from = 0;
    for (at, c) in key.char_indices() {
        let Some(icon) = Icon::symbol(c) else { continue };
        pen = out.text(font, Style::Caps, pen, base, &key[from..at], color, 0.0);
        icon::draw(out, icon, pen, (mid - size / 2.0).round(), size, color);
        pen += size;
        from = at + c.len_utf8();
    }
    out.text(font, Style::Caps, pen, base, &key[from..], color, 0.0);
    r
}

pub(super) fn tag(out: &mut DrawList, font: &Font, word: &str, x: f32, mid: f32, s: f32, tone: Tone) -> Rect {
    let upper = word.to_uppercase();
    let w = (font.measure(Style::Caps, &upper, 0.6 * s) + 12.0 * s).round();
    let h = (18.0 * s).round();
    let r = Rect::new(x.round(), (mid - h / 2.0).round(), w, h);
    out.rect(r, ink(tone, 0.16));
    caps(out, font, r.x + 6.0 * s, mid, &upper, s, ink(tone, 1.0));
    r
}

pub(super) fn progress(out: &mut DrawList, r: Rect, from: f32, to: f32) {
    out.rect(r, ink(dark::EDGE, 1.0));
    let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    if to <= from {
        return;
    }
    let [(a, _), (b, _)] = tokens::gradient::progress::STOPS;
    let x0 = (r.x + r.w * from).round();
    let x1 = (r.x + r.w * to).round().max(x0 + 1.0);
    let (left, right) = (mix(a, b, from), mix(a, b, to));
    out.quad_colours([[x0, r.y], [x1, r.y], [x0, r.bottom()], [x1, r.bottom()]], [left, right, left, right]);
}

pub(super) fn mix(a: Tone, b: Tone, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let ch = |v: u32, k: u32| ((v >> k) & 0xff) as f32;
    let one = |k: u32| (ch(a.rgb, k) + (ch(b.rgb, k) - ch(a.rgb, k)) * t).round() as u32;
    Rgba::hex((one(16) << 16) | (one(8) << 8) | one(0), a.alpha + (b.alpha - a.alpha) * t)
}

pub(super) fn sentence_width(font: &Font, style: Style, template: &str, number: &str) -> f32 {
    let (before, after) = template.split_once("{0}").unwrap_or((template, ""));
    let gap = if template.contains("{0}") { font.measure(Style::Mono, number, 0.0) } else { 0.0 };
    font.measure(style, before, 0.0) + gap + font.measure(style, after, 0.0)
}

pub(super) fn sentence(
    out: &mut DrawList,
    font: &Font,
    style: Style,
    x: f32,
    base: f32,
    template: &str,
    number: &str,
    color: Rgba,
    number_color: Rgba,
) -> f32 {
    match template.split_once("{0}") {
        Some((before, after)) => {
            let e = out.text(font, style, x, base, before, color, 0.0);
            let e = out.text(font, Style::Mono, e, base, number, number_color, 0.0);
            out.text(font, style, e, base, after, color, 0.0)
        }
        None => out.text(font, style, x, base, template, color, 0.0),
    }
}
