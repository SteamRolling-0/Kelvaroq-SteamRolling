// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_formats::ui_movie::{NewShape, UiMovie};

use super::letters::lettering;
use super::outline::{Bounds, Figure, Outline, Piece, Pt, pt};
use super::{Arrows, Pictured, Side, Symbol};

const LETTER_IN_DISC: f64 = 0.46;

const CROSS: (f64, f64) = (0.62, 0.115);
const CIRCLE: (f64, f64) = (0.68, 0.10);
const SQUARE: (f64, f64) = (0.57, 0.095);
const TRIANGLE: (f64, f64) = (0.72, 0.105);

const SHOULDER_TAG: f64 = 2.6;
const TRIGGER_TAG: f64 = 1.8;
const TAG_WIDTH: f64 = 1.3;
const TAG_CORNER: f64 = 0.24;
const TAG_EDGE: f64 = 0.09;
const TAG_LETTERING: (f64, f64) = (0.74, 0.50);

const CLICK_LETTERING: (f64, f64) = (0.70, 0.42);

const PAD_TOP: f64 = 1.10;
const PAD_BOTTOM: f64 = 0.90;
const PAD_HEIGHT: f64 = 0.50;
const PAD_BOW: f64 = 0.05;
const PAD_EDGE: f64 = 0.06;

const BARS: (f64, f64, f64) = (0.44, 0.08, 0.07);
const OVER_PILL: f64 = 0.10;
const PILL: (f64, f64) = (0.28, 0.40);

const ARROW_REACH: f64 = 0.47;
const ARROW_WIDTH: f64 = 0.27;
const ARROW_GAP: f64 = 0.05;
const PRESSED: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
const IDLE: [u8; 4] = [0x7A, 0x7A, 0x7A, 0xFF];

pub(super) const READABLE: f64 = 90.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub(super) id: u16,
    pub(super) bounds: Option<Bounds>,
    pub(super) colour: Option<[u8; 4]>,
}

impl Part {
    pub(super) fn of(movie: &UiMovie<'_>, id: u16) -> Self {
        let facts = movie.shape(id);
        Part {
            id,
            bounds: facts.as_ref().and_then(Bounds::of_shape),
            colour: facts.and_then(|facts| facts.colour),
        }
    }
}

pub(crate) struct Painter<'m, 'a> {
    movie: &'m UiMovie<'a>,
    stick_discs: [Option<Bounds>; 2],
}

impl<'m, 'a> Painter<'m, 'a> {
    pub(crate) fn new(movie: &'m UiMovie<'a>, discs: [Option<u16>; 2]) -> Self {
        let disc = |shape: Option<u16>| shape.and_then(|id| Bounds::of_shape(&movie.shape(id)?));
        Self { movie, stick_discs: discs.map(disc) }
    }

    pub(crate) fn redraw(&self, pictured: Pictured, shapes: &[u16]) -> Option<Vec<NewShape>> {
        let parts: Vec<Part> = shapes.iter().map(|&id| Part::of(self.movie, id)).collect();
        if parts.len() < 2 {
            return None;
        }
        match pictured {
            Pictured::Face(symbol) => face(&parts, symbol),
            Pictured::Bumper(side) => tag(&parts, label(side, '1'), SHOULDER_TAG, 1),
            Pictured::Trigger(side) => tag(&parts, label(side, '2'), TRIGGER_TAG, 2),
            Pictured::Click(side) => click(&parts, label(side, '3'), self.stick_discs[side as usize]),
            Pictured::View => touchpad(&parts),
            Pictured::Menu => options(&parts),
            Pictured::Dpad(arrows) => dpad(&parts, arrows),
            Pictured::Stick { .. } => None,
        }
    }
}

fn label(side: Side, number: char) -> String {
    let letter = match side {
        Side::Left => 'L',
        Side::Right => 'R',
    };
    [letter, number].iter().collect()
}

pub(super) fn solid(id: u16, colour: [u8; 4], figure: &Figure) -> Option<NewShape> {
    NewShape::solid(id, colour, &figure.loops())
}

pub(super) fn emptied(part: &Part) -> Option<NewShape> {
    NewShape::solid(part.id, part.colour.unwrap_or([0; 4]), &[])
}

