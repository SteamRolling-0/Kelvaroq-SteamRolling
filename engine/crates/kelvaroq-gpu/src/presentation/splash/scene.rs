// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const OUTLINE: [(f32, f32); 14] = [
    (941.0, 179.0),
    (684.0, 179.0),
    (425.0, 405.0),
    (496.0, 179.0),
    (292.0, 179.0),
    (82.0, 842.0),
    (274.0, 842.0),
    (336.0, 671.0),
    (271.0, 610.0),
    (529.0, 539.0),
    (384.0, 703.0),
    (527.0, 845.0),
    (825.0, 845.0),
    (547.0, 537.0),
];

pub const DEPTH: f32 = 0.5;
pub const BEVEL_THICKNESS: f32 = 0.07;
pub const BEVEL_SIZE: f32 = 0.04;
pub const BEVEL_SEGMENTS: usize = 5;

pub const FACE: f32 = 0.0;
pub const SIDE: f32 = 1.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub material: f32,
}

type V2 = (f32, f32);
type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normalize(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { [a[0] / l, a[1] / l, a[2] / l] } else { a }
}

fn area2(c: &[V2]) -> f32 {
    let n = c.len();
    (0..n).map(|i| c[(i + n - 1) % n].0 * c[i].1 - c[i].0 * c[(i + n - 1) % n].1).sum()
}

pub fn contour() -> Vec<V2> {
    let mut c: Vec<V2> = OUTLINE.iter().map(|&(x, y)| ((x - 511.5) / 300.0, -(y - 511.5) / 300.0)).collect();
    if area2(&c) > 0.0 {
        c.reverse();
    }
    c
}

fn bevel_vec(p: V2, prev: V2, next: V2) -> V2 {
    let (vpx, vpy) = (p.0 - prev.0, p.1 - prev.1);
    let (vnx, vny) = (next.0 - p.0, next.1 - p.1);
    let lp2 = vpx * vpx + vpy * vpy;
    let col = vpx * vny - vpy * vnx;
    let (tx, ty, shrink) = if col.abs() > f32::EPSILON {
        let lp = lp2.sqrt();
        let ln = (vnx * vnx + vny * vny).sqrt();
        let (psx, psy) = (prev.0 - vpy / lp, prev.1 + vpx / lp);
        let (nsx, nsy) = (next.0 - vny / ln, next.1 + vnx / ln);
        let sf = ((nsx - psx) * vny - (nsy - psy) * vnx) / col;
        let (tx, ty) = (psx + vpx * sf - p.0, psy + vpy * sf - p.1);
        let l2 = tx * tx + ty * ty;
        if l2 <= 2.0 {
            return (tx, ty);
        }
        (tx, ty, (l2 / 2.0).sqrt())
    } else {
        let same = if vpx > f32::EPSILON {
            vnx > f32::EPSILON
        } else if vpx < -f32::EPSILON {
            vnx < -f32::EPSILON
        } else {
            vpy.signum() == vny.signum()
        };
        if same { (-vpy, vpx, lp2.sqrt()) } else { (vpx, vpy, (lp2 / 2.0).sqrt()) }
    };
    (tx / shrink, ty / shrink)
}

fn rings() -> Vec<(f32, f32)> {
    let step = |b: usize| {
        let t = b as f32 / BEVEL_SEGMENTS as f32 * std::f32::consts::FRAC_PI_2;
        (BEVEL_THICKNESS * t.cos(), BEVEL_SIZE * t.sin())
    };
    let mut r = Vec::new();
    for b in 0..BEVEL_SEGMENTS {
        let (z, s) = step(b);
        r.push((-z, s));
    }
    r.push((0.0, BEVEL_SIZE));
    r.push((DEPTH, BEVEL_SIZE));
    for b in (0..BEVEL_SEGMENTS).rev() {
        let (z, s) = step(b);
        r.push((DEPTH + z, s));
    }
    r
}

