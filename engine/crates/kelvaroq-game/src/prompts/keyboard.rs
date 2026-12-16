// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_formats::ui_movie::{NewShape, UiMovie};

use super::keys::{Cap, Contour, Control, Glyph, Glyphs, KeySymbol, Keycaps, MouseMark, Segment};
use super::outline::{Bounds, Figure, Outline, Piece, Pt, Role, inside, pt};
use super::pictures::{Part, READABLE, apart, cross, emptied, farthest, lightness, rounded_box, solid};
use super::{Arrows, Pictured, Side, Symbol};

const KEY: f64 = 0.90;
const WIDE: f64 = 1.35;
const CORNER: f64 = 0.20;
const EDGE: f64 = 0.07;
const SKIRT: f64 = 0.14;
const LETTER: f64 = 0.50;
const ROOM: f64 = 0.80;
const GAP: f64 = 0.035;
const PLATE: f64 = 0.92;
const PLATE_EDGE: f64 = 0.07;
const MOUSE_ROOM: f64 = 0.68;
const CURVE_TOLERANCE: f64 = 1.0;
const WHITE: [u8; 4] = [0xFF; 4];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];
const LOOK: [Control; 4] = [Control::LookUp, Control::LookDown, Control::LookLeft, Control::LookRight];

#[derive(Debug)]
enum Shown<'c> {
    Keys(Vec<(Arrows, &'c Cap)>),
    Mouse { mark: Option<MouseMark>, arrows: Arrows },
}

#[derive(Debug, Default)]
struct Layers {
    rim: Figure,
    top: Figure,
    label: Figure,
}

pub(crate) struct Painter<'m, 'a, 'g> {
    movie: &'m UiMovie<'a>,
    caps: &'g Keycaps,
    glyphs: &'g dyn Glyphs,
}

impl<'m, 'a, 'g> Painter<'m, 'a, 'g> {
    pub(crate) fn new(movie: &'m UiMovie<'a>, caps: &'g Keycaps, glyphs: &'g dyn Glyphs) -> Self {
        Self { movie, caps, glyphs }
    }

    pub(crate) fn redraw(&self, pictured: Pictured, shapes: &[u16]) -> Option<Vec<NewShape>> {
        let parts: Vec<Part> = shapes.iter().map(|&id| Part::of(self.movie, id)).collect();
        if parts.len() < 2 {
            return None;
        }
        let shown = self.shown(pictured)?;
        let frame = parts.iter().filter_map(|part| part.bounds).reduce(Bounds::union)?;
        let layers = self.drawn(&shown, frame)?;
        painted(&parts, &layers)
    }

