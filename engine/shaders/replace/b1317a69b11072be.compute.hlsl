// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// b1317a69b11072be, compute: CS_VirtualTable_SortJobs, one counting pass over the top byte of a list of words. One
// group of 256 threads (numthreads 256, 1, 1; eight console waves of 32). The list's length n is the x of element
// c (the constant at user-data dword 6) of table 1 +0x40's typed buffer; its words are elements 0 to n - 1 of
// table 1 +0x0's; each word goes to table 1 +0x20's typed buffer at the place its top byte gives.
//
// The console program, from its disassembly (offsets are the console program's):
// - thread i = (g << 8) + t (0x1c; g the group, s10, plus the first group of this part) clears LDS dword i
//   (0x44); a barrier; n (0x58); while j < n, j from i by 256, LDS dword (word j >> 24) gets 1 (0x64-0xcc).
// - a barrier; each thread reads dword i, its console wave makes the exclusive prefix of the 32 values (DPP and
//   v_permlanex16, 0xdc-0x138), lane 31 writes the wave's total at byte 1028 + 4 (i >> 5) (0x158); a barrier;
//   thread i == 0 turns bytes 1024 to 1052 into the waves' starts (0, then the running sum of the totals,
//   0x170-0x1c0); a barrier; thread i writes its prefix plus its wave's start at byte 1280 + 4 i (0x1e8): the
//   start of byte value i among the sorted words.
// - a barrier; while j < n, j from i by 256: word w = element j, its place p the value an LDS add of 1 to dword
//   320 + (w >> 24) returns (0x250), and element p of the output gets (w, w, w, w) (0x264).
// Nothing else writes memory.
//
// Groups. In group 0, i is the thread's index and the bins, the totals and the starts are those above. In a group
// g > 0, i >= 256: the clear, the totals and the starts lie past the bins, thread 0's sum of the totals is not
// made (i == 0 is group 0's thread 0 alone), and the bins and starts that group reads were written by no thread of
// it. Such a group has no memory effect while n <= 256 (no j below n); above, its places come from LDS it never
// wrote. Here a group past 0 ends at once: it writes nothing.
//
// Here, in group 0: the same bins, cleared by their threads, a group barrier, the same adds; the starts as an
// exclusive prefix over the 256 bins, by blocks of 16 (thread t < 16 runs its block, then each thread adds the
// totals of the blocks before its own), group barriers between; the same scatter by LDS adds. Integer sums: the
// starts are the console's whatever the order of the adds, and nothing depends on the width of a host wave.
// Barriers order group-shared memory alone: no thread reads a buffer another writes, and the program's only
// writes to memory are the scatter's stores, after the last barrier.
//
// Loops: no guard of the translation's (1 << 20 passes). Each loop runs j from i up by 256 while j < n, and ends
// after at most 2^24 passes.
//
// Bounds as the translation has them: the read of a table's list, none; a slot from a list, min 999999; the
// typed elements (c, j, p), min 134217727.
//
// The interface is the translation's: user data b0 space0, 12 dwords (5: table 1, root parameter 1; 6: the
// constant c, root parameter 2, dword 0; 10: the first group, Other(260)); t252 space1; views from the heap at
// the slots the list gives, typed as the translation's handles (table 1 +0x0 Buffer<float4>, +0x20 and +0x40
// RWBuffer<float4>; README "Descriptors").
//
// Not established:
// - the dispatch's group count: one group, or n <= 256, gives the console's result; with more groups and
//   n > 256 the console's groups past 0 place words from LDS they did not write, and here they write nothing;
// - the order of the words with the same top byte: that of their LDS adds, which on the console follows its
//   waves' order, unfixed by the program, and here the host's. The pass is not stable;
// - the words are read and written as the translation types them, Buffer<float4> and RWBuffer<float4>, the
//   word as the bits of x: that the bits reach the shader and the output unchanged rests on the format of the
//   host's views.

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };

ByteAddressBuffer table_lists : register(t252, space1);

static const uint NULL_SLOT = 999999u;
static const uint MAX_ELEMENT = 134217727u;

groupshared uint bins[256];
groupshared uint block_totals[16];

// The view slot in the list entry for byte b of table 1 (user-data dword 5).
uint table_slot(uint b) { return min(table_lists.Load(((ud[1].y + b) >> 5u) << 2u), NULL_SLOT); }

[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex)
{
    uint g = group.x + ud[2].z;                 // s10
    if (g != 0u)
        return;

    bins[t] = 0u;                               // 0x44
    GroupMemoryBarrierWithGroupSync();          // 0x50

    RWBuffer<float4> lengths = ResourceDescriptorHeap[table_slot(0x40u)];   // 0x34
    uint n = asuint(lengths[min(ud[1].z, MAX_ELEMENT)].x);                  // 0x58
    Buffer<float4> words = ResourceDescriptorHeap[table_slot(0x0u)];       // 0x3c

    for (uint j = t; j < n; j += 256u)          // 0x64-0xcc
    {
        uint w = asuint(words[min(j, MAX_ELEMENT)].x);
        InterlockedAdd(bins[w >> 24u], 1u);
    }
    GroupMemoryBarrierWithGroupSync();          // 0xd8

    // 0xdc-0x1e8: bins[t] becomes the start of byte value t.
    if (t < 16u)
    {
        uint sum = 0u;
        for (uint k = 0u; k < 16u; ++k)
        {
            uint count = bins[(t << 4u) + k];
            bins[(t << 4u) + k] = sum;
            sum += count;
        }
        block_totals[t] = sum;
    }
    GroupMemoryBarrierWithGroupSync();
    uint before = 0u;
    for (uint b = 0u; b < (t >> 4u); ++b)
        before += block_totals[b];
    bins[t] += before;
    GroupMemoryBarrierWithGroupSync();          // 0x1f4

    RWBuffer<float4> sorted = ResourceDescriptorHeap[table_slot(0x20u)];   // 0x200
    for (uint i = t; i < n; i += 256u)          // 0x218-0x274
    {
        float x = words[min(i, MAX_ELEMENT)].x;
        uint place;
        InterlockedAdd(bins[asuint(x) >> 24u], 1u, place);   // 0x250
        sorted[min(place, MAX_ELEMENT)] = float4(x, x, x, x);   // 0x264
    }
}
