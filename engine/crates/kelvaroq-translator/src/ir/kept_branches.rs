// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Exit, Program};

const NO_EXIT: &str = "IR-NO-EXIT";

pub(super) fn spare_branches_before_endless_regions(p: &Program, which: &mut Vec<usize>) {
    let n = p.blocks.len();
    let exits = (0..n).filter(|&b| matches!(p.blocks[b].exit, Exit::End | Exit::Indirect));
    let leaves = reaching(p, exits);
    if !leaves.contains(&false) {
        return;
    }
    let before = which.len();
    which.retain(|&b| {
        let Exit::Branch { taken, not_taken } = p.blocks[b].exit else {
            return true;
        };
        let region = ahead_of(p, not_taken, taken);
        let stuck = |x: usize| region[x] && !leaves[x];
        if !(0..n).any(stuck) {
            return true;
        }
        let to_target = reaching(p, [taken]);
        (0..n).all(|x| !stuck(x) || to_target[x])
    });
    if which.len() != before {
        crate::emit::fired(NO_EXIT);
    }
}

pub(super) fn reads_lanes_in_a_cycle(p: &Program, region: &[bool]) -> bool {
    let reads_lanes = members(region)
        .flat_map(|b| &p.blocks[b].insts)
        .any(|inst| {
            let name = inst.name();
            name.starts_with("v_readfirstlane") || name.starts_with("v_readlane")
        });
    reads_lanes && holds_cycle(p, region)
}

fn members(region: &[bool]) -> impl Iterator<Item = usize> {
    region
        .iter()
        .enumerate()
        .filter(|(_, inside)| **inside)
        .map(|(b, _)| b)
}

fn reaching(p: &Program, goals: impl IntoIterator<Item = usize>) -> Vec<bool> {
    let mut marked = vec![false; p.blocks.len()];
    let mut pending: Vec<usize> = goals.into_iter().collect();
    for &goal in &pending {
        marked[goal] = true;
    }
    while let Some(b) = pending.pop() {
        for &from in &p.blocks[b].preds {
            if !marked[from] {
                marked[from] = true;
                pending.push(from);
            }
        }
    }
    marked
}

fn ahead_of(p: &Program, start: usize, stop: usize) -> Vec<bool> {
    let mut marked = vec![false; p.blocks.len()];
    let mut pending = vec![start];
    while let Some(b) = pending.pop() {
        if b == stop || marked[b] {
            continue;
        }
        marked[b] = true;
        pending.extend(p.blocks[b].exit.targets());
    }
    marked
}

fn holds_cycle(p: &Program, region: &[bool]) -> bool {
    let mut incoming = vec![0u32; region.len()];
    for b in members(region) {
        for to in p.blocks[b].exit.targets().filter(|&to| region[to]) {
            incoming[to] += 1;
        }
    }
    let mut free: Vec<usize> = members(region).filter(|&b| incoming[b] == 0).collect();
    let mut unpeeled = members(region).count();
    while let Some(b) = free.pop() {
        unpeeled -= 1;
        for to in p.blocks[b].exit.targets().filter(|&to| region[to]) {
            incoming[to] -= 1;
            if incoming[to] == 0 {
                free.push(to);
            }
        }
    }
    unpeeled != 0
}
