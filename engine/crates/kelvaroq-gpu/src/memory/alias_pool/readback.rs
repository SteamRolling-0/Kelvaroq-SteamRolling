// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{BTreeMap, Member, PAGE, rules};
use crate::memory::regions;

type Mapping = (usize, [usize; 2]);

pub(crate) fn writer(reader: usize, address: usize) -> Option<usize> {
    let range = regions::pool_range_of(address)?;
    let placement = regions::pool_placements();
    let pages = regions::pool_pages(range.0, range.1)?;
    let found = {
        let state = super::state();
        find(&state.as_ref()?.members, range, &pages, reader, address)?
    };
    if placement != regions::pool_placements() {
        return None;
    }
    if crate::memory::card_budget::share_pool()
        && super::written_through(reader, address) != Some(found)
    {
        return None;
    }
    Some(found)
}

fn covered(pages: &[Mapping], address: usize, end: usize) -> Option<&[Mapping]> {
    let start = address & !(PAGE - 1);
    let count = end.checked_sub(start)?.div_ceil(PAGE);
    let first = pages.partition_point(|p| p.0 < start);
    let span = pages.get(first..first + count)?;
    (end > address
        && span
            .iter()
            .enumerate()
            .all(|(i, p)| p.0 == start + i * PAGE))
    .then_some(span)
}

fn member(at: usize, m: &Member, first: [usize; 2]) -> rules::Member<'_> {
    rules::Member {
        desc: Some(&m.desc),
        start: Some((first, at % PAGE)),
        ..Default::default()
    }
}

fn find(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    pages: &[Mapping],
    reader: usize,
    address: usize,
) -> Option<usize> {
    let view = members
        .get(&address)
        .filter(|m| m.object == reader && m.end <= range.1)?;
    let read = covered(pages, address, view.end)?;
    let to = member(address, view, read[0].1);
    let mut found = None;
    for (&at, candidate) in members.range(range.0..range.1) {
        if at == address
            || candidate.end > range.1
            || candidate.end.checked_sub(at) != Some(view.end - address)
        {
            continue;
        }
        let Some(written) = covered(pages, at, candidate.end) else {
            continue;
        };
        let from = member(at, candidate, written[0].1);
        if rules::read_through(&from, &to) != Some(rules::Written::First)
            || !read.iter().map(|p| p.1).eq(written.iter().map(|p| p.1))
        {
            continue;
        }
        if found.replace(candidate.object).is_some() {
            return None;
        }
    }
    found
}
