// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const PATHS: &[(&str, &str)] = &[
    ("image", "M5,3 H19 A2,2 0 0 1 21,5 V19 A2,2 0 0 1 19,21 H5 A2,2 0 0 1 3,19 V5 A2,2 0 0 1 5,3 Z M7,9 A2,2 0 1 0 11,9 A2,2 0 1 0 7,9 Z M21,15 l-3.086,-3.086 a2,2 0 0 0 -2.828,0 L6,21"),
    ("scaling", "M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7 M14 15H9v-5 M16 3h5v5 M21 3 9 15"),
    ("sun", "M8,12 A4,4 0 1 0 16,12 A4,4 0 1 0 8,12 Z M12,2 v2 M12,20 v2 M4.93,4.93 l1.41,1.41 M17.66,17.66 l1.41,1.41 M2,12 h2 M20,12 h2 M6.34,17.66 l-1.41,1.41 M19.07,4.93 l-1.41,1.41"),
    ("sliders-horizontal", "M10,5 H3 M12,19 H3 M14,3 v4 M16,17 v4 M21,12 h-9 M21,19 h-5 M21,5 h-7 M8,10 v4 M8,12 H3"),
    ("gauge", "M12,14 l4,-4 M3.34,19 a10,10 0 1 1 17.32,0"),
    ("gamepad-2", "M6,11 L10,11 M8,9 L8,13 M15,12 L15.01,12 M18,10 L18.01,10 M17.32,5 H6.68 a4,4 0 0 0 -3.978,3.59 l-0.017,0.152 C2.604,9.416 2,14.456 2,16 a3,3 0 0 0 3,3 c1,0 1.5,-0.5 2,-1 l1.414,-1.414 A2,2 0 0 1 9.828,16 h4.344 a2,2 0 0 1 1.414,0.586 L17,18 c0.5,0.5 1,1 2,1 a3,3 0 0 0 3,-3 c0,-1.545 -0.604,-6.584 -0.685,-7.258 q-0.01,-0.075 -0.017,-0.151 A4,4 0 0 0 17.32,5"),
    ("globe", "M2,12 A10,10 0 1 0 22,12 A10,10 0 1 0 2,12 Z M12,2 a14.5,14.5 0 0 0 0,20 a14.5,14.5 0 0 0 0,-20 M2,12 h20"),
    ("volume-2", "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z M16 9a5 5 0 0 1 0 6 M19.364 18.364a9 9 0 0 0 0-12.728"),
    ("info", "M2,12 A10,10 0 1 0 22,12 A10,10 0 1 0 2,12 Z M12,16 v-4 M12,8 h0.01"),
    ("x", "M18,6 L6,18 M6,6 l12,12"),
    ("log-out", "m16 17 5-5-5-5 M21 12H9 M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"),
    ("chevron-left", "M15,18 l-6,-6 l6,-6"),
    ("chevron-right", "M9,18 l6,-6 l-6,-6"),
    ("chevron-down", "M6,9 l6,6 l6,-6"),
    ("check", "M20,6 L9,17 l-5,-5"),
    ("arrow-left", "M12,19 l-7,-7 l7,-7 M19,12 H5"),
    ("arrow-right", "M5,12 h14 M12,5 l7,7 l-7,7"),
    ("circle-check", "M2,12 A10,10 0 1 0 22,12 A10,10 0 1 0 2,12 Z M16,9 l-5.5,5.5 L8,12"),
    ("lock", "M5,11 H19 A2,2 0 0 1 21,13 V20 A2,2 0 0 1 19,22 H5 A2,2 0 0 1 3,20 V13 A2,2 0 0 1 5,11 Z M7,11 V7 a5,5 0 0 1 10,0 v4"),
    ("timer", "M10,2 L14,2 M12,14 L15,11 M4,14 A8,8 0 1 0 20,14 A8,8 0 1 0 4,14 Z"),
    ("loader-circle", "M21,12 a9,9 0 1 1 -6.219,-8.56"),
    ("download", "M12,15 V3 M21,15 v4 a2,2 0 0 1 -2,2 H5 a2,2 0 0 1 -2,-2 v-4 M7,10 l5,5 l5,-5"),
    ("flag", "M4,22 V4 a1,1 0 0 1 0.4,-0.8 A6,6 0 0 1 8,2 c3,0 5,2 7.333,2 q2,0 3.067,-0.8 A1,1 0 0 1 20,4 v10 a1,1 0 0 1 -0.4,0.8 A6,6 0 0 1 16,16 c-3,0 -5,-2 -8,-2 a6,6 0 0 0 -4,1.528"),
    ("activity", "M22,12 h-2.48 a2,2 0 0 0 -1.93,1.46 l-2.35,8.36 a0.25,0.25 0 0 1 -0.48,0 L9.24,2.18 a0.25,0.25 0 0 0 -0.48,0 l-2.35,8.36 A2,2 0 0 1 4.49,12 H2"),
    ("triangle-exclamation-point", "M21.73,18 l-8,-14 a2,2 0 0 0 -3.48,0 l-8,14 A2,2 0 0 0 4,21 h16 a2,2 0 0 0 1.73,-3 M12,9 v4 M12,17 h0.01"),
    ("search", "M21,21 l-4.34,-4.34 M3,11 A8,8 0 1 0 19,11 A8,8 0 1 0 3,11 Z"),
    ("delete", "M10,5 a2,2 0 0 0 -1.344,0.519 l-6.328,5.74 a1,1 0 0 0 0,1.481 l6.328,5.741 A2,2 0 0 0 10,19 h10 a2,2 0 0 0 2,-2 V7 a2,2 0 0 0 -2,-2 Z M12,9 l6,6 M18,9 l-6,6"),
    ("space", "M22,17 v1 c0,0.5 -0.5,1 -1,1 H3 c-0.5,0 -1,-0.5 -1,-1 v-1"),
    ("rotate-ccw-clock", "M3,12 a9,9 0 1 0 9,-9 a9.75,9.75 0 0 0 -6.74,2.74 L3,8 M3,3 v5 h5 M12,7 v5 l4,2"),
];

