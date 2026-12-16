// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::sync::atomic::AtomicU64;

const PLACEMENT: u64 = D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64;
const PITCH: u32 = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;
const SLICE_MOST: u64 = FIRST_BLOCK_BYTES;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted(std::env::var("KELVAROQ_UPLOAD_SLICES").ok().as_deref()))
}

fn wanted(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Slice,
    Off,
    Large,
    Rows,
}

fn fit(on: bool, bytes: u64, row_pitch: u32) -> Fit {
    if !on {
        Fit::Off
    } else if bytes > SLICE_MOST {
        Fit::Large
    } else if !row_pitch.is_multiple_of(PITCH) {
        Fit::Rows
    } else {
        Fit::Slice
    }
}

pub(crate) struct FootprintSource {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) data: *mut u8,
}

impl HostList {
    pub(crate) fn footprint_source(
        &self,
        host: &Host,
        bytes: u64,
        row_pitch: u32,
    ) -> Option<FootprintSource> {
        let why = fit(on(), bytes, row_pitch);
        if why == Fit::Slice {
            let started = std::time::Instant::now();
            let sliced = self
                .scratch
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .slice(bytes, |size| {
                    let (chunk, made) = acquire_block(host, size)?;
                    count(if made { CHUNKS_MADE } else { CHUNKS_TAKEN }, 1);
                    Some(chunk)
                });
            if let Some(source) = sliced {
                count(SLICES, 1);
                count(SLICE_BYTES, bytes);
                count(SLICE_US, started.elapsed().as_micros() as u64);
                return Some(source);
            }
        }
        count(
            match why {
                Fit::Slice => NO_CHUNK,
                Fit::Off => OFF,
                Fit::Large => LARGE,
                Fit::Rows => ROWS,
            },
            1,
        );
        let started = std::time::Instant::now();
        let (buffer, data) = self.upload(host, bytes)?;
        count(MADE_BUFFERS, 1);
        count(MADE_BYTES, bytes);
        count(MADE_US, started.elapsed().as_micros() as u64);
        Some(FootprintSource {
            buffer,
            offset: 0,
            data,
        })
    }
}

impl ListScratch {
    fn slice(
        &mut self,
        bytes: u64,
        acquire: impl FnOnce(u64) -> Option<ScratchBlock>,
    ) -> Option<FootprintSource> {
        let (chunk, at) = self.carve(bytes.max(1).next_multiple_of(GRANULE), PLACEMENT, acquire)?;
        let block = &self.chunks[chunk].0;
        Some(FootprintSource {
            buffer: block.buffer.clone(),
            offset: at,
            data: (block.data + at as usize) as *mut u8,
        })
    }
}

static SINCE: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];
const SLICES: usize = 0;
const SLICE_BYTES: usize = 1;
const SLICE_US: usize = 2;
const MADE_BUFFERS: usize = 3;
const MADE_BYTES: usize = 4;
const MADE_US: usize = 5;
const OFF: usize = 6;
const LARGE: usize = 7;
const ROWS: usize = 8;
const NO_CHUNK: usize = 9;
const CHUNKS_TAKEN: usize = 10;
const CHUNKS_MADE: usize = 11;
const COUNTERS: usize = 12;

fn count(what: usize, n: u64) {
    SINCE[what].fetch_add(n, Ordering::Relaxed);
}

pub(crate) fn copy_sources() -> String {
    let s: [u64; COUNTERS] = std::array::from_fn(|i| SINCE[i].swap(0, Ordering::Relaxed));
    let alive: [u64; 8] = std::array::from_fn(|i| ALIVE[i].load(Ordering::Relaxed));
    let mb = |bytes: u64| bytes as f64 / 1e6;
    let ms = |us: u64| us as f64 / 1e3;
    format!(
        "texture copy sources: {} slices of scratch ({:.2} MB, {:.2} ms), {} upload buffers made ({:.2} MB, {:.2} ms; \
         slices off {}, over {} KiB {}, rows off {} bytes {}, no chunk {}), chunks the slices \
         needed {} from the spare ones and {} made; lists hold {:.1} MB of scratch chunks and {} other upload buffers \
         {:.1} MB ({})",
        s[SLICES],
        mb(s[SLICE_BYTES]),
        ms(s[SLICE_US]),
        s[MADE_BUFFERS],
        mb(s[MADE_BYTES]),
        ms(s[MADE_US]),
        s[OFF],
        SLICE_MOST >> 10,
        s[LARGE],
        PITCH,
        s[ROWS],
        s[NO_CHUNK],
        s[CHUNKS_TAKEN],
        s[CHUNKS_MADE],
        mb(alive[2].saturating_sub(alive[4])),
        alive[6],
        mb(alive[7]),
        if on() {
            "KELVAROQ_UPLOAD_SLICES on"
        } else {
            "KELVAROQ_UPLOAD_SLICES=0"
        },
    )
}
