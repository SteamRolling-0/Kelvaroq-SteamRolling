// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// pad:     the warp's colour input, the picture with `margin` pixels on each side mirrored
//          across its edges, so that what a turn uncovers comes from the picture itself.
// restore: the title's interface put back over the warped picture, wherever the picture as
//          presented differs from the picture before the interface was laid over it.

// Both programs share one root signature, which the program carries.
#define PASSES_ROOT "RootConstants(num32BitConstants = 4, b0), DescriptorTable(SRV(t0, numDescriptors = 2), UAV(u0))"

cbuffer Pass : register(b0)
{
    uint2 size;
    uint margin;
    uint spare;
};

Texture2D<float4> source : register(t0);
Texture2D<float4> presented : register(t1);
RWTexture2D<float4> target : register(u0);

// An index outside 0..n-1 reflected back into it, the edge texel repeated once.
int fold(int i, int n)
{
    i = i < 0 ? -i - 1 : i;
    i = i >= n ? 2 * n - i - 1 : i;
    return clamp(i, 0, n - 1);
}

[RootSignature(PASSES_ROOT)]
[numthreads(8, 8, 1)]
void pad(uint3 id : SV_DispatchThreadID)
{
    uint2 outer = size + 2 * margin;
    if (id.x >= outer.x || id.y >= outer.y)
        return;
    int2 at = int2(id.xy) - int(margin);
    target[id.xy] = source[int2(fold(at.x, int(size.x)), fold(at.y, int(size.y)))];
}

[RootSignature(PASSES_ROOT)]
[numthreads(8, 8, 1)]
void restore(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= size.x || id.y >= size.y)
        return;
    float4 laid = presented[id.xy];
    if (any(laid.rgb != source[id.xy].rgb))
        target[id.xy] = laid;
}
