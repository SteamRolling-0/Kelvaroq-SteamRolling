// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// The block of shaders/replace/96ccb14ef981fd85.compute.hlsl that reserves the atlas's blocks, raises the atlas's high mark
// and reserves the denoiser's tile list, in the shape dxc compiles it to, with its values made inputs: the names are the
// program's, the lane conditions read per thread from `lanes` (bit 0 _22317, 1 _22319, 2 _22436, 3 _15594, 4 _22333,
// 5 _22423) so that the compiler folds none of them, and the threads whose lane's bit of `voters` is set enter the block
// (the program's tile lanes). Each entering thread writes its atlas block to `blocks` and its id to its record of the list.
//
// The program's tests of _22487 (_22317 && _22319) are left out: inside the arm that holds them they are always false, and
// dxc folds them in the program, whose DXIL reads each base where the add's branch rejoins. Kept here, dxc threads them
// through the base reads instead, a shape the program does not have.
//
// VOTE_IN_ARMS is test.32's list reservation as dxc compiled it in the program (its DXIL): the second vote, written after the
// add's branch, copied into each arm, where each arm's lanes vote alone.
//
// No [WaveSize]: WARP refuses any program that asks one, and runs its own waves.
// Built with the build script's flags (apps/kelvaroq-engine/build.rs, compile_to_dxil) by dxc 1.8.2502:
// shaders/replace-dxil/diagnostics/wave_reservation.dxil, and wave_reservation_vote_in_arms.dxil there with -D VOTE_IN_ARMS
// (the build copies only the replacements' files from that folder).

cbuffer Pass : register(b0, space0)
{
    uint voters;
    uint capacity;
};
ByteAddressBuffer lanes : register(t0, space0);
RWByteAddressBuffer counts : register(u0, space0);  // byte 0 the atlas's count, 4 its high mark, 16 the list's count
RWByteAddressBuffer list : register(u1, space0);    // 12 bytes a record
RWByteAddressBuffer blocks : register(u2, space0);  // a dword a thread

[numthreads(64, 1, 1)]
void main(uint3 thread : SV_DispatchThreadID)
{
    uint lane = WaveGetLaneIndex();
    uint below = (lane >= 32u) ? 4294967295u : ((1u << (lane & 31u)) - 1u);
    if (((voters >> (lane & 31u)) & 1u) != 0u)
    {
        uint bits = lanes.Load(thread.x * 4u);
        bool _22317 = (bits & 1u) != 0u;
        bool _22319 = (bits & 2u) != 0u;
        bool _22436 = (bits & 4u) != 0u;
        bool _15594 = (bits & 8u) != 0u;
        bool _22333 = (bits & 16u) != 0u;
        bool _22423 = (bits & 32u) != 0u;
        bool _22437 = !_22436;
        uint _22585;
        if (_22317 ? (_22319 || _22437) : _22437)
        {
            _22585 = 4294967295u;
        }
        else
        {
            bool _22448 = _22317 ? (_22319 ? false : _22436) : _22436;
            uint _22450 = WaveActiveBallot(_22448).x;
            bool _22453 = !(firstbitlow(_22450) == countbits(below));
            uint _22469;
            if (_22317 ? (_22319 || _22453) : _22453)
            {
                _22469 = 0u;
            }
            else
            {
                uint _24222;
                if (_22317 && _22319)
                {
                    _24222 = 0u;
                }
                else
                {
                    counts.InterlockedAdd(0u, countbits(_22450), _24222);
                }
                _22469 = _24222;
            }
            uint _22482 = WaveReadLaneAt(_22469, firstbitlow(_22450)) + countbits(_22450 & below);
            bool _22483 = capacity > _22482;
            bool _22484 = !_22483;
            uint _24220;
            if (_22317 ? (_22319 || _22484) : _22484)
            {
                _24220 = 4294967295u;
            }
            else
            {
                uint _22498;
                counts.InterlockedMax(4u, _22482, _22498);
                bool _22500 = _22333 ? (!_22423) : true;
                if (!(_15594 ? (_22317 ? (_22319 || _22500) : _22500) : true))
                {
                    bool _22513 = _22333 && (_22423 && (_22436 && _22483));
                    bool _22516 = _15594 && (_22317 ? (_22319 ? false : _22513) : _22513);
                    uint _22518 = WaveActiveBallot(_22516).x;
                    bool _22521 = !(firstbitlow(_22518) == countbits(below));
                    uint _22535;
                    uint _22536;
                    if (_22317 ? (_22319 || _22521) : _22521)
                    {
                        _22535 = 0u;
#ifdef VOTE_IN_ARMS
                        _22536 = WaveActiveBallot(_22516).x;
#endif
                    }
                    else
                    {
                        counts.InterlockedAdd(16u, countbits(_22518), _22535);
#ifdef VOTE_IN_ARMS
                        _22536 = WaveActiveBallot(_22516).x;
#endif
                    }
#ifndef VOTE_IN_ARMS
                    _22536 = _22518;
#endif
                    uint _22571 = min(((WaveReadLaneFirst(_22535) + countbits(_22536 & below)) * 12u), 2147483584u) >> 2u;
                    list.Store(_22571 * 4u, thread.x);
                    list.Store((_22571 + 1u) * 4u, 1u);
                    list.Store((_22571 + 2u) * 4u, 0u);
                }
                _24220 = _22482;
            }
            _22585 = _24220;
        }
        blocks.Store(thread.x * 4u, _22585);
    }
}
