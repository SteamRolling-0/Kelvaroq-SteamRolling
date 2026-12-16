// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const GROUP: usize = 16;

pub const GROUP_BYTES: usize = GROUP + GROUP * SLOT_BYTES;

pub const SLOT_BYTES: usize = 8;

pub const FREE_SLOT: u8 = 0x80;

pub const NULL_KEY: u32 = 0x1_FFFF;

pub const SLOT_BITS: u32 = 0x3F_FFFF;

pub fn hash(key: u32) -> u32 {
    let mut h = key ^ (key >> 16);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 16)
}

pub fn key(pool_type: u8, index: u64, generation: u32) -> u32 {
    ((u32::from(pool_type) & 0x1F) << 17)
        | (index as u32 & 0x1_FFFF)
        | ((generation << 5) & 0xFFC0_0000)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotPosition {
    pub group: usize,
    pub slot: usize,
}

pub fn probe_key(
    key: u32,
    groups: u32,
    control: impl Fn(usize) -> [u8; GROUP],
    slot_key: impl Fn(usize, usize) -> u32,
) -> Option<SlotPosition> {
    if groups == 0 {
        return None;
    }
    let h = hash(key);
    let tag = (h & 0x7F) as u8;
    let mask = groups.wrapping_sub(1);
    let mut g = h >> 7;
    for _ in 0..groups {
        let group = (g & mask) as usize;
        let bytes = control(group);
        for (slot, &byte) in bytes.iter().enumerate() {
            if byte == tag && slot_key(group, slot) == key {
                return Some(SlotPosition { group, slot });
            }
        }
        g = g.wrapping_add(1);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MissReport {
    pub full: usize,
    pub same_slot: Option<u32>,
}

pub fn describe_miss(
    key: u32,
    groups: u32,
    control: impl Fn(usize) -> [u8; GROUP],
    slot_key: impl Fn(usize, usize) -> u32,
) -> MissReport {
    let mut c = MissReport::default();
    for group in 0..groups as usize {
        for (slot, &byte) in control(group).iter().enumerate() {
            if byte & FREE_SLOT != 0 {
                continue;
            }
            c.full += 1;
            let k = slot_key(group, slot);
            if c.same_slot.is_none() && k != key && k & SLOT_BITS == key & SLOT_BITS {
                c.same_slot = Some(k);
            }
        }
    }
    c
}
