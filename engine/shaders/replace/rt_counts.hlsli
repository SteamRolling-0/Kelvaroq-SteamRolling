// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// rt_counts.hlsli: the lane counters of the six replacements that read the hit triangle's positions
// (6d7fe7745ab9c6d8, 381ef16494cc782d, 8e5d070d8d4793ea, 08e50a381bf0a55d, 0fa0a1fcb90a8d21,
// 41d9434155880e8a; README "The hit triangle's positions").
//
// RT_COUNT(i, lanes) adds the active lanes where `lanes` holds to counter i, the dword at byte
// RT_COUNTS_AT + 4 i of u252 space1: one wave count and, from the wave's first lane, one atomic add.
//
// Only the diagnostics report reads these counters, so only the diagnostics compile of this folder keeps
// them: the build defines KELVAROQ_RT_COUNTS when the engine is built with its `diagnostics` feature
// (apps/kelvaroq-engine/build.rs; README "Compiling"). Any other compile turns RT_COUNT into nothing,
// its operands with it: no wave count, no atomic, no arithmetic done for a counter alone, and the
// container does not bind u252. The host still declares and binds the counts buffer there for a view
// marked `positions`; an unbound root view costs nothing in the shader.

#define RT_COUNTS_AT 34000u

#ifdef KELVAROQ_RT_COUNTS
RWByteAddressBuffer rt_counts : register(u252, space1);

void rt_count(uint i, bool lanes)
{
    uint n = WaveActiveCountBits(lanes);
    if (WaveIsFirstLane() && n != 0u)
    {
        uint was;
        rt_counts.InterlockedAdd(RT_COUNTS_AT + 4u * i, n, was);
    }
}

#define RT_COUNT(i, lanes) rt_count((i), (lanes))
#else
#define RT_COUNT(i, lanes)
#endif
