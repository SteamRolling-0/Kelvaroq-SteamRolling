// WARP chooses its own wave size. Allocate consecutive guest lane numbers per
// wave as in both traces, without requiring the adapter to accept WaveSize(32).
RWByteAddressBuffer outputWords : register(u0, space1);

#include "../../../../../../shaders/replace/shadow_tile.hlsli"
groupshared uint arrived;
#ifdef LIGHTING
cbuffer Inputs : register(b0, space0) { uint4 tileWords[8]; };
#endif

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex)
{
    if (t == 0u)
        arrived = 0u;
    GroupMemoryBarrierWithGroupSync();
    uint base = 0u;
    if (WaveIsFirstLane())
        InterlockedAdd(arrived, WaveGetLaneCount(), base);
    uint lane = WaveReadLaneFirst(base) + WaveGetLaneIndex();
#ifdef LIGHTING
    // One asymmetric mask per case. Odd groups have no active lower lane.
    // The OR packs two adjacent pixels per bit. A count of 32 cannot stand
    // for a full tile. WARP is free to split each half further.
    uint seed = tileWords[group.x / 4u][group.x % 4u];
    bool live = lane >= (32u + (seed & 31u)) || ((group.x & 1u) == 0u && lane < (group.x + 1u));
    uint mask = tileOr(lane, live ? 1u << (lane >> 1u) : 0u);
    uint word = tileFirst(lane, seed ^ lane);
    uint first = uint(tileMin(lane, live ? float(lane) : 64.0f));
    TileMoments stats = tileMoments(lane, uint2(0u, 0u), live ? 1.0f : 0.0f, 0.0f);
    outputWords.Store4((group.x * 64u + lane) * 16u, uint4(mask, word, first, uint(stats.sum)));
#else
    bool full = group.x < 4u;
    uint pattern = group.x & 3u;
    bool lit = pattern == 0u ? lane >= 32u : pattern == 1u ? lane == 63u :
        pattern == 2u ? lane < 32u : true;
    float value = lit ? 0.75f : 0.25f;
    uint scale = full ? 255u : 15u;
    uint2 codes = uint2(uint(value * scale + 0.5f), full ? (lit ? 3u : 7u) : 0u);
    bool vote = tileAny(lane, lane == 63u);
    uint first = tileFirst(lane, 71u + lane);
    float depth = tileMin(lane, lane < 32u ? 9.0f : 2.0f);
    TileMoments stats = tileMoments(lane, codes, value, value * value);
    uint index = (group.x * 64u + lane) * 32u;
    outputWords.Store4(index, uint4(asuint(stats.sum), asuint(stats.squares), asuint(depth), first));
    outputWords.Store4(index + 16u, uint4(stats.lo.x, stats.hi.x, stats.lo.y,
        uint(vote) | (uint(stats.lo.y == stats.hi.y) << 1u)));
#endif
}
