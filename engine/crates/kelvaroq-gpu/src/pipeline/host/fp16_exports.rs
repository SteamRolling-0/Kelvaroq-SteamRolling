// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::D3D12_RT_FORMAT_ARRAY;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::Shader;
use super::GraphicsState;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FP16_EXPORTS").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "pixel programs: exports to 16-bit float targets made as the console's (finite values past 65504 \
             kept at 65504, not infinities); KELVAROQ_FP16_EXPORTS=0: as before"
        );
        on
    })
}

fn half_float(format: DXGI_FORMAT) -> bool {
    matches!(
        format,
        DXGI_FORMAT_R16G16B16A16_FLOAT
            | DXGI_FORMAT_R16G16_FLOAT
            | DXGI_FORMAT_R16_FLOAT
            | DXGI_FORMAT_R11G11B10_FLOAT
            | DXGI_FORMAT_R9G9B9E5_SHAREDEXP
    )
}

fn half_targets(targets: &D3D12_RT_FORMAT_ARRAY) -> u8 {
    let count = (targets.NumRenderTargets as usize).min(8);
    (0..count).filter(|&n| half_float(targets.RTFormats[n])).fold(0, |mask, n| mask | 1 << n)
}

pub(super) fn targets(g: &GraphicsState) -> u8 {
    if on() { half_targets(&g.targets) } else { 0 }
}

type Variants = HashMap<(String, Option<u8>, u8), Option<Arc<Shader>>>;

static VARIANTS: Mutex<Option<Variants>> = Mutex::new(None);

pub(super) fn variant(ps: &Arc<Shader>, mask: u8) -> Option<Arc<Shader>> {
    if mask == 0 || ps.fp16 != 0 || ps.stage != "pixel" || ps.translated()?.replaced {
        return None;
    }
    let key = (ps.hash.clone(), ps.effects, mask);
    if let Some(made) = VARIANTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|v| v.get(&key)) {
        return made.clone();
    }
    let v = Arc::new(Shader {
        stage: ps.stage,
        hash: format!("{}.fp16-{mask:02x}", ps.hash),
        container: ps.container.clone(),
        prune: ps.prune.clone(),
        fp16: mask,
        fixed_rows: ps.fixed_rows,
        effects: ps.effects,
        carries: OnceLock::new(),
        translated: OnceLock::new(),
        original: OnceLock::new(),
        quad: OnceLock::new(),
    });
    let made = if v.translated().is_some() {
        Some(v)
    } else {
        tracing::warn!(
            pixel = %ps.hash,
            targets = format_args!("{mask:#04x}"),
            "pixel programs: the variant with exports to 16-bit float targets made as the console's does not \
             translate; the program's translation is kept (its brightest values may become infinities there)"
        );
        None
    };
    let mut variants = VARIANTS.lock().unwrap_or_else(|e| e.into_inner());
    variants.get_or_insert_with(HashMap::new).entry(key).or_insert(made).clone()
}
