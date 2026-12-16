// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use iced_x86::{Decoder, DecoderOptions, Instruction, OpKind, Register};

use super::MoveError;
use super::image::Mapped;

pub(super) struct Ranges {
    sorted: Vec<(u32, u32, usize)>,
    lowest: i64,
    highest: i64,
}

impl Ranges {
    pub fn new(ranges: impl Iterator<Item = (u32, u32)>) -> Ranges {
        let mut sorted: Vec<(u32, u32, usize)> =
            ranges.enumerate().map(|(index, (rva, len))| (rva, rva.saturating_add(len), index)).collect();
        sorted.sort_by_key(|r| r.0);
        let lowest = sorted.first().map_or(0, |r| i64::from(r.0));
        let highest = sorted.iter().map(|r| i64::from(r.1)).max().unwrap_or(0);
        Ranges { sorted, lowest, highest }
    }

    pub fn holding(&self, rva: i64) -> Option<usize> {
        if rva < self.lowest || rva >= self.highest {
            return None;
        }
        let after = self.sorted.partition_point(|r| i64::from(r.0) <= rva);
        let (_, end, index) = self.sorted[after.checked_sub(1)?];
        (rva < i64::from(end)).then_some(index)
    }
}

fn candidate(ranges: &Ranges, at: u32, value: i32) -> bool {
    let value = i64::from(value);
    let end = i64::from(at) + 4 + value;
    ranges.holding(i64::from(value as u32)).is_some()
        || [0, 1, 2, 4].iter().any(|immediate| ranges.holding(end + immediate).is_some())
}

pub(super) fn find(image: &Mapped, ranges: &Ranges, count: usize) -> Result<Vec<Vec<u32>>, MoveError> {
    let mut sites = vec![Vec::new(); count];
    let mut walked = None;
    for &section in &image.sections {
        let code = image.bytes(section.start, section.end);
        for (offset, word) in code.windows(4).enumerate() {
            let at = section.start + offset as u32;
            let value = i32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            if !candidate(ranges, at, value) {
                continue;
            }
            let region = image.region_of(at, section);
            if walked == Some(region) {
                continue;
            }
            walked = Some(region);
            walk(image, ranges, region, &mut sites)?;
        }
    }
    Ok(sites)
}

fn walk(image: &Mapped, ranges: &Ranges, (start, end): (u32, u32), sites: &mut [Vec<u32>]) -> Result<(), MoveError> {
    let code = image.bytes(start, end);
    let base = image.base as u64;
    let mut decoder = Decoder::with_ip(64, code, base + u64::from(start), DecoderOptions::NONE);
    let mut image_relative = None;
    let mut position = 0;
    while position < code.len() {
        if code[position] == 0xCC {
            position += 1;
            continue;
        }
        decoder.set_ip(base + u64::from(start) + position as u64);
        let _ = decoder.set_position(position);
        let mut resume = position + 1;
        let mut instruction = Instruction::default();
        loop {
            decoder.decode_out(&mut instruction);
            if instruction.is_invalid() {
                break;
            }
            resume = decoder.position();
            let rva = (instruction.ip() - base) as u32;
            if !(0..instruction.op_count()).any(|k| instruction.op_kind(k) == OpKind::Memory) {
                continue;
            }
            let offsets = decoder.get_constant_offsets(&instruction);
            if offsets.displacement_size() != 4 {
                continue;
            }
            if instruction.is_ip_rel_memory_operand() {
                let target = instruction.ip_rel_memory_address().wrapping_sub(base) as i64;
                if let Some(range) = ranges.holding(target) {
                    sites[range].push(rva + offsets.displacement_offset() as u32);
                }
            } else if image_relative.is_none()
                && (instruction.memory_base() != Register::None || instruction.memory_index() != Register::None)
                && let Some(range) = ranges.holding(i64::from(instruction.memory_displacement32()))
            {
                image_relative = Some((rva, range));
            }
        }
        position = resume;
    }
    match image_relative {
        Some((at, range)) => Err(MoveError::ImageRelative(at, range)),
        None => Ok(()),
    }
}

pub(super) fn displacement_of(image: &Mapped, at: u32) -> Option<u32> {
    let code = image.bytes(at, at.saturating_add(15));
    let mut decoder = Decoder::with_ip(64, code, image.base as u64 + u64::from(at), DecoderOptions::NONE);
    let instruction = decoder.decode();
    let offsets = decoder.get_constant_offsets(&instruction);
    let rip_relative =
        !instruction.is_invalid() && instruction.is_ip_rel_memory_operand() && offsets.displacement_size() == 4;
    rip_relative.then(|| at + offsets.displacement_offset() as u32)
}
