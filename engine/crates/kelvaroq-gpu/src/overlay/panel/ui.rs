// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::too_many_arguments)]

pub(super) mod band;
mod benchmark;
mod limiter;
mod metrics;
mod one_low;
use crate::overlay::perf::unified_metrics;
pub(in crate::overlay) use metrics::{rate_text, settings};

#[cfg(feature = "menu-captures")]
pub(in crate::overlay) mod capture;
#[cfg(any(test, feature = "menu-captures"))]
mod fixture;
mod target;
mod vram;

use std::collections::VecDeque;
use std::fmt::Write as _;

use super::super::kit::{self, Surface};
use super::super::menu::font::{Font, Mark, Style};
use super::draw::{DrawList, Rect, Rgba};
use super::rates::{Rates, rates};
use super::system::{Info, Sample, Upscaler, VRAM_LABEL};
use super::words::{DASH, Words};

pub(in crate::overlay) mod palette {
    use crate::overlay::design::dark;

    pub const INK: u32 = dark::INK.rgb;
    pub const MUTED: u32 = dark::MUTED.rgb;
    pub const FAINT: u32 = dark::FAINT.rgb;
    pub const ACCENT: u32 = dark::ACCENT.rgb;
    pub const WARM: u32 = dark::AMBER.rgb;
    pub const HOT: u32 = dark::DANGER.rgb;
    pub const FIELD: u32 = dark::FIELD.rgb;
}
use palette::*;

fn fps_tone(fps: f32) -> u32 {
    if fps < 20.0 {
        HOT
    } else if fps < 27.0 {
        WARM
    } else {
        INK
    }
}

fn c(rgb: u32, a: f32) -> Rgba {
    Rgba::hex(rgb, a)
}

const PAIR_PAD: f32 = 12.0;
const SIMPLE_WIDTH: f32 = 252.0;
const ADVANCED_WIDTH: f32 = 600.0;
const PANEL_PAD: f32 = 16.0;
const COLUMN_GAP: f32 = 24.0;
pub(super) const MARGIN: f32 = 18.0;
const CONSOLE_MS: f32 = 1000.0 / 30.0;

fn engine() -> String {
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let features = if cfg!(feature = "diagnostics") { " \u{B7} diagnostics" } else { "" };
    format!("{} \u{B7} {profile}{features}", release(std::env::var("KELVAROQ_RELEASE").ok().as_deref()))
}

fn release(given: Option<&str>) -> String {
    match given.map(str::trim) {
        Some(v)
            if !v.is_empty()
                && v.len() <= 32
                && v.starts_with(|c: char| c.is_ascii_digit())
                && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')) =>
        {
            v.to_owned()
        }
        _ => env!("CARGO_PKG_VERSION").to_owned(),
    }
}

pub(super) struct Inputs<'a> {
    pub font: &'a Font,
    pub sample: &'a Sample,
    pub info: Option<&'static Info>,
    pub fps: f32,
    pub frame_ms: f32,
    pub displayed: f32,
    pub per_second: [Option<f32>; 3],
    pub card: Option<f32>,
    pub advanced: bool,
    pub hidden: u8,
    pub output: (u32, u32),
    pub opacity: f32,
    pub corner: usize,
    pub simple_top_center: bool,
    pub ease: f32,
    pub fade: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GraphAt {
    pub rect: Rect,
    pub field_alpha: f32,
    pub advanced: bool,
}

fn vram_cache(w: &Words, cache: u64) -> Option<String> {
    (gib(cache) >= 0.05).then(|| w.vram_cache.replace("{0}", &format!("{} {}", w.number(gib(cache), 1), w.memory_unit)))
}

fn used(w: &Words, v: Option<(u64, u64)>) -> String {
    match v {
        Some((used, all)) if all > 0 => {
            format!("{} / {} {}", w.number(gib(used), 1), w.number(gib(all), 1), w.memory_unit)
        }
        _ => DASH.to_string(),
    }
}

fn gib(bytes: u64) -> f32 {
    (bytes as f64 / f64::from(1u32 << 30)) as f32
}

fn bar_tone(fraction: f32) -> u32 {
    if fraction > 0.95 {
        HOT
    } else if fraction > 0.85 {
        WARM
    } else {
        ACCENT
    }
}

fn fitting<'t>(font: &Font, style: Style, text: &'t str, room: f32) -> (&'t str, f32) {
    let face = font.face(style);
    let ellipsis = font.measure(style, "\u{2026}", 0.0);
    let mut width = 0.0;
    let mut end = 0;
    for (i, ch) in text.char_indices() {
        let advance = face.glyph(ch).map_or(0.0, |g| g.advance);
        if width + advance + ellipsis > room {
            break;
        }
        width += advance;
        end = i + ch.len_utf8();
    }
    let kept = text[..end].trim_end();
    (kept, font.measure(style, kept, 0.0) + ellipsis)
}

fn fit_right(out: &mut DrawList, font: &Font, style: Style, right: f32, base: f32, text: &str, room: f32, color: Rgba) {
    if font.measure(style, text, 0.0) <= room {
        out.text_right(font, style, right, base, text, color, 0.0);
        return;
    }
    if unified_metrics() {
        metrics::fit(out, font, style, right - room, base, text, room, color);
        return;
    }
    let (kept, width) = fitting(font, style, text, room);
    let e = out.text(font, style, right - width, base, kept, color, 0.0);
    out.text(font, style, e, base, "\u{2026}", color, 0.0);
}