pub(super) fn lightness([r, g, b, _]: [u8; 4]) -> f64 {
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
}

pub(super) fn apart(one: [u8; 4], other: [u8; 4]) -> f64 {
    (lightness(one) - lightness(other)).abs()
}

pub(super) fn farthest(from: [u8; 4], colours: &[[u8; 4]]) -> Option<[u8; 4]> {
    colours.iter().copied().max_by(|a, b| apart(*a, from).total_cmp(&apart(*b, from)))
}

fn face(parts: &[Part], symbol: Symbol) -> Option<Vec<NewShape>> {
    let (back, front) = (parts.first()?, parts.last()?);
    let frame = back.bounds?;
    let letter = front.bounds?;
    let disc = frame.smaller_side().min(letter.height() / LETTER_IN_DISC);
    let figure = face_symbol(symbol, frame.centre(), disc);
    Some(vec![solid(front.id, front.colour?, &figure)?])
}

pub(crate) fn face_symbol(symbol: Symbol, centre: Pt, disc: f64) -> Figure {
    match symbol {
        Symbol::Cross => cross(centre, CROSS.0 * disc, CROSS.1 * disc),
        Symbol::Circle => {
            let (outer, stroke) = (CIRCLE.0 * disc / 2.0, CIRCLE.1 * disc);
            Figure::ring(Outline::circle(centre, outer), Outline::circle(centre, outer - stroke))
        }
        Symbol::Square => {
            let (half, stroke) = (SQUARE.0 * disc / 2.0, SQUARE.1 * disc);
            let square = |half: f64| {
                Outline::polygon(&[
                    centre + pt(-half, -half),
                    centre + pt(half, -half),
                    centre + pt(half, half),
                    centre + pt(-half, half),
                ])
            };
            Figure::ring(square(half), square(half - stroke))
        }
        Symbol::Triangle => triangle(centre, TRIANGLE.0 * disc, TRIANGLE.1 * disc),
    }
}

pub(super) fn cross(centre: Pt, across: f64, stroke: f64) -> Figure {
    let half = stroke / 2.0;
    let reach = across * std::f64::consts::FRAC_1_SQRT_2 - half;
    let plus = [
        (reach, -half),
        (reach, half),
        (half, half),
        (half, reach),
        (-half, reach),
        (-half, half),
        (-reach, half),
        (-reach, -half),
        (-half, -half),
        (-half, -reach),
        (half, -reach),
        (half, -half),
    ];
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let corners: Vec<Pt> = plus.iter().map(|&(u, v)| centre + pt((u - v) * k, (u + v) * k)).collect();
    Figure::ink(Outline::polygon(&corners))
}

fn triangle(centre: Pt, width: f64, stroke: f64) -> Figure {
    let height = width * 3f64.sqrt() / 2.0;
    let top = centre.y - height * 7.0 / 12.0;
    let base = top + height;
    let corners = [pt(centre.x, top), pt(centre.x + width / 2.0, base), pt(centre.x - width / 2.0, base)];
    let middle = pt(centre.x, top + height * 2.0 / 3.0);
    let shrink = 1.0 - stroke / (height / 3.0);
    let inner: Vec<Pt> = corners.iter().map(|&corner| middle + (corner - middle) * shrink).collect();
    Figure::ring(Outline::polygon(&corners), Outline::polygon(&inner))
}

pub(crate) fn rounded_box(centre: Pt, width: f64, height: f64, radius: f64) -> Outline {
    let (w, h) = (width / 2.0, height / 2.0);
    let r = radius.clamp(0.0, w.min(h));
    let (left, right, top, bottom) = (centre.x - w, centre.x + w, centre.y - h, centre.y + h);
    Outline::at(pt(left + r, top))
        .line(pt(right - r, top))
        .arc(pt(right - r, top + r), r, -90.0, 0.0)
        .line(pt(right, bottom - r))
        .arc(pt(right - r, bottom - r), r, 0.0, 90.0)
        .line(pt(left + r, bottom))
        .arc(pt(left + r, bottom - r), r, 90.0, 180.0)
        .line(pt(left, top + r))
        .arc(pt(left + r, top + r), r, 180.0, 270.0)
        .close()
}

