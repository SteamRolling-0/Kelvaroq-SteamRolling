// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod figures;
mod run;
mod sections;

use crate::overlay::bench::{self, Look, Said};
use crate::overlay::kit;
use crate::overlay::menu::font::{Mark, Style};

use super::super::draw::{DrawList, Rect};
use super::palette::*;
use super::{GraphAt, Inputs, MARGIN, background, c, fit_right};
use figures::{rates, settings, summary};
use run::run;
use sections::{config, cpu, gpu, memory, pair, stacked};

pub(super) const OPACITY_FLOOR: f32 = 0.8;

const CORNER_COMPACT: f32 = 340.0;
const CORNER_FULL: f32 = 600.0;
const BAND_COMPACT: f32 = 880.0;
const BAND_FULL: f32 = 940.0;
const BAND_FIRST: f32 = 300.0;
const BAND_GRAPH: f32 = 230.0;
const PAD: f32 = 16.0;
const GAP: f32 = 24.0;
const ROW_PAD: f32 = 3.0;
const GRAPH_FULL: f32 = 56.0;
const GRAPH_COMPACT: f32 = 40.0;
const GRAPH_BAND: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay) enum Place {
    Corner(usize),
    TopCentre,
    BottomCentre,
}

impl Place {
    pub(in crate::overlay) fn of(n: usize) -> Place {
        match n {
            4 => Place::TopCentre,
            5 => Place::BottomCentre,
            n => Place::Corner(n.min(3)),
        }
    }

    fn band(self) -> bool {
        matches!(self, Place::TopCentre | Place::BottomCentre)
    }

    fn bottom(self) -> bool {
        matches!(self, Place::BottomCentre) || matches!(self, Place::Corner(n) if n & 2 != 0)
    }
}

pub(super) fn opacity(player: f32) -> f32 {
    player.max(OPACITY_FLOOR)
}

pub(super) fn panel(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    place: Place,
) -> (Rect, Option<GraphAt>) {
    let s = i.font.scale;
    let full = i.advanced;
    let said = bench::said();
    let width = match (place.band(), full) {
        (false, false) => CORNER_COMPACT,
        (false, true) => CORNER_FULL,
        (true, false) => BAND_COMPACT,
        (true, true) => BAND_FULL,
    } * s;
    let pad = PAD * s;
    let inner = width - 2.0 * pad;
    let start = out.verts.len();
    out.fade = i.fade;
    let mut y = pad;
    y += header(out, i, &said, full, pad, y, inner, s) + 12.0 * s;
    let (bottom, graph) = match (place.band(), full) {
        (false, false) => corner_compact(out, i, look, &said, pad, y, inner, s),
        (false, true) => corner_full(out, i, look, &said, pad, y, inner, s),
        (true, false) => band_compact(out, i, look, &said, pad, y, inner, s),
        (true, true) => band_full(out, i, look, &said, pad, y, inner, s),
    };
    let height = (bottom + pad).ceil();
    let margin = MARGIN * s;
    let size = [i.output.0 as f32, i.output.1 as f32];
    let ox = match place {
        Place::Corner(n) if n & 1 != 0 => size[0] - margin - width,
        Place::Corner(_) => margin,
        Place::TopCentre | Place::BottomCentre => (size[0] - width) / 2.0,
    };
    let oy = if place.bottom() {
        size[1] - margin - height
    } else {
        margin
    };
    let slide = (1.0 - i.ease) * 6.0 * s * if place.bottom() { 1.0 } else { -1.0 };
    let (ox, oy) = (ox.round(), (oy + slide).round());
    out.shift(start, ox, oy);
    let rect = Rect::new(ox, oy, width, height);
    background(out, start, rect, s, opacity(i.opacity), i.fade);
    out.fade = 1.0;
    let graph = graph.map(|r| GraphAt {
        rect: Rect::new(r.x + ox, r.y + oy, r.w, r.h),
        field_alpha: 1.0,
        advanced: true,
    });
    (rect, graph)
}

