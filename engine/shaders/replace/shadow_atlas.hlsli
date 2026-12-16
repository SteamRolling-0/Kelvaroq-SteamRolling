// The lighting pass samples the whole byte as UNORM. Keep visibility in its high bits.
#ifdef KELVAROQ_CUT_SHADOW_ATLAS_ORDER
#define ATLAS_PACK(amplitude, category) (((category) << 6u) | (amplitude))
#define ATLAS_STORED(value) sqrt(value)
#define ATLAS_AMPLITUDE(word) (63u & (word))
#define ATLAS_CLASS(word) (((word) >> 6u) & 3u)
#define ATLAS_ROOT(sample) (sample)
#define ATLAS_VISIBILITY(sample) ((sample) * (sample))
#else
#define ATLAS_PACK(amplitude, category) ((((amplitude) & 63u) << 2u) | ((category) & 3u))
#define ATLAS_STORED(value) (value)
#define ATLAS_AMPLITUDE(word) (((word) >> 2u) & 63u)
#define ATLAS_CLASS(word) ((word) & 3u)
#define ATLAS_ROOT(sample) sqrt(sample)
#define ATLAS_VISIBILITY(sample) (sample)
#endif
