// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hooks::GuestFunction;

pub const NODE_BYTES: usize = 20;
pub const SIZE_AT: usize = 0xC;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub links: [u16; 4],
    pub size: u32,
}

impl Node {
    const FREE_NEXT: usize = 2;
    const FREE_PREVIOUS: usize = 3;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    FromHead,
    FromTail,
}

#[derive(Debug, Clone, Copy)]
pub struct FreeListSites {
    pub from_head: GuestFunction,
    pub from_tail: GuestFunction,
    pub nodes: usize,
    pub count: usize,
    pub head: usize,
    pub sentinel: usize,
    pub blocks: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ReleaseSites {
    pub pool: FreeListSites,
    pub first_free: usize,
    pub last_owner_calls: [usize; 2],
    pub release: usize,
}

const KNOWN_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const SITES: FreeListSites = FreeListSites {
    from_head: GuestFunction {
        rva: 0x262_6830,
        entry: &[0x56, 0x48, 0x83, 0xEC, 0x20],
        rip_relative: &[],
    },
    from_tail: GuestFunction {
        rva: 0x262_6930,
        entry: &[0x56, 0x48, 0x83, 0xEC, 0x20],
        rip_relative: &[],
    },
    nodes: 0x908_F020,
    count: 0x908_F01C,
    head: 0x908_F030,
    sentinel: 0x908_F032,
    blocks: 0x908_F040,
};

pub fn release_sites(blake3_hex: &str) -> Option<ReleaseSites> {
    Some(ReleaseSites {
        pool: sites(blake3_hex)?,
        first_free: 0x908_F02E,
        last_owner_calls: [0xAD_503D, 0xAD_504F],
        release: 0xAD_5100,
    })
}

pub fn sites(blake3_hex: &str) -> Option<FreeListSites> {
    KNOWN_BUILD
        .eq_ignore_ascii_case(blake3_hex)
        .then_some(SITES)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walk {
    Ends(Option<u16>),
    Outside { from: u16, link: u16 },
    Endless { steps: u32, last: u16 },
    Broken { node: u16, link: u16 },
}

pub fn walk(
    head: u16,
    sentinel: u16,
    count: u32,
    size: u32,
    direction: Direction,
    node: impl Fn(u16) -> Node,
) -> Walk {
    let (start, end, along) = match direction {
        Direction::FromHead => (head, sentinel, Node::FREE_NEXT),
        Direction::FromTail => (sentinel, head, Node::FREE_PREVIOUS),
    };
    let inside = |i: u16| u32::from(i) < count;
    if !inside(start) {
        return Walk::Outside {
            from: start,
            link: start,
        };
    }
    let mut at = node(start).links[along];
    if at == end {
        return Walk::Ends(None);
    }
    let mut from = start;
    for _ in 0..count {
        if !inside(at) {
            return Walk::Outside { from, link: at };
        }
        let n = node(at);
        if n.size >= size {
            return match n.links.iter().find(|&&l| l > 0x7FFF || !inside(l)) {
                Some(&link) => Walk::Broken { node: at, link },
                None => Walk::Ends(Some(at)),
            };
        }
        let next = n.links[along];
        if i32::from(next as i16) == i32::from(end) {
            return Walk::Ends(None);
        }
        (from, at) = (at, next);
    }
    Walk::Endless {
        steps: count,
        last: at,
    }
}