fn fit_left(out: &mut DrawList, font: &Font, style: Style, x: f32, base: f32, text: &str, room: f32, color: Rgba) -> f32 {
    if font.measure(style, text, 0.0) <= room {
        return out.text(font, style, x, base, text, color, 0.0);
    }
    if unified_metrics() {
        return metrics::fit(out, font, style, x, base, text, room, color);
    }
    let (kept, _) = fitting(font, style, text, room);
    let e = out.text(font, style, x, base, kept, color, 0.0);
    out.text(font, style, e, base, "\u{2026}", color, 0.0)
}

struct Block<'a> {
    font: &'a Font,
    x: f32,
    w: f32,
    y: f32,
    s: f32,
    first: bool,
    row_pad: f32,
}

const ROW_PAD: f32 = 6.0;
const ABOVE_TITLE: f32 = 12.0;
const TITLE_LINE: f32 = 18.0;
const BAR: f32 = 3.0;
const UNDER_BAR: f32 = 7.0;

impl Block<'_> {
    fn new<'a>(font: &'a Font, x: f32, w: f32, y: f32, s: f32) -> Block<'a> {
        Block { font, x, w, y, s, first: true, row_pad: ROW_PAD }
    }

    fn pitch(&self) -> f32 {
        let (small, mono) = (self.font.face(Style::Small), self.font.face(Style::Mono));
        ((small.ascent + small.descent).max(mono.ascent + mono.descent) + self.row_pad * self.s).round()
    }

    fn base(&self, style: Style, h: f32) -> f32 {
        (self.y + h / 2.0 + self.font.face(style).cap / 2.0).round()
    }

    fn title(&mut self, out: &mut DrawList, text: &str) {
        if !self.first {
            self.y += (ABOVE_TITLE * self.s).round();
        }
        self.first = false;
        let h = (TITLE_LINE * self.s).round();
        let upper = text.to_uppercase();
        fit_left(out, self.font, Style::Caps, self.x, self.base(Style::Caps, h), &upper, self.w, c(FAINT, 1.0));
        self.y += h;
    }

    fn name(&mut self, out: &mut DrawList, text: &str) {
        self.first = false;
        let body = self.font.face(Style::Body);
        let h = (body.ascent + body.descent + 4.0 * self.s).round();
        let dash = DASH.to_string();
        let text = if text.is_empty() { dash.as_str() } else { text };
        fit_left(out, self.font, Style::Body, self.x, self.base(Style::Body, h), text, self.w, c(INK, 1.0));
        self.y += h;
    }

    fn note(&mut self, out: &mut DrawList, text: &str) {
        if text.is_empty() {
            return;
        }
        let small = self.font.face(Style::Small);
        let h = (small.ascent + small.descent + 4.0 * self.s).round();
        fit_left(out, self.font, Style::Small, self.x, self.base(Style::Small, h), text, self.w, c(MUTED, 1.0));
        self.y += h;
    }

    fn row(&mut self, out: &mut DrawList, label: &str, value: &str, tone: u32) {
        self.first = false;
        let h = self.pitch();
        let dash = DASH.to_string();
        let value = if value.is_empty() { dash.as_str() } else { value };
        let gap = 10.0 * self.s;
        let value_w = self.font.measure(Style::Mono, value, 0.0).min(self.w * 0.6);
        let label_end = fit_left(out, self.font, Style::Small, self.x, self.base(Style::Small, h), label, self.w - value_w - gap, c(MUTED, 1.0));
        let room = self.x + self.w - label_end - gap;
        fit_right(out, self.font, Style::Mono, self.x + self.w, self.base(Style::Mono, h), value, room, c(tone, 1.0));
        self.y += h;
    }

    fn row_fitting(&mut self, out: &mut DrawList, label: &str, values: &[&str], tone: u32) {
        let room = self.w - self.font.measure(Style::Small, label, 0.0) - 10.0 * self.s;
        let value = values
            .iter()
            .find(|v| self.font.measure(Style::Mono, v, 0.0) <= room)
            .or(values.last())
            .copied()
            .unwrap_or("");
        self.row(out, label, value, tone);
    }

    fn bar(&mut self, out: &mut DrawList, fraction: Option<f32>) {
        let s = self.s;
        let bar = Rect::new(self.x.round(), self.y.round(), self.w.round(), (BAR * s).round().max(2.0));
        filled(out, bar, fraction.unwrap_or(0.0));
        self.y = bar.bottom() + (UNDER_BAR * s).round();
    }
}

pub(in crate::overlay) fn background(out: &mut DrawList, start: usize, panel: Rect, s: f32, opacity: f32, fade: f32) {
    kit::body(out, start, panel, s, opacity, fade, &Surface::CARD);
}

fn filled(out: &mut DrawList, r: Rect, fraction: f32) {
    let f = fraction.clamp(0.0, 1.0);
    let tone = bar_tone(f);
    if tone == ACCENT {
        kit::progress(out, r, 0.0, f);
    } else {
        out.rect(r, c(INK, 0.1));
        out.rect(Rect::new(r.x, r.y, (r.w * f).round().max(1.0), r.h), c(tone, 1.0));
    }
}

