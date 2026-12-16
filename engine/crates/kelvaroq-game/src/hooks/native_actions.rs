// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::GuestFunction;

#[derive(Debug, Clone, Copy)]
pub struct NativeActions {
    pub value_now: GuestFunction,
    pub value_before: GuestFunction,
    pub pressed: GuestFunction,
    pub filter: GuestFunction,
    pub no_row: usize,
    pub controls: usize,
    pub actions_at: usize,
    pub scheme_at: usize,
    pub binding_at: usize,
    pub action_size: usize,
    pub state_at: usize,
    pub names: usize,
    pub ids: usize,
    pub no_source: u32,
}

pub(super) const SITES: NativeActions = NativeActions {
    value_now: GuestFunction {
        rva: 0x4DB_8640,
        entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28],
        rip_relative: &[],
    },
    value_before: GuestFunction {
        rva: 0x501_BD10,
        entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28],
        rip_relative: &[],
    },
    pressed: GuestFunction {
        rva: 0x7C_CB90,
        entry: &[0x53, 0x48, 0x83, 0xEC, 0x20],
        rip_relative: &[],
    },
    filter: GuestFunction {
        rva: 0x4DB_86A0,
        entry: &[0x0F, 0xB6, 0x51, 0x46, 0x44, 0x89, 0xC0],
        rip_relative: &[],
    },
    no_row: 0x9AB_1C38,
    controls: 0xAB7_78D0,
    actions_at: 0x308,
    scheme_at: 0x2A45,
    binding_at: 0x2A50,
    action_size: 0x160,
    state_at: 0xD0,
    names: 0x619_1240,
    ids: 0x35A,
    no_source: 0xF000,
};

const _: () = assert!(SITES.binding_at > SITES.scheme_at && SITES.scheme_at > SITES.actions_at);
const _: () = assert!(SITES.state_at + 0x48 < SITES.action_size && 0x158 < SITES.action_size);
const _: () = assert!(SITES.ids < 1024);
