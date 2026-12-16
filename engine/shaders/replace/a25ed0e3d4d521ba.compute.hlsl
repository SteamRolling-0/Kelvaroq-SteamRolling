// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// a25ed0e3d4d521ba, compute: CS_ProjectionIteration, one Jacobi step of a pressure volume. One group of 4x4x4
// threads (numthreads 4, 4, 4; one console wave of 64) per block of 4x4x4 cells; the cell of thread t in group g
// is p = 4 g + t + 1 (0x30, 0x60, 0xb4, 0xc4), so the volume's outer layer is never written.
//
// The console program, from its disassembly (offsets are the console program's):
// - the LDS tile (0x1c-0x150): a 6x6x6 grid of floats, cell (a, b, c) at dword 36 a + 6 b + c, the block and
//   its six faces. Each thread writes x of table 1 +0x40's texture (S) at p into cell t + 1 (0xd4, 0x100); one
//   face cell, read at 4 g + 1 + (hx, hy, t.z) into cell (hx, hy, t.z) + 1 (0xdc, 0x10c), with hx = t.x and
//   hy = -1 or 4 (t.y 0 or 1) for t.y < 2, hx = -1 or 4 (t.y 2 or 3) and hy = t.x for t.y >= 2; and, for
//   t.z < 2, the cell at 4 g + 1 + (t.x, t.y, hz), hz = -1 or 4 (t.z 0 or 1), into its cell (0x11c-0x148).
//   No barrier: the group is one console wave.
// - a cell whose x is NaN ends there (0x154-0x168, v_cmp_class_f32 with the NaN classes).
// - the step (0x16c-0x290): each of the six neighbours n in LDS (x - 1, x + 1, y - 1, y + 1, z - 1, z + 1)
//   is taken as n, or as the cell's own x when n is NaN; the sum
//   ((((x+1 + x-1) + y+1) + y-1) + z+1) + z-1 in that order (0x22c-0x270);
//   then r = fma(-(k * k), s.y, sum) (0x268 v_mul_legacy_f32, 0x274 v_fmac_f32; k the float at byte 0xa8 of
//   table 1 +0x0's view, s.y the y of S at p) and r times 0x3e2aaaab with the legacy rule (0x27c: a zero
//   operand gives +0). Table 1 +0x20's texture (D) at p gets (r, D.y at p, r, r) (0x1a0, 0x290).
//
// Here: the same reads and writes, the LDS tile as the console's, and one group barrier between the writes and
// the reads in place of the console wave's order: every write precedes every read on the console, and no two
// threads write one cell. The arithmetic is the translation's, in its order: the adds and the product k * k plain
// and `precise` (k * k with the legacy rule is the plain product: a zero k gives +0 either way), the multiply-add
// the translation's FMad (`mad`). The compiler carries `precise` back through every value a precise one is made
// from, and an FMad marked so is not fused, where the translation's is the driver's to fuse: so nothing after the
// FMad is `precise`. The final product is a lone multiply, which no freedom of the compiler changes, and its legacy
// rule (+0 when the sum is 0) a test of the sum's bits, a zero of either sign, as the translation's compare finds
// it. The NaN tests are the translation's (`isnan`, IsNaN). Nothing depends on the width of a host wave.
//
// Bounds as the translation has them: the read of a table's list, none; a slot from a list, min 999999; the
// shift's index into t253, min 2097151; the byte offset through the raw view, the shift added unless the sum
// wraps (max of the two) and min 2147483584.
//
// The interface is the translation's: user data b0 space0, 8 dwords (5: table 1, root parameter 1); t252, t253
// space1; views from the heap at the slots the lists give, typed as the translation's handles (table 1 +0x0 a raw
// view whose entry may name a constant view, +0x20 and +0x40 RWTexture3D<float4>; README "Descriptors").
//
// Not established:
// - the console's v_fmac_f32 is fused; `mad` is the translation's FMad, and whether the host fuses it is the
//   driver's, as for the translation;
// - a sum that is a denormal number where the host flushes them: the translation's compare may take it for 0
//   (+0), the multiply here gives a zero of its sign;
// - the textures are read and written as the translation types them, RWTexture3D<float4>: the values that reach
//   the shader, and those stored, rest on the format of the host's views;
// - a cell read past the volume's edge (at 4 g + 1 + 4 for the last groups, or a dispatch larger than the
//   volume) gives what the host's view gives there, 0, as in the translation.

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