    fn shown(&self, pictured: Pictured) -> Option<Shown<'g>> {
        let key_of = |control: Control| lone(self.caps.cap(control));
        let sided = |side: Side, left: Control, right: Control| match side {
            Side::Left => left,
            Side::Right => right,
        };
        match pictured {
            Pictured::Face(Symbol::Cross) => key_of(Control::A),
            Pictured::Face(Symbol::Circle) => key_of(Control::B),
            Pictured::Face(Symbol::Square) => key_of(Control::X),
            Pictured::Face(Symbol::Triangle) => key_of(Control::Y),
            Pictured::Bumper(side) => key_of(sided(side, Control::LeftShoulder, Control::RightShoulder)),
            Pictured::Trigger(side) => key_of(sided(side, Control::LeftTrigger, Control::RightTrigger)),
            Pictured::Click(side) => key_of(sided(side, Control::LeftStickClick, Control::RightStickClick)),
            Pictured::View => key_of(Control::View),
            Pictured::Menu => key_of(Control::Menu),
            Pictured::Dpad(arrows) => {
                self.cluster(arrows, [Control::DpadUp, Control::DpadDown, Control::DpadLeft, Control::DpadRight])
            }
            Pictured::Stick { side: Side::Left, arrows } => {
                self.cluster(arrows, [Control::MoveUp, Control::MoveDown, Control::MoveLeft, Control::MoveRight])
            }
            Pictured::Stick { side: Side::Right, arrows } if self.caps.mouse_look => {
                let push = self.caps.stick_pushes_as_keys && arrows.each().count() <= 2;
                let keys = if push { self.cluster(arrows, LOOK) } else { None };
                keys.or(Some(Shown::Mouse { mark: None, arrows }))
            }
            Pictured::Stick { side: Side::Right, arrows } => self.cluster(arrows, LOOK),
        }
    }

    fn cluster(&self, arrows: Arrows, controls: [Control; 4]) -> Option<Shown<'g>> {
        let ways = [Arrows::UP, Arrows::DOWN, Arrows::LEFT, Arrows::RIGHT];
        let keys: Vec<(Arrows, &'g Cap)> = ways
            .into_iter()
            .zip(controls)
            .filter(|&(way, _)| arrows.has(way))
            .map(|(way, control)| (way, self.caps.cap(control)))
            .collect();
        match keys.as_slice() {
            [] => None,
            [(_, cap)] => lone(cap),
            _ if keys.iter().all(|(_, cap)| **cap == Cap::Unbound) => None,
            _ => Some(Shown::Keys(keys)),
        }
    }

    fn drawn(&self, shown: &Shown<'_>, frame: Bounds) -> Option<Layers> {
        let (centre, side) = (frame.centre(), frame.smaller_side());
        let mut layers = Layers::default();
        match shown {
            Shown::Mouse { mark, arrows } => {
                let radius = side * PLATE / 2.0;
                layers.rim = Figure::ink(Outline::circle(centre, radius));
                layers.top = Figure::ink(Outline::circle(centre, radius * (1.0 - 2.0 * PLATE_EDGE)));
                let room = Bounds::around(centre, 2.0 * radius * MOUSE_ROOM, 2.0 * radius * MOUSE_ROOM);
                layers.label = fit(&mouse_design(*mark, *arrows), room, f64::INFINITY)?;
            }
            Shown::Keys(keys) if keys.len() == 1 => {
                let cap = keys[0].1;
                let height = side * KEY;
                let wide = match cap {
                    Cap::Text(text) => text.chars().count() > 1,
                    Cap::Key(symbol) => *symbol == KeySymbol::Space,
                    _ => false,
                };
                let width = if wide { (height * WIDE).min(frame.width() * KEY).max(height) } else { height };
                self.key(centre, width, height, cap, &mut layers)?;
            }
            Shown::Keys(keys) => {
                let gap = side * GAP;
                let ways = keys.iter().fold(Arrows::NONE, |all, &(way, _)| all.and(way));
                let pair = ways == Arrows::UP.and(Arrows::DOWN) || ways == Arrows::LEFT.and(Arrows::RIGHT);
                let (size, step) = if pair {
                    let size = (side - gap) / 2.0;
                    (size, (size + gap) / 2.0)
                } else {
                    let size = (side - 2.0 * gap) / 3.0;
                    (size, size + gap)
                };
                for &(way, cap) in keys {
                    let towards = if way == Arrows::UP {
                        pt(0.0, -1.0)
                    } else if way == Arrows::DOWN {
                        pt(0.0, 1.0)
                    } else if way == Arrows::LEFT {
                        pt(-1.0, 0.0)
                    } else {
                        pt(1.0, 0.0)
                    };
                    self.key(centre + towards * step, size, size, cap, &mut layers)?;
                }
            }
        }
        Some(layers)
    }

    fn key(&self, centre: Pt, width: f64, height: f64, cap: &Cap, layers: &mut Layers) -> Option<()> {
        let side = width.min(height);
        let corner = side * CORNER;
        let (edge, skirt) = (side * EDGE, side * SKIRT);
        let top = Bounds {
            left: centre.x - width / 2.0 + edge,
            top: centre.y - height / 2.0 + edge,
            right: centre.x + width / 2.0 - edge,
            bottom: centre.y + height / 2.0 - skirt,
        };
        let label = self.label(cap, top)?;
        layers.rim.parts.push((rounded_box(centre, width, height, corner), Role::Ink));
        layers.top.parts.push((rounded_box(top.centre(), top.width(), top.height(), corner - edge), Role::Ink));
        layers.label.parts.extend(label.parts);
        Some(())
    }

    fn label(&self, cap: &Cap, top: Bounds) -> Option<Figure> {
        let room = Bounds::around(top.centre(), top.width() * ROOM, top.height() * ROOM);
        match cap {
            Cap::Unbound => Some(Figure::default()),
            Cap::Text(text) => {
                let glyphs: Vec<Glyph> = text.chars().map(|c| self.glyphs.glyph(c)).collect::<Option<_>>()?;
                set(&glyphs, self.glyphs.cap_height(), top)
            }
            Cap::Key(symbol) => fit(&symbol_design(*symbol), room, top.height() * LETTER),
            Cap::Mouse(mark) => fit(&mouse_design(Some(*mark), Arrows::NONE), room, f64::INFINITY),
        }
    }
}

