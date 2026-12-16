// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// 0908c3a85098c08c, compute: CS_CloudDensityField, the clouds' density volume. One thread per cell p = 4 g + t
// (numthreads 4, 4, 4; 0x38-0x48) of table 1 +0x0's 3D target, which gets four channels.
//
// The console program, from its disassembly (offsets are the console program's; the constants are table 0
// +0xca0's constant view, the textures table 0 +0x880 (A), +0x760 (B) and +0x7c0 (L), A and B sampled with the
// first immediate sampler, L with the second, all at level 0):
// - the place (0x60-0xd0): h = (p.z + 0.5) * (1 / dz), and (u, v) = fma(sx, h, (p.x + 0.5) * (1 / dx)),
//   fma(sy, h, (p.y + 0.5) * (1 / dy)): d the dimensions, dwords at 0x8e4 to 0x8ec, converted from integers;
//   s the shear at 0xb18 and 0xb1c; the products by v_mul_legacy_f32 (a zero operand gives +0), the reciprocals
//   v_rcp_iflag_f32, the sums v_fmac_f32.
// - the four channels at (u, v) (0xdc-0x250), from a = A at (u, v) and b = B.x there, each clamped to [0, 1]
//   (v_max_f32 with clamp): channel 0 is 0 unless a.x > 0 or a.y > 0, then max(L(a.x, h).x, L(a.y, h).y);
//   channel 1 is 0 unless a.z > 0, then L(a.z, h).z; below the middle (0.5 > h) channel 2 is 0 unless a.w > 0,
//   then L(a.w, h).w, and channel 3 is 0; otherwise channel 2 is 0 and channel 3 is 0 unless b > 0, then
//   L(b, h).w.
// - the blur (0x254-0x780): for each channel k with radius r (the floats at 0xbc4, 0xc34, 0xca4, 0xd14) not
//   at or below 0 (v_cmp_ge_f32: a NaN radius blurs), the channel k at four places in the order of the program's
//   table of offsets o, (1, 1), (-1, 1), (-1, -1), (1, -1) (s_getpc_b64 + 0x528), each at
//   (fma(o.x * r, 1 / dx, u), fma(o.y * r, 1 / dy, v)) (0x320-0x338, products v_mul_legacy_f32, sums v_fma_f32),
//   added one after the other to the channel's value (0x56c, 0x728), and the sum times 0x3e4ccccd with the legacy
//   rule (0x750). The program samples every channel at each place and keeps channel k's; the others' samples are
//   not used.
// - the target gets the four channels at p (0x794).
//
// Here: the same values, each place sampling only what channel k reads, and the blur of a channel that the
// middle test holds at 0 left out (its value is +0, and +0 plus four +0 times 0x3e4ccccd is +0). The arithmetic
// is the translation's, in its order: the adds and products before the places plain and `precise`, the legacy
// products as the translation makes them (the product, or +0 when an operand is 0), the reciprocals divisions,
// the fused sums the translation's FMad (`mad`), the clamps saturate(max(x, x)) (FMax and Saturate). The compiler
// carries `precise` back through every value a precise one is made from, and an FMad marked so is not fused,
// where the translation's is the driver's to fuse: so nothing made from a place is `precise`. Instead, each add of
// the blur is an FMad of the sample by 1.0 (x * 1 is x, so the FMad is the add, fused or not), the 1.0 taken from
// the wave's lane count (min(lanes, 1)) so that the compiler cannot turn the FMad into an add it may reorder; the
// compares made from a place compare clamped values, never NaN; the final product is a lone multiply, its legacy
// rule a test of the sum's bits (a zero of either sign, as the translation's compare finds it). Nothing depends on
// the width of a host wave.
//
// Bounds as the translation has them: the read of a table's list, none; a slot from a list, min 999999; the
// constant view's offsets, min 2147483584.
//
// The interface is the translation's: user data b0 space0, 8 dwords (4: table 0, root parameter 0; 5: table 1,
// root parameter 1); t252 space1; immediate samplers s0 and s1 space0; views from the heap at the slots the
// lists give, typed as the translation's handles (table 0 +0x760, +0x7c0, +0x880 Texture2D<float4>, +0xca0 a
// constant view read as raw bytes, table 1 +0x0 RWTexture3D<float4>; README "Descriptors").
//
// Not established:
// - the console's reciprocals (v_rcp_iflag_f32, v_rcp_f32) are approximations; here, as in the translation,
//   divisions;
// - the console's v_fmac_f32 and v_fma_f32 are fused; `mad` is the translation's FMad, and whether the host
//   fuses it is the driver's, as for the translation;
// - a blurred sum that is a denormal number where the host flushes them: the translation's compare may take it
//   for 0 (+0), the multiply here gives a zero of its sign;
// - the textures are sampled and the target written as the translation types them (Texture2D<float4>,
//   RWTexture3D<float4>), with the immediate samplers the host makes from the console's words: what reaches the
//   shader rests on the host's views and samplers, as for the translation.

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };

SamplerState map_sampler : register(s0, space0);
SamplerState lut_sampler : register(s1, space0);

ByteAddressBuffer table_lists : register(t252, space1);

static const uint NULL_SLOT = 999999u;
static const uint HEAP_VIEW_SLOT = 606783u;
static const uint MAX_BYTE = 2147483584u;

static const int2 OFFSETS[4] = { int2(1, 1), int2(-1, 1), int2(-1, -1), int2(1, -1) };

