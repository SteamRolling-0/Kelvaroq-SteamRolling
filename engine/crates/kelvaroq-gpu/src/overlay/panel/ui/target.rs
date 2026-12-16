// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::overlay::menu::font::{Font, Style};

use super::super::draw::DrawList;
use super::super::pacing::{Summary, TARGETS};
use super::super::words::Words;
use super::c;
use super::palette::*;

const WARM_UNDER: f32 = 0.9;

pub(super) fn line(
    out: &mut DrawList,
    font: &Font,
    w: &Words,
    pacing: Option<Summary>,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> Option<f32> {
    let p = pacing?;
    let (caps, mono) = (font.face(Style::Caps), font.face(Style::Mono));
    let label = w.target.to_uppercase();
    let parts: Vec<(String, String)> = TARGETS
        .iter()
        .zip(p.held)
        .map(|(fps, share)| (format!("{fps} {}", w.fps), w.percent(share * 100.0)))
        .collect();
    let (gap, inner, between) = (16.0 * s, 4.0 * s, 14.0 * s);
    let parts_w: f32 = parts
        .iter()
        .map(|(rate, share)| {
            font.measure(Style::Small, rate, 0.0) + inner + font.measure(Style::Mono, share, 0.0)
        })
        .sum::<f32>()
        + between * (parts.len() - 1) as f32;
    if font.measure(Style::Caps, &label, 0.0) + gap + parts_w > width {
        return None;
    }
    let base = (y + caps.cap.max(mono.cap)).round();
    out.text(font, Style::Caps, x, base, &label, c(FAINT, 1.0), 0.0);
    let mut at = x + width - parts_w;
    for ((rate, share), held) in parts.iter().zip(p.held) {
        let e = out.text(font, Style::Small, at, base, rate, c(MUTED, 1.0), 0.0);
        let tone = if held < WARM_UNDER { WARM } else { INK };
        at = out.text(font, Style::Mono, e + inner, base, share, c(tone, 1.0), 0.0) + between;
    }
    Some(base + 14.0 * s)
}
