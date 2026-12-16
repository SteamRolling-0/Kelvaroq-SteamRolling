#include "../../../../../shaders/replace/shadow_atlas.hlsli"

RWStructuredBuffer<uint4> results : register(u0);

[numthreads(64, 1, 1)]
void main(uint id : SV_DispatchThreadID)
{
    uint level = id >> 2;
    uint category = id & 3u;
    float visibility = float(level) / 63.0f;
    uint amplitude = uint(mad(63.0f, ATLAS_STORED(visibility), 0.5f));
    uint packed = ATLAS_PACK(amplitude, category);
    float history = float(ATLAS_AMPLITUDE(packed)) / 63.0f;
    results[id] = uint4(packed, ATLAS_CLASS(packed), asuint(ATLAS_VISIBILITY(history)), asuint(ATLAS_ROOT(history)));
}
