// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// eae3498e6553afa8, compute: CS_CalcRasterClassificationListCounts. One group of 1,024 threads (numthreads 1024,
// 1, 1) counts, for the 1,024 tiles n = (g << 10) + tid it covers (0x24; g the group, s6, plus the first group of
// this part), how many fall in each of 25 classes, and writes the 25 counts at byte g * 100 of table 1 +0x40's
// buffer.
//
// The console program, from its disassembly (offsets are the console program's):
// - constants (0x34, 0x40): dwords 0 to 2 of table 1 +0x60's constant view, the flags f, the tile count N and the
//   tiles per row d. The tile's place (0x4c-0xbc): x = n % d, y = n / d, by the 32-bit unsigned division the
//   console compiler makes (a reciprocal estimate, one refinement, two corrections).
// - a tile is taken when w > float(x << 4) and h > float(y << 4) (0xd8-0xec; w and h the floats at bytes 0x44
//   and 0x48 of table 1 +0x0's view, 0xc4) and n < N (0x104). Its word v is element 2 N + n of table 0 +0x780's
//   typed buffer (0x110, 0x128).
// - its classes (0x144-0x284): none when v & 1 is clear; else a class a from 0 to 15 from bits 1, 10, 11 of v and
//   the test s = (v & 0x200) == 0 and ((v & 0x10) | bit 8 of f) != 0, and, when v & 0x2004 is not 0, a second
//   class 18 + bit 6 of v, plus 2 when bit 13 is set.
// - the counts (0x28c-0xfac): thread 0, when its tile is taken, clears LDS bytes 0 to 3199; a barrier; each
//   console wave of 64 writes, per class, the number of its taken lanes in that class to its own LDS slot (class
//   * 32 + wave); a barrier; thread 0 sums each class's 16 slots and keeps the total at byte 3200 + 4 * class
//   (0xfb0-0x1028). A wave with no taken lane ends at 0x138.
// - the stores (0x1030-0x1238): thread 0, when its tile is taken, stores the 25 totals at index g (stride 100,
//   bytes 0 to 96) of table 1 +0x40's buffer. Nothing else in the program writes memory.
//
// Here: the same counts, without the console's waves. Thread 0's tile decides alone whether the group writes, and
// every thread computes that test, so a group whose first tile is not taken ends at once, as a whole. In the
// others, the threads with tid < 25 clear the 25 counters, a group barrier, each host wave adds, for each class
// some of its lanes have, the number of those lanes in one LDS add (WaveActiveBitOr, WaveActiveCountBits), a group
// barrier, and the threads with tid < 25 store their class's count. Integer sums: the order of the adds changes
// nothing, and nothing depends on the width of a host wave or on which threads make one. A console wave that ends
// early wrote no slot and adds nothing here either.
//
// The tile's place is the translation's sequence of the console's division, step for step: the estimate
// 1 / float(d) (a division, as the translation makes v_rcp_iflag_f32), times 0x4f7ffffe with the legacy rule of a
// zero operand (v_mul_legacy_f32), converted, refined by the high half of its product with -d times itself, and
// corrected twice. For d != 0 it is the exact quotient as far as the host's division allows the estimate; for
// d == 0 it gives what the sequence gives. The high halves are made from 16-bit pieces, exact. The float operations
// and compares are `precise`, as the translation's carry no freedom.
//
// Bounds as the translation has them: the read of a table's list, none; a slot from a list, min 999999; the
// shift's index into t253, min 2097151; byte offsets through a raw view, the shift added unless the sum wraps
// (max of the two) and min 2147483584; the constant view's offset, min 2147483584; the typed element, min
// 134217727.
//
// The interface is the translation's: user data b0 space0, 8 dwords (4: table 0, root parameter 0; 5: table 1,
// root parameter 1; 6: the first group, Other(260)); t252, t253 space1; views from the heap at the slots the lists
// give, typed as the translation's handles (table 1 +0x0 a raw view whose entry may name a constant view, +0x40 a
// raw UAV, +0x60 a constant view read as raw bytes, table 0 +0x780 RWBuffer<float4>; README "Descriptors").
//
// Not established:
// - the classes' meaning: the names here say only which bits make them;
// - the console's LDS slots of the waves that ended early: thread 0 cleared them before the first barrier and no
//   wave writes them, so they read 0; that rests on a console wave's index being tid >> 6 (0xf3c), the hardware's;
// - the estimate's conversion of +inf (d == 0) to 0xffffffff, which the translation's float-to-integer conversion
//   gives on the host as here;
// - the typed buffer is read as the translation types it, RWBuffer<float4>, the word as the bits of x: that the
//   bits reach the shader unchanged rests on the format of the host's view.

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

static const uint NULL_SLOT = 999999u;
static const uint HEAP_VIEW_SLOT = 606783u;
static const uint MAX_BYTE = 2147483584u;
static const uint MAX_ELEMENT = 134217727u;
static const uint MAX_SHIFT_SLOT = 2097151u;
static const uint CLASSES = 25u;

groupshared uint class_counts[CLASSES];

// The list entry for byte b of the table whose user-data dword is t.
uint table_entry(uint t, uint b) { return table_lists.Load(((t + b) >> 5u) << 2u); }

// A raw view whose entry e may name a constant view (top bit set): the view and the bytes its data begins after
// the view's start.
ByteAddressBuffer entry_view(uint e) { return ResourceDescriptorHeap[min((e >> 31u) != 0u ? HEAP_VIEW_SLOT : e, NULL_SLOT)]; }
uint entry_shift(uint e) { return (e >> 31u) != 0u ? e << 4u : view_shifts.Load(min(e, MAX_SHIFT_SLOT) << 2u); }

