// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::PACKET_SIZE;

const PACKET_BITS: usize = PACKET_SIZE * 8;
const HEADER_BITS: usize = 32;
const LENGTH_BITS: u32 = 15;
const FILL_LENGTH: usize = 0x7FFF;

#[derive(Debug, Clone, Copy)]
pub struct PacketHeader {
    pub frames: u32,
    pub first_frame_bit: u32,
    pub skip: u32,
}

pub fn read_packet_header(data: &[u8], index: usize) -> Option<PacketHeader> {
    let [count_byte, offset_byte, mixed_byte, skip_byte] = *data
        .get(index.checked_mul(PACKET_SIZE)?..)?
        .first_chunk::<4>()?;
    let offset_high = u32::from(count_byte & 0b11) << 13;
    Some(PacketHeader {
        frames: u32::from(count_byte >> 2),
        first_frame_bit: offset_high | u32::from(offset_byte) << 5 | u32::from(mixed_byte >> 3),
        skip: u32::from(skip_byte),
    })
}

#[derive(Debug, Clone)]
pub struct FrameBits {
    pub data: Vec<u8>,
    pub bits: usize,
    pub start: usize,
    pub next: Option<usize>,
}

pub fn collect_frame(data: &[u8], start: usize) -> Option<FrameBits> {
    let bits = frame_length(data, start)?;
    if bits <= LENGTH_BITS as usize || bits == FILL_LENGTH {
        return None;
    }
    let mut frame = vec![0u8; bits.div_ceil(8)];
    let mut cursor = StreamCursor {
        data,
        position: start,
    };
    cursor.copy(&mut frame, bits)?;
    Some(FrameBits {
        data: frame,
        bits,
        start,
        next: next_frame(data, start, cursor.position),
    })
}

fn frame_length(data: &[u8], at: usize) -> Option<usize> {
    StreamCursor { data, position: at }
        .read(LENGTH_BITS)
        .map(|length| length as usize)
}

fn first_frame_in(data: &[u8], packet: usize) -> Option<usize> {
    let offset = read_packet_header(data, packet)?.first_frame_bit as usize;
    Some(packet * PACKET_BITS + HEADER_BITS + offset)
}

fn packet_after(data: &[u8], packet: usize) -> Option<usize> {
    Some(packet + 1 + read_packet_header(data, packet)?.skip as usize)
}

fn frames_before(data: &[u8], packet: usize, start: usize) -> Option<usize> {
    let mut walked = first_frame_in(data, packet)?;
    let mut count = 0;
    while walked < start {
        let length = frame_length(data, walked).filter(|&l| l > LENGTH_BITS as usize)?;
        walked += length;
        count += 1;
    }
    Some(count)
}

fn next_frame(data: &[u8], start: usize, end: usize) -> Option<usize> {
    let packet = start / PACKET_BITS;
    let starting_here = read_packet_header(data, packet)?.frames as usize;
    let closes_packet = frames_before(data, packet, start)? + 1 >= starting_here;
    let jumps = end.is_multiple_of(PACKET_BITS) || (closes_packet && end / PACKET_BITS == packet);
    let next = if jumps {
        first_frame_in(data, packet_after(data, (end - 1) / PACKET_BITS)?)?
    } else {
        end
    };
    (next / 8 < data.len()).then_some(next)
}

struct StreamCursor<'a> {
    data: &'a [u8],
    position: usize,
}

impl StreamCursor<'_> {
    fn take(&mut self, wanted: usize) -> Option<(usize, usize)> {
        if self.position.is_multiple_of(PACKET_BITS) {
            let landing = match (self.position / PACKET_BITS).checked_sub(1) {
                Some(previous) => packet_after(self.data, previous)?,
                None => 0,
            };
            self.position = landing.checked_mul(PACKET_BITS)?.checked_add(HEADER_BITS)?;
        }
        let count = wanted.min(PACKET_BITS - self.position % PACKET_BITS);
        let at = self.position;
        if at.checked_add(count)? > self.data.len().saturating_mul(8) {
            return None;
        }
        self.position = at + count;
        Some((at, count))
    }

    fn read(&mut self, count: u32) -> Option<u32> {
        let mut value = 0u64;
        let mut left = count as usize;
        while left > 0 {
            let (at, taken) = self.take(left)?;
            value = (value << taken) | u64::from(read_bits(self.data, at, taken));
            left -= taken;
        }
        Some(value as u32)
    }

    fn copy(&mut self, out: &mut [u8], count: usize) -> Option<()> {
        let mut written = 0;
        let mut left = count;
        while left > 0 {
            let (mut at, taken) = self.take(left)?;
            let run_end = at + taken;
            while at < run_end {
                let chunk = (run_end - at).min(32);
                put_bits(out, written, read_bits(self.data, at, chunk), chunk);
                at += chunk;
                written += chunk;
            }
            left -= taken;
        }
        Some(())
    }
}

fn read_bits(data: &[u8], at: usize, count: usize) -> u32 {
    let first = at / 8;
    let mut word = [0u8; 8];
    let available = (data.len() - first).min(word.len());
    word[..available].copy_from_slice(&data[first..first + available]);
    ((u64::from_be_bytes(word) << (at % 8)) >> (64 - count)) as u32
}

fn put_bits(out: &mut [u8], at: usize, value: u32, count: usize) {
    let aligned = (u64::from(value) << (64 - count)) >> (at % 8);
    let first = at / 8;
    let span = (at % 8 + count).div_ceil(8);
    for (shift, byte) in out[first..first + span].iter_mut().enumerate() {
        *byte |= (aligned >> (56 - 8 * shift)) as u8;
    }
}
