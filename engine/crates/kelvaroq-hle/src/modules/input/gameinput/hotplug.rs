// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

pub const PROBE_EVERY: Duration = Duration::from_secs(1);

pub fn probe_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= PROBE_EVERY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    XInput,
    Hid(u64),
    Sdl(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Came(usize, Owner),
    Gone(usize, Owner),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival<T> {
    pub id: u64,
    pub key: u64,
    pub pad: T,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seats<const N: usize> {
    owners: [Option<Owner>; N],
    keys: [Option<u64>; N],
}

impl<const N: usize> Seats<N> {
    pub fn new() -> Self {
        Seats {
            owners: [None; N],
            keys: [None; N],
        }
    }

    pub fn owners(&self) -> [Option<Owner>; N] {
        self.owners
    }

    pub fn seat<T: Copy>(
        &mut self,
        xinput: [Option<T>; N],
        xinput_keys: [Option<u64>; N],
        hid: &[Arrival<T>],
        sdl: &[Arrival<T>],
    ) -> ([Option<T>; N], Vec<Change>) {
        let before = self.owners;
        let mut slots = xinput;
        let mut owners: [Option<Owner>; N] = [None; N];
        for slot in 0..N {
            if slots[slot].is_some() {
                owners[slot] = Some(Owner::XInput);
                if let Some(key) = xinput_keys[slot] {
                    self.keys[slot] = Some(key);
                }
            }
        }
        for (pads, owner) in [(hid, Owner::Hid as fn(u64) -> Owner), (sdl, Owner::Sdl as fn(u64) -> Owner)] {
            for slot in 0..N {
                if slots[slot].is_none()
                    && let Some(was) = before[slot]
                    && let Some(pad) = pads.iter().find(|p| owner(p.id) == was)
                {
                    slots[slot] = Some(pad.pad);
                    owners[slot] = Some(was);
                }
            }
            for pad in pads {
                if owners.contains(&Some(owner(pad.id))) {
                    continue;
                }
                let free = |slot: usize| slots[slot].is_none();
                let Some(slot) = (0..N)
                    .find(|&s| free(s) && self.keys[s] == Some(pad.key))
                    .or_else(|| (0..N).find(|&s| free(s) && self.keys[s].is_none()))
                    .or_else(|| (0..N).find(|&s| free(s)))
                else {
                    break;
                };
                slots[slot] = Some(pad.pad);
                owners[slot] = Some(owner(pad.id));
                self.keys[slot] = Some(pad.key);
            }
        }
        let mut changes = Vec::new();
        for slot in 0..N {
            if before[slot] != owners[slot]
                && let Some(was) = before[slot]
            {
                changes.push(Change::Gone(slot, was));
            }
        }
        for slot in 0..N {
            if before[slot] != owners[slot]
                && let Some(now) = owners[slot]
            {
                changes.push(Change::Came(slot, now));
            }
        }
        self.owners = owners;
        (slots, changes)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StandIn {
    seen_pad: bool,
    on: bool,
}

impl StandIn {
    pub fn poll(&mut self, any_pad: bool, typed: bool) -> bool {
        if any_pad {
            self.seen_pad = true;
            self.on = false;
        } else if !self.seen_pad || typed {
            self.on = true;
        }
        self.on
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    Off,
    Keys,
    Pad(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Feeds {
    stand_in: StandIn,
    adopted: Option<usize>,
}

impl Feeds {
    pub fn poll<const N: usize>(
        &mut self,
        present: [bool; N],
        typed: bool,
        title_on_stand_in: bool,
        stand_in_there: bool,
    ) -> ([bool; N], Fallback) {
        if self.adopted.is_none() && title_on_stand_in && stand_in_there {
            self.adopted = present.iter().position(|&p| p);
        }
        let mut own = present;
        if let Some(slot) = self.adopted {
            own[slot] = false;
        }
        let any = present.iter().any(|&p| p);
        let keys = self.stand_in.poll(any, !any && typed);
        let fallback = match self.adopted {
            Some(slot) if present[slot] => Fallback::Pad(slot),
            _ if keys => Fallback::Keys,
            _ => Fallback::Off,
        };
        (own, fallback)
    }

    pub fn adopted(&self) -> Option<usize> {
        self.adopted
    }
}

pub fn key(parts: &[&[u8]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &byte in *part {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
