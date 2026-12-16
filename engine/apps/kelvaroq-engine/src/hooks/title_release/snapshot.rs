// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::free_list::NODE_BYTES;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::Sites;

const ROW_BYTES: usize = 48;
const LIMIT: usize = 64;

fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut done = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            bytes.as_mut_ptr().cast(),
            N,
            &mut done,
        )
    };
    (ok != 0 && done == N).then_some(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub links: [u16; 4],
    pub start: u32,
    pub size: u32,
}

impl Block {
    pub fn detached(self) -> bool {
        self.size == 0 && self.links == [u16::MAX; 4]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Idle,
    Linked,
    OwnerMismatch,
    EmptyLinked,
    BrokenNeighbour,
    Cycle(u16),
    Limit,
}

pub(super) struct Sample {
    pub owner: usize,
    pub refs: u8,
    pub nodes: [u16; 2],
    pub sizes: [u16; 2],
    pub current: Block,
    pub previous: Option<Block>,
    pub next: Option<Block>,
    pub state: State,
}

impl std::fmt::Debug for Sample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} owner={} refs={} nodes={:x?} sizes={:?} current={:x?} prev={:x?} next={:x?}",
            self.state,
            self.owner,
            self.refs,
            self.nodes,
            self.sizes,
            self.current,
            self.previous,
            self.next
        )
    }
}

pub(super) struct Pool {
    pub nodes: usize,
    pub count: u32,
    pub owners: u32,
    pub first_free: u16,
    pub head: u16,
    pub sentinel: u16,
}

impl Pool {
    pub fn read(sites: &Sites) -> Self {
        let Sites { base, layout } = *sites;
        let pool = layout.pool;
        unsafe {
            Self {
                nodes: ((base + pool.nodes) as *const usize).read_volatile(),
                count: ((base + pool.count) as *const u32).read_volatile(),
                owners: ((base + pool.blocks) as *const u32).read_volatile(),
                first_free: ((base + layout.first_free) as *const u16).read_volatile(),
                head: ((base + pool.head) as *const u16).read_volatile(),
                sentinel: ((base + pool.sentinel) as *const u16).read_volatile(),
            }
        }
    }

    pub fn block(&self, id: u16) -> Option<Block> {
        if self.nodes == 0 || id == u16::MAX || u32::from(id) >= self.count {
            return None;
        }
        let b = read::<16>(self.nodes.checked_add(usize::from(id) * NODE_BYTES)?)?;
        Some(Block {
            links: std::array::from_fn(|i| u16::from_le_bytes([b[2 * i], b[2 * i + 1]])),
            start: u32::from_le_bytes(b[8..12].try_into().ok()?),
            size: u32::from_le_bytes(b[12..16].try_into().ok()?),
        })
    }

    pub fn sample(&self, row: usize, offset: usize, slot: usize, id: u16) -> Option<Sample> {
        let owner = offset / ROW_BYTES;
        let bytes = read::<25>(row)?;
        let word = |i| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let nodes = [word(0), word(2)];
        let sizes = [word(12), word(14)];
        let refs = bytes[24];
        let current = self.block(id)?;
        let next = self.block(current.links[0]);
        let previous = self.block(current.links[1]);
        let state = if !offset.is_multiple_of(ROW_BYTES)
            || owner >= self.owners as usize
            || u32::from(self.first_free) != self.owners.saturating_mul(2)
            || refs != 1
            || nodes[slot] != id
            || usize::from(id) != owner + slot * self.owners as usize
        {
            State::OwnerMismatch
        } else if current.detached() {
            State::Idle
        } else if current.size == 0 {
            State::EmptyLinked
        } else if previous.is_none_or(|b| b.links[0] != id) || next.is_none_or(|b| b.links[1] != id)
        {
            State::BrokenNeighbour
        } else {
            self.predecessors(id, current)
        };
        Some(Sample {
            owner,
            refs,
            nodes,
            sizes,
            current,
            previous,
            next,
            state,
        })
    }

    fn predecessors(&self, id: u16, current: Block) -> State {
        let free = |i| i >= self.first_free && i != self.head && i != self.sentinel;
        let [next, mut at, ..] = current.links;
        if free(next) || free(at) {
            return State::Linked;
        }
        let mut visited = [id; LIMIT];
        for step in 1..LIMIT {
            if u32::from(at) >= self.count || at == u16::MAX {
                return State::BrokenNeighbour;
            }
            if at >= self.first_free {
                return State::Linked;
            }
            if visited[..step].contains(&at) {
                return State::Cycle(at);
            }
            visited[step] = at;
            let Some(block) = self.block(at) else {
                return State::BrokenNeighbour;
            };
            at = block.links[1];
        }
        State::Limit
    }
}
