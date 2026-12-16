// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ROOT_CONSTANT_COUNT, Words};

const FFX_A: &str = include_str!("../cas/ffx_a.h");
const FFX_CAS: &str = include_str!("../cas/ffx_cas.h");

pub(super) const TILE: u32 = 16;

pub(super) const HDR_CEILING: f32 = 1023.0;

const PROXY_TOP: f32 = HDR_CEILING / (HDR_CEILING + 1.0);

#[cfg(test)]
fn hdr_in(x: f32) -> f32 {
    let x = x.max(0.0);
    x / (1.0 + x)
}

#[cfg(test)]
fn hdr_out(y: f32) -> f32 {
    let y = y.clamp(0.0, PROXY_TOP);
    y / (1.0 - y)
}

fn half_bits(f: f32) -> u16 {
    let u = f.to_bits();
    let sign = ((u >> 16) & 0x8000) as u16;
    let e = (u >> 23) & 0xff;
    let mantissa = u & 0x7f_ffff;
    let (base, shift) = match e {
        0..103 => (0, 24),
        103..113 => (0x400 >> (113 - e), 126 - e),
        113..143 => ((e - 112) << 10, 13),
        _ => (0x7bff, 24),
    };
    sign | (base + (mantissa >> shift)) as u16
}

pub(super) fn setup(sharpness: f32, width: u32, height: u32) -> Words {
    let (w, h) = (width as f32, height as f32);
    let mut out = [0u32; ROOT_CONSTANT_COUNT as usize];
    out[0] = (w * (1.0 / w)).to_bits();
    out[1] = (h * (1.0 / h)).to_bits();
    out[2] = (0.5 * w * (1.0 / w) - 0.5).to_bits();
    out[3] = (0.5 * h * (1.0 / h) - 0.5).to_bits();
    let s = sharpness.clamp(0.0, 1.0);
    let peak = -(1.0 / (5.0 * s + (-8.0 * s + 8.0)));
    out[4] = peak.to_bits();
    out[5] = u32::from(half_bits(peak)) | (u32::from(half_bits(0.0)) << 16);
    out[6] = (8.0 * w * (1.0 / w)).to_bits();
    out[7] = 0;
    out[8] = width.saturating_sub(1);
    out[9] = height.saturating_sub(1);
    out
}

pub(super) fn source(hdr: bool) -> String {
    let hooks = format!(
        r#"
cbuffer Constants : register(b0) {{ uint4 cas0; uint4 cas1; uint2 last; }};
Texture2D<float4> picture : register(t0);
RWTexture2D<float4> sharpened : register(u0);
float3 kv_read(int2 p) {{ return picture.Load(int3(clamp(p, int2(0, 0), int2(last)), 0)).rgb; }}
#if KV_CAS_HDR
AF3 CasLoad(ASU2 p) {{ AF3 c = max(kv_read(p), 0.0); return c / (1.0 + c); }}
AF3 kv_back(AF3 y) {{ y = clamp(y, 0.0, {PROXY_TOP:?}); return y / (1.0 - y); }}
#else
AF3 CasLoad(ASU2 p) {{ return kv_read(p); }}
AF3 kv_back(AF3 y) {{ return y; }}
#endif
void CasInput(inout AF1 r, inout AF1 g, inout AF1 b) {{}}
"#
    );
    let entry = format!(
        r#"
void kv_filter(AU2 p) {{
    if (p.x > last.x || p.y > last.y) return;
    AF3 c;
    CasFilter(c.r, c.g, c.b, p, cas0, cas1, true);
    sharpened[p] = float4(kv_back(c), picture.Load(int3(p, 0)).a);
}}
[numthreads(64, 1, 1)]
void main(uint3 thread : SV_GroupThreadID, uint3 group : SV_GroupID) {{
    AU2 p = ARmp8x8(thread.x) + AU2(group.x * {TILE}u, group.y * {TILE}u);
    kv_filter(p);
    kv_filter(p + AU2(8u, 0u));
    kv_filter(p + AU2(8u, 8u));
    kv_filter(p + AU2(0u, 8u));
}}
"#
    );
    let exact = if hdr { "#define CAS_GO_SLOWER 1\n" } else { "" };
    format!(
        "#define A_GPU 1\n#define A_HLSL 1\n#define KV_CAS_HDR {}\n{exact}{FFX_A}\n{hooks}\n{FFX_CAS}\n{entry}",
        u8::from(hdr)
    )
}
