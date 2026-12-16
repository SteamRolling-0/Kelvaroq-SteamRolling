// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bitstream::FrameReader;
use super::decoder::{FrameDecoder, MAX_SUBFRAMES};
use super::{Error, SAMPLES_PER_FRAME, SAMPLES_PER_SUBFRAME};

const LAST_SHORT_OFFSET: usize = SAMPLES_PER_FRAME - SAMPLES_PER_SUBFRAME;
const LENGTH_BITS: u32 = 15;
const MATRIX_BITS: usize = 16;
const GAIN_BITS: usize = 8;
const TRIM_BITS: usize = 10;

#[derive(Clone, Copy, Default)]
pub(super) struct Progress {
    covered: usize,
    pub(super) next: usize,
    pub(super) refreshed: bool,
}

pub(super) struct Subframe {
    members: [bool; 2],
    pub(super) count: usize,
    pub(super) offset: usize,
    pub(super) length: usize,
    pub(super) size: usize,
    last: bool,
}

impl Subframe {
    pub(super) fn channels(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.members.len()).filter(|&channel| self.members[channel])
    }
}

pub(super) fn floor_log2(value: usize) -> u32 {
    value.max(1).ilog2()
}

impl FrameDecoder {
    pub(super) fn read_frame(&mut self, reader: &mut FrameReader) -> Result<(), Error> {
        let declared = reader.read(LENGTH_BITS) as usize;
        self.read_tiling(reader)?;
        skip_frame_fields(reader, self.stereo);
        let mut progress = [Progress::default(); 2];
        loop {
            let subframe = self.plan_subframe(&mut progress)?;
            self.read_subframe(reader, &subframe, &mut progress)?;
            if subframe.last {
                break;
            }
        }
        if reader.overread() || reader.position() > declared {
            return Err(Error("frame overread"));
        }
        Ok(())
    }

    fn read_tiling(&mut self, reader: &mut FrameReader) -> Result<(), Error> {
        let channels = self.channel_count();
        let shared = reader.bit();
        let mut filled = [0usize; 2];
        let filled = &mut filled[..channels];
        for state in &mut self.states[..channels] {
            state.subframes = 0;
        }
        loop {
            let behind = filled.iter().copied().min().unwrap_or(0);
            let alone = filled.iter().filter(|&&f| f == behind).count() == 1;
            let mut joins = [false; 2];
            for (join, &f) in joins.iter_mut().zip(filled.iter()) {
                *join =
                    f == behind && (shared || alone || behind == LAST_SHORT_OFFSET || reader.bit());
            }
            let length = if behind == LAST_SHORT_OFFSET {
                SAMPLES_PER_SUBFRAME
            } else if reader.bit() {
                SAMPLES_PER_FRAME >> (1 + usize::from(reader.bit()))
            } else {
                SAMPLES_PER_FRAME
            };
            let joined = self.states.iter_mut().zip(filled.iter_mut()).zip(joins);
            for ((state, f), _) in joined.filter(|(_, join)| *join) {
                if state.subframes >= MAX_SUBFRAMES {
                    return Err(Error("too many subframes"));
                }
                state.tiling[state.subframes] = length as u16;
                state.subframes += 1;
                *f += length;
                if *f > SAMPLES_PER_FRAME {
                    return Err(Error("channel longer than a frame"));
                }
            }
            if filled.iter().all(|&f| f >= SAMPLES_PER_FRAME) || reader.overread() {
                break;
            }
        }
        if reader.overread() {
            return Err(Error("tile header"));
        }
        Ok(())
    }

    fn plan_subframe(&self, progress: &mut [Progress; 2]) -> Result<Subframe, Error> {
        let channels = self.channel_count();
        let offset = progress[..channels]
            .iter()
            .map(|p| p.covered)
            .min()
            .unwrap_or(0);
        let lead = progress[..channels]
            .iter()
            .position(|p| p.covered == offset)
            .unwrap_or(0);
        let slot = progress[lead].next.min(MAX_SUBFRAMES - 1);
        let length = usize::from(self.states[lead].tiling[slot]);
        let mut members = [false; 2];
        let standing = self.states.iter().zip(&progress[..channels]);
        for (member, (state, place)) in members.iter_mut().zip(standing) {
            *member = place.covered == offset
                && place.next < state.subframes
                && usize::from(state.tiling[place.next]) == length;
        }
        let count = members.iter().filter(|&&m| m).count();
        if count == 0 {
            return Err(Error("no channel in subframe"));
        }
        for (place, _) in progress.iter_mut().zip(members).filter(|(_, m)| *m) {
            place.covered += length;
        }
        Ok(Subframe {
            members,
            count,
            offset,
            length,
            size: floor_log2(SAMPLES_PER_FRAME / length) as usize,
            last: progress[..channels]
                .iter()
                .all(|p| p.covered == SAMPLES_PER_FRAME),
        })
    }
}

fn skip_frame_fields(reader: &mut FrameReader, stereo: bool) {
    let matrix = stereo && reader.bit() && reader.bit();
    reader.skip(if matrix {
        MATRIX_BITS + GAIN_BITS
    } else {
        GAIN_BITS
    });
    if reader.bit() {
        for _ in 0..2 {
            let present = reader.bit();
            reader.skip(if present { TRIM_BITS } else { 0 });
        }
    }
}