fn lone(cap: &Cap) -> Option<Shown<'_>> {
    match cap {
        Cap::Unbound => None,
        Cap::Mouse(mark) => Some(Shown::Mouse { mark: Some(*mark), arrows: Arrows::NONE }),
        _ => Some(Shown::Keys(vec![(Arrows::NONE, cap)])),
    }
}

fn painted(parts: &[Part], layers: &Layers) -> Option<Vec<NewShape>> {
    let (back, rest) = parts.split_first()?;
    let (front, between) = rest.split_last()?;
    let ink = front.colour?;
    let own: Vec<[u8; 4]> = std::iter::once(back).chain(between).filter_map(|part| part.colour).collect();
    let top = farthest(ink, &own)
        .filter(|&colour| apart(colour, ink) >= READABLE)
        .unwrap_or(if lightness(ink) < 128.0 { WHITE } else { BLACK });
    let others: Vec<[u8; 4]> = own.iter().copied().filter(|&colour| colour != top).collect();
    let rim = farthest(top, &others).unwrap_or(ink);
    let mut shapes = Vec::with_capacity(parts.len());
    match between.split_first() {
        Some((body, unused)) => {
            shapes.push(solid(back.id, rim, &layers.rim)?);
            shapes.push(solid(body.id, top, &layers.top)?);
            for part in unused {
                shapes.push(emptied(part)?);
            }
        }
        None => shapes.push(solid(back.id, top, &layers.rim)?),
    }
    shapes.push(solid(front.id, ink, &layers.label)?);
    Some(shapes)
}

fn placed(design: &Figure, place: impl Fn(Pt) -> Pt) -> Figure {
    Figure { parts: design.parts.iter().map(|(outline, role)| (outline.mapped(&place), *role)).collect() }
}

fn fit(design: &Figure, room: Bounds, most: f64) -> Option<Figure> {
    let bounds = design.bounds()?;
    let scale = (room.width() / bounds.width()).min(room.height() / bounds.height()).min(most);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let (from, to) = (bounds.centre(), room.centre());
    Some(placed(design, |p| to + (p - from) * scale))
}

