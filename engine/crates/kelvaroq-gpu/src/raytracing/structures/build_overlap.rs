// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::LazyLock;
use windows::Win32::Graphics::Direct3D12::*;

use super::{barriers_before, bottom_then_top_barrier, note_bottom_then_top, uav_barrier};

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| wanted(std::env::var("KELVAROQ_RT_BUILD_OVERLAP").ok().as_deref()));
    *ON
}

fn wanted(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) fn guest_bytes(at: u64, left: u64, all: &[u64], requested: u64, overlap: bool) -> u64 {
    if overlap {
        requested.min(left)
    } else {
        all.iter()
            .filter(|&&s| s > at)
            .min()
            .map_or(left, |&next| (next - at).min(left))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Scratch {
    Guest { at: u64, gpu: u64 },
    Engine { offset: u64 },
}

pub(super) struct Build {
    pub(super) desc: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
    pub(super) job: usize,
    pub(super) slot: Option<u32>,
    pub(super) scratch: Scratch,
    pub(super) scratch_bytes: u64,
    pub(super) dest_bytes: u64,
}

#[derive(Default)]
struct Ranges(BTreeMap<u64, u64>);

impl Ranges {
    fn overlaps(&self, at: u64, bytes: u64) -> bool {
        bytes != 0
            && self
                .0
                .range(..at.saturating_add(bytes))
                .next_back()
                .is_some_and(|(_, &end)| end > at)
    }

    fn insert(&mut self, at: u64, bytes: u64) {
        if bytes != 0 {
            self.0.insert(at, at.saturating_add(bytes));
        }
    }
}

#[derive(Default)]
struct Writes {
    guest: Ranges,
    gpu: Ranges,
}

impl Writes {
    fn before(&mut self, build: &Build, wait: bool) -> bool {
        let scratch = build.desc.ScratchAccelerationStructureData;
        let dest = build.desc.DestAccelerationStructureData;
        let bytes = build.scratch_bytes;
        let overlap = !wait
            && (self.gpu.overlaps(dest, build.dest_bytes)
                || self.gpu.overlaps(scratch, bytes)
                || matches!(build.scratch, Scratch::Guest { at, .. } if self.guest.overlaps(at, bytes)));
        if wait || overlap {
            *self = Self::default();
        }
        if let Scratch::Guest { at, .. } = build.scratch {
            self.guest.insert(at, bytes);
        }
        self.gpu.insert(scratch, bytes);
        self.gpu.insert(dest, build.dest_bytes);
        overlap
    }
}

/// # Safety
/// The list must be open. The caller keeps all descriptions and buffers valid for
/// recording and the buffers alive through execution.
pub(super) unsafe fn record(
    list: &ID3D12GraphicsCommandList4,
    builds: &mut [Build],
    base: u64,
    post_gpu: u64,
    overlap: bool,
) -> u64 {
    let waits = barriers_before(
        builds
            .iter()
            .map(|b| b.desc.Inputs.Type == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL),
        bottom_then_top_barrier(),
    );
    let mut writes = (overlap && builds.len() > 1).then(Writes::default);
    let mut count = 0;
    for (build, wait) in builds.iter_mut().zip(waits) {
        build.desc.ScratchAccelerationStructureData = match build.scratch {
            Scratch::Guest { gpu, .. } => gpu,
            Scratch::Engine { offset } => base + offset,
        };
        let info =
            build.slot.map(
                |s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                    DestBuffer: post_gpu + 8 * u64::from(s),
                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                },
            );
        let extra = writes.as_mut().is_some_and(|w| w.before(build, wait));
        unsafe {
            if wait || extra {
                list.ResourceBarrier(&[uav_barrier()]);
                if wait {
                    note_bottom_then_top();
                } else {
                    count += 1;
                }
            }
            list.BuildRaytracingAccelerationStructure(
                &build.desc,
                info.as_ref().map(std::slice::from_ref),
            );
        }
    }
    unsafe { list.ResourceBarrier(&[uav_barrier()]) };
    count
}