// The list entry for byte b of the table whose user-data dword is t.
uint table_entry(uint t, uint b) { return table_lists.Load(((t + b) >> 5u) << 2u); }

// A Texture2D<float4> of table 0 at byte b.
Texture2D<float4> texture_at(uint b) { return ResourceDescriptorHeap[min(table_entry(ud[1].x, b), NULL_SLOT)]; }

// a * b by v_mul_legacy_f32: +0 when an operand is 0.
float legacy(float a, float b)
{
    precise float product = a * b;
    precise bool zero = a == 0.0f || b == 0.0f;
    return zero ? 0.0f : product;
}

// x clamped to [0, 1] as the translation makes v_max_f32 x, x with clamp.
float clamped(float x) { return saturate(max(x, x)); }

// Channel k at (u, v); h the height, low its middle test.
float channel(uint k, float2 uv, float h, bool low)
{
    Texture2D<float4> lut = texture_at(0x7c0u);
    if (k == 3u)
    {
        float b = clamped(texture_at(0x760u).SampleLevel(map_sampler, uv, 0.0f).x);
        return 0.0f < b ? lut.SampleLevel(lut_sampler, float2(b, h), 0.0f).w : 0.0f;
    }
    float4 a = texture_at(0x880u).SampleLevel(map_sampler, uv, 0.0f);
    if (k == 0u)
    {
        float ax = clamped(a.x), ay = clamped(a.y);
        if (!(0.0f < ax || 0.0f < ay))
            return 0.0f;
        return max(lut.SampleLevel(lut_sampler, float2(ax, h), 0.0f).x, lut.SampleLevel(lut_sampler, float2(ay, h), 0.0f).y);
    }
    float c = clamped(k == 1u ? a.z : a.w);
    if (!(0.0f < c))
        return 0.0f;
    float4 l = lut.SampleLevel(lut_sampler, float2(c, h), 0.0f);
    return k == 1u ? l.z : l.w;
}

[numthreads(4, 4, 4)]
void main(uint3 group : SV_GroupID, uint3 t : SV_GroupThreadID)
{
    uint3 p = (group << 2u) + t;                // 0x38-0x48

    uint ce = table_entry(ud[1].x, 0xca0u);     // 0x28
    ByteAddressBuffer constants = ResourceDescriptorHeap[min((ce >> 31u) != 0u ? HEAP_VIEW_SLOT : ce, NULL_SLOT)];
    uint cb = (ce >> 31u) != 0u ? ce << 4u : 0u;
    uint3 d = constants.Load4(min(cb + 0x8e0u, MAX_BYTE)).yzw;                  // 0x7c
    float2 shear = asfloat(constants.Load4(min(cb + 0xb10u, MAX_BYTE)).zw);     // 0x84
    float radius[4] = {
        asfloat(constants.Load4(min(cb + 0xbc0u, MAX_BYTE)).y),                // 0x264
        asfloat(constants.Load4(min(cb + 0xc30u, MAX_BYTE)).y),                // 0x254
        asfloat(constants.Load4(min(cb + 0xca0u, MAX_BYTE)).y),                // 0x25c
        asfloat(constants.Load4(min(cb + 0xd10u, MAX_BYTE)).y) };              // 0x26c

    // 0x60-0xd0
    precise float pz = 0.5f + float(p.z);
    precise float px = 0.5f + float(p.x);
    precise float py = 0.5f + float(p.y);
    precise float iz = 1.0f / float(d.z);
    precise float ix = 1.0f / float(d.x);
    precise float iy = 1.0f / float(d.y);
    float h = legacy(pz, iz);
    float bu = legacy(px, ix);
    float bv = legacy(py, iy);
    float2 at = float2(mad(shear.x, h, bu), mad(shear.y, h, bv));   // 0xcc, 0xd0
    precise bool low = 0.5f > h;                // 0x1b4

    float value[4];
    [unroll]
    for (uint k = 0u; k < 4u; ++k)              // 0xdc-0x250
        value[k] = (k == 2u && !low) || (k == 3u && low) ? 0.0f : channel(k, at, h, low);

    [unroll]
    for (uint c = 0u; c < 4u; ++c)              // 0x298-0x780
    {
        precise bool flat = 0.0f >= radius[c];  // 0x2b0
        if (flat || (c == 2u && !low) || (c == 3u && low))
            continue;
        float sum = value[c];
        float one = float(min(WaveGetLaneCount(), 1u));   // 1.0, unknown to the compiler
        [unroll]
        for (uint i = 0u; i < 4u; ++i)
        {
            float ou = legacy(float(OFFSETS[i].x), radius[c]);   // 0x320, 0x328
            float ov = legacy(float(OFFSETS[i].y), radius[c]);
            float2 place = float2(mad(ou, ix, at.x), mad(ov, iy, at.y));   // 0x330, 0x338
            sum = mad(channel(c, place, h, low), one, sum);               // sum + it, 0x56c, 0x728
        }
        float scaled = asfloat(0x3e4ccccdu) * sum;                        // 0x750
        value[c] = (asuint(sum) << 1u) == 0u ? 0.0f : scaled;            // the legacy rule
    }

    RWTexture3D<float4> target = ResourceDescriptorHeap[min(table_entry(ud[1].y, 0x0u), NULL_SLOT)];   // 0x30
    target[p] = float4(value[0], value[1], value[2], value[3]);   // 0x794
}
