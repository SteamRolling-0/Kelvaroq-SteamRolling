// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::overlay::menu::font::{Font, Style};

use super::super::draw::DrawList;
use super::super::pacing::{Summary, in_simple_view};
use super::super::words::{DASH, Words};
use super::palette::*;
use super::{c, fit_left, fps_tone};

fn value(w: &Words, pacing: Option<Summary>) -> (String, Option<f32>) {
    let low = pacing.and_then(|p| p.low1);
    (
        low.map_or_else(|| DASH.to_string(), |v| w.number(v, 1)),
        low,
    )
}

pub(super) fn line(
    out: &mut DrawList,
    font: &Font,
    w: &Words,
    pacing: Option<Summary>,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    if !in_simple_view() {
        return y;
    }
    let mono = font.face(Style::Mono);
    let base = (y + mono.cap).round();
    let end = fit_left(
        out,
        font,
        Style::Caps,
        x,
        base,
        &w.pacing[1].to_uppercase(),
        width * 0.5,
        c(FAINT, 1.0),
    );
    let (text, low) = value(w, pacing);
    let tone = c(low.map_or(INK, fps_tone), 1.0);
    let e = out.text(font, Style::Mono, end + 8.0 * s, base, &text, tone, 0.0);
    if low.is_some() {
        out.text(
            font,
            Style::Small,
            e + 3.0 * s,
            base,
            &w.fps,
            c(MUTED, 1.0),
            0.0,
        );
    }
    base + 12.0 * s
}
