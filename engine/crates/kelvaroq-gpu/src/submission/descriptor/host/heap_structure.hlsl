// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// One lane traces the pass's ray from view-heap slot `slot` as the five CS_TraceShadowRays replacements trace
// their heap copy: heap_structure_at(slot), then shadow_rays_trace on ResourceDescriptorHeap[slot], both from
// trace_shadow_rays.hlsli as those programs include it. It stores what the code after the walk reads: the hit,
// t, the primitive and the hit kind.
//
// Built with the build script's flags (apps/kelvaroq-engine/build.rs, compile_to_dxil) by dxc 1.8.2502:
// shaders/replace-dxil/diagnostics/heap_structure.dxil (the build copies only the replacements' files from
// that folder). Read by submission/descriptor/host/structure_mark_tests/on_warp.rs.

#include "../../../../../../shaders/replace/trace_shadow_rays.hlsli"

cbuffer Pass : register(b0, space0)
{
    uint slot;
    float tmax;
    uint2 unused;
    float4 origin;
    float4 direction;
};
RWByteAddressBuffer traced : register(u0, space0);
SamplerState body_sampler : register(s0, space0);

[numthreads(1, 1, 1)]
void main()
{
    ShadowRaysPass shadow_pass = (ShadowRaysPass)0;
    ShadowRaysHit hit = shadow_rays_miss(tmax);
    if (heap_structure_at(slot))
    {
        RaytracingAccelerationStructure structure = ResourceDescriptorHeap[slot];
        hit = shadow_rays_trace(structure, origin.xyz, 0.0f, direction.xyz, tmax, shadow_pass, body_sampler);
    }
    traced.Store4(0, uint4(hit.hit ? 1u : 0u, asuint(hit.t), hit.primitive, hit.kind));
}
