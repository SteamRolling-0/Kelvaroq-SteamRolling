// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE, D3D12_RAYTRACING_GEOMETRY_DESC,
    D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS, D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
};

pub(super) const PERFORM_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE.0 as u32;
const ALLOW_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE.0 as u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Inputs {
    pub(super) flags: u32,
    pub(super) layout: u64,
}

impl Inputs {
    pub(super) fn of(flags: u32, layout: u64) -> Self {
        Inputs { flags: flags & !PERFORM_UPDATE, layout }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoUpdate {
    Without,
    OtherInputs,
}

pub(super) fn layout(
    top: bool,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    has_transform: impl Fn(usize) -> bool,
) -> u64 {
    let mut digest = Digest::default();
    digest.add(u64::from(top));
    digest.add(if top { u64::from(count) } else { geometries.len() as u64 });
    if top {
        return digest.0;
    }
    for (g, d) in geometries.iter().enumerate() {
        digest.add(d.Type.0 as u64);
        digest.add(u64::from(d.Flags.0 as u32));
        if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES {
            let t = unsafe { d.Anonymous.Triangles };
            digest.add(t.VertexFormat.0 as u64);
            digest.add(u64::from(t.VertexCount));
            digest.add(t.IndexFormat.0 as u64);
            digest.add(u64::from(t.IndexCount));
            digest.add(u64::from(t.Transform3x4 != 0 || has_transform(g)));
        } else if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS {
            let a = unsafe { d.Anonymous.AABBs };
            digest.add(a.AABBCount);
        }
    }
    digest.0
}

struct Digest(u64);

impl Default for Digest {
    fn default() -> Self {
        Digest(0xcbf2_9ce4_8422_2325)
    }
}

impl Digest {
    fn add(&mut self, word: u64) {
        for byte in word.to_le_bytes() {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    Level,
    Layout,
    Signature,
}

impl Check {
    pub(super) fn current() -> Self {
        if super::build_overlap::enabled() {
            Self::Signature
        } else if checked() {
            Self::Layout
        } else {
            Self::Level
        }
    }

    pub(super) fn checks_source(self) -> bool {
        self != Self::Level
    }
}

pub(super) fn update_flags(
    standing: Option<(bool, bool, Inputs)>,
    top: bool,
    asked: u32,
    layout: u64,
    check: Check,
) -> Result<u32, NoUpdate> {
    let Some((_, _, built)) = standing.filter(|&(level, updatable, _)| level == top && updatable) else {
        return Err(NoUpdate::Without);
    };
    if check == Check::Level {
        return Ok(asked);
    }
    if built.flags & ALLOW_UPDATE == 0
        || built.layout != layout
        || (check == Check::Signature && built.flags != (asked & !PERFORM_UPDATE))
    {
        return Err(NoUpdate::OtherInputs);
    }
    Ok(built.flags | PERFORM_UPDATE)
}

pub(super) fn output_bytes(full: u64, source: Option<u64>, limit: Option<u64>) -> Option<u64> {
    let bytes = source.unwrap_or(full);
    limit.is_none_or(|room| bytes <= room).then_some(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CopySource {
    pub(super) gpu: u64,
    pub(super) top: bool,
    pub(super) bytes: u64,
}

pub(super) fn copy_planned_for(planned: CopySource, now: Option<CopySource>, checked: bool) -> bool {
    !checked || now == Some(planned)
}

pub(super) fn checked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted(std::env::var("KELVAROQ_RT_UPDATE_CHECK").ok().as_deref());
        tracing::info!(
            on,
            "host ray tracing: {} (KELVAROQ_RT_UPDATE_CHECK)",
            if on {
                "an update repeats its build's host inputs and runs where the structure stands, else it is a full \
                 build; a copy is recorded only from the source it was sized for"
            } else if super::build_overlap::enabled() {
                "off for copies and non-strict updates"
            } else {
                "off, every update of an updatable structure of the level runs with the title's flags at its name"
            }
        );
        on
    })
}

fn wanted(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) static OTHER_INPUTS: AtomicU64 = AtomicU64::new(0);
pub(super) static MOVED: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(super) fn taken() -> (u64, u64) {
    (OTHER_INPUTS.swap(0, std::sync::atomic::Ordering::Relaxed), MOVED.swap(0, std::sync::atomic::Ordering::Relaxed))
}
