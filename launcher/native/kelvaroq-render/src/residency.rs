// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const BLOCK_BYTES: usize = 64 * 1024;
const PAGE_BYTES: usize = 4096;
pub const MAX_BATCH: usize = 256;

pub fn mapped_block_bytes(
    start: usize,
    length: usize,
    mut probe: impl FnMut(&[usize], &mut [bool]),
) -> u64 {
    let end = start.saturating_add(length);
    if start == end {
        return 0;
    }
    let mut addresses = [0; MAX_BATCH];
    let mut present = [false; MAX_BATCH];
    let mut block = start & !(BLOCK_BYTES - 1);
    let mut total = 0;
    while block < end {
        let mut count = 0;
        while count < MAX_BATCH && block < end {
            addresses[count] = block.max(start) & !(PAGE_BYTES - 1);
            count += 1;
            block = block.saturating_add(BLOCK_BYTES);
        }
        present[..count].fill(false);
        probe(&addresses[..count], &mut present[..count]);
        for (&address, &mapped) in addresses[..count].iter().zip(&present[..count]) {
            if mapped {
                let base = address & !(BLOCK_BYTES - 1);
                total += (base.saturating_add(BLOCK_BYTES).min(end) - base.max(start)) as u64;
            }
        }
    }
    total
}

pub fn heap_mapped_bytes(
    start: usize,
    length: usize,
    mut probe: impl FnMut(&[usize], &mut [bool]),
) -> u64 {
    let end = start.saturating_add(length);
    if start == end {
        return 0;
    }
    let first_end = (start | (BLOCK_BYTES - 1)).saturating_add(1).min(end);
    let mut present = [false];
    probe(&[start & !(PAGE_BYTES - 1)], &mut present);
    let first_bytes = if present[0] {
        (first_end - start) as u64
    } else {
        0
    };
    if first_end == end {
        return first_bytes;
    }
    if !present[0] {
        probe(&[(end - 1) & !(PAGE_BYTES - 1)], &mut present);
        if !present[0] {
            return 0;
        }
    }
    first_bytes + mapped_block_bytes(first_end, end - first_end, probe)
}

pub fn heap_texture_revisit(
    frame: u64,
    partial_bytes: Option<u64>,
    fully_mapped: impl FnOnce() -> bool,
) -> Option<(u64, u64)> {
    match partial_bytes {
        Some(bytes) => Some((frame + 1, bytes)),
        None if !fully_mapped() => Some((frame + 120, 0)),
        None => None,
    }
}
