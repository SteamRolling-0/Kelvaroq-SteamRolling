// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER};

pub(crate) mod history;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    NoCommonPage,
    CrowdedPagesOnly,
    SamePagesOtherLayout,
    UnorderedFirst,
    PartnerLaidOver,
    ReadFirst,
    TakenInPlace,
    ReadUnderOtherLayout,
    PartnerInside,
    History,
}

impl Refusal {
    const ALL: [Refusal; RULES] = [
        Refusal::NoCommonPage,
        Refusal::CrowdedPagesOnly,
        Refusal::SamePagesOtherLayout,
        Refusal::UnorderedFirst,
        Refusal::PartnerLaidOver,
        Refusal::ReadFirst,
        Refusal::TakenInPlace,
        Refusal::ReadUnderOtherLayout,
        Refusal::PartnerInside,
        Refusal::History,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|&r| r == self).unwrap_or(0)
    }

    fn name(self) -> &'static str {
        match self {
            Refusal::NoCommonPage => "no common page",
            Refusal::CrowdedPagesOnly => "only crowded pages",
            Refusal::SamePagesOtherLayout => "same pages, other layout",
            Refusal::UnorderedFirst => "unordered access first",
            Refusal::PartnerLaidOver => "a partial partner laid over it",
            Refusal::ReadFirst => "read first",
            Refusal::TakenInPlace => "taken in place before",
            Refusal::ReadUnderOtherLayout => "read under another layout, copied",
            Refusal::PartnerInside => "a partner nested inside it",
            Refusal::History => "colour history",
        }
    }

    fn on_member(self) -> bool {
        matches!(
            self,
            Refusal::UnorderedFirst
                | Refusal::PartnerLaidOver
                | Refusal::ReadFirst
                | Refusal::TakenInPlace
                | Refusal::PartnerInside
                | Refusal::History
        )
    }
}

const RULES: usize = 10;

#[derive(Clone, Copy, Default)]
pub(crate) struct Member<'a> {
    pub(crate) desc: Option<&'a D3D12_RESOURCE_DESC>,
    pub(crate) pages: &'a [[usize; 2]],
    pub(crate) whole: &'a [[usize; 2]],
    pub(crate) touch: Option<Touch>,
    pub(crate) facts: Option<super::Facts>,
    pub(crate) history: bool,
    pub(crate) start: Option<([usize; 2], usize)>,
}

pub(crate) fn may_share(a: &Member, b: Option<&Member>) -> Result<(), Refusal> {
    judge_by(keepers(), read_rule(), a, b)
}

#[cfg(test)]
fn judge(keepers: Keepers, a: &Member, b: Option<&Member>) -> Result<(), Refusal> {
    judge_by(keepers, false, a, b)
}

fn judge_by(keepers: Keepers, read: bool, a: &Member, b: Option<&Member>) -> Result<(), Refusal> {
    judge_with(keepers, read, copy_other_layout(), a, b)
}

fn judge_with(keepers: Keepers, read: bool, copy: bool, a: &Member, b: Option<&Member>) -> Result<(), Refusal> {
    alone(keepers, read, a)?;
    let Some(b) = b else { return Ok(()) };
    alone(keepers, read, b)?;
    if !meet(a.pages, b.pages) {
        return Err(Refusal::NoCommonPage);
    }
    if copy && read_through(a, b).is_some() {
        return Err(Refusal::ReadUnderOtherLayout);
    }
    if whole_pages() && !meet(a.whole, b.whole) {
        return Err(Refusal::CrowdedPagesOnly);
    }
    if same_pages() && same_layout(a, b) {
        return Err(Refusal::SamePagesOtherLayout);
    }
    Ok(())
}

