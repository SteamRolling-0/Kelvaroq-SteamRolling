// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::{Add, Mul, Sub};

use kelvaroq_formats::ui_movie::{Loop, ShapeFacts, Step, Twips};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pt {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

pub(crate) const fn pt(x: f64, y: f64) -> Pt {
    Pt { x, y }
}

impl Add for Pt {
    type Output = Pt;
    fn add(self, other: Pt) -> Pt {
        pt(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Pt {
    type Output = Pt;
    fn sub(self, other: Pt) -> Pt {
        pt(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f64> for Pt {
    type Output = Pt;
    fn mul(self, by: f64) -> Pt {
        pt(self.x * by, self.y * by)
    }
}

fn cross(a: Pt, b: Pt) -> f64 {
    a.x * b.y - a.y * b.x
}

fn towards(degrees: f64) -> Pt {
    let radians = degrees.to_radians();
    pt(radians.cos(), radians.sin())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece {
    Line(Pt),
    Quad { via: Pt, to: Pt },
}

impl Piece {
    pub(crate) fn end(self) -> Pt {
        match self {
            Self::Line(to) | Self::Quad { to, .. } => to,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Outline {
    pub(crate) from: Pt,
    pub(crate) pieces: Vec<Piece>,
}

const ARC_PIECE_DEGREES: f64 = 45.0;

impl Outline {
    pub(crate) fn at(from: Pt) -> Self {
        Self { from, pieces: Vec::new() }
    }

    pub(crate) fn polygon(points: &[Pt]) -> Self {
        let mut outline = Self::at(points[0]);
        for &point in &points[1..] {
            outline = outline.line(point);
        }
        outline.close()
    }

    pub(crate) fn circle(centre: Pt, radius: f64) -> Self {
        let mut circle = Self::at(centre + towards(0.0) * radius).arc(centre, radius, 0.0, 360.0);
        if let Some(Piece::Quad { to, .. }) = circle.pieces.last_mut() {
            *to = circle.from;
        }
        circle
    }

    pub(crate) fn end(&self) -> Pt {
        self.pieces.last().map_or(self.from, |piece| piece.end())
    }

    pub(crate) fn line(mut self, to: Pt) -> Self {
        if self.end() != to {
            self.pieces.push(Piece::Line(to));
        }
        self
    }

    pub(crate) fn arc(self, centre: Pt, radius: f64, from: f64, to: f64) -> Self {
        let mut outline = self.line(centre + towards(from) * radius);
        let sweep = to - from;
        if sweep == 0.0 {
            return outline;
        }
        let count = (sweep.abs() / ARC_PIECE_DEGREES).ceil().max(1.0);
        let step = sweep / count;
        let reach = radius / (step / 2.0).to_radians().cos();
        let count = count as usize;
        for index in 0..count {
            let start = from + step * index as f64;
            let end = if index + 1 == count { to } else { start + step };
            outline.pieces.push(Piece::Quad {
                via: centre + towards(start + step / 2.0) * reach,
                to: centre + towards(end) * radius,
            });
        }
        outline
    }

    pub(crate) fn close(self) -> Self {
        let from = self.from;
        self.line(from)
    }

    pub(crate) fn area(&self) -> f64 {
        let mut at = self.from;
        let mut twice = 0.0;
        for piece in &self.pieces {
            let to = piece.end();
            twice += cross(at, to);
            if let Piece::Quad { via, .. } = *piece {
                twice += 2.0 / 3.0 * cross(via - at, to - at);
            }
            at = to;
        }
        twice += cross(at, self.from);
        twice / 2.0
    }

    pub(crate) fn reversed(&self) -> Self {
        let mut ends = vec![self.from];
        ends.extend(self.pieces.iter().map(|piece| piece.end()));
        let pieces = self
            .pieces
            .iter()
            .enumerate()
            .rev()
            .map(|(index, piece)| match *piece {
                Piece::Line(_) => Piece::Line(ends[index]),
                Piece::Quad { via, .. } => Piece::Quad { via, to: ends[index] },
            })
            .collect();
        Self { from: self.end(), pieces }
    }

    pub(crate) fn mapped(&self, place: impl Fn(Pt) -> Pt) -> Self {
        let pieces = self
            .pieces
            .iter()
            .map(|piece| match *piece {
                Piece::Line(to) => Piece::Line(place(to)),
                Piece::Quad { via, to } => Piece::Quad { via: place(via), to: place(to) },
            })
            .collect();
        Self { from: place(self.from), pieces }
    }

    pub(crate) fn points(&self) -> impl Iterator<Item = Pt> + '_ {
        let rest = self.pieces.iter().flat_map(|piece| match *piece {
            Piece::Line(to) => [to, to],
            Piece::Quad { via, to } => [via, to],
        });
        std::iter::once(self.from).chain(rest)
    }

    pub(crate) fn flattened(&self, per_curve: usize) -> Vec<Pt> {
        let mut points = vec![self.from];
        for piece in &self.pieces {
            match *piece {
                Piece::Line(to) => points.push(to),
                Piece::Quad { via, to } => {
                    let at = *points.last().unwrap_or(&self.from);
                    for index in 1..=per_curve {
                        let t = index as f64 / per_curve as f64;
                        let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                        points.push(at * a + via * b + to * c);
                    }
                }
            }
        }
        points
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl Bounds {
    pub(crate) fn of_shape(facts: &ShapeFacts) -> Option<Self> {
        let bounds = Self {
            left: f64::from(facts.left),
            top: f64::from(facts.top),
            right: f64::from(facts.right),
            bottom: f64::from(facts.bottom),
        };
        (bounds.width() > 0.0 && bounds.height() > 0.0).then_some(bounds)
    }

    pub(crate) fn around(centre: Pt, width: f64, height: f64) -> Self {
        Self {
            left: centre.x - width / 2.0,
            top: centre.y - height / 2.0,
            right: centre.x + width / 2.0,
            bottom: centre.y + height / 2.0,
        }
    }

    pub(crate) fn of_points(points: impl IntoIterator<Item = Pt>) -> Option<Self> {
        points.into_iter().fold(None, |bounds: Option<Self>, p| {
            Some(match bounds {
                None => Self { left: p.x, top: p.y, right: p.x, bottom: p.y },
                Some(b) => Self {
                    left: b.left.min(p.x),
                    top: b.top.min(p.y),
                    right: b.right.max(p.x),
                    bottom: b.bottom.max(p.y),
                },
            })
        })
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub(crate) fn width(self) -> f64 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> f64 {
        self.bottom - self.top
    }

    pub(crate) fn centre(self) -> Pt {
        pt((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0)
    }

    pub(crate) fn smaller_side(self) -> f64 {
        self.width().min(self.height())
    }

    pub(crate) fn larger_side(self) -> f64 {
        self.width().max(self.height())
    }

    #[cfg(test)]
    pub(crate) fn holds(self, other: Self, slack: f64) -> bool {
        other.left >= self.left - slack
            && other.top >= self.top - slack
            && other.right <= self.right + slack
            && other.bottom <= self.bottom + slack
    }
}

pub(crate) fn inside(points: &[Pt], p: Pt) -> bool {
    let edges = points.iter().zip(points.iter().cycle().skip(1));
    edges
        .filter(|(a, b)| (a.y > p.y) != (b.y > p.y))
        .filter(|(a, b)| p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x))
        .count()
        % 2
        == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Ink,
    Hole,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Figure {
    pub(crate) parts: Vec<(Outline, Role)>,
}

impl Figure {
    pub(crate) fn ink(outline: Outline) -> Self {
        Self { parts: vec![(outline, Role::Ink)] }
    }

    pub(crate) fn ring(outer: Outline, inner: Outline) -> Self {
        Self { parts: vec![(outer, Role::Ink), (inner, Role::Hole)] }
    }

    pub(crate) fn with(mut self, other: Figure) -> Self {
        self.parts.extend(other.parts);
        self
    }

    pub(crate) fn bounds(&self) -> Option<Bounds> {
        Bounds::of_points(self.parts.iter().flat_map(|(outline, _)| outline.points()))
    }

    pub(crate) fn loops(&self) -> Vec<Loop> {
        self.parts
            .iter()
            .map(|(outline, role)| {
                let closed = outline.clone().close();
                let clockwise = closed.area() > 0.0;
                let turned = if clockwise == (*role == Role::Ink) { closed } else { closed.reversed() };
                rounded(&turned)
            })
            .collect()
    }
}

fn twips(point: Pt) -> Twips {
    Twips { x: point.x.round() as i32, y: point.y.round() as i32 }
}

fn rounded(outline: &Outline) -> Loop {
    let steps = outline
        .pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Line(to) => Step::Line(twips(to)),
            Piece::Quad { via, to } => Step::Quad { via: twips(via), to: twips(to) },
        })
        .collect();
    Loop { from: twips(outline.from), steps }
}
