// SPDX-License-Identifier: GPL-3.0-or-later

cbuffer Sizes : register(b0) {
    uint2 renderSize;
    uint2 outputSize;
};
Texture2D<float4> scene : register(t0);
RWTexture2D<float4> resolved : register(u0);

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= outputSize)) return;
    float2 pos = (float2(id.xy) + 0.5) * float2(renderSize) / float2(outputSize) - 0.5;
    pos = clamp(pos, 0.0, float2(renderSize - 1));
    uint2 a = uint2(pos);
    uint2 b = min(a + 1, renderSize - 1);
    float2 f = frac(pos);
    float4 top = lerp(scene[a], scene[uint2(b.x, a.y)], f.x);
    float4 bottom = lerp(scene[uint2(a.x, b.y)], scene[b], f.x);
    resolved[id.xy] = lerp(top, bottom, f.y);
}
