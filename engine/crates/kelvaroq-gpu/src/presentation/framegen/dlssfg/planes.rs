// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATES,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

use super::{OVER_REST, Over, PICTURE_REST, Pictures, describe};

pub(super) fn can_copy(scene: DXGI_FORMAT, output: DXGI_FORMAT, guard: bool) -> bool {
    !guard || scene == output
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    Generated,
    Native,
    Kept,
}

pub(super) fn after_evaluation(feature: bool, success: bool, recover: bool) -> Route {
    if feature && success {
        Route::Generated
    } else if recover {
        Route::Native
    } else {
        Route::Kept
    }
}

pub(super) fn reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_FG_REUSE_SCENE").is_ok_and(|v| v.trim() == "1"))
}

pub(super) fn prepare(
    slot: Option<&Arc<Pictures>>,
    key: (u32, u32, i32),
    count: usize,
    over: &[Over<'_>],
    reuse: bool,
    mut make: impl FnMut(&D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES) -> Option<ID3D12Resource>,
) -> Option<Arc<Pictures>> {
    let (descs, over_for): (Vec<_>, Vec<_>) =
        over.iter().map(|plane| describe(&plane.0.texture)).unzip();
    let matching = slot.filter(|p| p.made_for == key && p.generated.len() == count);
    if let Some(p) = matching.filter(|p| p.over_for == over_for) {
        return Some(p.clone());
    }
    let (kept, generated) = scene(
        matching.filter(|_| reuse).map(Arc::as_ref),
        key,
        count,
        &mut make,
    )?;
    let over = descs
        .into_iter()
        .zip(over)
        .map(|(mut desc, plane)| {
            desc.Alignment = 0;
            desc.Flags = D3D12_RESOURCE_FLAG_NONE;
            Some((make(&desc, OVER_REST)?, plane.1))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Arc::new(Pictures {
        kept,
        generated,
        over,
        made_for: key,
        over_for,
    }))
}

fn scene(
    slot: Option<&Pictures>,
    key: (u32, u32, i32),
    count: usize,
    mut make: impl FnMut(&D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES) -> Option<ID3D12Resource>,
) -> Option<(ID3D12Resource, Vec<ID3D12Resource>)> {
    if let Some(p) = slot {
        return Some((p.kept.clone(), p.generated.clone()));
    }
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(key.0),
        Height: key.1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT(key.2),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let kept = make(&desc, PICTURE_REST)?;
    let generated = (0..count)
        .map(|_| make(&desc, PICTURE_REST))
        .collect::<Option<Vec<_>>>()?;
    Some((kept, generated))
}