pub(super) fn corner(out: &mut DrawList, i: &Inputs) -> (Rect, Option<GraphAt>) {
    if crate::overlay::bench_runs() {
        let look = crate::overlay::bench::look();
        let place = benchmark::Place::of(crate::overlay::BENCH_PLACE.load(std::sync::atomic::Ordering::Relaxed));
        return benchmark::panel(out, i, look.as_deref(), place);
    }
    let (font, w) = (i.font, &*i.sample.words);
    let s = font.scale;
    let band = i.simple_top_center && !i.advanced && band::fits([i.output.0, i.output.1], s);
    let expanded = i.advanced && !(unified_metrics() && i.hidden & 0x7f == 0x7f);
    let width = if band {
        band::WIDTH
    } else if expanded {
        ADVANCED_WIDTH
    } else if unified_metrics() {
        320.0
    } else {
        SIMPLE_WIDTH
    } * s;
    let pad = PANEL_PAD * s;
    let start = out.verts.len();
    out.fade = i.fade;
    let inner = width - 2.0 * pad;
    let mut y = pad;
    y += header(out, font, w, expanded, pad, y, inner, s);
    y += 14.0 * s;
    let (height, graph) = if band {
        band::body(out, i, pad, y, inner, s)
    } else if expanded {
        advanced(out, i, pad, y, inner, s)
    } else {
        simple(out, i, pad, y, inner, s)
    };
    y += height + pad;
    let height = y.ceil();
    let margin = MARGIN * s;
    let (right, bottom) = (i.corner & 1 != 0, !band && i.corner & 2 != 0);
    let size = [i.output.0 as f32, i.output.1 as f32];
    let ox = if band {
        (size[0] - width) / 2.0
    } else if right {
        size[0] - margin - width
    } else {
        margin
    };
    let oy = if bottom { size[1] - margin - height } else { margin };
    let slide = (1.0 - i.ease) * 6.0 * s * if bottom { 1.0 } else { -1.0 };
    let (ox, oy) = (ox.round(), (oy + slide).round());
    out.shift(start, ox, oy);
    let rect = Rect::new(ox, oy, width, height);
    if i.opacity < 0.4 {
        out.outline_glyphs(start, s);
    }
    if i.opacity > 0.0 {
        background(out, start, rect, s, i.opacity, i.fade);
    }
    out.fade = 1.0;
    let graph = graph.map(|r| GraphAt {
        rect: Rect::new(r.x + ox, r.y + oy, r.w, r.h),
        field_alpha: (i.opacity / 0.4).min(1.0),
        advanced: i.advanced,
    });
    (rect, graph)
}

fn next_action(w: &Words, advanced: bool, first: bool, simple_close: bool) -> &str {
    match crate::overlay::panel_cycle(Some(advanced), first, simple_close) {
        Some(view) => &w.views[usize::from(view)],
        None => &w.hide,
    }
}

fn header(out: &mut DrawList, font: &Font, w: &Words, advanced: bool, x: f32, y: f32, width: f32, s: f32) -> f32 {
    let h = 20.0 * s;
    let mid = y + h / 2.0;
    let mark = font.mark(Mark::Small);
    let end = out.mark(font, Mark::Small, x, mid - mark.height as f32 / 2.0, c(ACCENT, 1.0));
    let strong = font.face(Style::Strong);
    let mut left = out.text(font, Style::Strong, end + 6.0 * s, mid + strong.cap / 2.0, "Kelvaroq", c(INK, 1.0), 0.0);
    let small = font.face(Style::Small);
    let cap_w = kit::key_width(font, &w.key, s);
    let cap = kit::key(out, font, &w.key, x + width - cap_w, mid, s, c(INK, 0.9));
    if advanced {
        let upper = w.badge.to_uppercase();
        let tag_w = font.measure(Style::Caps, &upper, 0.6 * s) + 12.0 * s;
        if left + 8.0 * s + tag_w <= cap.x - 8.0 * s {
            left = kit::tag(out, font, &w.badge, left + 8.0 * s, mid, s, crate::overlay::design::dark::ACCENT).right();
        }
    }
    let next = next_action(
        w,
        advanced,
        crate::overlay::perf::opens_advanced(),
        crate::overlay::SIMPLE_CLOSE.load(std::sync::atomic::Ordering::Relaxed),
    );
    let room = cap.x - 7.0 * s - (left + 10.0 * s);
    if room > 12.0 * s {
        fit_right(out, font, Style::Small, cap.x - 7.0 * s, mid + small.cap / 2.0, next, room, c(MUTED, 1.0));
    }
    h
}

fn rates_of(i: &Inputs) -> Rates {
    rates(i.fps, i.displayed, i.sample.generating.map(|(_, generated)| generated))
}