fn tag(parts: &[Part], text: String, size: f64, letters: usize) -> Option<Vec<NewShape>> {
    let letters = letters.min(parts.len() - 1);
    let (back, rest) = parts.split_first()?;
    let (spare, lettered) = rest.split_at(rest.len() - letters);
    let frame = back.bounds?;
    let ink = lettered[0].colour?;
    let lettering_room = lettered.iter().map(|part| part.bounds).reduce(|a, b| Some(a?.union(b?)))??;
    let height = (lettering_room.height() * size).min(frame.height());
    let width = (height * TAG_WIDTH).min(frame.width());
    let centre = frame.centre();
    let corner = height * TAG_CORNER;
    let outline = rounded_box(centre, width, height, corner);
    let own: Vec<[u8; 4]> = std::iter::once(back).chain(spare).filter_map(|part| part.colour).collect();
    let fill = farthest(ink, &own)
        .filter(|&colour| apart(colour, ink) >= READABLE)
        .unwrap_or(if lightness(ink) < 128.0 { [0xFF; 4] } else { [0, 0, 0, 0xFF] });
    let others: Vec<[u8; 4]> = own.iter().copied().filter(|&colour| colour != fill).collect();
    let edge = farthest(fill, &others).unwrap_or(ink);
    let mut shapes = Vec::new();
    match spare.split_first() {
        Some((body, unused)) => {
            let band = height * TAG_EDGE;
            let inside = rounded_box(centre, width - 2.0 * band, height - 2.0 * band, corner - band);
            shapes.push(solid(back.id, edge, &Figure::ink(outline))?);
            shapes.push(solid(body.id, fill, &Figure::ink(inside))?);
            for part in unused {
                shapes.push(emptied(part)?);
            }
        }
        None => shapes.push(solid(back.id, fill, &Figure::ink(outline))?),
    }
    let room = Bounds::around(centre, width * TAG_LETTERING.0, height * TAG_LETTERING.1);
    let characters = lettering(&text, room)?;
    shapes.extend(letter_shapes(lettered, characters, ink)?);
    Some(shapes)
}

fn letter_shapes(lettered: &[Part], characters: Vec<Figure>, ink: [u8; 4]) -> Option<Vec<NewShape>> {
    match lettered {
        [one] => {
            let all = characters.into_iter().fold(Figure::default(), Figure::with);
            Some(vec![solid(one.id, one.colour.unwrap_or(ink), &all)?])
        }
        [first, second] => {
            let [left_character, right_character] = <[Figure; 2]>::try_from(characters).ok()?;
            let x = |part: &Part| part.bounds.map_or(0.0, |b| b.centre().x);
            let (left, right) = if x(first) <= x(second) { (first, second) } else { (second, first) };
            Some(vec![
                solid(left.id, left.colour.unwrap_or(ink), &left_character)?,
                solid(right.id, right.colour.unwrap_or(ink), &right_character)?,
            ])
        }
        _ => None,
    }
}

fn click(parts: &[Part], text: String, stick_disc: Option<Bounds>) -> Option<Vec<NewShape>> {
    let (back, rest) = parts.split_first()?;
    let (front, spare) = rest.split_last()?;
    let disc = stick_disc.or(back.bounds)?;
    let (centre, across) = (disc.centre(), disc.smaller_side());
    let room = Bounds::around(centre, across * CLICK_LETTERING.0, across * CLICK_LETTERING.1);
    let characters = lettering(&text, room)?.into_iter().fold(Figure::default(), Figure::with);
    let mut shapes = vec![
        solid(back.id, back.colour?, &Figure::ink(Outline::circle(centre, across / 2.0)))?,
        solid(front.id, front.colour?, &characters)?,
    ];
    for part in spare {
        shapes.push(emptied(part)?);
    }
    Some(shapes)
}

