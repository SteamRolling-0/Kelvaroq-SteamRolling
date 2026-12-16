// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::submission::barriers::{
    ACCESS_COMMON, ACCESS_NO_ACCESS, LAYOUT_COMMON, LAYOUT_UNDEFINED, SYNC_ALL, SYNC_NONE, TextureBarrier, WHOLE,
};

pub(crate) const FLAG_DISCARD: u32 = 0x1;

fn forced() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| asked(std::env::var("KELVAROQ_KEEP_CONTENTS").ok().as_deref()))
}

pub(crate) fn on() -> bool {
    let on = forced() != Some(false);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| match (forced(), everyone()) {
        (Some(false), _) => tracing::info!(
            "KELVAROQ_KEEP_CONTENTS=0: the title's barriers to and from UNDEFINED pass unchanged (the driver may throw \
             the contents away)"
        ),
        (_, true) => tracing::info!(
            "contents kept at the title's barriers to and from UNDEFINED, as on the console ({}): from the layout the \
             range is in, without the discard; not the alias pool's shared copies",
            if forced().is_some() { "KELVAROQ_KEEP_CONTENTS=1" } else { "the alias pool not shared; KELVAROQ_KEEP_CONTENTS=0 turns it off" }
        ),
        (_, false) => tracing::info!(
            "contents kept at the title's barriers to and from UNDEFINED for the textures the title reads and writes in \
             place (crate::memory::alias_pool::rules): the alias pool's host copies share memory, the others pass \
             unchanged (KELVAROQ_KEEP_CONTENTS=1 keeps every copy of its own, =0 none)"
        ),
    });
    on
}

pub(crate) fn everyone() -> bool {
    forced() == Some(true) || !crate::memory::card_budget::share_pool()
}

pub(crate) fn keeps_copy(
    copy: &crate::textures::resource::HostTexture,
    layout: [u32; 2],
    flags: u32,
    key: impl FnOnce() -> Option<crate::memory::alias_pool::rules::Key>,
    what: impl FnOnce() -> String,
) -> bool {
    if everyone() || copy.keeper() {
        return true;
    }
    let touch = crate::memory::alias_pool::rules::Touch::of_barrier(layout, flags);
    if !crate::memory::alias_pool::rules::takes_at_barrier(touch, flags & FLAG_DISCARD != 0) || !copy.mark_keeper() {
        return false;
    }
    if copy.shared() {
        crate::memory::alias_pool::rules::learn(key());
        crate::memory::alias_pool::rules::missed(what);
    } else {
        crate::memory::alias_pool::rules::found_later(what);
    }
    true
}

