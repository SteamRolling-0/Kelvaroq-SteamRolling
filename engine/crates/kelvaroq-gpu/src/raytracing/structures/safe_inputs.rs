// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;

use super::{Kernel, KernelLayout, compile_kernel};

pub(super) const LIMIT_BITS: u32 = 0x5015_02F9;
#[cfg(test)]
pub(super) const NAN32: u32 = 0x7FC0_0000;

fn requested() -> bool {
    std::env::var_os("KELVAROQ_RT_SAFE_INPUTS").is_none_or(|v| v != "0")
}

static ON: AtomicBool = AtomicBool::new(false);

pub(super) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub(super) struct Kernels {
    pub(super) vertices: Kernel,
    pub(super) indices: Kernel,
}

const LAYOUT: KernelLayout = KernelLayout {
    constants: 4,
    srvs: 1,
    uavs: 1,
};

pub(super) fn arm(device: &ID3D12Device) -> Option<Kernels> {
    static SAID: OnceLock<()> = OnceLock::new();
    let made = requested()
        .then(|| {
            let vertices = compile_kernel(device, "checked positions", VERTICES, &LAYOUT)?;
            let indices = compile_kernel(device, "checked indices", INDICES, &LAYOUT)?;
            Some(Kernels { vertices, indices })
        })
        .flatten();
    ON.store(made.is_some(), Ordering::Relaxed);
    SAID.get_or_init(|| {
        tracing::info!(
            on = made.is_some(),
            asked = requested(),
            "host ray tracing: bottom levels read checked copies of their triangles: a NaN, infinite or larger than 1e10 \
             position makes its triangles inactive, an index past the vertex count makes its triangle degenerate \
             (KELVAROQ_RT_SAFE_INPUTS=0: read as before)"
        );
    });
    made
}

pub(super) fn tight_stride(format: u32) -> Option<u64> {
    match format {
        6 => Some(12),
        10 => Some(8),
        34 => Some(4),
        _ => None,
    }
}

pub(super) fn vertex_bytes(format: u32, vertices: u32) -> u64 {
    (u64::from(vertices) * tight_stride(format).unwrap_or(12)).next_multiple_of(256)
}

pub(super) fn index_bytes(size: u32, count: u32) -> u64 {
    let bytes = if size == 4 {
        u64::from(count) * 4
    } else {
        u64::from(count.div_ceil(6)) * 12
    };
    bytes.next_multiple_of(256)
}

pub(super) fn index_groups(size: u32, count: u32) -> u32 {
    let threads = if size == 4 {
        count / 3 + 1
    } else {
        count.div_ceil(6)
    };
    threads.div_ceil(64).max(1)
}

pub(super) fn sound(bits: u32) -> bool {
    bits & 0x7FFF_FFFF <= LIMIT_BITS
}

pub(super) static ZEROED_TRANSFORMS: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECKED_VERTICES: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECKED_INDICES: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(super) fn taken() -> (u64, u64, u64) {
    (
        CHECKED_VERTICES.swap(0, Ordering::Relaxed),
        CHECKED_INDICES.swap(0, Ordering::Relaxed),
        ZEROED_TRANSFORMS.swap(0, Ordering::Relaxed),
    )
}

pub(super) fn transform(bytes: [u32; 12]) -> [u32; 12] {
    checked_transform(on(), bytes)
}

fn checked_transform(on: bool, bytes: [u32; 12]) -> [u32; 12] {
    if !on || bytes.iter().all(|&b| sound(b)) {
        return bytes;
    }
    ZEROED_TRANSFORMS.fetch_add(1, Ordering::Relaxed);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "host ray tracing: a geometry's transform holds a NaN, infinite or larger than 1e10 entry; its triangles \
             are built as a point (the first of these said)"
        );
    });
    [0; 12]
}

pub(super) const VERTICES: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint format; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
bool sound32(uint b) { return (b & 0x7FFFFFFFu) <= 0x501502F9u; }
bool sound16(uint h) { return (h & 0x7C00u) != 0x7C00u; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint a = bias + stride * v;
    if (format == 6u) {
        uint3 p = vb.Load3(a);
        bool ok = sound32(p.x) && sound32(p.y) && sound32(p.z);
        outb.Store3(12u * v, ok ? p : uint3(0x7FC00000u, 0x7FC00000u, 0x7FC00000u));
    } else if (format == 10u) {
        uint x = half_at(a);
        uint y = half_at(a + 2u);
        uint z = half_at(a + 4u);
        uint w = half_at(a + 6u);
        bool ok = sound16(x) && sound16(y) && sound16(z);
        outb.Store2(8u * v, ok ? uint2(x | (y << 16), z | (w << 16)) : uint2(0x7E007E00u, 0x7E007E00u));
    } else {
        uint x = half_at(a);
        uint y = half_at(a + 2u);
        bool ok = sound16(x) && sound16(y);
        outb.Store(4u * v, ok ? (x | (y << 16)) : 0x7E007E00u);
    }
}
";

pub(super) const INDICES: &str = r"
cbuffer C : register(b0) { uint count; uint size; uint bias; uint vertices; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint index_at(uint k) {
    if (k >= count) return 0u;
    if (size == 4u) return ib.Load(bias + 4u * k);
    uint a = bias + 2u * k;
    return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint kept(uint i) { return i < vertices ? i : 0u; }
uint3 triangle_at(uint k) {
    uint3 i = uint3(index_at(k), index_at(k + 1u), index_at(k + 2u));
    if (k + 3u > count) return uint3(kept(i.x), kept(i.y), kept(i.z));
    return (i.x < vertices && i.y < vertices && i.z < vertices) ? i : uint3(0u, 0u, 0u);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (size == 4u) {
        uint whole = count / 3u;
        if (p < whole) {
            outb.Store3(12u * p, triangle_at(3u * p));
        } else if (p == whole) {
            for (uint k = 3u * p; k < count; k++) outb.Store(4u * k, kept(index_at(k)));
        }
        return;
    }
    if (6u * p >= count) return;
    uint3 a = triangle_at(6u * p);
    uint3 b = triangle_at(6u * p + 3u);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";
