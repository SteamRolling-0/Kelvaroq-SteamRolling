// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::core::HRESULT;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Timing {
    pub(super) chain_flags: DXGI_SWAP_CHAIN_FLAG,
    pub(super) interval: u32,
    pub(super) present_flags: DXGI_PRESENT,
}

impl Timing {
    pub(super) fn new(allowed: bool, supported: bool, sync: bool) -> Self {
        let tearing = allowed && supported;
        Self {
            chain_flags: if tearing {
                DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING
            } else {
                DXGI_SWAP_CHAIN_FLAG(0)
            },
            interval: u32::from(sync && !allowed),
            present_flags: if tearing {
                DXGI_PRESENT_ALLOW_TEARING
            } else {
                DXGI_PRESENT(0)
            },
        }
    }

    pub(super) fn waitable(mut self) -> Self {
        self.chain_flags |= DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        self
    }

    fn resize_flags(self) -> DXGI_SWAP_CHAIN_FLAG {
        self.chain_flags
    }

    pub(super) fn descriptor(
        self,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        buffers: u32,
    ) -> DXGI_SWAP_CHAIN_DESC1 {
        DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: buffers,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: self.chain_flags.0 as u32,
            ..Default::default()
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct SwapChain {
    pub(crate) raw: IDXGISwapChain3,
    pub(super) timing: Timing,
}

impl SwapChain {
    pub(crate) unsafe fn present(&self) -> HRESULT {
        unsafe {
            self.raw
                .Present(self.timing.interval, self.timing.present_flags)
        }
    }

    pub(super) unsafe fn resize(
        &self,
        count: u32,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> windows::core::Result<()> {
        unsafe {
            self.raw
                .ResizeBuffers(count, width, height, format, self.timing.resize_flags())
        }
    }
}
