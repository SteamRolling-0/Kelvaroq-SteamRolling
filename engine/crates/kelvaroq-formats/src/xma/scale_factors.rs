// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Error;
use super::bands::BandLayout;
use super::bitstream::FrameReader;
use super::decoder::ChannelState;
use super::facts::RUN_LEVEL_FIRST;
use super::tables::Tables;

const RUN_ESCAPE: usize = 0;
const RUN_END: usize = 1;
const DIFFERENCE_ZERO: i32 = 60;
const FRESH_BASE: i32 = 45;

impl ChannelState {
    pub(super) fn read_scale_factors(
        &mut self,
        reader: &mut FrameReader,
        refreshed: &mut bool,
        subframe: usize,
        size: usize,
        layout: &BandLayout,
        tables: &Tables,
    ) -> Result<usize, Error> {
        let target = 1 - self.current_set;
        let bands = layout.count(size);
        if *refreshed {
            let [first, second] = &mut self.factor_sets;
            let (source, destination) = if target == 1 {
                (first, second)
            } else {
                (second, first)
            };
            let sources = layout.source_bands(size, self.current_set_size);
            for (value, &band) in destination.iter_mut().zip(sources) {
                *value = source[usize::from(band)];
            }
        }
        if subframe != 0 && !reader.bit() {
            return Ok(target);
        }
        let set = &mut self.factor_sets[target];
        if *refreshed {
            update_runs(reader, &mut set[..bands], tables)?;
        } else {
            self.factor_step = reader.read(2) as i32 + 1;
            let mut value = FRESH_BASE / self.factor_step;
            for factor in &mut set[..bands] {
                value += tables.scale_differences.decode(reader) as i32 - DIFFERENCE_ZERO;
                *factor = value;
            }
        }
        self.current_set = target;
        self.current_set_size = size;
        *refreshed = true;
        Ok(target)
    }
}

fn update_runs(
    reader: &mut FrameReader,
    factors: &mut [i32],
    tables: &Tables,
) -> Result<(), Error> {
    let mut band = 0;
    while band < factors.len() {
        let (skip, level, positive) = match tables.scale_runs.decode(reader) {
            RUN_END => break,
            RUN_ESCAPE => {
                let packed = reader.read(14);
                (
                    (packed & 0x3F) as usize >> 1,
                    (packed >> 6) as i32,
                    packed & 1 == 1,
                )
            }
            symbol => {
                let (skip, level) = tables.scale_run_levels[symbol - RUN_LEVEL_FIRST];
                (skip, level, reader.bit())
            }
        };
        band += skip;
        let Some(factor) = factors.get_mut(band) else {
            return Err(Error("scale factor run"));
        };
        *factor = factor.wrapping_add(if positive { level } else { -level });
        band += 1;
    }
    Ok(())
}
