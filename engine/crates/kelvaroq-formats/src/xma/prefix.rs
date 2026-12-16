// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bitstream::FrameReader;

const DIRECT_BITS: u32 = 10;

#[derive(Clone, Copy, Default)]
struct Slot {
    value: u16,
    length: u8,
    extra: u8,
}

pub(super) struct PrefixCode {
    slots: Vec<Slot>,
}

impl PrefixCode {
    pub(super) fn build(words: &[(u32, u8)]) -> PrefixCode {
        let root = 1usize << DIRECT_BITS;
        let mut extra = vec![0u32; root];
        for &(code, length) in words {
            let length = u32::from(length);
            if length > DIRECT_BITS {
                let tail = length - DIRECT_BITS;
                let slot = &mut extra[(code >> tail) as usize];
                *slot = (*slot).max(tail);
            }
        }
        let mut slots = vec![Slot::default(); root];
        for (index, &bits) in extra.iter().enumerate() {
            if bits > 0 {
                let start = u16::try_from(slots.len()).expect("prefix tables fit 16-bit offsets");
                slots[index] = Slot {
                    value: start,
                    length: 0,
                    extra: bits as u8,
                };
                slots.resize(slots.len() + (1 << bits), Slot::default());
            }
        }
        for (symbol, &(code, length)) in words.iter().enumerate() {
            let leaf = Slot {
                value: symbol as u16,
                length,
                extra: 0,
            };
            let length = u32::from(length);
            let (first, count) = if length <= DIRECT_BITS {
                (
                    (code << (DIRECT_BITS - length)) as usize,
                    1usize << (DIRECT_BITS - length),
                )
            } else {
                let tail = length - DIRECT_BITS;
                let link = slots[(code >> tail) as usize];
                let spare = u32::from(link.extra) - tail;
                let within = ((code & ((1 << tail) - 1)) << spare) as usize;
                (usize::from(link.value) + within, 1usize << spare)
            };
            slots[first..first + count].fill(leaf);
        }
        PrefixCode { slots }
    }

    #[inline]
    pub(super) fn decode(&self, reader: &mut FrameReader) -> usize {
        let window = reader.peek();
        let mut slot = self.slots[(window >> (32 - DIRECT_BITS)) as usize];
        if slot.extra != 0 {
            let index = (window << DIRECT_BITS) >> (32 - u32::from(slot.extra));
            slot = self.slots[usize::from(slot.value) + index as usize];
        }
        reader.skip(usize::from(slot.length));
        usize::from(slot.value)
    }
}
