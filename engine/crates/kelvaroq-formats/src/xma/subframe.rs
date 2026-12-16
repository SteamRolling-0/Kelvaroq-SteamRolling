// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bands::MAX_BANDS;
use super::bitstream::FrameReader;
use super::coefficients::{CoefficientLayout, read_coefficients};
use super::decoder::{FrameDecoder, OVERLAP, Workspace};
use super::frame::{Progress, Subframe, floor_log2};
use super::{Error, SAMPLES_PER_FRAME};

const BASE_STEP: i32 = 90;
const UNMIXED_GAIN: f32 = 181.0 / 128.0;

struct StereoMix {
    active: bool,
    mixed: [bool; MAX_BANDS],
}

struct SideInfo {
    vectors: [usize; 2],
    counted: bool,
    steps: [i32; 2],
    sets: [usize; 2],
}

impl FrameDecoder {
    pub(super) fn read_subframe(
        &mut self,
        reader: &mut FrameReader,
        subframe: &Subframe,
        progress: &mut [Progress; 2],
    ) -> Result<(), Error> {
        let length = subframe.length;
        skip_fill(reader)?;
        let bands = self.layout.count(subframe.size);
        let mix = StereoMix::read(reader, self.stereo, subframe.count, bands)?;
        let mut sends = [false; 2];
        for channel in subframe.channels() {
            sends[channel] = reader.bit();
        }
        let at = subframe.offset + OVERLAP;
        if sends.contains(&true) {
            let side = self.read_side_info(reader, subframe, progress)?;
            self.read_channel_coefficients(reader, subframe, sends, &side)?;
            if mix.active {
                let edges = self.layout.edges(subframe.size);
                mix.apply(&mut self.workspace.coefficients, edges, length);
            }
            self.synthesize(subframe, &side, at);
        } else {
            for channel in subframe.channels() {
                self.states[channel].samples[at..at + length].fill(0.0);
            }
        }
        for channel in subframe.channels() {
            let state = &mut self.states[channel];
            let width = usize::from(state.previous_block).min(length);
            let start = at - width / 2;
            self.tables
                .spectrum
                .overlap(&mut state.samples[start..start + width]);
            state.previous_block = length as u16;
        }
        for channel in subframe.channels() {
            let place = &mut progress[channel];
            if place.next >= self.states[channel].subframes {
                return Err(Error("subframe overrun"));
            }
            place.next += 1;
        }
        if reader.overread() {
            return Err(Error("subframe overread"));
        }
        Ok(())
    }

    fn read_side_info(
        &mut self,
        reader: &mut FrameReader,
        subframe: &Subframe,
        progress: &mut [Progress; 2],
    ) -> Result<SideInfo, Error> {
        let counted = reader.bit();
        let mut vectors = [subframe.length; 2];
        if counted {
            let width = floor_log2(subframe.length.div_ceil(4)) + 1;
            for channel in subframe.channels() {
                let groups = reader.read(width) as usize;
                if groups * 4 > subframe.length {
                    return Err(Error("vector coefficient count"));
                }
                vectors[channel] = groups * 4;
            }
        }
        let steps = read_steps(reader, subframe);
        let mut sets = [0; 2];
        for channel in subframe.channels() {
            let place = &mut progress[channel];
            sets[channel] = self.states[channel].read_scale_factors(
                reader,
                &mut place.refreshed,
                place.next,
                subframe.size,
                self.layout,
                self.tables,
            )?;
        }
        Ok(SideInfo {
            vectors,
            counted,
            steps,
            sets,
        })
    }

    fn read_channel_coefficients(
        &mut self,
        reader: &mut FrameReader,
        subframe: &Subframe,
        sends: [bool; 2],
        side: &SideInfo,
    ) -> Result<(), Error> {
        let escape_bits = floor_log2(subframe.length - 1) + 1;
        for channel in subframe.channels() {
            let out = &mut self.workspace.coefficients[channel][..subframe.length];
            if sends[channel] && reader.position() < reader.limit() {
                let vectors = side.vectors[channel];
                let coding = CoefficientLayout {
                    vectors,
                    counted: side.counted,
                    escape_bits,
                };
                read_coefficients(reader, self.tables, &coding, out)?;
            } else {
                out.fill(0.0);
            }
        }
        Ok(())
    }

