// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) fn strip_console_bits(state: u32) -> u32 {
    state & 0x01ff_ffff
}

pub(crate) fn texture_state(state: u32) -> u32 {
    const BUFFER_STATE_BITS: u32 = 0x1 | 0x2 | 0x100 | 0x200;
    strip_console_bits(state) & !BUFFER_STATE_BITS
}

pub(super) const TEXTURE_WRITE_MASK: u32 = 0x4 | 0x8 | 0x10 | 0x100 | 0x400 | 0x1000 | 0x2_0000 | 0x8_0000 | 0x40_0000 | 0x80_0000;

pub(crate) const READ_CLASS: u32 = 0x20 | 0x40 | 0x80;

pub(crate) fn use_class(state: u32) -> u32 {
    if state & TEXTURE_WRITE_MASK != 0 { state } else { READ_CLASS }
}

pub(crate) fn legal_for(flags: u32, state: u32) -> u32 {
    const ILLEGAL_BY_FLAG: [(u32, bool, u32); 4] = [
        (0x1, false, 0x4),
        (0x4, false, 0x8),
        (0x2, false, 0x10 | 0x20),
        (0x8, true, 0x40 | 0x80),
    ];
    ILLEGAL_BY_FLAG
        .iter()
        .filter(|&&(flag, deny, _)| (flags & flag != 0) == deny)
        .fold(state, |s, &(_, _, bits)| s & !bits)
}

pub(crate) fn transition(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}
