// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::*;
use super::PresentQueue;
use crate::overlay::bench::drain::{self, Work};

const STAND_INS: usize = 3;

struct StandIn {
    texture: ID3D12Resource,
    read_at: u64,
}

struct CopyList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

#[derive(Default)]
pub(in crate::host) struct StandIns {
    slots: Vec<StandIn>,
    made_for: Option<([u32; 2], DXGI_FORMAT)>,
    refused: Option<([u32; 2], DXGI_FORMAT)>,
    turn: usize,
    lists: Vec<CopyList>,
    last_copy: Option<u64>,
    generated_run: u8,
}

impl StandIns {
    pub(in crate::host) fn take(
        &mut self,
        device: &ID3D12Device,
        queue: &PresentQueue,
        size: [u32; 2],
        format: DXGI_FORMAT,
    ) -> Option<(usize, ID3D12Resource)> {
        self.generated_run = 0;
        self.last_copy = None;
        if self.made_for != Some((size, format)) {
            if self.refused == Some((size, format)) {
                return None;
            }
            if !self.slots.is_empty() {
                queue.idle();
                for slot in self.slots.drain(..) {
                    drain::retire(Work::Replacement, slot.texture);
                }
            }
            self.made_for = None;
            match make(device, size, format) {
                Some(slots) => self.slots = slots,
                None => {
                    self.refused = Some((size, format));
                    return None;
                }
            }
            self.made_for = Some((size, format));
        }
        self.turn = (self.turn + 1) % self.slots.len();
        Some((self.turn, self.slots[self.turn].texture.clone()))
    }

    pub(in crate::host) fn release_unused(&mut self, queue: &PresentQueue) -> bool {
        let Some(last) = self.last_copy else {
            return false;
        };
        self.generated_run = self.generated_run.saturating_add(1);
        if self.generated_run < 60 {
            return false;
        }
        let completed = queue.completed();
        if completed == u64::MAX || completed < last {
            return false;
        }
        let bench = drain::replacement();
        self.slots.clear();
        if let Some(ticket) = bench {
            ticket.confirm();
        }
        self.made_for = None;
        self.last_copy = None;
        true
    }

    pub(in crate::host) fn before_drawing(&self, index: usize, queue: &PresentQueue) -> windows::core::Result<()> {
        queue.graphics_after(&queue.fence, self.slots[index].read_at)
    }

    pub(in crate::host) fn copy_in(
        &mut self,
        device: &ID3D12Device,
        queue: &PresentQueue,
        index: usize,
        back: &ID3D12Resource,
        drawn: (&ID3D12Fence, u64),
    ) -> windows::core::Result<u64> {
        let finished = queue.completed();
        let at = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                let made = unsafe {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                    list.Close()?;
                    CopyList { allocator, list, sent: 0 }
                };
                self.lists.push(made);
                self.lists.len() - 1
            }
        };
        let own = &mut self.lists[at];
        let texture = &self.slots[index].texture;
        let value = unsafe {
            own.allocator.Reset()?;
            own.list.Reset(&own.allocator, None)?;
            let list = &own.list;
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(back, texture);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]);
            list.Close()?;
            queue.run(&[drawn], list, None)?
        };
        own.sent = value;
        self.slots[index].read_at = value;
        self.last_copy = Some(value);
        Ok(value)
    }
}

fn make(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Option<Vec<StandIn>> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = super::super::present::picture_desc(size, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
    let mut slots = Vec::with_capacity(STAND_INS);
    for _ in 0..STAND_INS {
        let mut made: Option<ID3D12Resource> = None;
        let result = unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_SOURCE, None, &mut made) };
        match (result, made) {
            (Ok(()), Some(texture)) => slots.push(StandIn { texture, read_at: 0 }),
            (result, _) => {
                tracing::warn!(
                    target: "kelvaroq_gpu::host",
                    error = ?result.err(),
                    width = size[0],
                    height = size[1],
                    "present queue: no stand-ins for the swap chain's buffers; the plain present writes the buffer from the \
                     graphics queue at this size"
                );
                return None;
            }
        }
    }
    let bytes = if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8.0 } else { 4.0 };
    let mb = STAND_INS as f64 * f64::from(size[0]) * f64::from(size[1]) * bytes / 1048576.0;
    tracing::info!(
        target: "kelvaroq_gpu::host",
        width = size[0],
        height = size[1],
        format = format.0,
        "present queue: {STAND_INS} stand-ins for the swap chain's buffers, {mb:.0} MB on the card"
    );
    Some(slots)
}
