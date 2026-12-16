use super::{Camera, Inputs};
use std::sync::LazyLock;

static GUARDED: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("KELVAROQ_FG_CAMERA_GUARD")
        .ok()
        .is_none_or(|v| v.trim() != "0")
});

type Matrix = [[f32; 4]; 4];
pub(super) const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(super) struct Motion {
    pub(super) to_previous: Matrix,
    pub(super) to_current: Matrix,
    pub(super) reset: bool,
}

type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

pub(super) fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) to_world: M4,
    pub(super) from_world: M4,
    pub(super) to_clip: M4,
    pub(super) from_clip: M4,
    pub(super) near: f32,
    pub(super) far: f32,
    pub(super) fov: f32,
    pub(super) aspect: f32,
}

impl View {
    pub(super) fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        if *GUARDED
            && (inputs.render.contains(&0)
                || inputs.vectors_size.contains(&0)
                || !inputs
                    .jitter
                    .iter()
                    .chain(&inputs.vectors_scale)
                    .all(|x| x.is_finite()))
        {
            return None;
        }
        Self::project(
            camera,
            inputs.planes,
            inputs.fov,
            inputs.depth_inverted,
            *GUARDED,
        )
    }

    fn project(
        camera: &Camera,
        planes: [f32; 2],
        vertical: f32,
        inverted: bool,
        guarded: bool,
    ) -> Option<View> {
        let positive = |v: f32| v.is_finite() && v > 0.0;
        if guarded
            && (!planes.into_iter().all(positive)
                || ![
                    vertical,
                    camera.near,
                    camera.far,
                    camera.fov_degrees,
                    camera.aspect,
                ]
                .into_iter()
                .all(positive))
        {
            return None;
        }
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite())
            || (guarded && !m.iter().all(|row| row[3].is_finite()))
        {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right)
            && unit(up)
            && unit(back)
            && square(right, up)
            && square(up, back)
            && square(back, right))
        {
            return None;
        }
        let (near, far) = (
            f64::from(camera.near.min(camera.far)),
            f64::from(camera.near.max(camera.far)),
        );
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0
            && far > near
            && far.is_finite()
            && fov > 0.01
            && fov < 3.1
            && aspect > 0.1
            && aspect < 10.0)
        {
            return None;
        }
        let (least, most) = (
            f64::from(planes[0].min(planes[1])),
            f64::from(planes[0].max(planes[1])),
        );
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(vertical))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [
            [sx, 0.0, 0.0, 0.0],
            [0.0, sy, 0.0, 0.0],
            [0.0, 0.0, a, -1.0],
            [0.0, 0.0, b, 0.0],
        ];
        let from_clip = [
            [1.0 / sx, 0.0, 0.0, 0.0],
            [0.0, 1.0 / sy, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0 / b],
            [0.0, 0.0, -1.0, a / b],
        ];
        if guarded
            && ![from_world, to_clip, from_clip]
                .iter()
                .flatten()
                .flatten()
                .all(|&x| (x as f32).is_finite())
        {
            return None;
        }
        Some(View {
            to_world,
            from_world,
            to_clip,
            from_clip,
            near: near as f32,
            far: far as f32,
            fov: fov as f32,
            aspect: aspect as f32,
        })
    }

    pub(super) fn motion(&self, before: Option<View>, reset: bool) -> Option<Motion> {
        self.relative_to(before, reset, *GUARDED)
    }

    fn relative_to(&self, before: Option<View>, reset: bool, guarded: bool) -> Option<Motion> {
        let reset = reset || before.is_none();
        if guarded && reset {
            return Some(Motion {
                to_previous: IDENTITY,
                to_current: IDENTITY,
                reset,
            });
        }
        let before = before.as_ref().unwrap_or(self);
        let to_previous = single(&self.clip_to_clip_of(before));
        let to_current = single(&before.clip_to_clip_of(self));
        if guarded
            && !to_previous
                .iter()
                .chain(&to_current)
                .flatten()
                .all(|v| v.is_finite())
        {
            return None;
        }
        Some(Motion {
            to_previous,
            to_current,
            reset,
        })
    }

    fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(
            &mul(&mul(&self.from_clip, &self.to_world), &other.from_world),
            &other.to_clip,
        )
    }

    pub(super) fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}
