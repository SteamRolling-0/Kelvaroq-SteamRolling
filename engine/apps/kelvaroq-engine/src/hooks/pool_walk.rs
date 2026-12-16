// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use kelvaroq_game::free_list::{self, Direction, FreeListSites, NODE_BYTES, Node, SIZE_AT, Walk};

static FROM_HEAD: AtomicUsize = AtomicUsize::new(0);
static FROM_TAIL: AtomicUsize = AtomicUsize::new(0);

static SITES: OnceLock<(FreeListSites, usize)> = OnceLock::new();

static REFUSED: AtomicU64 = AtomicU64::new(0);

const REFUSED_SAID: u64 = 16;
const REFUSED_PER_LINE: u64 = 1024;

type Fit = extern "system" fn(usize, usize) -> usize;

unsafe fn load<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

unsafe fn global<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_volatile() }
}

struct Stop {
    walk: Walk,
    head: u16,
    sentinel: u16,
    count: u32,
    blocks: u32,
}

unsafe fn refused(
    s: &FreeListSites,
    image: usize,
    direction: Direction,
    size: u32,
) -> Option<Stop> {
    unsafe {
        let nodes: usize = global(image + s.nodes);
        if nodes == 0 {
            return None;
        }
        let count: u32 = global(image + s.count);
        let head: u16 = global(image + s.head);
        let sentinel: u16 = global(image + s.sentinel);
        let node = |i: u16| {
            let at = nodes + usize::from(i) * NODE_BYTES;
            Node {
                links: load(at),
                size: load(at + SIZE_AT),
            }
        };
        let walk = free_list::walk(head, sentinel, count, size, direction, node);
        if let Walk::Ends(_) = walk {
            return None;
        }
        Some(Stop {
            walk,
            head,
            sentinel,
            count,
            blocks: global(image + s.blocks),
        })
    }
}

fn said(stop: &Stop, direction: Direction, size: u32) {
    let n = REFUSED.fetch_add(1, Ordering::Relaxed) + 1;
    if n > REFUSED_SAID && !n.is_multiple_of(REFUSED_PER_LINE) {
        return;
    }
    let side = match direction {
        Direction::FromHead => "from the head",
        Direction::FromTail => "from the sentinel",
    };
    let end_past = stop.sentinel > 0x7FFF || stop.head > 0x7FFF;
    let why = match stop.walk {
        Walk::Outside { from, link } => {
            format!("would never end: node {from:#x} links to node {link:#x}, outside the array")
        }
        Walk::Endless { steps, last } if end_past => format!(
            "would never end: no block large enough and no end after {steps} nodes, the last {last:#x}; \
             an end node past 0x7fff, which the title's comparison never sees"
        ),
        Walk::Endless { steps, last } => format!(
            "would never end: no block large enough and no end after {steps} nodes, the last {last:#x}; \
             a cycle in the list"
        ),
        Walk::Broken { node, link } => format!(
            "found node {node:#x}, whose link {link:#x} it would write through outside the array: a \
             block already taken out of the list, still reached from a neighbour"
        ),
        Walk::Ends(_) => return,
    };
    tracing::warn!(
        "pool walk: the title's walk {side} of a pool's free blocks for a block of {size} {why} (head \
         {:#x}, sentinel {:#x}, {} nodes, {} blocks): the allocation is refused, as for a full pool \
         (refusal {n}; KELVAROQ_POOL_WALK_GUARD=0 leaves it as it was)",
        stop.head,
        stop.sentinel,
        stop.count,
        stop.blocks,
    );
}

fn fit(direction: Direction, original: &AtomicUsize, node: usize, size: usize) -> usize {
    let original: Fit = unsafe { std::mem::transmute(original.load(Ordering::Acquire)) };
    let asked = size as u32;
    if let Some((s, image)) = SITES.get()
        && let Some(stop) = unsafe { refused(s, *image, direction, asked) }
    {
        said(&stop, direction, asked);
        return 0;
    }
    original(node, size)
}

extern "system" fn fit_from_head(node: usize, size: usize) -> usize {
    fit(Direction::FromHead, &FROM_HEAD, node, size)
}

extern "system" fn fit_from_tail(node: usize, size: usize) -> usize {
    fit(Direction::FromTail, &FROM_TAIL, node, size)
}

fn wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

pub fn install(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a broken list of free blocks spins a task worker until the title's watchdog stops the game";
    if !wanted(std::env::var_os("KELVAROQ_POOL_WALK_GUARD").as_deref()) {
        tracing::info!(
            "hook: the pool's free block walks left as they were (KELVAROQ_POOL_WALK_GUARD=0): {WITHOUT}"
        );
        return;
    }
    let Some(s) = free_list::sites(blake3_hex) else {
        tracing::warn!("hook: none for this build (the pool's free block walks): {WITHOUT}");
        return;
    };
    let _ = SITES.set((s, base));
    for (f, hook, original) in [
        (s.from_head, fit_from_head as *const () as usize, &FROM_HEAD),
        (s.from_tail, fit_from_tail as *const () as usize, &FROM_TAIL),
    ] {
        match unsafe {
            kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!(
                "hook: a pool's free block walk at title+{:#x} (bounded by its node count, KELVAROQ_POOL_WALK_GUARD=0 off)",
                f.rva
            ),
            Err(e) => tracing::warn!(
                "hook: a pool's free block walk at title+{:#x} not placed: {e}; {WITHOUT}",
                f.rva
            ),
        }
    }
}
