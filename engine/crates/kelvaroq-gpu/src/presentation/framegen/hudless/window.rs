// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Arc, COUNTS, HELD, MOST_PICTURES, OnceLock, Pick, Picture, Pool, Relaxed, pick};
use crate::presentation::framegen::{streamline, xefg};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

pub(super) fn retained() -> usize {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON
        .get_or_init(|| std::env::var("KELVAROQ_FG_HUDLESS_WINDOW").is_ok_and(|v| v.trim() == "1"))
    {
        return 0;
    }
    if xefg::live() {
        xefg::KEPT
    } else if streamline::live() {
        streamline::buffers().map_or(0, streamline::window)
    } else {
        0
    }
}

pub(super) fn room(desc: &D3D12_RESOURCE_DESC) -> bool {
    let Some(host) = crate::host::host() else {
        return false;
    };
    let Some(figures) = crate::memory::card_budget::figures() else {
        return false;
    };
    if figures.used >= figures.target() {
        return false;
    }
    let bytes = unsafe {
        host.device
            .GetResourceAllocationInfo(0, &[*desc])
            .SizeInBytes
    };
    bytes <= figures.target().saturating_sub(figures.used)
}

impl Pool {
    pub(super) fn acquire(
        &mut self,
        retained: usize,
        room: impl FnOnce(&D3D12_RESOURCE_DESC) -> bool,
        make: impl FnOnce(&D3D12_RESOURCE_DESC) -> Option<ID3D12Resource>,
    ) -> Option<Arc<Picture>> {
        let (size, format) = self.made_for;
        let in_use: Vec<bool> = self
            .pictures
            .iter()
            .map(|p| Arc::strong_count(p) > 1)
            .collect();
        match pick(&in_use, MOST_PICTURES + retained) {
            Pick::Free(i) => Some(self.pictures[i].clone()),
            Pick::Make => {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(size[0]),
                    Height: size[1],
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT(format),
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Flags: D3D12_RESOURCE_FLAG_NONE,
                    ..Default::default()
                };
                if self.pictures.len() >= MOST_PICTURES && !room(&desc) {
                    COUNTS[HELD].fetch_add(1, Relaxed);
                    return None;
                }
                let texture = make(&desc)?;
                let made = Arc::new(Picture {
                    texture,
                    made_for: self.made_for,
                });
                self.pictures.push(made.clone());
                tracing::debug!(
                    pictures = self.pictures.len(),
                    picture = format_args!("{}x{} format {}", size[0], size[1], format),
                    "frame generation, the picture without the interface: a picture of ours made"
                );
                Some(made)
            }
            Pick::Held => {
                COUNTS[HELD].fetch_add(1, Relaxed);
                None
            }
        }
    }
}