fn rate(out: &mut DrawList, font: &Font, w: &Words, i: &Inputs, x: f32, top: f32, right: f32, s: f32) -> f32 {
    let (big, caps) = (font.face(Style::Big), font.face(Style::Caps));
    let base = (top + big.cap).round();
    let rates = rates_of(i);
    let fps = rates.headline.map_or_else(|| DASH.to_string(), |v| w.number(v, 0));
    let frame_ms = rates.headline_ms(i.frame_ms);
    let ms = if frame_ms > 0.0 { w.number(frame_ms, 1) } else { DASH.to_string() };
    let unit = out.text_right(font, Style::Small, right, base, "ms", c(MUTED, 1.0), 0.0);
    let ms_at = out.text_right(font, Style::Mono, unit - 3.0 * s, base, &ms, c(INK, 1.0), 0.0);
    if !unified_metrics() {
        out.text_right(
            font,
            Style::Caps,
            right,
            top + caps.cap,
            &w.frame_time,
            c(FAINT, 1.0),
            1.0 * s,
        );
    }
    let end = out.text(font, Style::Big, x - 1.0 * s, base, &fps, c(INK, 1.0), 0.0);
    let end = out.text(font, Style::Caps, end + 6.0 * s, base, &w.fps_unit, c(MUTED, 1.0), 1.2 * s);
    let shown_rate = rates.generation.is_some_and(|g| g.rendered.is_some());
    if unified_metrics() {
        let start = end + 6.0 * s;
        let label = if shown_rate { &w.shown } else { &w.rendered };
        fit_right(
            out,
            font,
            Style::Caps,
            right,
            top + caps.cap,
            &w.frame_time,
            right - start,
            c(FAINT, 1.0),
        );
        fit_left(
            out,
            font,
            Style::Small,
            start,
            base,
            label,
            ms_at - 6.0 * s - start,
            c(INK, 1.0),
        );
    } else if shown_rate {
        let room = ms_at - 10.0 * s - (end + 6.0 * s);
        if let Some(style) = [Style::Body, Style::Small].into_iter().find(|&st| font.measure(st, &w.shown, 0.0) <= room) {
            out.text(font, style, end + 6.0 * s, base, &w.shown, c(INK, 1.0), 0.0);
        }
    }
    base
}

fn displayed(out: &mut DrawList, font: &Font, w: &Words, i: &Inputs, x: f32, y: f32, right: f32, s: f32) -> f32 {
    let Some(generation) = rates_of(i).generation else {
        if let Some(reason) = i.sample.fg_suspended {
            let figure = font.face(Style::Figure);
            let mid = (y + figure.cap / 2.0).round();
            let chip_w = (font.measure(Style::Caps, &w.fg_suspended.to_uppercase(), 0.6 * s) + 12.0 * s).round();
            let chip_at = kit::tag(out, font, &w.fg_suspended, right - chip_w, mid, s, crate::overlay::design::dark::MUTED).x;
            let base = (y + figure.cap).round();
            fit_left(out, font, Style::Body, x, base, &suspended_why(w, reason), chip_at - 10.0 * s - x, c(MUTED, 1.0));
            return y + figure.cap + 12.0 * s;
        }
        return y;
    };
    let figure = font.face(Style::Figure);
    let base = (y + figure.cap).round();
    let mid = base - figure.cap / 2.0;
    let chip = format!("FG {}\u{D7}", generation.multiplier);
    let chip_w = (font.measure(Style::Caps, &chip, 0.6 * s) + 12.0 * s).round();
    let chip_at = kit::tag(out, font, &chip, right - chip_w, mid, s, crate::overlay::design::dark::ACCENT).x;
    if let Some(rendered) = generation.rendered {
        let e = out.text(font, Style::Figure, x - 0.5 * s, base, &w.number(rendered, 0), c(INK, 1.0), 0.0);
        let e = out.text(font, Style::Caps, e + 5.0 * s, base, &w.fps_unit, c(MUTED, 1.0), 1.2 * s);
        let mut room_end = chip_at - 10.0 * s;
        if i.frame_ms > 0.0 {
            let unit = out.text_right(font, Style::Small, room_end, base, "ms", c(MUTED, 1.0), 0.0);
            room_end = out.text_right(font, Style::Mono, unit - 3.0 * s, base, &w.number(i.frame_ms, 1), c(INK, 1.0), 0.0) - 10.0 * s;
        }
        fit_left(out, font, Style::Body, e + 5.0 * s, base, &w.rendered, room_end - (e + 5.0 * s), c(INK, 1.0));
    }
    base + 12.0 * s
}

pub(super) fn suspended_why(w: &Words, reason: crate::presentation::framegen::automatic::Reason) -> String {
    use crate::presentation::framegen::automatic::{Reason, SUSPEND_UNDER_FPS};
    match reason {
        Reason::VramShort => w.fg_vram.clone(),
        _ => w.fg_low_base.replace("{0}", &format!("{SUSPEND_UNDER_FPS:.0}")),
    }
}

fn compiling(out: &mut DrawList, font: &Font, w: &Words, i: &Inputs, x: f32, y: f32, width: f32, s: f32) -> f32 {
    let [_, _, making, waiting] = i.sample.pipelines;
    if waiting == 0 && (!unified_metrics() || making == 0) {
        return y;
    }
    let small = font.face(Style::Small);
    let base = (y + small.cap).round();
    let e = if i.simple_top_center && !i.advanced {
        fit_left(
            out,
            font,
            Style::Small,
            x,
            base,
            &w.compiling,
            width * 0.5,
            c(WARM, 1.0),
        )
    } else {
        out.text(font, Style::Small, x, base, &w.compiling, c(WARM, 1.0), 0.0)
    };
    let tail = format!("{making} {} \u{B7} {} {}", w.queued, waiting.saturating_sub(making), w.waiting);
    fit_right(out, font, Style::Small, x + width, base, &tail, x + width - e - 8.0 * s, c(MUTED, 1.0));
    base + 12.0 * s
}

pub(super) fn card_full_words(w: &Words, running: Option<Upscaler>, suited: Upscaler) -> String {
    let name = |u: Upscaler| match u {
        Upscaler::Dlss => "DLSS",
        Upscaler::Fsr => "FSR",
        Upscaler::Xess => "XeSS",
    };
    match running {
        Some(upscaler) => w.warn_card_upscaled.replace("{0}", name(upscaler)),
        None => w.warn_card.replace("{0}", name(suited)),
    }
}

