// SPDX-License-Identifier: GPL-3.0-or-later

// Suppress unsupported peaks before this diffuse resolve becomes history.
// No exposure, motion or colour estimate is carried from a different frame.

cbuffer Bounds : register(b0) {
    uint2 size;
    uint base;
    uint cell;
};
ByteAddressBuffer parameters : register(t0);
Texture2D<float> depth : register(t1);
RWTexture2D<uint> diffuse : register(u0);
RWStructuredBuffer<float> grid : register(u1);

bool packedResolve() {
    // Resolve constants c1.xy are the active extent. c2.w selects RGB9E5.
    uint2 outputSize, depthSize;
    diffuse.GetDimensions(outputSize.x, outputSize.y);
    depth.GetDimensions(depthSize.x, depthSize.y);
    return parameters.Load(base + 44) != 0
        && all(parameters.Load2(base + 16) == asuint(float2(size)))
        && all(outputSize == size) && all(depthSize == size);
}

bool surface(uint2 p) {
    // Positive reversed depth through 1. Bit comparisons also exclude NaNs and infinity.
    uint z = asuint(depth.Load(int3(p, 0)));
    return z > 0 && z <= asuint(1.0f);
}

float3 unpackLight(uint word) {
    uint3 mantissa = uint3(word, word >> 9, word >> 18) & 511u;
    return float3(mantissa) * asfloat(((word >> 27) + 103u) << 23);
}

float peak(float3 c) {
    return max(c.r, max(c.g, c.b));
}

uint packBelow(float3 c) {
    // Round down so quantization can never push a channel back above the bound.
    uint e = max(asuint(peak(c)) >> 23, 111u) - 111u;
    uint3 m = min(uint3(c * asfloat((151u - e) << 23)), 511u);
    return (e << 27) | (m.b << 18) | (m.g << 9) | m.r;
}

uint stride() {
    return (size.x + cell - 1) / cell + 1;
}

// A stratified neighbourhood wider than a single bright patch. Fourth roots
// keep a few sky misses from setting their own ceiling. Black geometry counts.
groupshared float2 sums[256];

[numthreads(16, 16, 1)]
void measure(uint3 node : SV_GroupID, uint3 lane : SV_GroupThreadID, uint i : SV_GroupIndex) {
    int2 jitter = int2((lane.y * 5 + 3) & 15, (lane.x * 7 + 4) & 15);
    int2 q = int2(node.xy * cell) + (int2(lane.xy) - 8) * 16 + jitter;
    float2 sampleSum = 0;
    if (packedResolve() && all(q >= 0) && all(q < int2(size))) {
        if (surface(uint2(q))) {
            float v = peak(unpackLight(diffuse[uint2(q)]));
            if (v < 65408.0f)
                sampleSum = float2(sqrt(sqrt(v)), 1.0f);
        }
    }
    sums[i] = sampleSum;
    GroupMemoryBarrierWithGroupSync();
    [unroll]
    for (uint stepSize = 128; stepSize > 0; stepSize >>= 1) {
        if (i < stepSize)
            sums[i] += sums[i + stepSize];
        GroupMemoryBarrierWithGroupSync();
    }
    if (i == 0) {
        float mean = sums[0].x / max(1.0f, sums[0].y);
        float squared = mean * mean;
        grid[node.y * stride() + node.x] = sums[0].y >= 16 ? squared * squared : -1.0f;
    }
}

[numthreads(8, 8, 1)]
void limit(uint3 id : SV_DispatchThreadID) {
    uint2 p = id.xy;
    if (any(p >= size) || !packedResolve())
        return;
    if (!surface(p))
        return;

    uint word = diffuse[p];
    if (word == 0)
        return;
    uint2 node = p / cell;
    uint a = node.y * stride() + node.x;
    uint b = a + stride();
    float4 neighbours = float4(grid[a], grid[a + 1], grid[b], grid[b + 1]);
    if (any(neighbours < 0))
        return;
    float2 t = (float2(p % cell) + 0.5f) / float(cell);
    float2 rows = lerp(neighbours.xz, neighbours.yw, t.x);
    float reference = lerp(rows.x, rows.y, t.y);
    // Keep three stops of headroom. A saturated centre has lost its magnitude.
    float3 c = unpackLight(word);
    float v = peak(c);
    float bound = reference * (v >= 65408.0f ? 1.0f : 8.0f);
    if (v > bound)
        diffuse[p] = packBelow(c * (bound / v));
}
