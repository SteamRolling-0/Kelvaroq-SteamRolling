// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::outline::{Bounds, Figure, Outline, Pt, Role, pt};

const STROKE: f64 = 0.18;
const SPACING: f64 = 0.10;

struct Glyph {
    width: f64,
    parts: Vec<(Outline, Role)>,
}

fn ink(outline: Outline) -> (Outline, Role) {
    (outline, Role::Ink)
}

fn hole(outline: Outline) -> (Outline, Role) {
    (outline, Role::Hole)
}

fn ell() -> Glyph {
    let (w, width) = (STROKE, 0.54);
    let outline = Outline::polygon(&[
        pt(0.0, 0.0),
        pt(0.0, 1.0),
        pt(w, 1.0),
        pt(w, w),
        pt(width, w),
        pt(width, 0.0),
    ]);
    Glyph { width, parts: vec![ink(outline)] }
}

fn one() -> Glyph {
    let slope: f64 = 0.8;
    let (stem, right) = (0.20, 0.20 + STROKE);
    let gap = STROKE * (1.0 + slope * slope).sqrt();
    let tip = 0.80;
    let outline = Outline::polygon(&[
        pt(stem, 0.0),
        pt(right, 0.0),
        pt(right, 1.0),
        pt((1.0 - tip) / slope, 1.0),
        pt(0.0, tip),
        pt(0.0, tip - gap),
        pt(stem, tip - gap + stem * slope),
    ]);
    Glyph { width: right, parts: vec![ink(outline)] }
}

fn arr() -> Glyph {
    let (w, width) = (STROKE, 0.60);
    let waist = 0.46;
    let (bar_low, bar_high) = (waist - w / 2.0, waist + w / 2.0);
    let outer = (1.0 - bar_low) / 2.0;
    let inner = outer - w;
    let centre = pt(width - outer, 1.0 - outer);
    let leaves = 50.0f64;
    let from = centre + pt(leaves.to_radians().cos(), -leaves.to_radians().sin()) * outer;
    let foot = pt(width, 0.0);
    let run = foot - from;
    let across = w * run.x.hypot(run.y) / -run.y;
    let back_foot = pt(width - across, 0.0);
    let meets_bar = pt(back_foot.x - run.x / -run.y * bar_low, bar_low);
    let outline = Outline::at(pt(0.0, 0.0))
        .line(pt(0.0, 1.0))
        .line(pt(centre.x, 1.0))
        .arc(centre, outer, 90.0, -leaves)
        .line(foot)
        .line(back_foot)
        .line(meets_bar)
        .line(pt(w, bar_low))
        .line(pt(w, 0.0))
        .close();
    let counter = Outline::at(pt(w, 1.0 - w))
        .line(pt(centre.x, 1.0 - w))
        .arc(centre, inner, 90.0, -90.0)
        .line(pt(w, bar_high))
        .close();
    Glyph { width, parts: vec![ink(outline), hole(counter)] }
}

fn two() -> Glyph {
    let (w, width) = (STROKE, 0.60);
    let outer = width / 2.0;
    let inner = outer - w;
    let centre = pt(outer, 1.0 - outer);
    let (hook, turn) = (160.0f64, -45.0f64);
    let along = pt(turn.to_radians().cos(), turn.to_radians().sin());
    let tangent = pt(along.y, -along.x);
    let outer_turn = centre + along * outer;
    let inner_turn = centre + along * inner;
    let to_foot = (w - outer_turn.y) / tangent.y;
    let on_foot = outer_turn + tangent * to_foot;
    let to_side = -inner_turn.x / tangent.x;
    let on_side = inner_turn + tangent * to_side;
    let outline = Outline::at(centre + pt(hook.to_radians().cos(), hook.to_radians().sin()) * inner)
        .arc(centre, outer, hook, turn)
        .line(on_foot)
        .line(pt(width, w))
        .line(pt(width, 0.0))
        .line(pt(0.0, 0.0))
        .line(on_side)
        .line(inner_turn)
        .arc(centre, inner, turn, hook)
        .close();
    Glyph { width, parts: vec![ink(outline)] }
}

fn three() -> Glyph {
    let (w, width) = (STROKE, 0.60);
    let half = w / 2.0;
    let middle = 0.53;
    let low = (middle + half) / 2.0;
    let high = (1.0 - middle + half) / 2.0;
    let x = width - low;
    let (top, bottom) = (pt(x, 1.0 - high), pt(x, low));
    let apart = top.y - bottom.y;
    let down = (apart * apart + high * high - low * low) / (2.0 * apart);
    let out = (high * high - down * down).sqrt();
    let waist = pt(x + out, top.y - down);
    let on_top = (waist.y - top.y).atan2(waist.x - top.x).to_degrees();
    let on_bottom = (waist.y - bottom.y).atan2(waist.x - bottom.x).to_degrees();
    let (upper_end, lower_end) = (150.0f64, -150.0f64);
    let bar_left = 0.16;
    let start = top + pt(upper_end.to_radians().cos(), upper_end.to_radians().sin()) * high;
    let outline = Outline::at(start)
        .arc(top, high, upper_end, on_top)
        .arc(bottom, low, on_bottom, lower_end)
        .arc(bottom, low - w, lower_end, 90.0)
        .line(pt(bar_left, middle - half))
        .line(pt(bar_left, middle + half))
        .line(pt(x, middle + half))
        .arc(top, high - w, -90.0, upper_end)
        .close();
    Glyph { width, parts: vec![ink(outline)] }
}

fn glyph(character: char) -> Option<Glyph> {
    Some(match character {
        'L' => ell(),
        'R' => arr(),
        '1' => one(),
        '2' => two(),
        '3' => three(),
        _ => return None,
    })
}

pub(crate) fn lettering(text: &str, room: Bounds) -> Option<Vec<Figure>> {
    let glyphs: Vec<Glyph> = text.chars().map(glyph).collect::<Option<_>>()?;
    let pens: Vec<f64> = glyphs
        .iter()
        .scan(0.0, |pen, glyph| {
            let at = *pen;
            *pen += glyph.width + SPACING;
            Some(at)
        })
        .collect();
    let total = pens.last().zip(glyphs.last()).map(|(pen, glyph)| pen + glyph.width)?;
    let scale = (room.width() / total).min(room.height());
    let centre = room.centre();
    let left = centre.x - total * scale / 2.0;
    let baseline = centre.y + scale / 2.0;
    let figures = glyphs
        .iter()
        .zip(pens)
        .map(|(glyph, pen)| {
            let place = |p: Pt| pt(left + (pen + p.x) * scale, baseline - p.y * scale);
            let parts = glyph.parts.iter().map(|(outline, role)| (outline.mapped(place), *role));
            Figure { parts: parts.collect() }
        })
        .collect();
    Some(figures)
}
