// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::address::LevelMap;
use super::{Dimension, Error, Layout, Mip};

trait Transfer {
    fn fixed<const N: usize>(&mut self, tiled: usize, linear: usize);
    fn span(&mut self, tiled: usize, linear: usize, len: usize);
}

struct ToRows<'a> {
    tiled: &'a [u8],
    linear: &'a mut [u8],
}

struct ToTiles<'a> {
    tiled: &'a mut [u8],
    linear: &'a [u8],
}

impl Transfer for ToRows<'_> {
    #[inline(always)]
    fn fixed<const N: usize>(&mut self, tiled: usize, linear: usize) {
        self.linear[linear..linear + N].copy_from_slice(&self.tiled[tiled..tiled + N]);
    }

    #[inline(always)]
    fn span(&mut self, tiled: usize, linear: usize, len: usize) {
        self.linear[linear..linear + len].copy_from_slice(&self.tiled[tiled..tiled + len]);
    }
}

impl Transfer for ToTiles<'_> {
    #[inline(always)]
    fn fixed<const N: usize>(&mut self, tiled: usize, linear: usize) {
        self.tiled[tiled..tiled + N].copy_from_slice(&self.linear[linear..linear + N]);
    }

    #[inline(always)]
    fn span(&mut self, tiled: usize, linear: usize, len: usize) {
        self.tiled[tiled..tiled + len].copy_from_slice(&self.linear[linear..linear + len]);
    }
}

impl Layout {
    pub fn detile(
        &self,
        tiled: &[u8],
        mip: u32,
        slice: u32,
        linear: &mut [u8],
        row_pitch: usize,
        depth_pitch: usize,
    ) -> Result<(), Error> {
        let plain = Plain { len: linear.len(), row_pitch, depth_pitch };
        self.plan_walk(mip, slice, tiled.len(), plain, &mut Vec::new())?.dispatch(&mut ToRows { tiled, linear });
        Ok(())
    }

    pub fn tile(
        &self,
        tiled: &mut [u8],
        mip: u32,
        slice: u32,
        linear: &[u8],
        row_pitch: usize,
        depth_pitch: usize,
    ) -> Result<(), Error> {
        let plain = Plain { len: linear.len(), row_pitch, depth_pitch };
        self.plan_walk(mip, slice, tiled.len(), plain, &mut Vec::new())?.dispatch(&mut ToTiles { tiled, linear });
        Ok(())
    }

    fn first_copied_slice(&self, slice: u32) -> Result<u32, Error> {
        let first = match self.desc.dimension {
            Dimension::Tex3d => (slice == 0).then_some(0),
            _ => Some(slice),
        };
        first.filter(|&first| first < self.slices).ok_or(Error::Invalid)
    }

    pub fn check_detile(
        &self,
        mip: u32,
        slice: u32,
        tiled_len: usize,
        len: usize,
        row_pitch: usize,
        depth_pitch: usize,
    ) -> Result<(), Error> {
        self.check_copy(mip, slice, tiled_len, Plain { len, row_pitch, depth_pitch })?;
        Ok(())
    }

    pub fn detile_reusing(
        &self,
        tiled: &[u8],
        subresource: (u32, u32),
        linear: &mut [u8],
        pitches: (usize, usize),
        columns: &mut Vec<u64>,
    ) -> Result<(), Error> {
        let (mip, slice) = subresource;
        let (row_pitch, depth_pitch) = pitches;
        let plain = Plain { len: linear.len(), row_pitch, depth_pitch };
        self.plan_walk(mip, slice, tiled.len(), plain, columns)?
            .dispatch(&mut ToRows { tiled, linear });
        Ok(())
    }

    fn check_copy(&self, mip: u32, slice: u32, tiled_len: usize, plain: Plain) -> Result<(&Mip, u32), Error> {
        let level = self.level(mip)?;
        let first = self.first_copied_slice(slice)?;
        self.require_addresses()?;
        let element_bytes = self.desc.element_bytes as usize;
        let row_bytes = (level.width as usize).checked_mul(element_bytes);
        let fits = self.bytes_from(mip) <= tiled_len as u64 && row_bytes.is_some_and(|row| plain.holds(level, row));
        if !fits {
            return Err(Error::TooSmall);
        }
        Ok((level, first))
    }

    fn plan_walk<'a>(
        &'a self,
        mip: u32,
        slice: u32,
        tiled_len: usize,
        plain: Plain,
        columns: &'a mut Vec<u64>,
    ) -> Result<Walk<'a>, Error> {
        let (level, first) = self.check_copy(mip, slice, tiled_len, plain)?;
        let element_bytes = self.desc.element_bytes as usize;
        let map = LevelMap::new(self, level);
        let run = map.run(level.width, self.desc.element_bytes).max(1);
        let whole = level.width / run;
        let short = (level.width % run) as usize;
        columns.clear();
        columns.extend((0..whole).map(|k| map.column(k * run)));
        Ok(Walk {
            level,
            map,
            first,
            plain,
            columns,
            run_bytes: run as usize * element_bytes,
            rest: (map.column(whole * run), short * element_bytes),
        })
    }
}

#[derive(Clone, Copy)]
struct Plain {
    len: usize,
    row_pitch: usize,
    depth_pitch: usize,
}

impl Plain {
    fn holds(&self, level: &Mip, row_bytes: usize) -> bool {
        let last_slice = (level.depth as usize).checked_sub(1).and_then(|z| z.checked_mul(self.depth_pitch));
        let last_row = (level.height as usize).checked_sub(1).and_then(|y| y.checked_mul(self.row_pitch));
        let Some(span) = last_row.and_then(|start| start.checked_add(row_bytes)) else {
            return false;
        };
        static CHECK: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::env::var_os("KELVAROQ_VOLUME_PITCH").is_some_and(|v| v == "1")
        });
        row_bytes <= self.row_pitch
            && (level.depth <= 1 || self.depth_pitch >= span || !*CHECK)
            && last_slice.and_then(|start| start.checked_add(span)).is_some_and(|end| end <= self.len)
    }
}

struct Walk<'a> {
    level: &'a Mip,
    map: LevelMap,
    first: u32,
    plain: Plain,
    columns: &'a [u64],
    run_bytes: usize,
    rest: (u64, usize),
}

impl Walk<'_> {
    fn dispatch<T: Transfer>(&self, transfer: &mut T) {
        match self.run_bytes {
            4 => self.rows::<4, T>(transfer),
            8 => self.rows::<8, T>(transfer),
            16 => self.rows::<16, T>(transfer),
            32 => self.rows::<32, T>(transfer),
            _ => self.rows::<0, T>(transfer),
        }
    }

    fn rows<const N: usize, T: Transfer>(&self, transfer: &mut T) {
        for z in 0..self.level.depth {
            let (start, inner) = self.map.slice(self.first + z);
            let plane = z as usize * self.plain.depth_pitch;
            for y in 0..self.level.height {
                let row = start + self.map.row(y, inner);
                let mut linear = plane + y as usize * self.plain.row_pitch;
                for &column in self.columns {
                    let tiled = (row + column) as usize;
                    if N == 0 {
                        transfer.span(tiled, linear, self.run_bytes);
                    } else {
                        transfer.fixed::<N>(tiled, linear);
                    }
                    linear += self.run_bytes;
                }
                if self.rest.1 > 0 {
                    transfer.span((row + self.rest.0) as usize, linear, self.rest.1);
                }
            }
        }
    }
}
