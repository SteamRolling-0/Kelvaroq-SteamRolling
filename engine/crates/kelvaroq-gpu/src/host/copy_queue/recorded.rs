// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::super::copy_plan::Piece;
use super::super::scatter::Row;
use super::batch::{Counts, List, Region};
use super::{CopyLent, CopyUp};

pub(crate) struct Copies {
    buffers: Vec<ID3D12Resource>,
    copies: Vec<Region>,
}

unsafe impl Send for Copies {}

fn index_of(buffers: &mut Vec<ID3D12Resource>, buffer: &ID3D12Resource) -> u32 {
    let raw = buffer.as_raw();
    match buffers.iter().rposition(|b| b.as_raw() == raw) {
        Some(i) => i as u32,
        None => {
            buffers.push(buffer.clone());
            (buffers.len() - 1) as u32
        }
    }
}

impl Copies {
    pub(crate) fn of(copies: &[CopyLent<'_>], pieces: &[Piece]) -> Copies {
        Self::collect(pieces.iter().map(|piece| {
            let c = &copies[piece.copy as usize];
            CopyLent {
                at: c.at + piece.skip,
                offset: c.offset + piece.skip,
                len: piece.len,
                ..*c
            }
        }))
    }

    pub(super) fn run(copies: &[CopyUp], run: &[usize]) -> Copies {
        Self::collect(run.iter().map(|&i| copies[i].lent()).filter(|c| c.len > 0))
    }

    fn collect<'a>(ranges: impl Iterator<Item = CopyLent<'a>>) -> Copies {
        let mut buffers = Vec::new();
        let copies = ranges
            .map(|c| Region {
                to: index_of(&mut buffers, c.to),
                from: index_of(&mut buffers, c.from),
                at: c.at,
                offset: c.offset,
                len: c.len,
            })
            .collect();
        Copies { buffers, copies }
    }

    /// # Safety
    /// `list` is an open copy list; the pieces lie inside their buffers.
    pub(super) unsafe fn record(&self, list: &List) -> Counts {
        #[cfg(test)]
        for c in &self.copies {
            let (to, from) = (&self.buffers[c.to as usize], &self.buffers[c.from as usize]);
            super::super::issue::journal::copied(
                to.as_raw() as usize,
                c.at,
                from.as_raw() as usize,
                c.offset,
                c.len,
            );
        }
        unsafe { list.record(&self.buffers, &self.copies) }
    }
}

pub(crate) struct Scatter {
    pub(crate) to: ID3D12Resource,
    pub(crate) sources: Vec<ID3D12Resource>,
    pub(crate) rows: Vec<Vec<Row>>,
}

unsafe impl Send for Scatter {}

impl Scatter {
    pub(crate) fn count(&self) -> usize {
        self.rows
            .iter()
            .take(self.sources.len())
            .map(Vec::len)
            .sum()
    }
}
