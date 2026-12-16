// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BARRIER_GROUP, D3D12_BARRIER_GROUP_0, D3D12_BARRIER_TYPE_BUFFER, D3D12_BUFFER_BARRIER,
    D3D12_COMMAND_LIST_TYPE_COMPUTE, ID3D12GraphicsCommandList7,
};

use super::{
    ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS,
    SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING, SYNC_COPY,
};

const SYNC_DRAW: u32 = 0x2;
const SYNC_CLEAR_UAV: u32 = 0x8000;
const ACCESS_CONSTANT_BUFFER: u32 = 0x2;
const VIEW_READS: u32 = ACCESS_CONSTANT_BUFFER | ACCESS_SHADER_RESOURCE;
const CARD_WRITES: u32 = ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct BufferBarrier {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
    pub(crate) resource: *mut core::ffi::c_void,
    pub(crate) offset: u64,
    pub(crate) size: u64,
}

const _: () = assert!(size_of::<BufferBarrier>() == size_of::<D3D12_BUFFER_BARRIER>());

impl BufferBarrier {
    const fn on(buffer: *mut core::ffi::c_void, sync: [u32; 2], access: [u32; 2]) -> Self {
        Self {
            sync,
            access,
            resource: buffer,
            offset: 0,
            size: u64::MAX,
        }
    }
}

#[derive(Clone, Copy)]
struct Scopes {
    readers: u32,
    writers: u32,
}

impl Scopes {
    const fn of(compute: bool) -> Self {
        let shading = if compute {
            SYNC_COMPUTE_SHADING
        } else {
            SYNC_ALL_SHADING
        };
        Self {
            readers: if compute {
                SYNC_COMPUTE_SHADING
            } else {
                SYNC_DRAW | SYNC_ALL_SHADING
            },
            writers: shading | SYNC_CLEAR_UAV | SYNC_COPY,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CopyBarriers {
    held: [BufferBarrier; 2],
    len: usize,
}

impl CopyBarriers {
    fn new() -> Self {
        let none = BufferBarrier::on(std::ptr::null_mut(), [0, 0], [0, 0]);
        Self {
            held: [none; 2],
            len: 0,
        }
    }

    fn add(&mut self, barrier: BufferBarrier) {
        self.held[self.len] = barrier;
        self.len += 1;
    }

    pub(crate) fn as_slice(&self) -> &[BufferBarrier] {
        &self.held[..self.len]
    }
}

pub(crate) fn before_copy(
    compute: bool,
    source: Option<*mut core::ffi::c_void>,
    constants: *mut core::ffi::c_void,
    readable: bool,
) -> CopyBarriers {
    let scopes = Scopes::of(compute);
    let mut barriers = CopyBarriers::new();
    if readable {
        barriers.add(BufferBarrier::on(
            constants,
            [scopes.readers, SYNC_COPY],
            [VIEW_READS, ACCESS_COPY_DEST],
        ));
    }
    if let Some(source) = source {
        barriers.add(BufferBarrier::on(
            source,
            [scopes.writers, SYNC_COPY],
            [CARD_WRITES, ACCESS_COPY_SOURCE],
        ));
    }
    barriers
}

pub(crate) fn after_copy(
    compute: bool,
    source: Option<*mut core::ffi::c_void>,
    constants: *mut core::ffi::c_void,
) -> CopyBarriers {
    let scopes = Scopes::of(compute);
    let mut barriers = CopyBarriers::new();
    barriers.add(BufferBarrier::on(
        constants,
        [SYNC_COPY, scopes.readers],
        [ACCESS_COPY_DEST, VIEW_READS],
    ));
    if let Some(source) = source {
        barriers.add(BufferBarrier::on(
            source,
            [SYNC_COPY, scopes.writers],
            [ACCESS_COPY_SOURCE, CARD_WRITES],
        ));
    }
    barriers
}

pub(crate) fn on_compute(list: &ID3D12GraphicsCommandList7) -> bool {
    unsafe { list.GetType() == D3D12_COMMAND_LIST_TYPE_COMPUTE }
}

pub(crate) fn record(list: &ID3D12GraphicsCommandList7, barriers: &CopyBarriers) {
    let entries = barriers.as_slice();
    if entries.is_empty() {
        return;
    }
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_BUFFER,
        NumBarriers: entries.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 {
            pBufferBarriers: entries.as_ptr().cast(),
        },
    };
    unsafe { list.Barrier(&[group]) };
}

pub(crate) fn scoped() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = scoped_of(std::env::var("KELVAROQ_CARD_COPY_SCOPED").ok().as_deref());
        tracing::info!(
            on,
            "card constants: copies of bytes the card wrote are ordered by {} (KELVAROQ_CARD_COPY_SCOPED{})",
            if on { "buffer barriers on their source and their destination" } else { "a UAV barrier on no resource" },
            if on { "=0: the UAV barrier" } else { "=0" }
        );
        on
    })
}

fn scoped_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}
