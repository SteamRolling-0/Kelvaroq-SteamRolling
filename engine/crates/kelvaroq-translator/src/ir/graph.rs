// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Block;
use crate::ShaderError;

const ABSENT: usize = usize::MAX;

pub(super) fn link(blocks: &mut [Block]) {
    for block in blocks.iter_mut() {
        block.preds.clear();
    }
    for from in 0..blocks.len() {
        let exit = blocks[from].exit;
        for to in exit.targets() {
            blocks[to].preds.push(from);
        }
    }
}

pub(crate) fn reverse_postorder(blocks: &[Block]) -> Vec<usize> {
    let mut finished = Vec::with_capacity(blocks.len());
    if blocks.is_empty() {
        return finished;
    }
    let mut trail = vec![(ABSENT, 0u8); blocks.len()];
    trail[0].1 = 1;
    let mut at = 0;
    loop {
        let (from, looked) = trail[at];
        match blocks[at].exit.targets().nth(usize::from(looked - 1)) {
            Some(next) => {
                trail[at].1 += 1;
                if trail[next].1 == 0 {
                    trail[next] = (at, 1);
                    at = next;
                }
            }
            None => {
                finished.push(at);
                if from == ABSENT {
                    break;
                }
                at = from;
            }
        }
    }
    finished.reverse();
    finished
}

fn positions(order: &[usize], count: usize) -> Vec<usize> {
    let mut index = vec![ABSENT; count];
    for (at, &block) in order.iter().enumerate() {
        index[block] = at;
    }
    index
}

pub(crate) fn idoms(blocks: &[Block], order: &[usize], index: &[usize]) -> Vec<usize> {
    let mut idom = vec![ABSENT; blocks.len()];
    if order.is_empty() {
        return idom;
    }
    let mut up = vec![ABSENT; order.len()];
    up[0] = 0;
    let meet = |up: &[usize], mut a: usize, mut b: usize| {
        while a != b {
            if a > b {
                a = up[a];
            } else {
                b = up[b];
            }
        }
        a
    };
    let mut moved = true;
    while moved {
        moved = false;
        for k in 1..order.len() {
            let mut best = ABSENT;
            for &pred in &blocks[order[k]].preds {
                let from = index[pred];
                if from == ABSENT || up[from] == ABSENT {
                    continue;
                }
                best = if best == ABSENT { from } else { meet(&up, best, from) };
            }
            if up[k] != best {
                up[k] = best;
                moved = true;
            }
        }
    }
    for (k, &block) in order.iter().enumerate() {
        if up[k] != ABSENT {
            idom[block] = order[up[k]];
        }
    }
    idom
}

pub(crate) fn irreducible_edge(
    blocks: &[Block],
    order: &[usize],
    index: &[usize],
) -> Option<(usize, usize)> {
    if order.is_empty() {
        return None;
    }
    let idom = idoms(blocks, order, index);
    let dominates = |head: usize, mut block: usize| loop {
        if block == head {
            return true;
        }
        let up = idom[block];
        if up == block || up == ABSENT {
            return false;
        }
        block = up;
    };
    order.iter().find_map(|&from| {
        let back = |to: usize| index[to] <= index[from];
        blocks[from].exit.targets().find(|&to| back(to) && !dominates(to, from)).map(|to| (from, to))
    })
}

pub(super) fn split_irreducible(blocks: &mut Vec<Block>) -> Result<(), ShaderError> {
    let ceiling = 4 * blocks.len() + 64;
    loop {
        let order = reverse_postorder(blocks);
        let index = positions(&order, blocks.len());
        let Some((from, _)) = irreducible_edge(blocks, &order, &index) else {
            return Ok(());
        };
        let refusal = ShaderError::Unsupported {
            offset: blocks[from].offset,
            what: "irreducible control flow",
        };
        if blocks.len() >= ceiling {
            return Err(refusal);
        }
        let Some(tangle) = multi_entry_loop(blocks) else {
            return Err(refusal);
        };
        split_entry(blocks, tangle, &index);
    }
}

struct MultiEntry {
    members: Vec<bool>,
    entries: Vec<usize>,
}

fn multi_entry_loop(blocks: &[Block]) -> Option<MultiEntry> {
    let n = blocks.len();
    struct Level {
        admitted: Vec<bool>,
        done: Vec<bool>,
        next: usize,
    }
    let mut levels = vec![Level { admitted: vec![true; n], done: vec![false; n], next: 0 }];
    while let Some(level) = levels.last_mut() {
        let Some(v) = (level.next..n).find(|&v| level.admitted[v] && !level.done[v]) else {
            levels.pop();
            continue;
        };
        level.next = v + 1;
        let Some(members) = cycle_through(blocks, &level.admitted, v) else {
            continue;
        };
        for (done, &inside) in level.done.iter_mut().zip(&members) {
            *done |= inside;
        }
        let entries: Vec<usize> = (0..n)
            .filter(|&b| members[b] && blocks[b].preds.iter().any(|&p| !members[p]))
            .collect();
        match entries.len() {
            0 => {}
            1 => {
                let mut admitted = members;
                admitted[entries[0]] = false;
                levels.push(Level { admitted, done: vec![false; n], next: 0 });
            }
            _ => return Some(MultiEntry { members, entries }),
        }
    }
    None
}

fn cycle_through(blocks: &[Block], admitted: &[bool], v: usize) -> Option<Vec<bool>> {
    let n = blocks.len();
    let mut ahead = vec![false; n];
    let mut work: Vec<usize> = blocks[v].exit.targets().filter(|&s| admitted[s]).collect();
    while let Some(b) = work.pop() {
        if !ahead[b] {
            ahead[b] = true;
            work.extend(blocks[b].exit.targets().filter(|&s| admitted[s] && !ahead[s]));
        }
    }
    if !ahead[v] {
        return None;
    }
    let mut members = vec![false; n];
    members[v] = true;
    work.push(v);
    while let Some(b) = work.pop() {
        for &p in &blocks[b].preds {
            if ahead[p] && !members[p] {
                members[p] = true;
                work.push(p);
            }
        }
    }
    Some(members)
}

fn split_entry(blocks: &mut Vec<Block>, tangle: MultiEntry, index: &[usize]) {
    let MultiEntry { members, mut entries } = tangle;
    entries.sort_by_key(|&b| index[b]);
    let (header, entry) = (entries[0], entries[1]);
    let first_copy = blocks.len();
    let mut copy_of = vec![ABSENT; first_copy];
    let mut copied = Vec::new();
    let mut pending = vec![entry];
    while let Some(b) = pending.pop() {
        if copy_of[b] != ABSENT {
            continue;
        }
        copy_of[b] = first_copy + copied.len();
        copied.push(b);
        pending.extend(blocks[b].exit.targets().filter(|&s| members[s] && s != header));
    }
    let to_copy = |s: usize| if copy_of[s] == ABSENT { s } else { copy_of[s] };
    for &b in &copied {
        let mut copy = blocks[b].clone();
        copy.exit = copy.exit.retarget(to_copy);
        blocks.push(copy);
    }
    let entry_copy = copy_of[entry];
    let outside: Vec<usize> =
        blocks[entry].preds.iter().copied().filter(|&p| !members[p]).collect();
    for p in outside {
        blocks[p].exit = blocks[p].exit.retarget(|s| if s == entry { entry_copy } else { s });
    }
    link(blocks);
}
