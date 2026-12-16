// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) type M4 = [[f64; 4]; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub(crate) to_world: M4,
    pub(crate) from_world: M4,
    pub(crate) to_clip: M4,
    pub(crate) fov: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Turn {
    pub(crate) heading: f64,
    pub(crate) pitch: f64,
    pub(crate) moved: f64,
}

impl Turn {
    pub(crate) fn angle(&self) -> f64 {
        self.heading.hypot(self.pitch)
    }
}

const MOST_ELEVATION: f64 = 1.48;

fn row(m: &M4, i: usize) -> [f64; 3] {
    [m[i][0], m[i][1], m[i][2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        a[j] * b[k] - a[k] * b[j]
    })
}

fn rotate(v: [f64; 3], k: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let kv = cross(k, v);
    let along = dot(k, v) * (1.0 - c);
    std::array::from_fn(|i| v[i] * c + kv[i] * s + k[i] * along)
}

fn forward(p: &Pose) -> [f64; 3] {
    row(&p.to_world, 2).map(|v| -v)
}

fn heading_of(f: [f64; 3]) -> f64 {
    f[1].atan2(f[0])
}

fn elevation_of(f: [f64; 3]) -> f64 {
    f[2].atan2(f[0].hypot(f[1]))
}

pub(crate) fn turn_between(from: &Pose, to: &Pose) -> Turn {
    let (a, b) = (forward(from), forward(to));
    let mut heading = heading_of(b) - heading_of(a);
    if heading > std::f64::consts::PI {
        heading -= std::f64::consts::TAU;
    } else if heading < -std::f64::consts::PI {
        heading += std::f64::consts::TAU;
    }
    let (pa, pb) = (row(&from.to_world, 3), row(&to.to_world, 3));
    let moved = (0..3).map(|i| (pb[i] - pa[i]).powi(2)).sum::<f64>().sqrt();
    Turn {
        heading,
        pitch: elevation_of(b) - elevation_of(a),
        moved,
    }
}

pub(crate) fn from_rows(
    right: [f64; 3],
    up: [f64; 3],
    back: [f64; 3],
    at: [f64; 3],
    to_clip: M4,
    fov: f64,
) -> Pose {
    let axes = [right, up, back];
    let to_world: M4 = std::array::from_fn(|r| {
        let (v, w) = if r < 3 { (axes[r], 0.0) } else { (at, 1.0) };
        [v[0], v[1], v[2], w]
    });
    let from_world: M4 = std::array::from_fn(|r| {
        if r < 3 {
            [axes[0][r], axes[1][r], axes[2][r], 0.0]
        } else {
            let along = axes.map(|a| -dot(at, a));
            [along[0], along[1], along[2], 1.0]
        }
    });
    Pose {
        to_world,
        from_world,
        to_clip,
        fov,
    }
}

pub(crate) fn turned(p: &Pose, heading: f64, pitch: f64) -> Pose {
    const UP: [f64; 3] = [0.0, 0.0, 1.0];
    let axes = [
        row(&p.to_world, 0),
        row(&p.to_world, 1),
        row(&p.to_world, 2),
    ]
    .map(|a| rotate(a, UP, heading));
    let elevation = elevation_of(axes[2].map(|v| -v));
    let bound = MOST_ELEVATION.max(elevation.abs());
    let pitch = (elevation + pitch).clamp(-bound, bound) - elevation;
    let [right, up, back] = axes.map(|a| rotate(a, axes[0], pitch));
    from_rows(right, up, back, row(&p.to_world, 3), p.to_clip, p.fov)
}

pub(crate) fn rows(m: &M4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4] as f32)
}

pub(crate) fn clamp_turn(turn: [f64; 2], limit: f64) -> [f64; 2] {
    let size = turn[0].hypot(turn[1]);
    if !size.is_finite() || size < 1e-12 || limit <= 0.0 {
        return [0.0; 2];
    }
    let knee = 0.75 * limit;
    let kept = if size <= knee {
        size
    } else {
        let over = size - knee;
        let span = limit - knee;
        knee + span * over / (over + span)
    };
    turn.map(|v| v * kept / size)
}

pub(crate) fn shift_pixels(heading: f64, fov: f64, aspect: f64, width: u32) -> f64 {
    let half = ((fov / 2.0).tan() * aspect).max(1e-6);
    f64::from(width) / 2.0 * heading.abs().tan() / half
}