fn set(glyphs: &[Glyph], cap_height: f64, top: Bounds) -> Option<Figure> {
    let mut pens = Vec::with_capacity(glyphs.len());
    let mut pen = 0.0;
    for glyph in glyphs {
        pens.push(pen);
        pen += glyph.advance;
    }
    let points = glyphs.iter().zip(&pens).flat_map(|(glyph, &pen)| {
        glyph.contours.iter().flat_map(move |contour| contour_points(contour).map(move |p| pt(p.x + pen, p.y)))
    });
    let ink = Bounds::of_points(points)?;
    if ink.width() <= 0.0 || ink.height() <= 0.0 {
        return None;
    }
    let cap = if cap_height > 0.0 { cap_height } else { 0.7 };
    let room = Bounds::around(top.centre(), top.width() * ROOM, top.height() * ROOM);
    let scale = (top.height() * LETTER / cap).min(room.width() / ink.width()).min(room.height() / ink.height());
    let left = room.centre().x - ink.centre().x * scale;
    let mut baseline = room.centre().y + cap * scale / 2.0;
    let (high, low) = (baseline + ink.top * scale, baseline + ink.bottom * scale);
    if high < room.top {
        baseline += room.top - high;
    } else if low > room.bottom {
        baseline -= low - room.bottom;
    }
    let figure = glyphs
        .iter()
        .zip(pens)
        .map(|(glyph, pen)| glyph_figure(glyph, |p| pt(left + (pen + p.x) * scale, baseline + p.y * scale)))
        .fold(Figure::default(), Figure::with);
    Some(figure)
}

fn contour_points(contour: &Contour) -> impl Iterator<Item = Pt> + '_ {
    let rest = contour.segments.iter().flat_map(|segment| match *segment {
        Segment::Line(to) => vec![to],
        Segment::Cubic(a, b, to) => vec![a, b, to],
    });
    std::iter::once(contour.from).chain(rest).map(|[x, y]| pt(x, y))
}

pub(super) fn glyph_figure(glyph: &Glyph, place: impl Fn(Pt) -> Pt) -> Figure {
    let outlines: Vec<Outline> = glyph.contours.iter().filter_map(|contour| contour_outline(contour, &place)).collect();
    let polygons: Vec<Vec<Pt>> = outlines.iter().map(|outline| outline.flattened(6)).collect();
    let parts = outlines
        .iter()
        .enumerate()
        .map(|(index, outline)| {
            let around = polygons
                .iter()
                .enumerate()
                .filter(|&(other, polygon)| other != index && inside(polygon, outline.from))
                .count();
            (outline.clone(), if around % 2 == 0 { Role::Ink } else { Role::Hole })
        })
        .collect();
    Figure { parts }
}

fn contour_outline(contour: &Contour, place: &impl Fn(Pt) -> Pt) -> Option<Outline> {
    let at = |[x, y]: [f64; 2]| place(pt(x, y));
    let mut outline = Outline::at(at(contour.from));
    for segment in &contour.segments {
        match *segment {
            Segment::Line(to) => outline = outline.line(at(to)),
            Segment::Cubic(a, b, to) => {
                let from = outline.end();
                quadratics(from, at(a), at(b), at(to), 0, &mut outline.pieces);
            }
        }
    }
    let outline = outline.close();
    (outline.pieces.len() >= 2 && outline.area().abs() >= 1.0).then_some(outline)
}

pub(super) fn quadratics(from: Pt, a: Pt, b: Pt, to: Pt, depth: u32, pieces: &mut Vec<Piece>) {
    let bend = to - b * 3.0 + a * 3.0 - from;
    if bend.x.hypot(bend.y) * 3f64.sqrt() / 36.0 <= CURVE_TOLERANCE || depth >= 6 {
        pieces.push(Piece::Quad { via: ((a + b) * 3.0 - from - to) * 0.25, to });
        return;
    }
    let half = |p: Pt, q: Pt| (p + q) * 0.5;
    let (ab, bc, cd) = (half(from, a), half(a, b), half(b, to));
    let (abc, bcd) = (half(ab, bc), half(bc, cd));
    let middle = half(abc, bcd);
    quadratics(from, ab, abc, middle, depth + 1, pieces);
    quadratics(middle, bcd, cd, to, depth + 1, pieces);
}

fn polygon(points: &[(f64, f64)]) -> Outline {
    let points: Vec<Pt> = points.iter().map(|&(x, y)| pt(x, y)).collect();
    Outline::polygon(&points)
}