// Byte `off` of a title view through its raw view, `shift` bytes in: the sum unless it wraps.
uint shifted(uint shift, uint off) { return min(max(off, off + shift), MAX_BYTE); }

// The high 32 bits of a * b, exact.
uint mul_high(uint a, uint b)
{
    uint al = a & 0xffffu, ah = a >> 16u, bl = b & 0xffffu, bh = b >> 16u;
    uint lo = al * bl, mid1 = al * bh, mid2 = ah * bl;
    uint carry = ((lo >> 16u) + (mid1 & 0xffffu) + (mid2 & 0xffffu)) >> 16u;
    return ah * bh + (mid1 >> 16u) + (mid2 >> 16u) + carry;
}

// The divisor's refined reciprocal estimate (0x4c-0x70).
uint estimate(uint d)
{
    precise float r = 1.0f / float(d);              // 0x4c, 0x54
    precise float s = asfloat(0x4f7ffffeu) * r;      // 0x58
    precise bool zero = r == 0.0f;
    uint z = uint(zero ? 0.0f : s);                 // 0x60, a zero operand gives 0
    return z + mul_high(z, (0u - d) * z);           // 0x50, 0x68-0x70
}

// Tile n's column and row for d tiles a row (0x74-0xbc).
void place(uint n, uint d, uint z, out uint x, out uint y)
{
    uint q = mul_high(n, z);
    uint r = n - q * d;
    bool once = d <= r;
    r = once ? r - d : r;
    bool twice = d <= r;
    r = twice ? r - d : r;
    q = once ? q + 1u : q;
    q = twice ? q + 1u : q;
    x = r;
    y = q;
}

// Whether tile n is taken (0xd8-0x104): inside w by h, and below the count.
bool taken(uint n, uint count, uint d, uint z, float w, float h)
{
    uint x, y;
    place(n, d, z, x, y);
    precise bool inside = w > float(x << 4u) && h > float(y << 4u);
    return inside && n < count;
}

// The classes of a taken tile's word v as a mask (0x144-0x284); f the flags.
uint classes_of(uint v, uint f)
{
    if ((v & 1u) == 0u)
        return 0u;
    bool b10 = ((v >> 10u) & 1u) != 0u;
    bool b11 = ((v >> 11u) & 1u) != 0u;
    bool s = (v & 0x200u) == 0u && ((v & 0x10u) | ((f >> 8u) & 1u)) != 0u;
    uint a;
    if ((v & 2u) == 0u)
        a = b11 ? (b10 ? 15u : (s ? 12u : 10u)) : (b10 ? 6u : (s ? 3u : 1u));
    else
        a = b11 ? (s ? (b10 ? 14u : 11u) : (b10 ? 13u : 9u)) : (s ? (b10 ? 5u : 2u) : (b10 ? 4u : 0u));
    uint mask = 1u << a;
    if ((v & 0x2004u) != 0u)
        mask |= 1u << ((((v >> 13u) & 1u) != 0u ? 20u : 18u) + ((v >> 6u) & 1u));
    return mask;
}

[numthreads(1024, 1, 1)]
void main(uint3 group : SV_GroupID, uint tid : SV_GroupIndex)
{
    uint g = group.x + ud[1].z;                 // s6

    uint ce = table_entry(ud[1].y, 0x60u);      // 0x34
    ByteAddressBuffer constants = entry_view(ce);
    uint3 k = constants.Load4(min((ce >> 31u) != 0u ? ce << 4u : 0u, MAX_BYTE)).xyz;   // 0x40
    uint f = k.x, count = k.y, d = k.z;

    uint se = table_entry(ud[1].y, 0x0u);       // 0x2c
    ByteAddressBuffer size_view = entry_view(se);
    uint size_shift = entry_shift(se);
    float w = asfloat(size_view.Load(shifted(size_shift, 0x44u)));   // 0xc4
    float h = asfloat(size_view.Load(shifted(size_shift, 0x48u)));

    uint z = estimate(d);
    uint first = g << 10u;
    if (!taken(first, count, d, z, w, h))       // thread 0's tile: no clear, no store (0x28c, 0x1034)
        return;

    if (tid < CLASSES)
        class_counts[tid] = 0u;
    GroupMemoryBarrierWithGroupSync();

    uint n = first + tid;                       // 0x24
    uint mask = 0u;
    if (taken(n, count, d, z, w, h))
    {
        RWBuffer<float4> words = ResourceDescriptorHeap[min(table_entry(ud[1].x, 0x780u), NULL_SLOT)];   // 0x118
        uint v = asuint(words[min((count << 1u) + n, MAX_ELEMENT)].x);                                    // 0x110, 0x128
        mask = classes_of(v, f);
    }

    // Each class a host wave has: one add of its number of lanes (0xf48-0xfa4, per wave).
    uint left = WaveActiveBitOr(mask);
    while (left != 0u)
    {
        uint c = firstbitlow(left);
        left &= left - 1u;
        uint lanes = WaveActiveCountBits(((mask >> c) & 1u) != 0u);
        if (WaveIsFirstLane())
            InterlockedAdd(class_counts[c], lanes);
    }
    GroupMemoryBarrierWithGroupSync();

    if (tid < CLASSES)                          // 0x1030-0x1238
    {
        uint oe = table_entry(ud[1].y, 0x40u);  // 0x1044
        RWByteAddressBuffer counts = ResourceDescriptorHeap[min(oe, NULL_SLOT)];
        counts.Store(shifted(entry_shift(oe), g * 100u + (tid << 2u)), class_counts[tid]);
    }
}
