// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Default)]
pub struct RowPlan {
    runs: Box<[(usize, usize, usize)]>,
    body_width: usize,
}

impl RowPlan {
    pub fn new(width: u32, element_bytes: usize, mut column: impl FnMut(u32) -> usize) -> Self {
        if width == 0 {
            return Self::default();
        }
        let mut runs = Vec::new();
        let mut first_tiled = column(0);
        let mut first_linear = 0;
        for x in 1..width {
            let tiled = column(x);
            let linear = x as usize * element_bytes;
            if first_tiled.checked_add(linear - first_linear) != Some(tiled) {
                runs.push((first_tiled, first_linear, linear - first_linear));
                first_tiled = tiled;
                first_linear = linear;
            }
        }
        let body_width = runs.first().map_or(0, |run| run.2);
        let body_width = if runs.iter().all(|run| run.2 == body_width) {
            body_width
        } else {
            0
        };
        runs.push((
            first_tiled,
            first_linear,
            width as usize * element_bytes - first_linear,
        ));
        Self {
            runs: runs.into_boxed_slice(),
            body_width,
        }
    }

    #[inline]
    pub fn copy_row(&self, tiled: usize, linear: usize, mut copy: impl FnMut(usize, usize, usize)) {
        let Some((&(last_t, last_l, last_n), body)) = self.runs.split_last() else {
            return;
        };
        #[inline]
        fn body_runs<const N: usize>(
            runs: &[(usize, usize, usize)],
            t: usize,
            l: usize,
            copy: &mut impl FnMut(usize, usize, usize),
        ) {
            for &(tiled, linear, length) in runs {
                copy(t + tiled, l + linear, if N == 0 { length } else { N });
            }
        }
        match self.body_width {
            8 => body_runs::<8>(body, tiled, linear, &mut copy),
            16 => body_runs::<16>(body, tiled, linear, &mut copy),
            32 => body_runs::<32>(body, tiled, linear, &mut copy),
            _ => body_runs::<0>(body, tiled, linear, &mut copy),
        }
        copy(tiled + last_t, linear + last_l, last_n);
    }
}
