// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// Lane i casts ray i of a side x side fan from the plane z = 0 toward +z and queries the top level twice:
// once for the closest hit, once stopping at the first hit (ACCEPT_FIRST_HIT_AND_END_SEARCH), as the
// replacement shaders query it. It stores 32 bytes: closest status, t, instance index and primitive index,
// then the two barycentrics, the geometry index and the first-hit status. A missed closest query stores
// status 0, t = t max and all ones for the indices.
//
// Built with the build script's flags (apps/kelvaroq-engine/build.rs, compile_to_dxil) by dxc 1.8.2502:
// shaders/replace-dxil/diagnostics/trace_preference.dxil (the build copies only the replacements' files
// from that folder). Read by raytracing/structures/trace_preference/on_warp.rs.

RaytracingAccelerationStructure scene : register(t0, space0);
RWByteAddressBuffer traced : register(u0, space0);

cbuffer Rays : register(b0, space0)
{
    uint side;
    float spread;
    float tmax;
    uint unused;
};

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint i = id.x;
    if (i >= side * side)
    {
        return;
    }
    float2 cell = (float2(i % side, i / side) + 0.5f) / float(side);
    RayDesc ray;
    ray.Origin = float3(lerp(-1.25f, 1.25f, cell.x), lerp(-1.25f, 1.25f, cell.y), 0.0f);
    ray.Direction = float3((cell.x - 0.5f) * spread, (0.5f - cell.y) * spread, 1.0f);
    ray.TMin = 0.0f;
    ray.TMax = tmax;

    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> closest;
    closest.TraceRayInline(scene, RAY_FLAG_NONE, 0xFF, ray);
    while (closest.Proceed())
    {
        if (closest.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE)
        {
            closest.CommitNonOpaqueTriangleHit();
        }
    }

    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> first;
    first.TraceRayInline(scene, RAY_FLAG_NONE, 0xFF, ray);
    while (first.Proceed())
    {
        if (first.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE)
        {
            first.CommitNonOpaqueTriangleHit();
        }
    }

    bool hit = closest.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    bool met = first.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    float2 bary = hit ? closest.CommittedTriangleBarycentrics() : float2(0.0f, 0.0f);
    uint at = i * 32u;
    traced.Store4(at, uint4(hit ? 1u : 0u, asuint(hit ? closest.CommittedRayT() : tmax),
                            hit ? closest.CommittedInstanceIndex() : 0xFFFFFFFFu,
                            hit ? closest.CommittedPrimitiveIndex() : 0xFFFFFFFFu));
    traced.Store4(at + 16u, uint4(asuint(bary.x), asuint(bary.y),
                                  hit ? closest.CommittedGeometryIndex() : 0xFFFFFFFFu, met ? 1u : 0u));
}