fn warning(out: &mut DrawList, font: &Font, w: &Words, i: &Inputs, x: f32, y: f32, width: f32, s: f32) -> f32 {
    use crate::memory::card_budget::pressure::{WARN_BY_SOURCE, Warning};
    let y = if i.sample.rt_unavailable {
        let base = (y + font.face(Style::Small).cap).round();
        fit_left(out, font, Style::Small, x, base, &w.warn_rt, width, c(WARM, 1.0));
        base + 12.0 * s
    } else {
        y
    };
    let y = if i.sample.arc_limited {
        notice(out, font, i, &w.arc_load, WARM, false, x, y, width, s)
    } else {
        y
    };
    let by_source = *WARN_BY_SOURCE && i.sample.warning != Some(Warning::CommitFull);
    let Some(text) = vram::advice(w, i.sample, by_source) else {
        return y;
    };
    notice(out, font, i, &text, HOT, by_source, x, y, width, s)
}

#[allow(clippy::too_many_arguments)]
fn notice(
    out: &mut DrawList,
    font: &Font,
    i: &Inputs,
    text: &str,
    tone: u32,
    whole: bool,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    let small = font.face(Style::Small);
    let step = (small.ascent + small.descent + 3.0 * s).round();
    let lines = font
        .chinese_lines(Style::Small, text, width)
        .unwrap_or_else(|| {
            let mut lines: Vec<String> = Vec::new();
            for word in text.split_whitespace() {
                match lines.last_mut() {
                    Some(line)
                        if font.measure(Style::Small, &format!("{line} {word}"), 0.0) <= width =>
                    {
                        line.push(' ');
                        line.push_str(word);
                    }
                    _ => lines.push(word.to_owned()),
                }
            }
            lines
        });
    let mut base = (y + small.cap).round();
    let shown = if whole {
        lines.len()
    } else {
        lines.len().min(3)
    };
    for (k, line) in lines.iter().take(shown).enumerate() {
        if k + 1 == shown && lines.len() > shown {
            fit_left(out, font, Style::Small, x, base, &lines[k..].join(" "), width, c(tone, 1.0));
        } else if whole && font.measure(Style::Small, line, 0.0) > width {
            metrics::fit(out, font, Style::Small, x, base, line, width, c(tone, 1.0));
        } else if i.simple_top_center && !i.advanced {
            fit_left(out, font, Style::Small, x, base, line, width, c(tone, 1.0));
        } else {
            out.text(font, Style::Small, x, base, line, c(tone, 1.0), 0.0);
        }
        base += step;
    }
    base - step + 12.0 * s
}

fn simple(out: &mut DrawList, i: &Inputs, x: f32, y: f32, width: f32, s: f32) -> (f32, Option<Rect>) {
    let (font, w) = (i.font, &*i.sample.words);
    let top = y;
    let right = x + width;
    let base = rate(out, font, w, i, x, top, right, s);
    let y = displayed(out, font, w, i, x, base + 12.0 * s, right, s);
    let y = one_low::line(out, font, w, i.sample.pacing, x, y, width, s);
    let y = compiling(out, font, w, i, x, y, width, s);
    let y = warning(out, font, w, i, x, y, width, s);
    if unified_metrics() && i.hidden & 0x7f == 0x7f {
        return (y - top, None);
    }
    let mut y = limiter::line(out, font, w, i.sample.limit, x, y, width, s);
    let graph = Rect::new(x, y, width, 46.0 * s);
    y += graph.h + 14.0 * s;
    (simple_metrics(out, i, x, y, width, s) - top, Some(graph))
}