pub(super) fn inset(points: &[Pt], by: f64) -> Vec<Pt> {
    let count = points.len();
    let clockwise = Outline::polygon(points).area() > 0.0;
    let inwards = |d: Pt| {
        let length = d.x.hypot(d.y);
        let normal = pt(-d.y / length, d.x / length);
        if clockwise { normal } else { normal * -1.0 }
    };
    (0..count)
        .map(|index| {
            let (before, at, after) = (points[(index + count - 1) % count], points[index], points[(index + 1) % count]);
            let (one, other) = (inwards(at - before), inwards(after - at));
            let meet = 1.0 + one.x * other.x + one.y * other.y;
            at + (one + other) * (by / meet)
        })
        .collect()
}

pub(super) fn symbol_design(symbol: KeySymbol) -> Figure {
    let quarters = match symbol {
        KeySymbol::Up => 0,
        KeySymbol::Right => 1,
        KeySymbol::Down => 2,
        KeySymbol::Left => 3,
        _ => 4,
    };
    match symbol {
        KeySymbol::Up | KeySymbol::Down | KeySymbol::Left | KeySymbol::Right => {
            let up = polygon(&[
                (0.0, -0.5),
                (0.48, 0.0),
                (0.17, 0.0),
                (0.17, 0.5),
                (-0.17, 0.5),
                (-0.17, 0.0),
                (-0.48, 0.0),
            ]);
            Figure::ink(up.mapped(|p| (0..quarters).fold(p, |p, _| pt(-p.y, p.x))))
        }
        KeySymbol::Shift => {
            let outer: Vec<Pt> =
                [(0.0, -0.5), (0.5, 0.02), (0.22, 0.02), (0.22, 0.5), (-0.22, 0.5), (-0.22, 0.02), (-0.5, 0.02)]
                    .iter()
                    .map(|&(x, y)| pt(x, y))
                    .collect();
            Figure::ring(Outline::polygon(&outer), Outline::polygon(&inset(&outer, 0.1)))
        }
        KeySymbol::Enter => Figure::ink(polygon(&[
            (0.32, -0.5),
            (0.5, -0.5),
            (0.5, 0.27),
            (-0.18, 0.27),
            (-0.18, 0.48),
            (-0.5, 0.18),
            (-0.18, -0.12),
            (-0.18, 0.09),
            (0.32, 0.09),
        ])),
        KeySymbol::Tab => Figure::ink(polygon(&[
            (-0.6, -0.09),
            (0.1, -0.09),
            (0.1, -0.32),
            (0.42, 0.0),
            (0.1, 0.32),
            (0.1, 0.09),
            (-0.6, 0.09),
        ]))
        .with(Figure::ink(polygon(&[(0.5, -0.42), (0.64, -0.42), (0.64, 0.42), (0.5, 0.42)]))),
        KeySymbol::Backspace => {
            let outer: Vec<Pt> =
                [(-0.62, 0.0), (-0.27, -0.45), (0.62, -0.45), (0.62, 0.45), (-0.27, 0.45)].iter().map(|&(x, y)| pt(x, y)).collect();
            Figure::ring(Outline::polygon(&outer), Outline::polygon(&inset(&outer, 0.1))).with(cross(pt(0.14, 0.0), 0.4, 0.1))
        }
        KeySymbol::Space => Figure::ink(polygon(&[
            (-0.7, -0.22),
            (-0.56, -0.22),
            (-0.56, 0.08),
            (0.56, 0.08),
            (0.56, -0.22),
            (0.7, -0.22),
            (0.7, 0.22),
            (-0.7, 0.22),
        ])),
    }
}

const BODY: f64 = 0.62;
const WALL: f64 = 0.08;
const LINE: f64 = 0.07;
const SPLIT: f64 = -0.08;
const WHEEL: (f64, f64, f64) = (-0.37, -0.14, 0.09);
const ARROW_GAP: f64 = 0.08;
const ARROW_LENGTH: f64 = 0.36;
const ARROW_HEAD: f64 = 0.20;
const ARROW_HALF: f64 = 0.19;
const ARROW_SHAFT: f64 = 0.065;
const ARROW_HEAD_ALONE: (f64, f64) = (0.22, 0.20);

