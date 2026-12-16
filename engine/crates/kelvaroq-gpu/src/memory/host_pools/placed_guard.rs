// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod selection;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

static REMOVED: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Outcome {
    pub kept: usize,
    #[cfg(test)]
    pub removed: usize,
    pub result: Option<windows::core::Result<()>>,
}

impl Outcome {
    pub(crate) fn took(&self) -> bool {
        matches!(self.result, Some(Ok(())))
    }
}

fn parse(text: Option<&str>) -> bool {
    text.map(str::trim) != Some("0")
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var("KELVAROQ_RESIDENCY_PLACED_GUARD").ok().as_deref());
        if on {
            tracing::info!(
                "residency priorities: placed buffers are kept out of the calls, the system takes committed resources and heaps only \
                 (KELVAROQ_RESIDENCY_PLACED_GUARD)"
            );
        }
        on
    })
}

pub(crate) fn removed() -> u64 {
    REMOVED.load(Ordering::Relaxed)
}

pub(crate) fn set_with(
    device: &ID3D12Device1,
    objects: &[Option<ID3D12Pageable>],
    priorities: &[D3D12_RESIDENCY_PRIORITY],
    guard: bool,
) -> Outcome {
    debug_assert_eq!(objects.len(), priorities.len());
    let count = objects.len();
    let filtered = selection::without_pieces(objects, priorities, guard, |object| {
        object.as_ref().is_some_and(|o| super::super::heaps::is_piece(o))
    });
    let call = |objects: &[Option<ID3D12Pageable>], priorities: &[D3D12_RESIDENCY_PRIORITY]| {
        unsafe {
            device.SetResidencyPriority(objects.len() as u32, objects.as_ptr(), priorities.as_ptr())
        }
    };
    let (objects, priorities) = filtered.as_ref().map_or((objects, priorities), |(kept, levels)| {
        (kept.as_slice(), levels.as_slice())
    });
    let removed = count - objects.len();
    if removed != 0 && REMOVED.fetch_add(removed as u64, Ordering::Relaxed) == 0 {
        tracing::info!(
            removed,
            "residency priorities: a placed buffer was kept out of a priority call (said once; counted, KELVAROQ_RESIDENCY_PLACED_GUARD)"
        );
    }
    let result = (!objects.is_empty()).then(|| call(objects, priorities));
    Outcome {
        kept: objects.len(),
        #[cfg(test)]
        removed,
        result,
    }
}

pub(crate) fn set(
    device: &ID3D12Device1,
    objects: &[Option<ID3D12Pageable>],
    priorities: &[D3D12_RESIDENCY_PRIORITY],
) -> Outcome {
    set_with(device, objects, priorities, on())
}