fn simple_metrics(out: &mut DrawList, i: &Inputs, x: f32, mut y: f32, width: f32, s: f32) -> f32 {
    let (font, w) = (i.font, &*i.sample.words);
    let (caps, strong) = (font.face(Style::Caps), font.face(Style::Mono));
    let right = x + width;
    let half = width / 2.0;
    let value_base = y + caps.cap + 8.0 * s + strong.cap;
    let labels = if unified_metrics() {
        [w.submit.as_str(), w.card_time.as_str()]
    } else {
        ["CPU", "GPU"]
    };
    for (k, (label, value)) in labels
        .into_iter()
        .zip([i.per_second[0], i.card])
        .enumerate()
    {
        let cx = x + half * k as f32;
        fit_left(
            out,
            font,
            Style::Caps,
            cx,
            y + caps.cap,
            &label.to_uppercase(),
            half - 6.0 * s,
            c(FAINT, 1.0),
        );
        let text = value.map_or_else(|| DASH.to_string(), |v| w.number(v, 1));
        let e = out.text(font, Style::Mono, cx, value_base, &text, c(INK, 1.0), 0.0);
        if value.is_some() {
            out.text(font, Style::Small, e + 3.0 * s, value_base, "ms", c(MUTED, 1.0), 0.0);
        }
    }
    y = value_base + 14.0 * s;
    if *VRAM_LABEL {
        let mut block = Block::new(font, x, width, y, s);
        block.vram_details(out, i.sample, true);
        return block.y;
    }
    let label_base = y + caps.cap;
    let value_start = match i.sample.vram {
        Some((used, budget)) if budget > 0 => {
            let tail = format!(" / {} {}", w.number(gib(budget), 1), w.memory_unit);
            let e = out.text_right(font, Style::Small, right, label_base, &tail, c(MUTED, 1.0), 0.0);
            out.text_right(font, Style::Mono, e, label_base, &w.number(gib(used), 1), c(INK, 1.0), 0.0)
        }
        _ => out.text_right(font, Style::Mono, right, label_base, &DASH.to_string(), c(INK, 1.0), 0.0),
    };
    let fraction = match i.sample.vram {
        Some((used, budget)) if budget > 0 => (used as f32 / budget as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    fit_left(out, font, Style::Caps, x, label_base, &w.vram.to_uppercase(), value_start - x - 8.0 * s, c(FAINT, 1.0));
    y = label_base + 9.0 * s;
    let bar = Rect::new(x.round(), y.round(), width.round(), (4.0 * s).round().max(3.0));
    filled(out, bar, fraction);
    let mut block = Block::new(font, x, width, y + bar.h, s);
    block.budget_source(out, i.sample);
    y = block.y;
    if let Some(text) = vram_cache(w, i.sample.vram_cache) {
        let small = font.face(Style::Small);
        let base = (y + 6.0 * s + small.cap).round();
        fit_right(out, font, Style::Small, right, base, &text, width, c(MUTED, 1.0));
        y = base + small.descent;
    }
    y
}

fn advanced(out: &mut DrawList, i: &Inputs, x: f32, y: f32, width: f32, s: f32) -> (f32, Option<Rect>) {
    let (font, w) = (i.font, &*i.sample.words);
    let (caps, strong) = (font.face(Style::Caps), font.face(Style::Mono));
    let top = y;
    let right = x + width;
    let base = rate(out, font, w, i, x, top, right, s);
    let y = displayed(out, font, w, i, x, base + 12.0 * s, right, s);
    let y = compiling(out, font, w, i, x, y, width, s);
    let y = warning(out, font, w, i, x, y, width, s);
    let mut y = limiter::line(out, font, w, i.sample.limit, x, y, width, s);
    let p = i.sample.pacing;
    let column = width / 4.0;
    let shown = |k: u8| i.hidden & (1 << k) == 0;
    let mut t = String::new();
    for line in 0..2 {
        if !shown(0) {
            break;
        }
        let value_base = y + caps.cap + 7.0 * s + strong.cap;
        for k in 0..4 {
            let cx = x + column * k as f32;
            let room = column - 8.0 * s;
            let label = w.pacing[line * 4 + k].to_uppercase();
            fit_left(out, font, Style::Caps, cx, y + caps.cap, &label, room, c(FAINT, 1.0));
            t.clear();
            let mut tone = INK;
            let mut unit = "";
            match (line, k, p) {
                (0, 0, Some(p)) => {
                    t.push_str(&w.number(p.average_fps, 1));
                    unit = w.fps.as_str();
                    tone = fps_tone(p.average_fps);
                }
                (0, 1, Some(p)) if p.low1.is_some() => {
                    let v = p.low1.unwrap_or_default();
                    t.push_str(&w.number(v, 1));
                    unit = w.fps.as_str();
                    tone = fps_tone(v);
                }
                (0, 2, Some(p)) if p.low01.is_some() => {
                    let v = p.low01.unwrap_or_default();
                    t.push_str(&w.number(v, 1));
                    unit = w.fps.as_str();
                    tone = fps_tone(v);
                }
                (0, 3, Some(p)) => {
                    let _ = write!(t, "{}", p.hitches);
                    tone = if p.hitches > 0 { WARM } else { INK };
                }
                (1, 0, Some(p)) => {
                    t.push_str(&w.number(p.min_ms, 1));
                    unit = "ms";
                }
                (1, 1, Some(p)) => {
                    t.push_str(&w.number(p.max_ms, 1));
                    unit = "ms";
                    tone = if p.max_ms > 2.0 * p.median_ms { WARM } else { INK };
                }
                (1, 2, Some(p)) => {
                    t.push_str(&w.number(p.median_ms, 1));
                    unit = "ms";
                }
                (1, 3, Some(p)) => {
                    let _ = write!(t, "{:.0} s \u{B7} {}", p.seconds, p.frames);
                    unit = w.frames.as_str();
                    tone = MUTED;
                }
                _ => t.push(DASH),
            }
            let unit_w = if unit.is_empty() { 0.0 } else { font.measure(Style::Small, unit, 0.0) + 3.0 * s };
            let e = fit_left(out, font, Style::Mono, cx, value_base, &t, (room - unit_w).max(room * 0.5), c(tone, 1.0));
            if !unit.is_empty() && e + 3.0 * s + font.measure(Style::Small, unit, 0.0) <= cx + room {
                out.text(font, Style::Small, e + 3.0 * s, value_base, unit, c(MUTED, 1.0), 0.0);
            }
        }
        y = value_base + 14.0 * s;
    }
    if shown(0)
        && let Some(next) = target::line(out, font, w, p, x, y, width, s)
    {
        y = next;
    }
    let mut graph = None;
    if shown(1) {
        let r = Rect::new(x, y, width, 64.0 * s);
        graph = Some(r);
        y += r.h + 14.0 * s;
    }
    let gap = COLUMN_GAP * s;
    let cw = (width - gap) / 2.0;
    let (lx, rx) = (x, x + cw + gap);
    for pair in 0..2 {
        let (one, two) = if pair == 0 { (2, 3) } else { (4, 5) };
        if !shown(one) && !shown(two) {
            continue;
        }
        out.rect(Rect::new(x.round(), y.round(), width.round(), s.max(1.0).round()), c(INK, 0.08));
        y += (PAIR_PAD * s).round();
        let mut left = Block::new(font, lx, cw, y, s);
        let mut right_block = Block::new(font, rx, cw, y, s);
        if pair == 0 {
            if shown(one) {
                cpu_block(out, &mut left, i);
            }
            if shown(two) {
                gpu_block(out, &mut right_block, i);
            }
        } else {
            if shown(one) {
                memory_block(out, &mut left, i, shown(6));
            }
            if shown(two) {
                config_block(out, &mut right_block, i);
            }
        }
        let bottom = left.y.max(right_block.y);
        out.rect(Rect::new((x + cw + gap / 2.0).round(), y.round(), s.max(1.0).round(), (bottom - y).round()), c(INK, 0.06));
        y = bottom + (PAIR_PAD * s).round();
    }
    (y - top - (PAIR_PAD * s).round(), graph)
}

fn ms(w: &Words, v: Option<f32>) -> String {
    v.map_or_else(|| DASH.to_string(), |v| format!("{} ms", w.number(v, 1)))
}

fn cpu_block(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title(out, &w.cpu);
    b.name(out, i.info.map_or("", |i| i.cpu.as_str()));
    let mut t = String::new();
    if let Some(info) = i.info.filter(|i| i.cores > 0) {
        let _ = write!(t, "{} {}", info.cores, w.cores);
        if info.efficient_cores > 0 {
            let _ = write!(t, ", {} {} E", w.efficient, info.efficient_cores);
        }
        let _ = write!(t, " \u{B7} {} {}", info.threads, w.threads);
    }
    b.note(out, &t);
    for (label, value, hot) in
        [(&w.total, st.cpu_total, 90.0), (&w.process, st.cpu_process, 90.0), (&w.busiest, st.cpu_busiest, 95.0)]
    {
        let text = value.map_or_else(|| DASH.to_string(), |v| w.percent(v));
        b.row(out, label, &text, if value.is_some_and(|v| v >= hot) { WARM } else { INK });
    }
    b.row(out, &w.submit, &ms(w, i.per_second[0]), INK);
}

fn gpu_block(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title(out, &w.gpu);
    b.name(out, i.info.map_or("", |i| i.gpu.as_str()));
    b.row(out, &w.driver, i.info.map_or("", |i| i.driver.as_str()), MUTED);
    if *VRAM_LABEL {
        b.vram_details(out, st, true);
    } else {
        b.row(out, &w.vram, &used(w, st.vram), INK);
        b.bar(
            out,
            st.vram
                .map(|(used, budget)| used as f32 / budget.max(1) as f32),
        );
        b.budget_source(out, st);
        if let Some(text) = vram_cache(w, st.vram_cache) {
            b.note(out, &text);
        }
    }
    b.row(out, &w.shared, &used(w, st.shared), INK);
    if let Some(v) = i.card {
        b.row(out, &w.card_time, &ms(w, Some(v)), INK);
    }
    b.row(out, &w.card_wait, &ms(w, i.per_second[1]), INK);
    if let Some(v) = metrics::gpu_load(i) {
        b.row(out, &w.busy, &w.percent(v), INK);
    } else if unified_metrics() {
        b.row(out, &w.busy, &DASH.to_string(), FAINT);
    }
    if st.gpu_temp.is_some() || st.gpu_clock.is_some() || st.gpu_power.is_some() {
        let mut t = String::new();
        let mut sep = "";
        if let Some(temp) = st.gpu_temp {
            let _ = write!(t, "{temp} \u{B0}C");
            sep = " \u{B7} ";
        }
        if let Some(clock) = st.gpu_clock {
            let _ = write!(t, "{sep}{clock} MHz");
            sep = " \u{B7} ";
        }
        if let Some(power) = st.gpu_power {
            let _ = write!(t, "{sep}{power:.0} W");
        }
        b.row(out, &w.sensors, &t, if st.gpu_temp.is_some_and(|c| c >= 85) { WARM } else { INK });
    }
}

fn memory_block(out: &mut DrawList, b: &mut Block, i: &Inputs, pools: bool) {
    let (w, st) = (&*i.sample.words, i.sample);
    let unit = &w.memory_unit;
    b.title(out, &w.memory);
    b.row(out, &w.ram, &used(w, st.ram), INK);
    b.bar(out, st.ram.map(|(used, total)| used as f32 / total.max(1) as f32));
    for (label, value) in [(&w.private, st.private), (&w.working_set, st.working_set)] {
        let text = value.map_or_else(|| DASH.to_string(), |bytes| format!("{} {unit}", w.number(gib(bytes), 1)));
        b.row(out, label, &text, INK);
    }
    let warm = st.commit.is_some_and(|(u, l)| u as f64 > 0.9 * l as f64);
    b.row(out, &w.commit, &used(w, st.commit), if warm { WARM } else { INK });
    if let Some(t) = st.textures {
        b.title(out, &w.textures);
        b.row(out, &w.on_card, &format!("{} \u{B7} {} {unit}", t.count, w.number(gib(t.card), 2)), INK);
        b.row(out, &w.in_pc, &format!("{} {unit}", w.number(gib(t.pc), 2)), if t.pc > 0 { WARM } else { INK });
    }
    if pools && !st.pools.is_empty() {
        b.title(out, &w.pools_title);
        for &(pool, bytes) in st.pools.iter().filter(|(pool, _)| pool.is_some()) {
            b.row(out, w.pool(pool), &format!("{} {unit}", w.number(gib(bytes), 2)), MUTED);
        }
        if gib(st.pools_rest) >= 0.005 {
            b.row(out, &w.pools_rest, &format!("{} {unit}", w.number(gib(st.pools_rest), 2)), MUTED);
        }
        for &(pool, bytes) in st.pools.iter().filter(|(pool, _)| pool.is_none()) {
            b.row(out, w.pool(pool), &format!("{} {unit}", w.number(gib(bytes), 2)), MUTED);
        }
    }
}

fn config_block(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title(out, &w.config);
    if let Some(label) = &st.anti_lag {
        b.row(out, "AMD Anti-Lag 2", label, INK);
    }
    if let Some(label) = &st.xell {
        b.row(out, "Intel XeLL", label, INK);
    }
    b.row(out, &w.os, i.info.map_or("", |i| i.os.as_str()), INK);
    let mut t = String::new();
    if let Some((width, height)) = st.screen {
        let _ = write!(t, "{width}\u{D7}{height}");
        if let Some(hz) = st.refresh_hz {
            let _ = write!(t, " \u{B7} {hz} Hz");
        }
    }
    let unknown_screen = t.is_empty();
    if unknown_screen {
        t.push(DASH);
    }
    b.row(out, &w.output, &t, if unknown_screen { FAINT } else { INK });
    metrics::configuration(out, b, st, false);
    b.row(out, &w.play_time, &clock(played()), INK);
    b.row(out, &w.engine, &engine(), MUTED);
}

fn played() -> std::time::Duration {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user, mut now) = (zero, zero, zero, zero, zero);
    let known = unsafe {
        GetSystemTimeAsFileTime(&mut now);
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user)
    } != 0;
    if !known {
        return std::time::Duration::ZERO;
    }
    std::time::Duration::from_nanos(ticks(now).saturating_sub(ticks(created)).saturating_mul(100))
}

