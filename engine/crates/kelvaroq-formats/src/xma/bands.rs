// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::facts::{BAND_EDGES, band_edge_hz};

pub(super) const MAX_BANDS: usize = BAND_EDGES;
pub(super) const SIZE_CLASSES: usize = 3;
pub(super) const REFERENCE_RATES: [u32; 4] = [24_000, 32_000, 44_100, 48_000];

pub(super) struct BandLayout {
    edges: [[u16; MAX_BANDS + 1]; SIZE_CLASSES],
    counts: [usize; SIZE_CLASSES],
    sources: [[[u8; MAX_BANDS]; SIZE_CLASSES]; SIZE_CLASSES],
}

pub(super) fn reference_rate(sample_rate: u32) -> usize {
    REFERENCE_RATES[..3]
        .iter()
        .take_while(|&&rate| sample_rate > rate)
        .count()
}

impl BandLayout {
    pub(super) fn build(reference_rate: u32) -> BandLayout {
        let mut edges = [[0u16; MAX_BANDS + 1]; SIZE_CLASSES];
        let mut counts = [0usize; SIZE_CLASSES];
        for (size, (row, count)) in edges.iter_mut().zip(&mut counts).enumerate() {
            *count = place_edges(row, 512 >> size, reference_rate);
        }
        let mut sources = [[[0u8; MAX_BANDS]; SIZE_CLASSES]; SIZE_CLASSES];
        for (size, by_source) in sources.iter_mut().enumerate() {
            let bands = edges[size][..=counts[size]].windows(2);
            for (band, pair) in bands.enumerate() {
                let center = ((u32::from(pair[0]) + u32::from(pair[1]) - 1) << size) >> 1;
                for (from, row) in by_source.iter_mut().enumerate() {
                    row[band] = covering_band(&edges[from], from, center);
                }
            }
        }
        BandLayout {
            edges,
            counts,
            sources,
        }
    }

    pub(super) fn count(&self, size: usize) -> usize {
        self.counts[size]
    }

    pub(super) fn edges(&self, size: usize) -> &[u16] {
        &self.edges[size][..=self.counts[size]]
    }

    pub(super) fn source_bands(&self, size: usize, from: usize) -> &[u8] {
        &self.sources[size][from][..self.counts[size]]
    }
}

fn covering_band(row: &[u16; MAX_BANDS + 1], from: usize, center: u32) -> u8 {
    let reaches = |upper: &u16| u32::from(*upper) << from >= center;
    row[1..].iter().position(reaches).unwrap_or(MAX_BANDS - 1) as u8
}

fn place_edges(row: &mut [u16; MAX_BANDS + 1], length: u32, reference_rate: u32) -> usize {
    let mut placed = 1;
    for index in 0..BAND_EDGES {
        if u32::from(row[placed - 1]) >= length {
            break;
        }
        let edge = ((length * 2 * band_edge_hz(index)) / reference_rate + 2) & !3;
        if edge > u32::from(row[placed - 1]) {
            row[placed] = edge as u16;
            placed += 1;
        }
        if edge >= length {
            break;
        }
    }
    row[placed - 1] = length as u16;
    placed - 1
}