pub(crate) const PAIR_RULES: [Refusal; 3] = [
    Refusal::CrowdedPagesOnly,
    Refusal::SamePagesOtherLayout,
    Refusal::ReadUnderOtherLayout,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Written {
    First,
    Second,
}

pub(crate) type StartPair = Result<Written, &'static str>;

pub(crate) fn start_pair(a: &Member, b: &Member) -> Option<StartPair> {
    const TARGET: i32 = 0x1;
    const DEPTH: i32 = 0x2;
    const UNORDERED: i32 = 0x4;
    let (x, y) = a.desc.zip(b.desc)?;
    if a.start.is_none() || a.start != b.start {
        return None;
    }
    if x.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER || y.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER || super::same(x, y) {
        return None;
    }
    let shape = |d: &D3D12_RESOURCE_DESC| (d.Dimension, d.Width, d.Height, d.DepthOrArraySize, d.MipLevels);
    if shape(x) != shape(y) || x.SampleDesc.Count > 1 || y.SampleDesc.Count > 1 {
        return Some(Err("another shape"));
    }
    let texel = |d: &D3D12_RESOURCE_DESC| crate::textures::resource::element(d.Format.0 as u32);
    if texel(x).is_none() || texel(x) != texel(y) {
        return Some(Err("texels of another width"));
    }
    if (x.Flags.0 | y.Flags.0) & DEPTH != 0 {
        return Some(Err("depth"));
    }
    if !crate::textures::host_copies::copies_whole(x) {
        return Some(Err("more levels and layers than a copy takes"));
    }
    match (x.Flags.0 & (TARGET | UNORDERED) != 0, y.Flags.0 & (TARGET | UNORDERED) != 0) {
        (true, false) => Some(Ok(Written::First)),
        (false, true) => Some(Ok(Written::Second)),
        (true, true) => Some(Err("both written by the host")),
        (false, false) => Some(Err("neither written by the host")),
    }
}

pub(crate) fn read_through(a: &Member, b: &Member) -> Option<Written> {
    start_pair(a, b).and_then(Result::ok)
}

pub(crate) fn copy_other_layout() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_ALIAS_COPY_OTHER_LAYOUT");
        tracing::info!(
            on,
            "alias pool other layouts: {} (KELVAROQ_ALIAS_COPY_OTHER_LAYOUT)",
            if on {
                "two members starting on the same page under another description of one shape, one \
                 written by the host and the other read, get memory apart, and the read one takes the \
                 written one's texels by a copy at its reads"
            } else {
                "off, such a pair is left to the other rules"
            }
        );
        on
    })
}

pub(crate) fn same_layout(a: &Member, b: &Member) -> bool {
    !a.pages.is_empty()
        && a.pages == b.pages
        && a.desc.zip(b.desc).is_some_and(|(x, y)| reinterprets(x, y))
}

fn alone(keepers: Keepers, read: bool, m: &Member) -> Result<(), Refusal> {
    let Some(touch) = m.touch else {
        return Ok(());
    };
    if keepers == Keepers::Off {
        return Ok(());
    }
    let facts = m.facts.unwrap_or_default();
    if read && touch == Touch::Read && (facts.partners > 0 || m.history) {
        return Err(Refusal::ReadFirst);
    }
    let takes = takes_by(keepers, touch);
    match keepers {
        Keepers::Partial if takes && facts.partial > 0 => Err(Refusal::UnorderedFirst),
        Keepers::Partial if takes && facts.inside > 0 && inside_partners() => {
            Err(Refusal::PartnerInside)
        }
        _ if m.history && touch != Touch::Read => Err(Refusal::History),
        Keepers::Partner if takes && facts.laid > 0 => Err(Refusal::PartnerLaidOver),
        _ => Ok(()),
    }
}

pub(crate) fn inside_partners() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_INSIDE_PARTNERS.get() {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_asked("KELVAROQ_ALIAS_INSIDE_PARTNERS");
        tracing::info!(
            on,
            "alias pool nested partners: {} (KELVAROQ_ALIAS_INSIDE_PARTNERS)",
            if on {
                "a member made by unordered access that another member lies nested in gets memory \
                 of its own and keeps its contents, as one with a partial partner does"
            } else {
                "off by default, a nested partner lets such a member share (1 turns the rule on)"
            }
        );
        on
    })
}

#[cfg(test)]
thread_local! {
    static TEST_INSIDE_PARTNERS: Cell<Option<bool>> = const { Cell::new(None) };
}

