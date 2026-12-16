// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_tracy::Tally;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
};

#[derive(Default)]
struct TanTextureHistory {
    reads: u64,
    writes: u64,
    all_reads: u64,
    all_writes: u64,
    unwritten_reads: u64,
    first_read: Option<u64>,
    first_write: Option<u64>,
    last_read: u64,
    last_write: u64,
}

static TAN_TEXTURES: Tally<usize, TanTextureHistory> = Tally::new();

const GAP: u64 = 16;

fn is(desc: &D3D12_RESOURCE_DESC) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width == 256
        && desc.Height == 256
        && desc.MipLevels == 1
        && (23..=25).contains(&desc.Format.0)
        && desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 != 0
}

fn update_tan_history(resource: usize, desc: &D3D12_RESOURCE_DESC, f: impl FnOnce(&mut TanTextureHistory, u64)) {
    if !is(desc) {
        return;
    }
    let frame = crate::submission::frame::current();
    TAN_TEXTURES.update(resource, |s| f(s, frame));
}

pub(crate) fn record_texture_read(resource: usize, desc: &D3D12_RESOURCE_DESC) {
    update_tan_history(resource, desc, |s, frame| {
        if s.first_read.is_none() || frame > s.last_read + GAP {
            tracing::debug!(
                texture = format_args!("{resource:#x}"),
                frame,
                frames_since_last_read = s.first_read.map(|_| frame - s.last_read),
                writes_so_far = s.all_writes,
                last_write_frame = s.first_write.map(|_| s.last_write),
                "sun-tan texture: read begins"
            );
        }
        if s.all_writes == 0 {
            s.unwritten_reads += 1;
        }
        s.first_read.get_or_insert(frame);
        s.last_read = frame;
        s.reads += 1;
        s.all_reads += 1;
    });
}

pub(crate) fn record_texture_write(resource: usize, desc: &D3D12_RESOURCE_DESC) {
    update_tan_history(resource, desc, |s, frame| {
        if s.first_write.is_none() || frame > s.last_write + GAP {
            tracing::debug!(
                texture = format_args!("{resource:#x}"),
                frame,
                frames_since_last_write = s.first_write.map(|_| frame - s.last_write),
                reads_so_far = s.all_reads,
                reads_before_any_write = s.unwritten_reads,
                "sun-tan texture: writes begin"
            );
        }
        s.first_write.get_or_insert(frame);
        s.last_write = frame;
        s.writes += 1;
        s.all_writes += 1;
    });
}

pub(crate) fn log_texture_rates(frames: f64) {
    TAN_TEXTURES.with(|seen| {
        for (resource, s) in seen.iter_mut() {
            tracing::debug!(
                "  sun-tan texture {resource:#x} per frame: read by {:.1} draws, written by {:.2} commands; since it was first seen {} reads and {} writes, {} \
                 reads before any write; first read at frame {:?}, first write at frame {:?}, last write at frame {}",
                std::mem::take(&mut s.reads) as f64 / frames,
                std::mem::take(&mut s.writes) as f64 / frames,
                s.all_reads,
                s.all_writes,
                s.unwritten_reads,
                s.first_read,
                s.first_write,
                s.last_write,
            );
        }
    });
}