pub(crate) fn touchpad_outline(centre: Pt, across: f64, inset: f64) -> Outline {
    let top = centre.y - across * PAD_HEIGHT / 2.0 + inset;
    let bottom = centre.y + across * PAD_HEIGHT / 2.0 - inset;
    let upper = across * PAD_TOP / 2.0 - inset;
    let lower = across * PAD_BOTTOM / 2.0 - inset;
    let bow = pt(centre.x, bottom + 2.0 * across * PAD_BOW);
    let mut outline = Outline::at(pt(centre.x - upper, top))
        .line(pt(centre.x + upper, top))
        .line(pt(centre.x + lower, bottom));
    outline.pieces.push(Piece::Quad { via: bow, to: pt(centre.x - lower, bottom) });
    outline.close()
}

fn touchpad(parts: &[Part]) -> Option<Vec<NewShape>> {
    let (back, rest) = parts.split_first()?;
    let (front, spare) = rest.split_last()?;
    let frame = back.bounds?;
    let (centre, across) = (frame.centre(), frame.smaller_side());
    let pad = touchpad_outline(centre, across, 0.0);
    let inner = touchpad_outline(centre, across, across * PAD_EDGE);
    let mut shapes = vec![
        solid(back.id, back.colour?, &Figure::ink(pad.clone()))?,
        solid(front.id, front.colour?, &Figure::ring(pad, inner))?,
    ];
    for part in spare {
        shapes.push(emptied(part)?);
    }
    Some(shapes)
}

pub(crate) fn options_figure(centre: Pt, across: f64) -> Figure {
    let (bar_width, bar, gap) = (BARS.0 * across, BARS.1 * across, BARS.2 * across);
    let (pill_width, pill_height) = (PILL.0 * across, PILL.1 * across);
    let tall = 3.0 * bar + 2.0 * gap + OVER_PILL * across + pill_height;
    let top = centre.y - tall / 2.0;
    let mut figure = Figure::default();
    for index in 0..3u8 {
        let y = top + f64::from(index) * (bar + gap);
        figure = figure.with(Figure::ink(Outline::polygon(&[
            pt(centre.x - bar_width / 2.0, y),
            pt(centre.x + bar_width / 2.0, y),
            pt(centre.x + bar_width / 2.0, y + bar),
            pt(centre.x - bar_width / 2.0, y + bar),
        ])));
    }
    let pill_centre = pt(centre.x, centre.y + tall / 2.0 - pill_height / 2.0);
    figure.with(Figure::ink(rounded_box(pill_centre, pill_width, pill_height, pill_width / 2.0)))
}

fn options(parts: &[Part]) -> Option<Vec<NewShape>> {
    let (back, rest) = parts.split_first()?;
    let frame = back.bounds?;
    let mut shapes = vec![solid(back.id, back.colour?, &options_figure(frame.centre(), frame.smaller_side()))?];
    for part in rest {
        shapes.push(emptied(part)?);
    }
    Some(shapes)
}

pub(crate) fn arrow(centre: Pt, across: f64, quarters: u8) -> Outline {
    let (reach, half, gap) = (ARROW_REACH * across, ARROW_WIDTH * across / 2.0, ARROW_GAP * across);
    let up = [pt(-half, -reach), pt(half, -reach), pt(half, -gap - half), pt(0.0, -gap), pt(-half, -gap - half)];
    let turn = |p: Pt| (0..quarters).fold(p, |p, _| pt(-p.y, p.x));
    let corners: Vec<Pt> = up.iter().map(|&p| centre + turn(p)).collect();
    Outline::polygon(&corners)
}

fn dpad(parts: &[Part], arrows: Arrows) -> Option<Vec<NewShape>> {
    let (back, rest) = parts.split_first()?;
    let (front, spare) = rest.split_last()?;
    let frame = back.bounds?;
    let (centre, across) = (frame.centre(), frame.larger_side());
    let drawn = |pressed: bool| {
        let mut figure = Figure::default();
        for (quarters, direction) in [Arrows::UP, Arrows::RIGHT, Arrows::DOWN, Arrows::LEFT].into_iter().enumerate() {
            if arrows.has(direction) == pressed {
                figure = figure.with(Figure::ink(arrow(centre, across, quarters as u8)));
            }
        }
        figure
    };
    let mut shapes = vec![solid(back.id, IDLE, &drawn(false))?, solid(front.id, PRESSED, &drawn(true))?];
    for part in spare {
        shapes.push(emptied(part)?);
    }
    Some(shapes)
}