static const uint NULL_SLOT = 999999u;
static const uint HEAP_VIEW_SLOT = 606783u;
static const uint MAX_BYTE = 2147483584u;
static const uint MAX_SHIFT_SLOT = 2097151u;

groupshared float tile[216];

// The list entry for byte b of table 1 (user-data dword 5).
uint table_entry(uint b) { return table_lists.Load(((ud[1].y + b) >> 5u) << 2u); }

// The LDS cell of the tile at (a, b, c).
uint cell(uint3 c) { return c.x * 36u + c.y * 6u + c.z; }

// n, or the cell's own value when n is NaN.
float taken(float n, float own) { return isnan(n) ? own : n; }

[numthreads(4, 4, 4)]
void main(uint3 group : SV_GroupID, uint3 t : SV_GroupThreadID)
{
    RWTexture3D<float4> source = ResourceDescriptorHeap[min(table_entry(0x40u), NULL_SLOT)];   // 0x44
    uint3 base = (group << 2u) + 1u;            // 0x30, 0x50, 0x68-0x78
    uint3 p = base + t;                         // 0xb4, 0xc4, 0x60

    // 0xd4-0x148: the block and its faces.
    float2 own = source[p].xy;                  // 0xd4
    tile[cell(t + 1u)] = own.x;                 // 0x100
    int hx = t.y < 2u ? int(t.x) : (t.y < 3u ? -1 : 4);   // 0x1c-0x54
    int hy = t.y < 2u ? (t.y == 0u ? -1 : 4) : int(t.x);  // 0x3c, 0x58, 0x74
    uint3 face = uint3(uint(hx + 1), uint(hy + 1), t.z + 1u);
    tile[cell(face)] = source[base + face - 1u].x;        // 0xdc, 0x10c
    if (t.z < 2u)                               // 0x114
    {
        uint hz = t.z == 0u ? 0u : 5u;          // -1 or 4, plus 1 (0x128)
        tile[cell(uint3(t.x + 1u, t.y + 1u, hz))] = source[base + uint3(t.x, t.y, hz) - uint3(0u, 0u, 1u)].x;   // 0x13c, 0x148
    }
    GroupMemoryBarrierWithGroupSync();

    float c = own.x;
    if (isnan(c))                               // 0x154-0x168
        return;

    uint e = table_entry(0x0u);                 // 0x16c
    ByteAddressBuffer params = ResourceDescriptorHeap[min((e >> 31u) != 0u ? HEAP_VIEW_SLOT : e, NULL_SLOT)];
    uint shift = (e >> 31u) != 0u ? e << 4u : view_shifts.Load(min(e, MAX_SHIFT_SLOT) << 2u);
    float k = asfloat(params.Load(min(max(0xa8u, 0xa8u + shift), MAX_BYTE)));   // 0x224

    RWTexture3D<float4> target = ResourceDescriptorHeap[min(table_entry(0x20u), NULL_SLOT)];   // 0x174
    float kept = target[p].y;                   // 0x1a0

    uint at = cell(t + 1u);
    float xm = taken(tile[at - 36u], c);        // 0x1d0, 0x1fc, 0x20c
    float xp = taken(tile[at + 36u], c);        // 0x204, 0x210
    float yp = taken(tile[at + 6u], c);         // 0x1e8, 0x21c, 0x230
    float ym = taken(tile[at - 6u], c);         // 0x234, 0x240
    float zp = taken(tile[at + 1u], c);         // 0x1f0, 0x248, 0x254
    float zm = taken(tile[at - 1u], c);         // 0x258, 0x264

    precise float sum = xp + xm;                // 0x22c
    sum = sum + yp;                             // 0x23c
    sum = sum + ym;                             // 0x250
    sum = sum + zp;                             // 0x260
    precise float kk = k * k;                   // 0x268
    sum = sum + zm;                             // 0x270
    precise float nkk = -kk;
    // Past the multiply-add, nothing is `precise`: the compiler would carry it back to the FMad.
    float fused = mad(nkk, own.y, sum);         // 0x274
    float scaled = asfloat(0x3e2aaaabu) * fused;   // 0x27c
    float r = (asuint(fused) << 1u) == 0u ? 0.0f : scaled;   // the legacy rule: +0 for a zero operand
    target[p] = float4(r, kept, r, r);          // 0x290
}
