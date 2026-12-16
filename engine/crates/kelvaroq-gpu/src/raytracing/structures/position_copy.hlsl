cbuffer C : register(b0) { uint source; uint dest; uint quads; uint threads; };
RWByteAddressBuffer pool : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    for (uint q = id.x; q < quads; q += threads) {
        uint at = source + 16u * q;
#ifdef SCALAR_LOADS
        uint4 data = uint4(pool.Load(at), pool.Load(at + 4u), pool.Load(at + 8u), pool.Load(at + 12u));
#else
        uint4 data = pool.Load4(at);
#endif
        pool.Store4(dest + 16u * q, data);
    }
}
