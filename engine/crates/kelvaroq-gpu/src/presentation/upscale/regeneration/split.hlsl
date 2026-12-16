// SPDX-License-Identifier: GPL-3.0-or-later

// Both signals are estimates from pre-upscale HDR. Indirect signals would
// require physical hit distances, which the composite does not encode.
cbuffer Frame : register(b0) {
    uint2 size;
    float projA;
    float projB;
    float2 motionScale;
    float2 jitterDelta;
    uint reuse;
};
Texture2D<float4> hdr : register(t0);
Texture2D<float> depth : register(t1);
Texture2D<float2> motion : register(t2);
Texture2D<float4> diffuse : register(t3);
Texture2D<float4> specular : register(t4);
Texture2D<float> previousDepth : register(t5);
RWTexture2D<float> linearDepth : register(u0);
RWTexture2D<float4> velocity : register(u1);
RWTexture2D<float4> diffuseLight : register(u2);
RWTexture2D<float4> specularLight : register(u3);

[numthreads(8,8,1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    int2 p = int2(id.xy);
    float z = -projB / (depth[p] + projA);
    float2 v = motion[p] * motionScale;
    bool valid = z < 0 && z > -1e7 && all(abs(v) <= 1);
    float2 q = p + v * size + jitterDelta;
    float dz = 0;
    bool follows = false;
    if (valid && reuse != 0 && all(q >= 0) && all(q < float2(size) - 0.5)) {
        float old = previousDepth[int2(floor(q + 0.5))];
        // Never explain a disocclusion as the motion of the old surface.
        follows = abs(old - z) < 0.02 * abs(z);
        if (follows) dz = old - z;
    }
    linearDepth[p] = valid ? z : 0;
    velocity[p] = float4(valid ? v : float2(0,0), dz, follows ? 1.0 : 0.0);

    // Per channel, minimize D^2 + S^2 subject to albedoD*D + albedoS*S = HDR.
    // Avoid amplifying black texels. Composition preserves the unmodelled residual.
    float3 d = saturate(diffuse[p].rgb);
    float3 s = saturate(specular[p].rgb);
    float3 c = hdr[p].rgb;
    float3 light = valid && all(c >= 0) && all(c < 65504)
        ? c / max(d*d + s*s, 0.0025) : 0;
    diffuseLight[p] = float4(min(d * light, 65504), 0);
    specularLight[p] = float4(min(s * light, 65504), 0);
}