fn meet(a: &[[usize; 2]], b: &[[usize; 2]]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

fn reinterprets(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    let shape = |d: &D3D12_RESOURCE_DESC| {
        (
            d.Dimension,
            d.Width,
            d.Height,
            d.DepthOrArraySize,
            d.MipLevels,
            d.SampleDesc.Count,
        )
    };
    a.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER && shape(a) == shape(b) && !super::same(a, b)
}

pub(crate) fn whole_pages() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_ALIAS_WHOLE_PAGES");
        tracing::info!(
            on,
            "alias pool whole pages: {} (KELVAROQ_ALIAS_WHOLE_PAGES)",
            if on {
                "where the pool is shared, a page of its addresses that two members lie in lets \
                 neither share memory through it; only the pages a member holds alone do"
            } else {
                "off, every page a member lies in lets it share memory (the former rule)"
            }
        );
        on
    })
}

pub(crate) fn common_bytes_bound() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_asked("KELVAROQ_ALIAS_COMMON_BYTES");
        tracing::info!(
            on,
            "alias pool common bytes: {} (KELVAROQ_ALIAS_COMMON_BYTES)",
            if on {
                "where the pool is shared, two members that may share overlap in the heap by no more \
                 than the bytes the console has them share, scaled to each host copy"
            } else {
                "off by default, a page in common lets the heap overlap two members whole (1 turns the bound on)"
            }
        );
        on
    })
}

pub(super) fn isolate_shore() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("KELVAROQ_ALIAS_SHORE"))
}

pub(super) fn shore_pair(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT,
    };

    let (shore, target) = if a.Format == DXGI_FORMAT_R32G32B32A32_FLOAT { (a, b) } else { (b, a) };
    shore.Format == DXGI_FORMAT_R32G32B32A32_FLOAT
        && target.Format == DXGI_FORMAT_R11G11B10_FLOAT
        && target.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
        && [shore, target].iter().all(|d| {
            d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        })
}

pub(crate) fn overlap_room(common: u64, a: (u64, u64), b: (u64, u64)) -> u64 {
    let share = |(console, host): (u64, u64)| {
        let part = u128::from(common.min(console)) * u128::from(host) / u128::from(console.max(1));
        u64::try_from(part).unwrap_or(u64::MAX)
    };
    share(a).min(share(b))
}

fn switch(name: &str) -> bool {
    asked(std::env::var(name).ok().as_deref())
}

fn asked(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0"))
}

fn switch_asked(name: &str) -> bool {
    asked_on(std::env::var(name).ok().as_deref())
}

fn asked_on(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1"))
}

fn same_pages() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_ALIAS_SAME_PAGES");
        tracing::info!(
            on,
            "alias pool same pages: {} (KELVAROQ_ALIAS_SAME_PAGES)",
            if on {
                "two members the title lays on the same pages with the same shape and another \
                 description get memory apart"
            } else {
                "off, they share memory as any two members that share a page"
            }
        );
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    Unknown,
    Read,
    Unordered,
    UnorderedDiscarded,
    Target,
    Write,
}

impl Touch {
    pub(crate) fn of_barrier(layout: [u32; 2], flags: u32) -> Touch {
        if layout[0] != crate::submission::barriers::LAYOUT_UNDEFINED {
            return Touch::Unknown;
        }
        match layout[1] {
            1 | 5 | 6 | 7 | 9 | 11 | 19 | 21 | 22 => Touch::Read,
            0 | 3 | 18 | 20 if flags & crate::submission::keep_contents::FLAG_DISCARD != 0 => {
                Touch::UnorderedDiscarded
            }
            0 | 3 | 18 | 20 => Touch::Unordered,
            2 | 4 => Touch::Target,
            8 | 10 | 23 => Touch::Write,
            _ => Touch::Unknown,
        }
    }