pub(super) fn mouse_design(mark: Option<MouseMark>, arrows: Arrows) -> Figure {
    let radius = BODY / 2.0;
    let inner = radius - WALL;
    let (upper, lower) = (pt(0.0, -0.5 + radius), pt(0.0, 0.5 - radius));
    let half = LINE / 2.0;
    let wheel = matches!(mark, Some(MouseMark::Middle | MouseMark::WheelUp | MouseMark::WheelDown));
    let mut left = Outline::at(pt(-half, SPLIT - half));
    if wheel {
        let (top, bottom, width) = WHEEL;
        left = left.line(pt(-half, bottom)).line(pt(-width, bottom)).line(pt(-width, top)).line(pt(-half, top));
    }
    let start = -90.0 - (half / inner).asin().to_degrees();
    let left = left.arc(upper, inner, start, -180.0).line(pt(-inner, SPLIT - half)).close();
    let right = left.mapped(|p| pt(-p.x, p.y));
    let palm = Outline::at(pt(-inner, SPLIT + half)).line(pt(inner, SPLIT + half)).arc(lower, inner, 0.0, 180.0).close();
    let mut figure = Figure::ink(rounded_box(pt(0.0, 0.0), BODY, 1.0, radius));
    if mark != Some(MouseMark::Left) {
        figure.parts.push((left, Role::Hole));
    }
    if mark != Some(MouseMark::Right) {
        figure.parts.push((right, Role::Hole));
    }
    figure.parts.push((palm, Role::Hole));
    let triangle = |points: [(f64, f64); 3]| Figure::ink(polygon(&points));
    match mark {
        Some(MouseMark::WheelUp) => figure = figure.with(triangle([(0.46, -0.37), (0.56, -0.2), (0.36, -0.2)])),
        Some(MouseMark::WheelDown) => figure = figure.with(triangle([(0.36, -0.31), (0.56, -0.31), (0.46, -0.14)])),
        Some(MouseMark::Forward) => figure = figure.with(Figure::ink(rounded_box(pt(-0.41, -0.075), 0.08, 0.13, 0.03))),
        Some(MouseMark::Back) => figure = figure.with(Figure::ink(rounded_box(pt(-0.41, 0.105), 0.08, 0.13, 0.03))),
        _ => {}
    }
    let shafted = arrows.each().count() <= 2;
    for way in arrows.each() {
        figure = figure.with(Figure::ink(motion_arrow(way, shafted)));
    }
    figure
}

fn motion_arrow(way: Arrows, shafted: bool) -> Outline {
    let vertical = way == Arrows::UP || way == Arrows::DOWN;
    let from = if vertical { 0.5 } else { BODY / 2.0 } + ARROW_GAP;
    let points = if shafted {
        let (neck, tip) = (from + ARROW_LENGTH - ARROW_HEAD, from + ARROW_LENGTH);
        vec![
            (from, -ARROW_SHAFT),
            (neck, -ARROW_SHAFT),
            (neck, -ARROW_HALF),
            (tip, 0.0),
            (neck, ARROW_HALF),
            (neck, ARROW_SHAFT),
            (from, ARROW_SHAFT),
        ]
    } else {
        let (length, half) = ARROW_HEAD_ALONE;
        vec![(from, -half), (from + length, 0.0), (from, half)]
    };
    let turned = |(x, y): (f64, f64)| {
        if way == Arrows::LEFT {
            (-x, y)
        } else if way == Arrows::UP {
            (y, -x)
        } else if way == Arrows::DOWN {
            (y, x)
        } else {
            (x, y)
        }
    };
    polygon(&points.into_iter().map(turned).collect::<Vec<_>>())
}
