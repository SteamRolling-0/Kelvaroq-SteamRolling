// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bands::{BandLayout, MAX_BANDS, reference_rate};
use super::bitstream::FrameReader;
use super::spectrum::MAX_POINTS;
use super::tables::{Tables, shared};
use super::{Error, SAMPLES_PER_FRAME};

pub(super) const OVERLAP: usize = SAMPLES_PER_FRAME / 2;
const KEPT: usize = OVERLAP + SAMPLES_PER_FRAME;
pub(super) const MAX_SUBFRAMES: usize = 32;

#[derive(Clone)]
pub(super) struct ChannelState {
    pub(super) samples: [f32; KEPT],
    pub(super) previous_block: u16,
    pub(super) factor_sets: [[i32; MAX_BANDS]; 2],
    pub(super) current_set: usize,
    pub(super) current_set_size: usize,
    pub(super) factor_step: i32,
    pub(super) tiling: [u16; MAX_SUBFRAMES],
    pub(super) subframes: usize,
}

impl ChannelState {
    const START: ChannelState = ChannelState {
        samples: [0.0; KEPT],
        previous_block: SAMPLES_PER_FRAME as u16,
        factor_sets: [[0; MAX_BANDS]; 2],
        current_set: 0,
        current_set_size: 0,
        factor_step: 1,
        tiling: [0; MAX_SUBFRAMES],
        subframes: 0,
    };
}

#[derive(Clone)]
pub(super) struct Workspace {
    pub(super) coefficients: [[f32; SAMPLES_PER_FRAME]; 2],
    pub(super) spectrum: [f32; SAMPLES_PER_FRAME],
    pub(super) points: [[f64; 2]; MAX_POINTS],
}

#[derive(Clone)]
pub struct FrameDecoder {
    pub(super) tables: &'static Tables,
    pub(super) layout: &'static BandLayout,
    pub(super) stereo: bool,
    pub(super) states: [ChannelState; 2],
    pub(super) workspace: Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carry {
    pub block_len: [u16; 2],
    pub samples: Vec<i16>,
}

pub(super) fn to_pcm(value: f32) -> i16 {
    let scaled = (value * 32768.0).clamp(-32768.0, 32767.0);
    let whole = scaled as i32;
    let fraction = scaled - whole as f32;
    (whole + i32::from(fraction >= 0.5) - i32::from(fraction <= -0.5)) as i16
}

impl FrameDecoder {
    pub fn new(channels: usize, sample_rate: u32) -> FrameDecoder {
        let tables = shared();
        FrameDecoder {
            tables,
            layout: &tables.layouts[reference_rate(sample_rate)],
            stereo: channels >= 2,
            states: [ChannelState::START, ChannelState::START],
            workspace: Workspace {
                coefficients: [[0.0; SAMPLES_PER_FRAME]; 2],
                spectrum: [0.0; SAMPLES_PER_FRAME],
                points: [[0.0; 2]; MAX_POINTS],
            },
        }
    }

    pub fn channel_count(&self) -> usize {
        1 + usize::from(self.stereo)
    }

    pub fn reset(&mut self) {
        self.states.fill(ChannelState::START);
    }

    pub fn decode_frame(
        &mut self,
        data: &[u8],
        bits: usize,
        out: &mut Vec<i16>,
    ) -> Result<(), Error> {
        let mut reader = FrameReader::new(data, bits);
        let outcome = self.read_frame(&mut reader);
        let channels = self.channel_count();
        if outcome.is_err() {
            for state in &mut self.states[..channels] {
                state.samples.fill(0.0);
            }
        }
        self.append_samples(SAMPLES_PER_FRAME, out);
        for state in &mut self.states[..channels] {
            state.samples.copy_within(SAMPLES_PER_FRAME..KEPT, 0);
        }
        outcome
    }

    pub fn export_carry(&self) -> Carry {
        let mut samples = Vec::with_capacity(OVERLAP * self.channel_count());
        self.append_samples(OVERLAP, &mut samples);
        Carry {
            block_len: self.states.each_ref().map(|s| s.previous_block),
            samples,
        }
    }

    pub fn resume(&mut self, carry: &Carry) -> bool {
        let channels = self.channel_count();
        if carry.samples.len() != OVERLAP * channels {
            return false;
        }
        self.reset();
        let lengths = &carry.block_len[..channels];
        let usable = |length: u16| (128..=512).contains(&length) && length.is_power_of_two();
        if !lengths.iter().all(|&length| usable(length)) {
            return false;
        }
        for (channel, state) in self.states[..channels].iter_mut().enumerate() {
            state.previous_block = lengths[channel];
            let source = carry.samples.iter().skip(channel).step_by(channels);
            for (sample, &value) in state.samples[..OVERLAP].iter_mut().zip(source) {
                *sample = f32::from(value) / 32768.0;
            }
        }
        true
    }

    pub fn flush(&mut self, out: &mut Vec<i16>) {
        self.append_samples(OVERLAP, out);
        self.reset();
    }

    fn append_samples(&self, count: usize, out: &mut Vec<i16>) {
        let channels = self.channel_count();
        let start = out.len();
        out.resize(start + count * channels, 0);
        for (channel, state) in self.states[..channels].iter().enumerate() {
            let slots = out[start + channel..].iter_mut().step_by(channels);
            for (slot, &value) in slots.zip(&state.samples[..count]) {
                *slot = to_pcm(value);
            }
        }
    }
}