fn asked(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    Shared,
    Twinned,
    Undefined,
    Mixed,
    Used,
    Unkept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Candidate {
    No,
    Out,
    Into,
    Left(Left),
}

pub(crate) fn candidate(layout: [u32; 2], twinned: bool, shared: bool, kept: bool) -> Candidate {
    let (from, to) = (layout[0] == LAYOUT_UNDEFINED, layout[1] == LAYOUT_UNDEFINED);
    if from == to {
        Candidate::No
    } else if shared {
        Candidate::Left(Left::Shared)
    } else if twinned {
        Candidate::Left(Left::Twinned)
    } else if !kept {
        Candidate::Left(Left::Unkept)
    } else if from {
        Candidate::Out
    } else {
        Candidate::Into
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Known {
    Nothing,
    In(u32),
    Mixed,
}

pub(crate) fn subresources(shape: [u32; 3], sub: [u32; 6]) -> Vec<u32> {
    let [mips, slices, planes] = shape.map(|n| n.max(1));
    let all = mips * slices * planes;
    if sub[1] == 0 {
        return if sub[0] == u32::MAX {
            (0..all).collect()
        } else if sub[0] < all {
            vec![sub[0]]
        } else {
            Vec::new()
        };
    }
    let mut named = Vec::new();
    for plane in sub[4]..sub[4].saturating_add(sub[5]).min(planes) {
        for slice in sub[2]..sub[2].saturating_add(sub[3]).min(slices) {
            for mip in sub[0]..sub[0].saturating_add(sub[1]).min(mips) {
                named.push(mip + slice * mips + plane * mips * slices);
            }
        }
    }
    named
}

pub(crate) fn known(shape: [u32; 3], sub: [u32; 6], earlier: &[([u32; 6], u32)]) -> Known {
    if earlier.is_empty() {
        return Known::Nothing;
    }
    let mut first: Option<Option<u32>> = None;
    for index in subresources(shape, sub) {
        let here = earlier.iter().rev().find(|&&(s, _)| crate::host::range_names(s, shape, index)).map(|&(_, layout)| layout);
        match first {
            None => first = Some(here),
            Some(seen) if seen == here => {}
            Some(_) => return Known::Mixed,
        }
    }
    match first {
        Some(None) => Known::Nothing,
        Some(Some(layout)) => Known::In(layout),
        None => Known::Mixed,
    }
}

fn layout_of(pieces: &[([u32; 6], u32)], shape: [u32; 3], index: u32) -> u32 {
    pieces.iter().find(|&&(s, _)| crate::host::range_names(s, shape, index)).map_or(LAYOUT_COMMON, |&(_, layout)| layout)
}

pub(crate) fn at_start(shape: [u32; 3], sub: [u32; 6], pieces: &[([u32; 6], u32)]) -> u32 {
    let mut one = None;
    for index in subresources(shape, sub) {
        let here = layout_of(pieces, shape, index);
        match one {
            None => one = Some(here),
            Some(seen) if seen == here => {}
            Some(_) => return LAYOUT_COMMON,
        }
    }
    match one {
        Some(layout) if layout != LAYOUT_UNDEFINED => layout,
        _ => LAYOUT_COMMON,
    }
}

pub(crate) fn moves(shape: [u32; 3], sub: [u32; 6], pieces: &[([u32; 6], u32)], to: u32) -> Vec<([u32; 6], u32)> {
    if let [(whole, layout)] = pieces
        && *whole == WHOLE
    {
        return if *layout == to { Vec::new() } else { vec![(sub, *layout)] };
    }
    subresources(shape, sub)
        .into_iter()
        .map(|index| ([index, 0, 0, 0, 0, 0], layout_of(pieces, shape, index)))
        .filter(|&(_, layout)| layout != to)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    Earlier(u32),
    Start(u32),
    Left(Left),
}

pub(crate) fn decide(known: Known, used: bool, start: impl FnOnce() -> u32) -> Keep {
    match known {
        Known::In(LAYOUT_UNDEFINED) => Keep::Left(Left::Undefined),
        Known::In(layout) => Keep::Earlier(layout),
        Known::Mixed => Keep::Left(Left::Mixed),
        Known::Nothing if used => Keep::Left(Left::Used),
        Known::Nothing => Keep::Start(start()),
    }
}

pub(crate) fn apply(barrier: &mut TextureBarrier, from: u32) {
    barrier.layout[0] = from;
    barrier.sync[0] = SYNC_ALL;
    barrier.access[0] = ACCESS_COMMON;
    barrier.flags &= !FLAG_DISCARD;
}

pub(crate) fn hold(barrier: &mut TextureBarrier) {
    barrier.layout[1] = barrier.layout[0];
    barrier.flags &= !FLAG_DISCARD;
}

#[cfg(test)]
fn keeps(barrier: &TextureBarrier) -> bool {
    barrier.layout[0] != LAYOUT_UNDEFINED && barrier.layout[1] != LAYOUT_UNDEFINED && barrier.flags & FLAG_DISCARD == 0
}

pub(crate) fn entries(
    list: &crate::host::HostList,
    textures: &mut [TextureBarrier],
    says: &[(usize, bool)],
    copies: &[std::sync::Arc<crate::textures::resource::HostTexture>],
    candidates: &[Candidate],
) {
    let n = textures.len().min(says.len());
    for (i, &candidate) in candidates.iter().enumerate().take(n) {
        let at = says[i].0;
        match candidate {
            Candidate::No => continue,
            Candidate::Left(why) => {
                count_left(why);
                continue;
            }
            Candidate::Into => {
                hold(&mut textures[i]);
                COUNT[HELD].fetch_add(1, Relaxed);
                continue;
            }
            Candidate::Out => {}
        }
        let copy = &copies[at];
        let shape = copy.shape();
        let sub = textures[i].sub;
        let mut earlier = list.stated_of(copy);
        earlier.extend(textures[..i].iter().zip(&says[..i]).filter(|(_, s)| s.0 == at).map(|(t, _)| (t.sub, t.layout[1])));
        let known = known(shape, sub, &earlier);
        let used = known == Known::Nothing && list.used(copy);
        match decide(known, used, || at_start(shape, sub, &copy.layouts())) {
            Keep::Earlier(from) => {
                apply(&mut textures[i], from);
                COUNT[EARLIER].fetch_add(1, Relaxed);
            }
            Keep::Start(from) => {
                list.kept_from_start(copy, sub, from, textures[i].flags);
                apply(&mut textures[i], from);
                COUNT[START].fetch_add(1, Relaxed);
            }
            Keep::Left(why) => count_left(why),
        }
    }
}

pub(crate) fn ahead(
    starts: &[(std::sync::Arc<crate::textures::resource::HostTexture>, [u32; 6], u32, u32)],
) -> Vec<TextureBarrier> {
    use windows::core::Interface;
    let mut barriers = Vec::new();
    for (copy, sub, to, flags) in starts {
        for (range, from) in moves(copy.shape(), *sub, &copy.layouts(), *to) {
            barriers.push(onto(copy.texture.as_raw(), range, from, *to, *flags));
            COUNT[MOVED].fetch_add(1, Relaxed);
            if from == LAYOUT_UNDEFINED {
                COUNT[MOVED_UNDEFINED].fetch_add(1, Relaxed);
            }
        }
        copy.stated(*sub, *to);
    }
    barriers
}

pub(crate) fn onto(resource: *mut core::ffi::c_void, sub: [u32; 6], from: u32, to: u32, flags: u32) -> TextureBarrier {
    let (sync, access, flags) =
        if from == LAYOUT_UNDEFINED { (SYNC_NONE, ACCESS_NO_ACCESS, flags) } else { (SYNC_ALL, ACCESS_COMMON, 0) };
    TextureBarrier { sync: [sync, SYNC_ALL], access: [access, ACCESS_COMMON], layout: [from, to], resource, sub, flags }
}

const EARLIER: usize = 0;
const START: usize = 1;
const HELD: usize = 2;
const MOVED: usize = 3;
const MOVED_UNDEFINED: usize = 4;
const LEFT_SHARED: usize = 5;
const LEFT_TWINNED: usize = 6;
const LEFT_UNDEFINED: usize = 7;
const LEFT_MIXED: usize = 8;
const LEFT_USED: usize = 9;
const LEFT_UNKEPT: usize = 10;
static COUNT: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

fn count_left(why: Left) {
    let at = match why {
        Left::Shared => LEFT_SHARED,
        Left::Twinned => LEFT_TWINNED,
        Left::Undefined => LEFT_UNDEFINED,
        Left::Mixed => LEFT_MIXED,
        Left::Used => LEFT_USED,
        Left::Unkept => LEFT_UNKEPT,
    };
    COUNT[at].fetch_add(1, Relaxed);
}

pub(crate) fn second() {
    static SECONDS: AtomicU64 = AtomicU64::new(0);
    if !on() || SECONDS.fetch_add(1, Relaxed) % 60 != 59 {
        return;
    }
    let c: [u64; 11] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    tracing::info!(
        "contents kept at the title's barriers (KELVAROQ_KEEP_CONTENTS), since the start: out of UNDEFINED {} from an \
         earlier entry's layout and {} from the list's start, {} into UNDEFINED kept in their layout; {} ranges taken \
         to their layout ahead of a list ({} from UNDEFINED: let go in an earlier list); left as the title wrote them: \
         {} on the alias pool's shared memory, {} depth textures with a twin, {} left UNDEFINED earlier in the list, {} \
         partly named or in several layouts, {} used earlier in the list, {} on a shared pool not read first; {}",
        c[EARLIER],
        c[START],
        c[HELD],
        c[MOVED],
        c[MOVED_UNDEFINED],
        c[LEFT_SHARED],
        c[LEFT_TWINNED],
        c[LEFT_UNDEFINED],
        c[LEFT_MIXED],
        c[LEFT_USED],
        c[LEFT_UNKEPT],
        crate::memory::alias_pool::rules::line(),
    );
}