    pub(crate) fn of_state(state: u32) -> Touch {
        const TARGET: u32 = 0x4 | 0x10;
        const UNORDERED: u32 = 0x8;
        const WRITE: u32 = 0x400 | 0x1000;
        const READ: u32 = 0x20 | 0x40 | 0x80 | 0x800 | 0x2000;
        if state & TARGET != 0 {
            Touch::Target
        } else if state & UNORDERED != 0 {
            Touch::Unordered
        } else if state & WRITE != 0 {
            Touch::Write
        } else if state & READ != 0 {
            Touch::Read
        } else {
            Touch::Unknown
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keepers {
    Off,
    Partial,
    Partner,
}

pub(crate) fn keepers() -> Keepers {
    static RULE: OnceLock<Keepers> = OnceLock::new();
    *RULE.get_or_init(|| {
        let value = std::env::var("KELVAROQ_ALIAS_KEEPERS").ok();
        let rule = keepers_of(value.as_deref());
        tracing::info!(
            "alias pool rules: {} (KELVAROQ_ALIAS_KEEPERS{})",
            match rule {
                Keepers::Off => "off, every member placed as laid out",
                Keepers::Partial => {
                    "a member whose host copy's first touch is unordered access and that has a \
                     partial partner gets memory of its own and keeps its contents"
                }
                Keepers::Partner => {
                    "a member whose host copy's first touch is unordered access without the \
                     discard flag, and over which the heap lays a partial partner, gets memory of \
                     its own and keeps its contents, within a fiftieth of the card's budget"
                }
            },
            value.map(|v| format!("={v}")).unwrap_or_default()
        );
        rule
    })
}

fn keepers_of(value: Option<&str>) -> Keepers {
    match value.map(str::trim) {
        Some("0") => Keepers::Off,
        Some("partner") => Keepers::Partner,
        _ => Keepers::Partial,
    }
}

pub(crate) fn takes(touch: Touch) -> bool {
    takes_by(keepers(), touch)
}

pub(crate) fn takes_at_barrier(touch: Touch, discarded: bool) -> bool {
    takes(touch) || read_takes(read_rule() && keepers() != Keepers::Off, touch, discarded)
}

fn read_takes(read: bool, touch: Touch, discarded: bool) -> bool {
    read && touch == Touch::Read && !discarded
}

pub(crate) fn read_rule() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_ALIAS_READ_KEEPERS");
        tracing::info!(
            on,
            "alias pool rules: {} (KELVAROQ_ALIAS_READ_KEEPERS)",
            if on {
                "a member the title reads before it writes it, or one taken in place after it was \
                 placed in the shared heap, gets memory of its own at its making and keeps its \
                 contents; =0: the member rule alone"
            } else {
                "=0: only the member rule keeps members out of the shared heap"
            }
        );
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) offset: usize,
    pub(crate) shape: [u64; 6],
}

static LEARNT: Mutex<Option<HashSet<Key>>> = Mutex::new(None);

pub(crate) fn learn(key: Option<Key>) -> bool {
    let Some(key) = key.filter(|_| read_rule() && keepers() != Keepers::Off) else {
        return false;
    };
    let new = learn_in(&LEARNT, key);
    if new && LEARNT_SAID.fetch_add(1, Relaxed) < SAID {
        tracing::info!(
            "alias pool rules: the member at offset {:#x} ({}x{}x{} {} mips f{} flags {:#x}) has \
             memory of its own from its next making (said for the first {SAID})",
            key.offset,
            key.shape[0],
            key.shape[1],
            key.shape[2],
            key.shape[3],
            key.shape[4],
            key.shape[5]
        );
    }
    new
}

fn learnt(key: Option<Key>) -> bool {
    key.is_some_and(|k| knows(&LEARNT, k))
}

fn learn_in(set: &Mutex<Option<HashSet<Key>>>, key: Key) -> bool {
    set.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_with(HashSet::new).insert(key)
}

fn knows(set: &Mutex<Option<HashSet<Key>>>, key: Key) -> bool {
    set.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_some_and(|s| s.contains(&key))
}

static LEARNT_SAID: AtomicU64 = AtomicU64::new(0);

fn takes_by(keepers: Keepers, touch: Touch) -> bool {
    match keepers {
        Keepers::Off => false,
        Keepers::Partial => matches!(touch, Touch::Unordered | Touch::UnorderedDiscarded),
        Keepers::Partner => touch == Touch::Unordered,
    }
}

const ROOM_SHARE: u64 = 50;

fn room() -> Option<u64> {
    static ROOM: OnceLock<u64> = OnceLock::new();
    if let Some(&room) = ROOM.get() {
        return Some(room);
    }
    crate::memory::card_budget::figures().map(|f| *ROOM.get_or_init(|| f.budget / ROOM_SHARE))
}

fn claim(held: &AtomicU64, bytes: u64, room: Option<u64>) -> bool {
    held.fetch_update(Relaxed, Relaxed, |h| {
        let after = h.checked_add(bytes)?;
        room.is_none_or(|r| after <= r).then_some(after)
    })
    .is_ok()
}

static HELD: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static TOUCH: Cell<Touch> = const { Cell::new(Touch::Unknown) };
}

