// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::overlay::bench::{self, Look};
use crate::overlay::menu::font::Style;

use super::super::super::draw::DrawList;
use super::super::super::words::DASH;
use super::super::palette::*;
use super::super::{
    Block, Inputs, VRAM_LABEL, c, compiling, displayed, fit_left, rate, rates_of, target, used,
    warning,
};

pub(super) fn rates(
    out: &mut DrawList,
    i: &Inputs,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
    held: bool,
) -> f32 {
    let (font, w) = (i.font, &*i.sample.words);
    let right = x + width;
    let base = rate(out, font, w, i, x, y, right, s);
    let mut y = base + 12.0 * s;
    if rates_of(i).generation.is_some()
        || (super::super::unified_metrics() && i.sample.fg_suspended.is_some())
    {
        y = displayed(out, font, w, i, x, y, right, s);
    }
    y = compiling(out, font, w, i, x, y, width, s);
    y = warning(out, font, w, i, x, y, width, s);
    if super::super::unified_metrics() || crate::overlay::limiter::gpu_first() {
        y = super::super::limiter::line(out, font, w, i.sample.limit, x, y, width, s);
    }
    let (caps, mono) = (font.face(Style::Caps), font.face(Style::Mono));
    let p = i.sample.pacing;
    let values = [
        p.map(|p| p.average_fps),
        p.and_then(|p| p.low1),
        p.and_then(|p| p.low01),
    ];
    let column = width / 3.0;
    let value_base = y + caps.cap + 7.0 * s + mono.cap;
    for (k, value) in values.into_iter().enumerate() {
        let cx = x + column * k as f32;
        let room = column - 8.0 * s;
        fit_left(
            out,
            font,
            Style::Caps,
            cx,
            y + caps.cap,
            &w.pacing[k].to_uppercase(),
            room,
            c(FAINT, 1.0),
        );
        let (text, tone) = match value {
            Some(v) => (
                w.number(v, 1),
                if v < 20.0 {
                    HOT
                } else if v < 27.0 {
                    WARM
                } else {
                    INK
                },
            ),
            None => (DASH.to_string(), INK),
        };
        let e = fit_left(
            out,
            font,
            Style::Mono,
            cx,
            value_base,
            &text,
            room * 0.6,
            c(tone, 1.0),
        );
        if value.is_some() && e + 3.0 * s + font.measure(Style::Small, &w.fps, 0.0) <= cx + room {
            out.text(
                font,
                Style::Small,
                e + 3.0 * s,
                value_base,
                &w.fps,
                c(MUTED, 1.0),
                0.0,
            );
        }
    }
    let next = value_base + mono.descent;
    if held && let Some(after) = target::line(out, font, w, p, x, next + 8.0 * s, width, s) {
        return after - 14.0 * s + mono.descent;
    }
    next
}

pub(super) fn summary(out: &mut DrawList, i: &Inputs, x: f32, y: f32, width: f32, s: f32) -> f32 {
    let (font, w, st) = (i.font, &*i.sample.words, i.sample);
    let (caps, mono) = (font.face(Style::Caps), font.face(Style::Mono));
    let base = y + 10.0 * s + mono.cap / 2.0;
    let busy = super::super::metrics::gpu_load(i);
    let parts = [
        (
            "CPU",
            st.cpu_total
                .map_or_else(|| DASH.to_string(), |v| w.percent(v)),
        ),
        (
            "GPU",
            busy.map_or_else(|| DASH.to_string(), |v| w.percent(v)),
        ),
    ];
    let ratio = (!*VRAM_LABEL).then(|| (w.vram.as_str(), used(w, st.vram)));
    let mut at = x;
    for (label, value) in parts.into_iter().chain(ratio) {
        let e = out.text(
            font,
            Style::Caps,
            at,
            base - mono.cap / 2.0 + caps.cap / 2.0,
            label,
            c(FAINT, 1.0),
            0.0,
        );
        at = fit_left(
            out,
            font,
            Style::Mono,
            e + 5.0 * s,
            base,
            &value,
            x + width - e - 5.0 * s,
            c(INK, 1.0),
        ) + 14.0 * s;
        if at >= x + width {
            break;
        }
    }
    let mut block = Block::new(font, x, width, y + 19.0 * s, s);
    if *VRAM_LABEL {
        block.vram_details(out, st, false);
    } else {
        block.budget_source(out, st);
    }
    block.y
}

pub(super) fn settings(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    let font = i.font;
    let active;
    let text = if super::super::unified_metrics() {
        active = super::super::settings(i.sample, false);
        &active
    } else if let Some(l) = look.filter(|l| !l.settings.is_empty()) {
        &l.settings
    } else {
        return y - 4.0 * s;
    };
    let small = font.face(Style::Small);
    let pitch = (small.cap * 1.9).round();
    let lines = bench::settings_lines(font, Style::Small, text, width);
    for (k, line) in lines.iter().enumerate() {
        out.text(
            font,
            Style::Small,
            x,
            y + small.cap + pitch * k as f32,
            line,
            c(FAINT, 1.0),
            0.0,
        );
    }
    y + small.cap + pitch * lines.len().saturating_sub(1) as f32 + small.descent
}
