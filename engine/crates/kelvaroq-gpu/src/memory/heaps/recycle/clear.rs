// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Instant;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

use super::{Bin, Kind, Location, MIB, Ready, book};
use crate::host::create_times;
use crate::memory::{card_budget, host_pools};

fn buffer(bytes: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}

fn properties(kind: Kind) -> D3D12_HEAP_PROPERTIES {
    if kind == Kind::Card {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        }
    } else {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        }
    }
}

pub(super) fn place(
    device: &ID3D12Device,
    heap: &ID3D12Heap,
    at: u64,
    width: u64,
) -> Option<ID3D12Resource> {
    let mut desc = buffer(width);
    desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    let mut made = None;
    unsafe {
        device.CreatePlacedResource(
            heap,
            at,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut made,
        )
    }
    .ok()?;
    made
}

pub(super) fn make(device: &ID3D12Device, bin: Bin) -> Option<(ID3D12Heap, Vec<ID3D12Resource>)> {
    let size = bin.bytes();
    let card = bin.kind() == Kind::Card;
    if card {
        card_budget::required_heap(size);
    }
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: properties(bin.kind()),
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        Alignment: 0,
    };
    let mut heap = None;
    let start = Instant::now();
    let result = unsafe { device.CreateHeap(&desc, &mut heap) };
    create_times::note(create_times::Kind::CopiesHeap, start);
    let Some(heap) = result.ok().and(heap) else {
        if card {
            card_budget::ungrow(size);
        }
        return None;
    };
    let Some(buffers) = (0..bin.pieces())
        .map(|n| place(device, &heap, n * bin.len(), bin.len()))
        .collect::<Option<Vec<_>>>()
    else {
        if card {
            card_budget::ungrow(size);
        }
        return None;
    };
    host_pools::heap_of_pieces(bin.kind().place(), size);
    host_pools::prioritize(&heap, bin.kind().place());
    crate::diag::objects_made::at("heap of cleared copies", size);
    Some((heap, buffers))
}

fn zeros(device: &ID3D12Device) -> Option<ID3D12Resource> {
    let props = properties(Kind::Card);
    let mut resource = None;
    card_budget::required_heap(MIB);
    let start = Instant::now();
    let result = unsafe {
        device.CreateCommittedResource(
            &props,
            D3D12_HEAP_FLAG_NONE,
            &buffer(MIB),
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut resource,
        )
    };
    create_times::note(create_times::Kind::CopiesBuffer, start);
    let Some(resource) = result.ok().and(resource) else {
        card_budget::ungrow(MIB);
        return None;
    };
    host_pools::committed(host_pools::Pool::Copies, &props, &resource);
    Some(resource)
}

pub(super) struct Queue {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    zeros: ID3D12Resource,
    sent: u64,
}

fn complete(done: u64, sent: u64) -> bool {
    done != u64::MAX && done >= sent
}

impl Queue {
    pub(super) fn new(device: &ID3D12Device) -> Option<Self> {
        let copy = D3D12_COMMAND_LIST_TYPE_COPY;
        unsafe {
            let queue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: copy,
                    ..Default::default()
                })
                .ok()?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(copy).ok()?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, copy, &allocator, None).ok()?;
            list.Close().ok()?;
            Some(Self {
                queue,
                allocator,
                list,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?,
                zeros: zeros(device)?,
                sent: 0,
            })
        }
    }

    pub(super) fn clear(
        &mut self,
        device: &ID3D12Device,
        dirty: Vec<(Location, ID3D12Heap, u64)>,
    ) -> Option<()> {
        self.sent = self.sent.checked_add(1)?;
        let mut batch = Vec::with_capacity(dirty.len());
        unsafe {
            self.allocator.Reset().ok()?;
            self.list.Reset(&self.allocator, None).ok()?;
            for (loc, heap, len) in dirty {
                let buffer = place(device, &heap, loc.at, len)?;
                self.list.CopyBufferRegion(&buffer, 0, &self.zeros, 0, len);
                batch.push(Ready { loc, buffer });
            }
            self.list.Close().ok()?;
            #[cfg(test)]
            super::warp::before_clear(&self.queue);
            self.queue
                .ExecuteCommandLists(&[Some(self.list.cast().ok()?)]);
        }
        if !self.wait() {
            std::mem::forget(batch);
            return None;
        }
        book().cooling.push_back((crate::host::finished(), batch));
        #[cfg(test)]
        super::warp::observed();
        Some(())
    }

    fn wait(&self) -> bool {
        unsafe {
            if self.queue.Signal(&self.fence, self.sent).is_err() {
                return false;
            }
            let done = self.fence.GetCompletedValue();
            if complete(done, self.sent) {
                return true;
            }
            #[cfg(test)]
            super::warp::observed();
            done != u64::MAX
                && self
                    .fence
                    .SetEventOnCompletion(self.sent, HANDLE::default())
                    .is_ok()
                && complete(self.fence.GetCompletedValue(), self.sent)
        }
    }
}

#[cfg(test)]
#[test]
fn the_clear_fence_must_have_landed_on_a_live_device() {
    assert!(!complete(4, 5));
    assert!(complete(5, 5));
    assert!(!complete(u64::MAX, 5));
}