pub(crate) fn touching<R>(touch: Touch, f: impl FnOnce() -> R) -> R {
    let was = TOUCH.with(|t| t.replace(touch));
    let out = f();
    TOUCH.with(|t| t.set(was));
    out
}

pub(crate) fn now() -> Touch {
    TOUCH.with(Cell::get)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    pub(crate) why: Refusal,
    claimed: u64,
}

impl Kept {
    pub(crate) fn let_go(self) {
        HELD.fetch_sub(self.claimed, Relaxed);
    }
}

pub(crate) fn at_making(at: usize, key: Option<Key>) -> Option<Kept> {
    if at == 0 || !crate::memory::card_budget::share_pool() {
        return None;
    }
    let range = crate::memory::regions::pool_range_of(at)?;
    let facts = super::facts(at);
    if read_rule() && keepers() != Keepers::Off && facts.is_some_and(|f| f.partners > 0) && learnt(key) {
        return Some(Kept { why: Refusal::TakenInPlace, claimed: 0 });
    }
    let member = history::member(now(), facts, key, history::enabled());
    let why = may_share(&member, None).err()?;
    if why != Refusal::PartnerLaidOver {
        return Some(Kept { why, claimed: 0 });
    }
    let bytes = facts.map_or(0, |f| f.bytes);
    if claim(&HELD, bytes, room()) {
        Some(Kept {
            why,
            claimed: bytes,
        })
    } else {
        past_room(at - range.0, bytes);
        None
    }
}

static MADE: [[AtomicU64; 2]; RULES] = [const { [const { AtomicU64::new(0) }; 2] }; RULES];
static PAIRS: [AtomicU64; RULES] = [const { AtomicU64::new(0) }; RULES];
static LATER: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);
static PAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

const SAID: u64 = 16;
const SAID_MEMBERS: u64 = 256;

pub(crate) fn made(why: Refusal, bytes: u64, offset: usize, what: impl FnOnce() -> String) {
    let at = why.index();
    MADE[at][1].fetch_add(bytes, Relaxed);
    let n = MADE[at][0].fetch_add(1, Relaxed);
    let said = if why.on_member() { SAID_MEMBERS } else { SAID };
    if n < said {
        tracing::info!(
            "alias pool rules: {} kept out of the shared heap ({}; {} KB; offset {offset:#x})",
            what(),
            why.name(),
            bytes >> 10
        );
    }
}

fn past_room(offset: usize, bytes: u64) {
    PAST[1].fetch_add(bytes, Relaxed);
    if PAST[0].fetch_add(1, Relaxed) < SAID {
        tracing::info!(
            "alias pool rules: the member at offset {offset:#x} ({} KB) placed in the shared heap: \
             the partner rule's room of {} MB is taken (said for the first {SAID})",
            bytes >> 10,
            room().unwrap_or(0) >> 20
        );
    }
}

pub(crate) fn pairs_refused(why: Refusal, pairs: u64) {
    PAIRS[why.index()].fetch_add(pairs, Relaxed);
}

pub(crate) fn same_layout_said(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC, apart: bool) {
    static SAID_PAIRS: AtomicU64 = AtomicU64::new(0);
    if SAID_PAIRS.fetch_add(1, Relaxed) < SAID {
        let brief = |d: &D3D12_RESOURCE_DESC| {
            format!(
                "{}x{}x{} {} mips f{} flags {:#x}",
                d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Flags.0
            )
        };
        tracing::info!(
            "alias pool rules: the same pages under another layout: {} and {} ({}; said for the \
             first {SAID})",
            brief(a),
            brief(b),
            if apart {
                "kept apart"
            } else {
                "sharing, KELVAROQ_ALIAS_SAME_PAGES=0"
            }
        );
    }
}