    fn synthesize(&mut self, subframe: &Subframe, side: &SideInfo, at: usize) {
        let length = subframe.length;
        let edges = self.layout.edges(subframe.size);
        let tables = self.tables;
        let spectrum_tables = &tables.spectrum;
        let scale = (2.0f32 / length as f32) / 32768.0;
        for channel in subframe.channels() {
            let state = &mut self.states[channel];
            let factors = &state.factor_sets[side.sets[channel]][..edges.len() - 1];
            let top = factors.iter().copied().max().unwrap_or(0);
            let Workspace {
                coefficients,
                spectrum,
                points,
            } = &mut self.workspace;
            for (band, &factor) in edges.windows(2).zip(factors) {
                let below = top.wrapping_sub(factor).wrapping_mul(state.factor_step);
                let gain = spectrum_tables.gain(side.steps[channel].wrapping_sub(below));
                let range = usize::from(band[0])..usize::from(band[1]).min(length);
                let quantised = &coefficients[channel][range.clone()];
                for (value, &level) in spectrum[range].iter_mut().zip(quantised) {
                    *value = level * gain;
                }
            }
            let out = &mut state.samples[at..at + length];
            spectrum_tables.inverse_transform(&spectrum[..length], out, scale, points);
        }
    }
}

impl StereoMix {
    fn read(
        reader: &mut FrameReader,
        stereo: bool,
        members: usize,
        bands: usize,
    ) -> Result<StereoMix, Error> {
        let mut mix = StereoMix {
            active: false,
            mixed: [false; MAX_BANDS],
        };
        if !stereo {
            return Ok(mix);
        }
        if reader.bit() {
            return Err(Error("channel transform bit"));
        }
        if members < 2 {
            return Ok(mix);
        }
        if reader.bit() {
            return if reader.bit() {
                Err(Error("channel transform type"))
            } else {
                Ok(mix)
            };
        }
        mix.active = true;
        let every_band = reader.bit();
        for flag in &mut mix.mixed[..bands] {
            *flag = every_band || reader.bit();
        }
        Ok(mix)
    }

    fn apply(
        &self,
        coefficients: &mut [[f32; SAMPLES_PER_FRAME]; 2],
        edges: &[u16],
        length: usize,
    ) {
        let [left, right] = coefficients;
        for (band, &mixed) in edges.windows(2).zip(&self.mixed) {
            let range = usize::from(band[0])..usize::from(band[1]).min(length);
            for (l, r) in left[range.clone()].iter_mut().zip(&mut right[range]) {
                if mixed {
                    (*l, *r) = (*l - *r, *l + *r);
                } else {
                    *l *= UNMIXED_GAIN;
                    *r *= UNMIXED_GAIN;
                }
            }
        }
    }
}

fn skip_fill(reader: &mut FrameReader) -> Result<(), Error> {
    if reader.bit() {
        let short = reader.read(2) as usize;
        let fill = if short != 0 {
            short
        } else {
            let width = reader.read(4);
            reader.read(width) as usize + 1
        };
        reader.skip(fill);
    }
    if reader.bit() {
        Err(Error("reserved bit"))
    } else {
        Ok(())
    }
}

fn read_steps(reader: &mut FrameReader, subframe: &Subframe) -> [i32; 2] {
    let change = reader.read_signed(6);
    let mut step = BASE_STEP + change;
    if change == -32 || change == 31 {
        let mut extension = 0i32;
        let mut part = change;
        while reader.position() + 5 < reader.limit() {
            part = reader.read(5) as i32;
            if part != 31 {
                break;
            }
            extension = extension.wrapping_add(31);
        }
        let total = extension.wrapping_add(part);
        step = if change == 31 {
            step.wrapping_add(total)
        } else {
            step.wrapping_sub(total)
        };
    }
    let mut steps = [step; 2];
    if subframe.count > 1 {
        let modifier_bits = reader.read(3);
        for channel in subframe.channels() {
            if reader.bit() {
                let raise = if modifier_bits > 0 {
                    reader.read(modifier_bits) + 1
                } else {
                    1
                };
                steps[channel] = steps[channel].wrapping_add(raise as i32);
            }
        }
    }
    steps
}
