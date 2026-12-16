// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Console, D3D12_RESOURCE_DIMENSION_BUFFER, One, PAGE};

pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_from(std::env::var("KELVAROQ_ALIAS_BUFFER_PAGES").ok().as_deref());
        tracing::info!(on, "alias pool buffer page matching");
        on
    })
}

fn on_from(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn guard(
    on: bool,
    ones: &[One],
    pages: &[Console],
    shares: &[Vec<bool>],
    room: Option<&[Vec<u64>]>,
    offsets: Vec<u64>,
    heaps: Vec<Vec<Span>>,
) -> (Vec<u64>, Vec<Vec<Span>>) {
    if on {
        protect(ones, pages, shares, room, offsets, heaps)
    } else {
        (offsets, heaps)
    }
}

fn linear(one: &One) -> bool {
    one.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER
}

fn complete(one: &One, span: &Console) -> bool {
    let head = one.address % PAGE;
    span.bytes != 0
        && span.on_pages.len() == (head + span.bytes as usize).div_ceil(PAGE)
        && span.on_pages.first().is_some_and(|p| p.1 == head)
}

fn matches(ones: &[One], pages: &[Console], (i, a): (usize, u64), (j, b): (usize, u64)) -> bool {
    let (x, y) = (&ones[i], &ones[j]);
    if !linear(x) && !linear(y) {
        return true;
    }
    let (left, right) = (&pages[i], &pages[j]);
    if !complete(x, left) || !complete(y, right) {
        return false;
    }
    if !linear(x) || !linear(y) {
        return a == b && left.on_pages == right.on_pages;
    }
    let head = x.address % PAGE;
    if head != y.address % PAGE {
        return false;
    }
    let low = a.max(b);
    let high = (a + left.bytes).min(b + right.bytes);
    if high <= low {
        return false;
    }
    let count = (head + (high - low) as usize).div_ceil(PAGE);
    let p = (low - a) as usize / PAGE;
    let q = (low - b) as usize / PAGE;
    left.on_pages[p..p + count]
        .iter()
        .zip(&right.on_pages[q..q + count])
        .all(|(l, r)| l.0 == r.0)
}

type Span = (u64, u64, usize);

pub(super) fn protect(
    ones: &[One],
    pages: &[Console],
    shares: &[Vec<bool>],
    room: Option<&[Vec<u64>]>,
    mut offsets: Vec<u64>,
    mut heaps: Vec<Vec<Span>>,
) -> (Vec<u64>, Vec<Vec<Span>>) {
    let mut move_buffer = vec![false; ones.len()];
    let mut moved = 0;
    let mut before = 0;
    let mut after = 0;
    for placed in &mut heaps {
        before += super::heap_bytes(ones, placed).0;
        for (n, &(a, end, i)) in placed.iter().enumerate() {
            for &(b, stop, j) in &placed[..n] {
                if end <= b || stop <= a || move_buffer[j] || matches(ones, pages, (i, a), (j, b)) {
                    continue;
                }
                if linear(&ones[i]) {
                    move_buffer[i] = true;
                    break;
                }
                move_buffer[j] = true;
            }
        }
        let mut pending = Vec::new();
        placed.retain(|&(_, _, i)| {
            if move_buffer[i] {
                pending.push(i);
            }
            !move_buffer[i]
        });
        moved += pending.len();
        for i in pending {
            let mut candidates = vec![0];
            for &(from, to, j) in placed.iter() {
                candidates.push(to);
                if shares[i][j] && linear(&ones[j]) {
                    for (k, &(page, _, _)) in pages[j].on_pages.iter().enumerate() {
                        if pages[i].on_pages.first().is_some_and(|p| p.0 == page) {
                            candidates.push(from + (k * PAGE) as u64);
                        }
                    }
                }
            }
            candidates.sort_unstable();
            candidates.dedup();
            let at = candidates
                .into_iter()
                .map(|at| at.next_multiple_of(ones[i].alignment))
                .find(|&at| {
                    placed.iter().all(|&(from, to, j)| {
                        let low = at.max(from);
                        let high = (at + ones[i].size).min(to);
                        high <= low
                            || (shares[i][j]
                                && room.is_none_or(|limit| high - low <= limit[i][j])
                                && matches(ones, pages, (i, at), (j, from)))
                    })
                })
                .expect("the heap end is always available");
            offsets[i] = at;
            placed.push((at, at + ones[i].size, i));
        }
        after += super::heap_bytes(ones, placed).0;
    }
    tracing::info!(moved, before, after, "alias pool buffer placements (bytes)");
    (offsets, heaps)
}