fn corner_full(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    said: &Said,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> (f32, Option<Rect>) {
    let mut y = run(out, i, look, said, x, y, width, s);
    y = rule(out, x, y, width, s);
    y = rates(out, i, x, y, width, s, true);
    let graph = Rect::new(x, y + 10.0 * s, width, GRAPH_FULL * s);
    y = rule(out, x, graph.bottom(), width, s);
    y = pair(out, i, x, y, width, s, cpu, gpu);
    y = rule(out, x, y, width, s);
    y = pair(out, i, x, y, width, s, memory, config);
    (y, Some(graph))
}

fn corner_compact(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    said: &Said,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> (f32, Option<Rect>) {
    let mut y = run(out, i, look, said, x, y, width, s);
    y = rule(out, x, y, width, s);
    y = rates(out, i, x, y, width, s, false);
    let graph = Rect::new(x, y + 10.0 * s, width, GRAPH_COMPACT * s);
    y = rule(out, x, graph.bottom(), width, s);
    y = summary(out, i, x, y, width, s);
    y = settings(out, i, look, x, y + 4.0 * s, width, s);
    (y, Some(graph))
}

fn band_full(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    said: &Said,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> (f32, Option<Rect>) {
    let (gap, first) = (GAP * s, BAND_FIRST * s);
    let column = (width - first - 2.0 * gap) / 2.0;
    let mut left = run(out, i, look, said, x, y, first, s);
    left = rule(out, x, left, first, s);
    left = rates(out, i, x, left, first, s, true);
    let graph = Rect::new(x, left + 10.0 * s, first, GRAPH_BAND * s);
    let (mx, rx) = (x + first + gap, x + first + gap + column + gap);
    let middle = stacked(out, i, mx, y, column, s, cpu, gpu);
    let right = stacked(out, i, rx, y, column, s, memory, config);
    let bottom = graph.bottom().max(middle).max(right);
    divider(out, mx - gap / 2.0, y, bottom, s);
    divider(out, rx - gap / 2.0, y, bottom, s);
    (bottom, Some(graph))
}

fn band_compact(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    said: &Said,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> (f32, Option<Rect>) {
    let (gap, first, last) = (GAP * s, BAND_FIRST * s, BAND_GRAPH * s);
    let middle = width - first - last - 2.0 * gap;
    let mut left = run(out, i, look, said, x, y, first, s);
    left = rule(out, x, left, first, s);
    left = summary(out, i, x, left, first, s);
    let mx = x + first + gap;
    let centre = rates(out, i, mx, y, middle, s, false);
    let row = left.max(centre);
    let graph = Rect::new(mx + middle + gap, y, last, (row - y).max(GRAPH_FULL * s));
    let bottom = row.max(graph.bottom());
    divider(out, mx - gap / 2.0, y, bottom, s);
    let y = settings(out, i, look, x, bottom + 10.0 * s, width, s);
    (y, Some(graph))
}

fn rule(out: &mut DrawList, x: f32, y: f32, width: f32, s: f32) -> f32 {
    let y = y + 10.0 * s;
    out.rect(
        Rect::new(x.round(), y.round(), width.round(), s.max(1.0).round()),
        c(INK, 0.08),
    );
    y + s.max(1.0).round() + 10.0 * s
}

fn divider(out: &mut DrawList, x: f32, top: f32, bottom: f32, s: f32) {
    out.rect(
        Rect::new(
            x.round(),
            top.round(),
            s.max(1.0).round(),
            (bottom - top).round(),
        ),
        c(INK, 0.06),
    );
}

fn header(
    out: &mut DrawList,
    i: &Inputs,
    said: &Said,
    full: bool,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    let (font, w) = (i.font, &*i.sample.words);
    let h = 20.0 * s;
    let mid = y + h / 2.0;
    let mark = font.mark(Mark::Small);
    let end = out.mark(
        font,
        Mark::Small,
        x,
        mid - mark.height as f32 / 2.0,
        c(ACCENT, 1.0),
    );
    let strong = font.face(Style::Strong);
    let mut left = out.text(
        font,
        Style::Strong,
        end + 6.0 * s,
        mid + strong.cap / 2.0,
        "Kelvaroq",
        c(INK, 1.0),
        0.0,
    );
    let cap_w = kit::key_width(font, &w.key, s);
    let cap = kit::key(out, font, &w.key, x + width - cap_w, mid, s, c(INK, 0.9));
    let tag_w = font.measure(Style::Caps, &said.title.to_uppercase(), 0.6 * s) + 12.0 * s;
    if left + 8.0 * s + tag_w <= cap.x - 8.0 * s {
        left = kit::tag(
            out,
            font,
            &said.title,
            left + 8.0 * s,
            mid,
            s,
            crate::overlay::design::dark::ACCENT,
        )
        .right();
    }
    let next = if full == crate::overlay::perf::opens_advanced() {
        &w.bench_sizes[usize::from(!full)]
    } else {
        &w.hide
    };
    let room = cap.x - 7.0 * s - (left + 10.0 * s);
    if room > 12.0 * s {
        let small = font.face(Style::Small);
        fit_right(
            out,
            font,
            Style::Small,
            cap.x - 7.0 * s,
            mid + small.cap / 2.0,
            next,
            room,
            c(MUTED, 1.0),
        );
    }
    h
}