pub fn path(name: &str) -> Option<&'static str> {
    PATHS.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
}

pub type Point = [f32; 2];

const CURVE_STEPS: usize = 10;
const ARC_DEGREES: f32 = 12.0;

pub fn flatten(d: &str) -> Option<Vec<Vec<Point>>> {
    let mut p = Parser { s: d.as_bytes(), i: 0 };
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut line: Vec<Point> = Vec::new();
    let (mut cur, mut start): (Point, Point) = ([0.0; 2], [0.0; 2]);
    let mut last_cubic: Option<Point> = None;
    let mut last_quad: Option<Point> = None;
    let mut cmd = 0u8;
    loop {
        p.space();
        if p.done() {
            break;
        }
        let c = p.s[p.i];
        if c.is_ascii_alphabetic() {
            cmd = c;
            p.i += 1;
        } else if cmd == 0 {
            return None;
        } else if cmd == b'M' {
            cmd = b'L';
        } else if cmd == b'm' {
            cmd = b'l';
        }
        let rel = cmd.is_ascii_lowercase();
        let at = |q: Point, cur: Point| if rel { [cur[0] + q[0], cur[1] + q[1]] } else { q };
        let (mut cubic, mut quad) = (None, None);
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let q = at(p.pair()?, cur);
                if line.len() > 1 {
                    lines.push(std::mem::take(&mut line));
                }
                line.clear();
                line.push(q);
                (cur, start) = (q, q);
            }
            b'L' => {
                cur = at(p.pair()?, cur);
                line.push(cur);
            }
            b'H' => {
                let x = p.number()?;
                cur = [if rel { cur[0] + x } else { x }, cur[1]];
                line.push(cur);
            }
            b'V' => {
                let y = p.number()?;
                cur = [cur[0], if rel { cur[1] + y } else { y }];
                line.push(cur);
            }
            b'C' | b'S' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'C') {
                    at(p.pair()?, cur)
                } else {
                    last_cubic.map_or(cur, |k| [2.0 * cur[0] - k[0], 2.0 * cur[1] - k[1]])
                };
                let c2 = at(p.pair()?, cur);
                let end = at(p.pair()?, cur);
                for k in 1..=CURVE_STEPS {
                    let t = k as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    line.push([
                        w[0] * cur[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * end[0],
                        w[0] * cur[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * end[1],
                    ]);
                }
                cubic = Some(c2);
                cur = end;
            }
            b'Q' | b'T' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'Q') {
                    at(p.pair()?, cur)
                } else {
                    last_quad.map_or(cur, |k| [2.0 * cur[0] - k[0], 2.0 * cur[1] - k[1]])
                };
                let end = at(p.pair()?, cur);
                for k in 1..=CURVE_STEPS {
                    let t = k as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    line.push([
                        u * u * cur[0] + 2.0 * u * t * c1[0] + t * t * end[0],
                        u * u * cur[1] + 2.0 * u * t * c1[1] + t * t * end[1],
                    ]);
                }
                quad = Some(c1);
                cur = end;
            }
            b'A' => {
                let (rx, ry, rotation) = (p.number()?, p.number()?, p.number()?);
                let (large, sweep) = (p.flag()?, p.flag()?);
                let end = at(p.pair()?, cur);
                arc(&mut line, cur, end, [rx, ry], rotation, large, sweep);
                cur = end;
            }
            b'Z' => {
                if line.len() > 1 && line.last() != Some(&start) {
                    line.push(start);
                }
                cur = start;
                if line.len() > 1 {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(start);
            }
            _ => return None,
        }
        last_cubic = cubic;
        last_quad = quad;
    }
    if line.len() > 1 {
        lines.push(line);
    }
    Some(lines)
}

