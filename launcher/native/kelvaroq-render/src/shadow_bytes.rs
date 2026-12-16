// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let n = a.len().min(b.len());
    let (a, a_tail) = a[..n].as_chunks::<8>();
    let (b, b_tail) = b[..n].as_chunks::<8>();
    for (index, (x, y)) in a.iter().zip(b).enumerate() {
        let mask = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if mask != 0 {
            return Some(index * 8 + mask.trailing_zeros() as usize / 8);
        }
    }
    a_tail
        .iter()
        .zip(b_tail)
        .position(|(x, y)| x != y)
        .map(|i| a.len() * 8 + i)
}

pub fn last_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let n = a.len().min(b.len());
    let (a, a_tail) = a[..n].as_chunks::<8>();
    let (b, b_tail) = b[..n].as_chunks::<8>();
    if let Some(i) = a_tail.iter().zip(b_tail).rposition(|(x, y)| x != y) {
        return Some(a.len() * 8 + i);
    }
    for (index, (x, y)) in a.iter().zip(b).enumerate().rev() {
        let mask = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if mask != 0 {
            return Some(index * 8 + 7 - mask.leading_zeros() as usize / 8);
        }
    }
    None
}

pub fn read_scratch(bytes: &mut Vec<u8>, n: usize) -> &mut [u8] {
    if bytes.len() < n {
        bytes.resize(n, 0);
    }
    &mut bytes[..n]
}
