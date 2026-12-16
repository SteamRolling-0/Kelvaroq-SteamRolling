// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod stand_ins;

pub(super) use stand_ins::StandIns;

use std::sync::atomic::AtomicU64;

use super::*;
use crate::overlay::bench::drain;

pub(crate) struct PresentQueue {
    pub(crate) queue: ID3D12CommandQueue,
    pub(crate) fence: ID3D12Fence,
    graphics: ID3D12CommandQueue,
    sent: Mutex<u64>,
}

unsafe impl Send for PresentQueue {}
unsafe impl Sync for PresentQueue {}

static QUEUE: OnceLock<Option<PresentQueue>> = OnceLock::new();

fn asked() -> bool {
    asked_by(std::env::var("KELVAROQ_FG_PRESENT_QUEUE").ok().as_deref())
}

fn asked_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::host) enum Holder {
    Nobody,
    FsrSwapChain,
}

fn takes(asked: bool, holder: Holder) -> bool {
    asked && holder == Holder::Nobody
}

pub(super) fn make(device: &ID3D12Device, graphics: &ID3D12CommandQueue, holder: Holder) -> Option<&'static PresentQueue> {
    QUEUE
        .get_or_init(|| {
            if crate::presentation::antilag::same_queue() {
                tracing::info!("AMD presentation compatibility: using the graphics queue");
                return None;
            }
            if !takes(asked(), holder) {
                if asked() {
                    tracing::info!(
                        target: "kelvaroq_gpu::host",
                        holder = ?holder,
                        "present queue: not made, another route presents the swap chain's pictures (KELVAROQ_FG_PRESENT_QUEUE)"
                    );
                }
                return None;
            }
            match PresentQueue::new(device, graphics) {
                Ok(queue) => {
                    tracing::info!(target: "kelvaroq_gpu::host", "present queue: the swap chain presents from a queue of its own (KELVAROQ_FG_PRESENT_QUEUE)");
                    Some(queue)
                }
                Err(e) => {
                    tracing::warn!(
                        target: "kelvaroq_gpu::host",
                        error = %e,
                        "present queue: not made; the swap chain presents from the graphics queue (KELVAROQ_FG_PRESENT_QUEUE)"
                    );
                    None
                }
            }
        })
        .as_ref()
}

pub(crate) fn swap_chain_queue() -> Option<&'static PresentQueue> {
    QUEUE.get().and_then(Option::as_ref)
}

pub(super) fn drained() -> bool {
    swap_chain_queue().is_none_or(PresentQueue::drained)
}

static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn plain_presented() {
    if swap_chain_queue().is_some() {
        COUNTS[0].fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn wrote_buffer(own: bool) {
    if swap_chain_queue().is_some() {
        COUNTS[1].fetch_add(1, Ordering::Relaxed);
        if !own {
            COUNTS[2].fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(super) fn line() {
    if swap_chain_queue().is_none() {
        return;
    }
    let [plain, writes, outside] = COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if outside == 0 {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            plain,
            writes,
            outside,
            "present queue: plain presents, lists that wrote a swap chain buffer, and those outside the swap chain's own queue"
        );
    } else {
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            plain,
            writes,
            outside,
            "present queue: lists wrote a swap chain buffer outside the swap chain's own queue"
        );
    }
}

impl PresentQueue {
    pub(crate) fn new(device: &ID3D12Device, graphics: &ID3D12CommandQueue) -> windows::core::Result<PresentQueue> {
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0,
                ..Default::default()
            })?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok(PresentQueue { queue, fence, graphics: graphics.clone(), sent: Mutex::new(0) })
        }
    }

    fn sent(&self) -> std::sync::MutexGuard<'_, u64> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn completed(&self) -> u64 {
        unsafe { self.fence.GetCompletedValue() }
    }

    pub(crate) fn run(
        &self,
        after: &[(&ID3D12Fence, u64)],
        list: &ID3D12GraphicsCommandList,
        also: Option<(&ID3D12Fence, u64)>,
    ) -> windows::core::Result<u64> {
        self.send(after, list, also, false)
    }

    pub(crate) fn run_generated(
        &self,
        after: &[(&ID3D12Fence, u64)],
        list: &ID3D12GraphicsCommandList,
        also: Option<(&ID3D12Fence, u64)>,
    ) -> windows::core::Result<u64> {
        self.send(after, list, also, true)
    }

    fn send(
        &self,
        after: &[(&ID3D12Fence, u64)],
        list: &ID3D12GraphicsCommandList,
        also: Option<(&ID3D12Fence, u64)>,
        generated: bool,
    ) -> windows::core::Result<u64> {
        let list: ID3D12CommandList = list.cast()?;
        let mut sent = self.sent();
        unsafe {
            for &(fence, value) in after {
                if fence.GetCompletedValue() < value {
                    self.queue.Wait(fence, value)?;
                }
            }
            crate::host::queue_lock::serial_apart(generated, || self.queue.ExecuteCommandLists(&[Some(list)]));
            if let Some((fence, value)) = also {
                self.queue.Signal(fence, value)?;
            }
            self.queue.Signal(&self.fence, *sent + 1)?;
        }
        *sent += 1;
        drain::signalled(drain::Queue::Present, &self.fence, *sent);
        Ok(*sent)
    }

    pub(crate) fn wait_for(&self, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        let _sent = self.sent();
        unsafe {
            if fence.GetCompletedValue() < value {
                self.queue.Wait(fence, value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn signal(&self, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        let _sent = self.sent();
        unsafe { self.queue.Signal(fence, value) }
    }

    pub(crate) fn graphics_after(&self, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        super::issue::drain(super::issue::Why::Present);
        unsafe {
            if fence.GetCompletedValue() < value {
                self.graphics.Wait(fence, value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn idle(&self) {
        let value = {
            let mut sent = self.sent();
            if unsafe { self.queue.Signal(&self.fence, *sent + 1) }.is_err() {
                return;
            }
            *sent += 1;
            *sent
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while self.completed() < value && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    fn drained(&self) -> bool {
        let mut sent = self.sent();
        unsafe {
            if self.queue.Signal(&self.fence, *sent + 1).is_err() {
                return false;
            }
            *sent += 1;
            self.fence.SetEventOnCompletion(*sent, HANDLE::default()).is_ok()
        }
    }
}