pub fn triangulate(poly: &[V2]) -> Vec<[usize; 3]> {
    let ccw = area2(poly) > 0.0;
    let mut left: Vec<usize> = (0..poly.len()).collect();
    let mut out = Vec::new();
    let turn = |a: V2, b: V2, c: V2| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let inside = |p: V2, a: V2, b: V2, c: V2| {
        let (d1, d2, d3) = (turn(a, b, p), turn(b, c, p), turn(c, a, p));
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    };
    let mut guard = 0;
    while left.len() > 3 && guard < 10_000 {
        guard += 1;
        let n = left.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            let t = turn(a, b, c);
            let convex = if ccw { t > 0.0 } else { t < 0.0 };
            if !convex {
                continue;
            }
            if left.iter().any(|&j| j != ia && j != ib && j != ic && inside(poly[j], a, b, c)) {
                continue;
            }
            out.push([ia, ib, ic]);
            left.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if left.len() == 3 {
        out.push([left[0], left[1], left[2]]);
    }
    out
}

pub fn mark() -> Vec<Vertex> {
    let c = contour();
    let n = c.len();
    let moves: Vec<V2> = (0..n).map(|i| bevel_vec(c[i], c[(i + n - 1) % n], c[(i + 1) % n])).collect();
    let rings = rings();
    let ring = |k: usize, i: usize| -> V3 {
        let (z, s) = rings[k];
        [c[i].0 + moves[i].0 * s, c[i].1 + moves[i].1 * s, z]
    };
    let mut tris: Vec<([V3; 3], V3, f32)> = Vec::new();
    let last = rings.len() - 1;
    for t in triangulate(&c) {
        let back = [ring(last, t[0]), ring(last, t[1]), ring(last, t[2])];
        let front = [ring(0, t[0]), ring(0, t[1]), ring(0, t[2])];
        tris.push((back, [0.0, 0.0, 1.0], FACE));
        tris.push((front, [0.0, 0.0, -1.0], FACE));
    }
    for k in 0..last {
        let (z0, z1) = (rings[k].0, rings[k + 1].0);
        let zs = if z1 <= 0.0 && z0 < 0.0 {
            -1.0
        } else if z0 >= DEPTH && z1 > DEPTH {
            1.0
        } else {
            0.0
        };
        for i in 0..n {
            let j = (i + 1) % n;
            let (dx, dy) = (c[j].0 - c[i].0, c[j].1 - c[i].1);
            let out = normalize([-dy, dx, zs]);
            let (a, b, cc, d) = (ring(k, i), ring(k, j), ring(k + 1, j), ring(k + 1, i));
            for tri in [[a, b, d], [b, cc, d]] {
                let mut normal = normalize(cross(sub(tri[1], tri[0]), sub(tri[2], tri[0])));
                if dot(normal, out) < 0.0 {
                    normal = [-normal[0], -normal[1], -normal[2]];
                }
                tris.push((tri, normal, SIDE));
            }
        }
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (p, _, _) in &tris {
        for v in p {
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
        }
    }
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    tris.iter()
        .flat_map(|(p, normal, material)| p.map(|v| Vertex { pos: sub(v, mid), normal: *normal, material: *material }))
        .collect()
}

pub type Mat = [f32; 16];

pub fn identity() -> Mat {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

pub fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut m = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    m
}

pub fn translate(x: f32, y: f32, z: f32) -> Mat {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

pub fn scale(s: f32) -> Mat {
    let mut m = identity();
    m[0] = s;
    m[5] = s;
    m[10] = s;
    m
}

pub fn rot_x(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[5] = c;
    m[6] = s;
    m[9] = -s;
    m[10] = c;
    m
}

pub fn rot_y(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[2] = -s;
    m[8] = s;
    m[10] = c;
    m
}

pub fn rot_z(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[1] = s;
    m[4] = -s;
    m[5] = c;
    m
}

pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32, shift: f32) -> Mat {
    let f = 1.0 / (fov_y / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[9] = -shift;
    m[10] = far / (near - far);
    m[11] = -1.0;
    m[14] = near * far / (near - far);
    m
}

pub const CAMERA_Z: f32 = 7.4;
pub const FOV_Y: f32 = 41.0 * std::f32::consts::PI / 180.0;
pub const SHIFT: f32 = 0.2;

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub scale: f32,
    pub rig_y: f32,
    pub rot: [f32; 3],
    pub glow: f32,
}

pub fn pose(t: f32, pointer: (f32, f32)) -> Pose {
    let x = (t / 1.6).clamp(0.0, 1.0);
    let intro = 1.0 - (1.0 - x).powi(3);
    Pose {
        scale: 0.55 + 0.45 * intro,
        rig_y: (t * 0.9).sin() * 0.07,
        rot: [
            (t * 0.37).sin() * 0.12 + pointer.1 * 0.18,
            (1.0 - intro) * -1.4 + (t * 0.55).sin() * 0.42 + pointer.0 * 0.3,
            (t * 0.23).sin() * 0.03,
        ],
        glow: 0.75 + (t * 1.3).sin() * 0.2,
    }
}

impl Pose {
    pub fn model(&self) -> Mat {
        let r = mul(&mul(&rot_x(self.rot[0]), &rot_y(self.rot[1])), &rot_z(self.rot[2]));
        mul(&mul(&translate(0.0, self.rig_y, 0.0), &scale(self.scale)), &r)
    }

    pub fn glow_quad(&self) -> ([f32; 3], f32) {
        ([0.0, self.rig_y, -1.2 * self.scale], 4.4 * self.scale)
    }
}

pub fn view_projection(aspect: f32) -> Mat {
    mul(&perspective(FOV_Y, aspect, 0.1, 100.0, SHIFT), &translate(0.0, 0.0, -CAMERA_Z))
}
