// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

cbuffer Frame : register(b0) {
    uint2 size;
    uint reuse;
    uint checkCamera;
    float2 jitterDelta;
    float2 currentJitter;
    float4 previousX;
    float4 previousY;
    float4 previousW;
    float2 invertedDepth;
};
Texture2D<float4> color : register(t0);
Texture2D<float> depth : register(t1);
Texture2D<float2> motion : register(t2);
Texture2D<float2> history : register(t3);
RWTexture2D<float4> filtered : register(u0);
RWTexture2D<float2> nextHistory : register(u1);

float luminance(float3 rgb) {
    return dot(rgb, float3(0.2126, 0.7152, 0.0722));
}

// A static point can change depth during a pan. Compare in the previous
// view, and require the guest motion to agree with the camera projection.
bool sameSurface(int2 p, float z, float2 v, float oldDepth) {
    if (checkCamera == 0) return abs(oldDepth - z) < z * 0.02;
    float2 halfScreen = float2(size) * float2(0.5, -0.5);
    float2 ndc = (float2(p) + 0.5 + currentJitter - 0.5 * float2(size)) / halfScreen;
    float distanceNow = invertedDepth.y / (z + invertedDepth.x);
    float4 pointNow = float4(ndc * distanceNow, distanceNow, 1);
    float w = dot(previousW, pointNow);
    if (!(w > 0)) return false;
    float2 xy = float2(dot(previousX, pointNow), dot(previousY, pointNow)) / w;
    float expected = invertedDepth.y / w - invertedDepth.x;
    return all(abs((xy - ndc) * halfScreen - v) <= 0.75)
        && expected > 0 && expected <= 1 && oldDepth > 0 && oldDepth <= 1
        && abs(oldDepth - expected) < expected * 0.02;
}

// Motion is unjittered, in render pixels towards the previous view.
// The guest's dispatch jitter has the opposite sign to its projection offset.
float resolve(int2 p, float3 rgb, float y, float z) {
    if (reuse == 0 || !(z > 0 && z <= 1 && y > 0.0001 && y < 65504)) return y;
    float2 v = motion[p];
    if (!all(abs(v) <= 64)) return y;
    float2 q = p + v + jitterDelta;
    if (any(q < 0) || any(q > float2(size) - 1)) return y;
    float2 old = history[int2(floor(q + 0.5))];
    if (!sameSurface(p, z, v, old.y) || !(abs(old.x - y) < y * 0.4)) return y;

    // Reject silhouettes, chromatic detail and coherent gradients. Only an
    // isolated luminance deviation on a locally uniform surface is eligible.
    const int2 offsets[4] = { int2(-1,0), int2(1,0), int2(0,-1), int2(0,1) };
    float lo = 65504, hi = 0, mean = 0;
    [unroll] for (int i = 0; i < 4; ++i) {
        int2 t = p + offsets[i];
        if (any(t < 0) || any(t >= int2(size))) return y;
        float3 neighbor = color[t].rgb;
        float n = luminance(neighbor);
        if (!(n > 0 && abs(depth[t] - z) < z * 0.02)) return y;
        if (any(abs(neighbor * y - rgb * n) > (0.12 * n * y))) return y;
        lo = min(lo, n);
        hi = max(hi, n);
        mean += 0.25 * n;
    }
    float residual = abs(y - mean);
    if (hi - lo > 0.18 * mean || residual < 0.025 * mean || residual > 0.35 * mean) return y;
    if (checkCamera != 0 && abs(old.x - mean) >= min(residual, 0.1 * mean)) return y;
    return lerp(y, clamp(old.x, 0.9 * mean, 1.1 * mean), 0.625);
}

[numthreads(8,8,1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    int2 p = int2(id.xy);
    float4 c = color[p];
    float y = luminance(c.rgb);
    float z = depth[p];
    float result = resolve(p, c.rgb, y, z);
    if (result != y && y > 0) c.rgb *= result / y;
    filtered[p] = c;
    // Keep motion correction local to a pair of views to avoid feedback trails.
    nextHistory[p] = float2(checkCamera != 0 ? y : result, z);
}