fn arc(line: &mut Vec<Point>, from: Point, to: Point, r: [f32; 2], rotation: f32, large: bool, sweep: bool) {
    let (mut rx, mut ry) = (r[0].abs(), r[1].abs());
    if rx < 1e-6 || ry < 1e-6 || (from[0] - to[0]).abs() + (from[1] - to[1]).abs() < 1e-6 {
        line.push(to);
        return;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let grow = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if grow > 1.0 {
        rx *= grow.sqrt();
        ry *= grow.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den).max(0.0).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (from[0] + to[0]) / 2.0, sin * cx1 + cos * cy1 + (from[1] + to[1]) / 2.0);
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - start;
    let full = std::f32::consts::TAU;
    if sweep && delta < 0.0 {
        delta += full;
    } else if !sweep && delta > 0.0 {
        delta -= full;
    }
    let n = ((delta.abs().to_degrees() / ARC_DEGREES).ceil() as usize).max(2);
    for i in 1..=n {
        let t = start + delta * i as f32 / n as f32;
        let (ex, ey) = (rx * t.cos(), ry * t.sin());
        line.push(if i == n { to } else { [cos * ex - sin * ey + cx, sin * ex + cos * ey + cy] });
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn done(&self) -> bool {
        self.i >= self.s.len()
    }

    fn space(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b',' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn number(&mut self) -> Option<f32> {
        self.space();
        let begin = self.i;
        let s = self.s;
        if self.i < s.len() && matches!(s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while self.i < s.len() {
            match s[self.i] {
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                _ => break,
            }
            self.i += 1;
        }
        if self.i < s.len() && digits && matches!(s[self.i], b'e' | b'E') {
            let mark = self.i;
            self.i += 1;
            if self.i < s.len() && matches!(s[self.i], b'-' | b'+') {
                self.i += 1;
            }
            let from = self.i;
            while self.i < s.len() && s[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == from {
                self.i = mark;
            }
        }
        if !digits {
            self.i = begin;
            return None;
        }
        std::str::from_utf8(&s[begin..self.i]).ok()?.parse().ok()
    }

    fn pair(&mut self) -> Option<Point> {
        Some([self.number()?, self.number()?])
    }

    fn flag(&mut self) -> Option<bool> {
        self.space();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
}