fn clock(d: std::time::Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

pub(super) fn graph(
    out: &mut DrawList,
    font: &Font,
    w: &Words,
    times: &VecDeque<f32>,
    at: GraphAt,
    frame_ms: f32,
    median_ms: Option<f32>,
    top: &mut f32,
) {
    let (r, s) = (at.rect, font.scale);
    if at.field_alpha > 0.0 {
        out.rect(
            Rect::new(r.x.round(), r.y.round(), r.w.round(), r.h.round()),
            c(FIELD, 0.55 * at.field_alpha),
        );
    }
    let inner = Rect::new(r.x + 1.0 * s, r.y + 5.0 * s, r.w - 2.0 * s, r.h - 6.0 * s);
    let spacing = 2.0 * s;
    let room = (inner.w / spacing).floor() as usize + 1;
    let n = times.len().min(room);
    let target = CONSOLE_MS;
    let shown = || times.iter().skip(times.len() - n).copied();
    let peak = shown().fold(0.0f32, f32::max);
    let want = (peak * 1.15).max(target * 1.4).clamp(8.0, 2000.0);
    *top = if *top <= 0.0 { want } else { *top + (want - *top) * 0.08 };
    let scale = top.max(1.0);
    let y_of = |ms: f32| inner.bottom() - (ms / scale).clamp(0.0, 1.0) * inner.h;
    let line = (target < scale).then(|| {
        let ty = y_of(target).round() + 0.5;
        let mut dx = inner.x + 4.0 * s;
        while dx < inner.right() - 4.0 * s {
            let dash = Rect::new(dx, ty - 0.5 * s.max(1.0), (3.0 * s).min(inner.right() - dx), s.max(1.0));
            out.rect(dash, c(INK, if at.advanced { 0.24 } else { 0.14 }));
            dx += 7.0 * s;
        }
        ty
    });
    if n >= 2 {
        let x0 = inner.right() - (n - 1) as f32 * spacing;
        let hitch = match (at.advanced, median_ms) {
            (true, Some(median)) => 2.0 * median,
            _ => frame_ms.max(target) * 1.4,
        };
        let fill = |y: f32| c(ACCENT, 0.26 * ((inner.bottom() - y) / inner.h).clamp(0.0, 1.0));
        let bottom = inner.bottom();
        let mut before: Option<([f32; 2], f32)> = None;
        for (k, ms) in shown().enumerate() {
            let b = [x0 + k as f32 * spacing, y_of(ms)];
            if let Some((a, last)) = before {
                out.quad_colours(
                    [[a[0], a[1]], [b[0], b[1]], [a[0], bottom], [b[0], bottom]],
                    [fill(a[1]), fill(b[1]), fill(bottom), fill(bottom)],
                );
                let spike = last.max(ms) > hitch;
                out.line(a, b, 1.6 * s, c(if spike { WARM } else { ACCENT }, 1.0));
            }
            before = Some((b, ms));
        }
    }
    if let (true, Some(ty)) = (at.advanced, line) {
        let small = font.face(Style::Small);
        let label = &w.console_line;
        let lw = font.measure(Style::Small, label, 0.0) + 8.0 * s;
        let base = (ty - 4.0 * s).max(inner.y + small.cap + 2.0 * s);
        out.rect(Rect::new(inner.x + 2.0 * s, base - small.cap - 3.0 * s, lw, small.cap + 6.0 * s), c(FIELD, 0.85));
        out.text(font, Style::Small, inner.x + 6.0 * s, base, label, c(MUTED, 1.0), 0.0);
    }
}
