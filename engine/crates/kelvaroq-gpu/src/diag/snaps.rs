// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use crate::memory::host_pools::{self, Pool};

pub(crate) fn read_back_buffer(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0;
    unsafe {
        device.GetCopyableFootprints(
            desc,
            0,
            1,
            0,
            Some(&mut footprint),
            None,
            None,
            Some(&mut total),
        )
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let buffer_desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: total,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &buffer_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut made,
            )
            .ok()?;
    }
    let buffer = made?;
    host_pools::committed(Pool::Diagnostics, &heap, &buffer);
    Some((buffer, footprint))
}

/// # Safety
/// `list` is open, `from` is in a state a copy reads, and both resources live until the card has
/// run the list.
pub(crate) unsafe fn record_copy(
    list: &ID3D12GraphicsCommandList,
    from: &ID3D12Resource,
    buffer: &ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) {
    unsafe {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(from),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
    }
}

pub(super) struct Writer<T> {
    pub(super) fence: ID3D12Fence,
    pub(super) sent: AtomicU64,
    pub(super) send: Mutex<Sender<T>>,
}

impl<T: Send + 'static> Writer<T> {
    pub(super) fn start(
        name: &str,
        folder: &Path,
        write: fn(Receiver<T>, ID3D12Fence, PathBuf),
    ) -> Option<Self> {
        let host = crate::host::host()?;
        let fence: ID3D12Fence =
            unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        let (send, receive) = std::sync::mpsc::channel();
        let waited = fence.clone();
        let folder = folder.to_owned();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || write(receive, waited, folder))
            .ok()?;
        Some(Self {
            fence,
            sent: AtomicU64::new(0),
            send: Mutex::new(send),
        })
    }
}

pub(crate) fn passed(fence: &ID3D12Fence, value: u64) -> bool {
    let until = Instant::now() + Duration::from_secs(30);
    while unsafe { fence.GetCompletedValue() } < value && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    unsafe { fence.GetCompletedValue() >= value }
}
