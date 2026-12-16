// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod plan;

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

use kelvaroq_shader::emit::HostShader;
use windows::Win32::Graphics::Direct3D12::*;

use super::super::Shader;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_WAVE_PIN_RETRY").is_ok_and(|v| v.trim() == "0"))
}

static TRIED: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);
static LOST: AtomicU64 = AtomicU64::new(0);

fn host_waves(device: &ID3D12Device) -> Option<(u32, u32)> {
    let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut o1).cast(), size_of_val(&o1) as u32) }
        .ok()
        .map(|()| (o1.WaveLaneCountMin, o1.WaveLaneCountMax))
}

fn binds_alike(a: &HostShader, b: &HostShader) -> bool {
    a.stage == b.stage
        && a.user_data == b.user_data
        && a.samplers == b.samplers
        && a.static_samplers == b.static_samplers
        && a.root_cbvs == b.root_cbvs
        && a.root_srvs == b.root_srvs
        && a.root_uavs == b.root_uavs
        && a.root_indexed_views == b.root_indexed_views
        && a.half_views == b.half_views
        && a.constant_reads == b.constant_reads
        && a.slot_views == b.slot_views
        && a.direct_cbvs == b.direct_cbvs
}

pub(super) fn again(cs: &Shader, device: &ID3D12Device, first: &windows::core::Error) -> Option<HostShader> {
    if !on() || super::super::guard::stopped() {
        return None;
    }
    let t = cs.translated()?;
    let translator = crate::pipeline::translator::chosen();
    let pinned = translator.pinned_wave(&t.host.dxil)?;
    let tried = TRIED.fetch_add(1, Relaxed) + 1;
    let waves = host_waves(device);
    let lost = |why: &str| {
        let lost = LOST.fetch_add(1, Relaxed) + 1;
        tracing::warn!(
            hash = %cs.hash,
            pinned,
            host_waves = ?waves,
            first = %first,
            tried,
            lost,
            "host pipeline: refused with its program pinned to waves of {pinned} lanes, not made again: {why}; its \
             dispatches are dropped (KELVAROQ_WAVE_PIN_RETRY)"
        );
        None
    };
    if t.replaced {
        return lost("its code is a replacement's, of which there is no other form");
    }
    let (form, retry) = match plan::retry(pinned, waves) {
        plan::Retry::Nothing(why) => return lost(why),
        plan::Retry::Unpinned => ("without the pin", true),
        plan::Retry::Lanes32 => ("in the forms of 32-lane waves", false),
    };
    let edited = cs.edited_copy();
    let source = edited.as_deref().unwrap_or(&cs.container);
    let translate = || crate::pipeline::shader_cache::host_shader_wave_retry(source, retry);
    let other = match crate::pipeline::content_cache::retained::lookup(translate) {
        Ok(other) => other,
        Err(e) => return lost(&format!("its translation {form} failed: {e}")),
    };
    if other.dxil == t.host.dxil {
        return lost(&format!("its translation {form} is the same code"));
    }
    if !binds_alike(&t.host, &other) {
        return lost(&format!("its translation {form} binds otherwise"));
    }
    tracing::info!(
        hash = %cs.hash,
        pinned,
        host_waves = ?waves,
        asks = ?translator.pinned_wave(&other.dxil),
        first = %first,
        "host pipeline: refused with its program pinned to waves of {pinned} lanes, made again {form} (exact)"
    );
    Some(other)
}

pub(super) fn made(
    cs: &Shader,
    made: windows::core::Result<ID3D12PipelineState>,
) -> Option<ID3D12PipelineState> {
    match made {
        Ok(pso) => {
            let n = MADE.fetch_add(1, Relaxed) + 1;
            tracing::info!(hash = %cs.hash, made = n, tried = TRIED.load(Relaxed), "host pipeline: made again from the other form");
            Some(pso)
        }
        Err(e) => {
            let lost = LOST.fetch_add(1, Relaxed) + 1;
            tracing::warn!(
                hash = %cs.hash,
                error = %e,
                lost,
                tried = TRIED.load(Relaxed),
                "host pipeline: refused again from the other form of its program, its dispatches are dropped"
            );
            None
        }
    }
}
