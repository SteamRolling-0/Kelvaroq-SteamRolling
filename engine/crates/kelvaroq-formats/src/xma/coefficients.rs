// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Error;
use super::bitstream::FrameReader;
use super::facts::RUN_LEVEL_FIRST;
use super::tables::Tables;

const RUN_ESCAPE: usize = 0;
const RUN_END: usize = 1;
const LARGE_SINGLE: u32 = 100;

pub(super) struct CoefficientLayout {
    pub(super) vectors: usize,
    pub(super) counted: bool,
    pub(super) escape_bits: u32,
}

pub(super) fn read_coefficients(
    reader: &mut FrameReader,
    tables: &Tables,
    layout: &CoefficientLayout,
    out: &mut [f32],
) -> Result<(), Error> {
    let table = usize::from(reader.bit());
    let length = out.len();
    let zeros_allowed = length >> 8;
    let mut at = 0;
    let mut zeros = 0;
    let mut sparse = false;
    while (layout.counted || !sparse) && at + 3 < layout.vectors {
        for value in read_vector(reader, tables) {
            out[at] = if value == 0 {
                zeros += 1;
                sparse |= zeros > zeros_allowed;
                0.0
            } else {
                zeros = 0;
                let magnitude = value as f32;
                if reader.bit() { magnitude } else { -magnitude }
            };
            at += 1;
        }
        if reader.overread() {
            return Err(Error("vector coefficients"));
        }
    }
    if at < length {
        out[at..].fill(0.0);
        read_runs(reader, tables, table, layout.escape_bits, at, out)?;
    }
    Ok(())
}

fn read_vector(reader: &mut FrameReader, tables: &Tables) -> [u32; 4] {
    if let Some(&row) = tables
        .four_value_rows
        .get(tables.four_values.decode(reader))
    {
        return row;
    }
    let mut values = [0u32; 4];
    for pair in values.chunks_exact_mut(2) {
        if let Some(row) = tables.two_value_rows.get(tables.two_values.decode(reader)) {
            pair.copy_from_slice(row);
            continue;
        }
        for value in pair {
            let single = tables.single_values.decode(reader) as u32;
            *value = if single == LARGE_SINGLE {
                single + reader.large_value()
            } else {
                single
            };
        }
    }
    values
}

fn read_runs(
    reader: &mut FrameReader,
    tables: &Tables,
    table: usize,
    escape_bits: u32,
    first: usize,
    out: &mut [f32],
) -> Result<(), Error> {
    let wrap = out.len() - 1;
    let code = &tables.coefficient_runs[table];
    let levels = &tables.coefficient_run_levels[table];
    let mut at = first;
    while at < out.len() {
        let value = match code.decode(reader) {
            RUN_END => break,
            RUN_ESCAPE => {
                let magnitude = reader.large_value() as i32;
                let Some(skip) = escape_skip(reader, escape_bits) else {
                    break;
                };
                at += skip;
                (if reader.bit() { magnitude } else { -magnitude }) as f32
            }
            symbol => {
                let (skip, level) = levels[symbol - RUN_LEVEL_FIRST];
                at += skip;
                if reader.bit() { level } else { -level }
            }
        };
        out[at & wrap] = value;
        if reader.overread() {
            return Err(Error("run level coefficients"));
        }
        at += 1;
    }
    Ok(())
}

fn escape_skip(reader: &mut FrameReader, escape_bits: u32) -> Option<usize> {
    if !reader.bit() {
        Some(0)
    } else if !reader.bit() {
        Some(reader.read(2) as usize + 1)
    } else if reader.bit() {
        None
    } else {
        Some(reader.read(escape_bits) as usize + 4)
    }
}