pub(crate) fn start_pair_said(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC, pair: StartPair, kept: bool) {
    static SAID_PAIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    if SAID_PAIRS[usize::from(pair.is_err())].fetch_add(1, Relaxed) >= SAID {
        return;
    }
    let brief = |d: &D3D12_RESOURCE_DESC| {
        format!("{}x{}x{} {} mips f{} flags {:#x}", d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Flags.0)
    };
    match pair {
        Ok(written) => {
            let (w, r) = if written == Written::First { (a, b) } else { (b, a) };
            tracing::info!(
                "alias pool rules: read under another layout: {} read through {} on the same first page ({}; said for \
                 the first {SAID})",
                brief(r),
                brief(w),
                if kept {
                    "kept apart, copied at its reads"
                } else {
                    "left to the other rules, KELVAROQ_ALIAS_COPY_OTHER_LAYOUT=0"
                }
            );
        }
        Err(why) => tracing::info!(
            "alias pool rules: two members start on the same page under other descriptions: {} and {} ({why}: left \
             to the other rules; said for the first {SAID})",
            brief(a),
            brief(b)
        ),
    }
}

pub(crate) fn several_writers_said(read: &D3D12_RESOURCE_DESC, writers: usize) {
    static SAID_READERS: AtomicU64 = AtomicU64::new(0);
    if SAID_READERS.fetch_add(1, Relaxed) < SAID {
        tracing::info!(
            "alias pool rules: a member read under another layout ({}x{} f{} flags {:#x}) starts where {writers} written \
             members do: none copied into it (said for the first {SAID})",
            read.Width,
            read.Height,
            read.Format.0,
            read.Flags.0
        );
    }
}

pub(crate) fn found_later(what: impl FnOnce() -> String) {
    if LATER.fetch_add(1, Relaxed) < SAID {
        tracing::info!(
            "alias pool rules: a copy of its own found taken in place at a later barrier: {} \
             (said for the first {SAID})",
            what()
        );
    }
}

pub(crate) fn missed(what: impl FnOnce() -> String) {
    if MISSED.fetch_add(1, Relaxed) < SAID {
        tracing::info!(
            "alias pool rules: member missed: {}: placed in the shared heap at its making, then \
             taken in place after a barrier out of UNDEFINED (said for the first {SAID})",
            what()
        );
    }
}

pub(crate) fn describe(copy: &crate::textures::resource::HostTexture) -> String {
    let d = unsafe { copy.texture.GetDesc() };
    format!(
        "{}x{}x{} {} mips f{} host flags {:#x}, made by a touch {:?}",
        d.Width,
        d.Height,
        d.DepthOrArraySize,
        d.MipLevels,
        d.Format.0,
        d.Flags.0,
        copy.touch()
    )
}

pub(crate) fn line() -> String {
    let kept: Vec<String> = Refusal::ALL
        .iter()
        .filter_map(|&r| {
            let n = MADE[r.index()][0].load(Relaxed);
            (n > 0).then(|| {
                format!(
                    "{} {n} ({} MB)",
                    r.name(),
                    MADE[r.index()][1].load(Relaxed) >> 20
                )
            })
        })
        .collect();
    let pairs: Vec<String> = Refusal::ALL
        .iter()
        .filter_map(|&r| {
            let n = PAIRS[r.index()].load(Relaxed);
            (n > 0).then(|| format!("{} {n}", r.name()))
        })
        .collect();
    let partner = match (keepers(), room()) {
        (Keepers::Partner, Some(room)) => format!(
            "; the partner rule's room {} MB, {} MB of it held, {} members past it ({} MB)",
            room >> 20,
            HELD.load(Relaxed) >> 20,
            PAST[0].load(Relaxed),
            PAST[1].load(Relaxed) >> 20
        ),
        (Keepers::Partner, None) => {
            "; the partner rule's room not bounded yet (no budget figures)".to_owned()
        }
        _ => String::new(),
    };
    let learnt = LEARNT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or(0, HashSet::len);
    format!(
        "alias pool rules: kept out of the shared heap: {}{partner}; pairs sharing a page kept \
         apart: {}; {} copies of their own found later, {} members missed ({learnt} of them kept \
         out from their next making); {} copies into members read under another layout{}",
        if kept.is_empty() {
            "none".to_owned()
        } else {
            kept.join(", ")
        },
        if pairs.is_empty() {
            "none".to_owned()
        } else {
            pairs.join(", ")
        },
        LATER.load(Relaxed),
        MISSED.load(Relaxed),
        crate::textures::host_copies::READ_THROUGH.load(Relaxed),
        history::CARD.line(),
    )
}
