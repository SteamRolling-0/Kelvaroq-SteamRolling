// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::atomic::Ordering;

use kelvaroq_shader::{ResourceType, RootType, UsedResource};
use windows::Win32::Graphics::Direct3D12::D3D12_GPU_DESCRIPTOR_HANDLE;
use windows::core::Interface;

use crate::device::object::This;
use crate::host::HostList;
use crate::submission::descriptor::View;
use crate::submission::tablefill::Described;

use super::census::{self, C};
use super::entries::{by_record, bytes_word};
#[cfg(feature = "diagnostics")]
use super::listing::program_of;
use super::readable::{Readiness, answer_validity, readable};
use super::record_census::{Cause, Timer};
use super::{Root, State};

mod byte_slots;
pub(super) mod direct;
mod fills;
pub(super) mod kept;
mod pending;
mod stage_words;
mod standing;

use pending::Pending;
pub(super) use stage_words::StageWords;
use standing::Ground;

#[derive(Default)]
pub(super) struct Built {
    pub(super) made: bool,
    part: u64,
    list: u64,
    live: u64,
    heap: usize,
    writes: u64,
    counts: Counts,
    count: u32,
    entries: Vec<u32>,
    owed: u32,
    owing: Vec<u64>,
    at: Vec<u16>,
    words: Vec<u32>,
    bytes: Vec<u32>,
    chunk: usize,
    offset: u64,
    pub(super) prior: bool,
    layout: u64,
    records: Vec<Option<[u64; 4]>>,
    before: Vec<u32>,
    before_bytes: Vec<u32>,
    found: Vec<u64>,
    shaped: u64,
    fills: fills::Fills,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    moved: u64,
    buffers: u64,
    textures: u64,
    objects: u64,
}

#[derive(Clone, Copy)]
struct Reads<'a> {
    named: &'a [Option<ResourceType>],
    bits: &'a [u64],
    picks: &'a [u32],
}

impl Reads<'_> {
    fn names(&self, k: u32) -> bool {
        self.named.get(k as usize).is_some_and(Option::is_some)
    }

    fn has(&self, k: u32) -> bool {
        self.names(k) || self.picks.binary_search(&k).is_ok()
    }
}

#[derive(Default)]
pub(super) struct SlotTable {
    pub(super) table: u64,
    pub(super) described: Described,
    pub(super) built: Box<Built>,
    room: usize,
}

impl SlotTable {
    pub(super) fn forget(&mut self) {
        self.table = 0;
        self.described = Described::None;
        self.built.made = false;
    }
}

#[derive(Default)]
pub(super) struct Persistent {
    built: Box<Built>,
    room: usize,
    made: bool,
}

impl Persistent {
    pub(super) fn unmake(&mut self) {
        if self.made || !room_noted() {
            self.built.made = false;
        }
        self.made = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Own {
    None = 0,
    View = 1,
    Refused = 2,
    Place = 3,
}

const OWN_SHIFT: u32 = 30;
const OWED: u32 = 1 << 29;
const LASTS_SHIFT: u32 = 27;
const TEXTURE: u32 = 1 << 26;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Lasts {
    Counts = 0,
    Opening = 1,
    List = 2,
}

impl Lasts {
    fn of(entry: u32) -> Lasts {
        match entry >> LASTS_SHIFT & 3 {
            1 => Lasts::Opening,
            2 => Lasts::List,
            _ => Lasts::Counts,
        }
    }
}

impl Own {
    fn of(entry: u32) -> Own {
        match entry >> OWN_SHIFT {
            1 => Own::View,
            2 => Own::Refused,
            3 => Own::Place,
            _ => Own::None,
        }
    }
}

pub(super) struct Entry {
    pub(super) word: u32,
    pub(super) owed: bool,
    pub(super) lasts: Lasts,
    pub(super) own: Own,
    pub(super) texture: bool,
}

impl Entry {
    pub(super) fn lasting(word: u32, own: Own) -> Self {
        Entry {
            word,
            owed: false,
            lasts: Lasts::List,
            own,
            texture: false,
        }
    }

    pub(super) fn staged(word: u32, ready: Option<Lasts>, texture: bool) -> Self {
        let lasts = ready.unwrap_or(Lasts::Counts);
        Entry {
            word,
            owed: ready.is_none(),
            lasts,
            own: Own::None,
            texture,
        }
    }

    pub(super) fn single(word: u32, steady: Option<Readiness>, own: Own) -> Self {
        let lasts = answer_validity(steady);
        Entry {
            word,
            owed: steady.is_none(),
            lasts,
            own,
            texture: false,
        }
    }
}

#[derive(Clone, Copy)]
enum At {
    Slot(u8),
    Persistent(u32),
}

pub(super) struct Placed {
    slot: u8,
    source: Source,
    len: usize,
    chunk: usize,
    offset: u64,
}

#[derive(Clone, Copy)]
enum Source {
    Table(At),
    Own(usize),
}

pub(super) const LIST_MOST: u32 = 1 << 14;

fn entries_in(heap: &crate::submission::descriptor::Heap, table: u64) -> u32 {
    u32::try_from(heap.end().saturating_sub(table).div_ceil(32)).unwrap_or(u32::MAX)
}

impl State {
    fn table_entry(&self, list: &HostList, u: &UsedResource, compute: bool) {
        let Some(Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return;
        };
        let handle = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(handle) else {
            return;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(handle)) else {
            return;
        };
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::clear();
        if let Some(view) = host.mirror(index, handle, true) {
            #[cfg(feature = "diagnostics")]
            {
                let now = crate::diag::null_views::last_null_reason();
                let why = if now != 0 { now } else { host.null_why(index) };
                crate::diag::null_views::record_null_entry(why, u.slot, u.table_offset_dwords, &view);
            }
            readable(list, u.kind, &view, None);
            #[cfg(feature = "diagnostics")]
            if crate::submission::descriptor::host::is_texture_view(&view) {
                crate::diag::texture_faults::record_table_bind(std::ptr::from_ref(list) as usize, handle);
            }
        }
    }

    fn past_host(&self, u: &UsedResource, compute: bool) -> bool {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return false;
        };
        let end = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(table) else {
            return false;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(end)) else {
            return false;
        };
        index >= host.count()
    }

    pub(super) fn sampler_tables(&self, list: &HostList, used: &[UsedResource], compute: bool) {
        #[cfg(feature = "diagnostics")]
        let _whole = {
            use crate::submission::descriptor::host::drawstat;
            drawstat::span(drawstat::TABLES, drawstat::TABLES_T)
        };
        for u in used {
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
                continue;
            };
            if self.heap_of(table).is_some_and(|h| h.samplers()) && !self.past_host(u, compute) {
                self.table_entry(list, u, compute);
            }
        }
    }

    pub(super) fn table_lists(
        &mut self,
        list: &HostList,
        t: &crate::pipeline::Translated,
        plan: &crate::pipeline::host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::drawstat;
        #[cfg(feature = "diagnostics")]
        let _whole = (drawstat::span(drawstat::TABLES, drawstat::TABLES_T), drawstat::span(drawstat::LIST_BINDS, drawstat::LIST_T));
        let _timed = crate::diag::submit_zones::record(crate::diag::submit_zones::RecordZone::TableLists);
        let stage_time = Timer::start();
        let mut words = std::mem::take(&mut self.scratch.words);
        let mut starts = std::mem::take(&mut self.scratch.starts);
        let mut selected = std::mem::take(&mut self.scratch.selected);
        self.scratch.direct.clear();
        self.scratch.direct.resize(t.host.direct_cbvs.len(), 0);
        self.scratch.direct_rows = 0;
        words.begin();
        starts.clear();
        let lists = (&mut words, &mut starts, &mut selected);
        let handle = self.stage_lists(list, t, plan, compute, made, lists);
        self.scratch.words = words;
        self.scratch.starts = starts;
        self.scratch.selected = selected;
        stage_time.end(Cause::Stage);
        #[cfg(feature = "diagnostics")]
        if handle.is_none() {
            drawstat::add(drawstat::LIST_DROPPED, 1);
        }
        handle
    }

    fn stage_lists(
        &mut self,
        list: &HostList,
        t: &crate::pipeline::Translated,
        plan: &crate::pipeline::host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
        (private, starts, selected): (&mut StageWords, &mut Vec<Placed>, &mut Vec<u32>),
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::drawstat;
        let Some(heap) = (match self.heaps[0] {
            0 => None,
            h => Some(crate::submission::descriptor::heap(h as This)),
        }) else {
            once!("draw: dropped, a stage reads its tables through lists without a bound view heap");
            return None;
        };
        let host = heap.host()?;
        let heap_key = std::ptr::from_ref(heap) as usize;
        let staged_here = crate::submission::descriptor::stage::region_in(&host.heap);
        let live = self.live.begin();
        self.seen.begin(list, live);
        let now = {
            let moved = crate::submission::descriptor::stage::moved();
            self.seen.refreshes_now(list);
            self.seen.textures_now(list);
            self.seen.objects_now();
            Counts {
                moved,
                buffers: self.seen.buffers_emptied,
                textures: self.seen.textures_emptied,
                objects: self.seen.objects_emptied,
            }
        };
        if !t.host.half_views.is_empty() {
            crate::textures::views::halves::add(crate::textures::views::halves::N::Binds, 1);
        }
        let quick = standing::quick_path();
        let retain = super::stand_enabled();
        for table_plan in &plan.tables {
            let slot = table_plan.slot;
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
                continue;
            };
            let Some(first) = heap.index(table) else {
                for u in &table_plan.used {
                    if !self.past_host(u, compute) {
                        self.table_entry(list, u, compute);
                    }
                }
                continue;
            };
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::LIST_TABLES, 1);
            let described = self.table_slots[usize::from(compute)]
                .get(usize::from(slot))
                .filter(|s| s.table == table)
                .map_or(Described::None, |s| s.described);
            let at = match described {
                Described::None => {
                    once!(
                        slot,
                        table = format_args!("{table:#x}"),
                        "descriptor table: a draw or dispatch reads one nothing described (not the table of its \
                         thread's last fill, not a persistent table), it is dropped"
                    );
                    crate::submission::tablefill::add(crate::submission::tablefill::N::Dropped, 1);
                    return None;
                }
                Described::Transient(_) => At::Slot(slot),
                Described::Persistent(i) => At::Persistent(i),
            };
            census::bound(matches!(at, At::Persistent(_)));
            let table_time = Timer::start();
            let picks: &[u32] = if table_plan.indexed.is_empty() && table_plan.halves.last().is_none_or(|&k| k < LIST_MOST) {
                &table_plan.halves
            } else {
                selected.clear();
                selected.extend(table_plan.indexed.iter().map(|index| {
                    let constant = self.user_value(compute, index.constant_slot, RootType::Constants, index.constant_dword);
                    index.byte_offset.wrapping_add(constant << index.shift) / 32
                }));
                selected.extend_from_slice(&table_plan.halves);
                selected.sort_unstable();
                selected.dedup();
                if selected.last().is_some_and(|&k| k >= LIST_MOST) {
                    once!(slot, "table entry: one selected past the most a list holds is not written");
                    selected.retain(|&k| k < LIST_MOST);
                }
                &selected[..]
            };
            let reads = Reads { named: &table_plan.named, bits: &table_plan.named_bits, picks };
            let in_place = quick
                && self.built_at(compute, at).is_none_or(|b| b.fills.quiet(list))
                && {
                    let ground = self.ground(list, heap_key, described);
                    self.bind_in_place(compute, at, ground, now, reads).is_some()
                };
            let standing = if in_place {
                true
            } else {
                let lent = self.lent.take().unwrap_or_default();
                let mut built = std::mem::replace(self.built_mut(compute, at), lent);
                let shaped = built.shaped;
                let source = (table, first, described);
                let stood = if pending::direct() {
                    self.stand::<true>(
                        list, host, heap, heap_key, staged_here, source, now, reads, &mut built,
                    )
                } else {
                    self.stand::<false>(
                        list, host, heap, heap_key, staged_here, source, now, reads, &mut built,
                    )
                };
                let (room, made) = ((built.shaped != shaped).then(|| built.room()), built.made);
                self.lent = Some(std::mem::replace(self.built_mut(compute, at), built));
                self.note_list(compute, at, room, made);
                stood?
            };
            table_time.end(if standing { Cause::Standing } else { Cause::Build });
            let replacement_time = Timer::start();
            let reach = (table_plan.named.len() as u32).max(picks.last().map_or(0, |&k| k + 1));
            if !table_plan.direct.is_empty() {
                self.direct_constants(
                    list,
                    host,
                    (compute, at),
                    &table_plan.direct,
                    plan.direct_rows,
                );
            }
            let built = self.built_ref(compute, at);
            #[cfg(feature = "diagnostics")]
            let checked = !table_plan.constant_reads.is_empty() || crate::diag::view_targets::any_stale_descriptor();
            #[cfg(not(feature = "diagnostics"))]
            let checked = false;
            if retain && !checked && stage_words::plain(
                built, reach as usize, &table_plan.half_dwords,
                table_plan.every_slot, &table_plan.slot_bits, reads,
            ) {
                replacement_time.replacements(false, false, false);
                if plan.tables.len() == 1
                    && let Some(&view) = self.list_views.get(&(heap_key, built.chunk))
                {
                    made.push((slot, (built.offset * 8) as u32));
                    return Some(host.gpu_handle(view));
                }
                starts.push(Placed {
                    slot, source: Source::Table(at), len: built.words.len(),
                    chunk: built.chunk, offset: built.offset,
                });
                continue;
            }
            let twins = if table_plan.half_dwords.is_empty() {
                Vec::new()
            } else {
                half_twins(heap, &self.live, table, &table_plan.half_dwords)
            };
            let len = built.words.len();
            let viewed = slot_viewed(built, table_plan.every_slot, &table_plan.slot_bits, reads, !bytes_slots_skipped());
            let has_bytes = !viewed.is_empty();
            let mut reused = false;
            if twins.is_empty() && viewed.is_empty() && reach as usize <= len {
                starts.push(Placed { slot, source: Source::Table(at), len, chunk: built.chunk, offset: built.offset });
            } else {
                if reach > built.count {
                    once!(
                        slot,
                        reach,
                        count = built.count,
                        "table entry: a stage names or selects one at or past the table's size, it reads the null \
                         slot"
                    );
                }
                let (start, hit) = private.append(
                    built, reach as usize, host.title_null(), retain && twins.is_empty() && !has_bytes,
                );
                reused = hit;
                let words = &mut private.words;
                let kinds: Vec<Option<ResourceType>> = twins
                    .iter()
                    .map(|(k, ..)| built.entries.iter().find(|&&e| e & crate::submission::tablefill::INDEX == *k).map(|&e| entry_kind(e)))
                    .collect();
                if !twins.is_empty() {
                    crate::textures::views::halves::add(crate::textures::views::halves::N::Fresh, 1);
                }
                for ((k, view, twin), kind) in twins.iter().zip(kinds) {
                    let Some(kind) = kind else {
                        continue;
                    };
                    let word = self.twin_entry(list, host, heap_key, view, twin, kind)?;
                    if let Some(w) = words.get_mut(start + *k as usize) {
                        *w = word;
                    }
                }
                if table_plan.every_slot {
                    crate::submission::tablefill::add(crate::submission::tablefill::N::ByteViewsEvery, viewed.len() as u64);
                }
                for (k, kind) in viewed {
                    let word = self.view_entry(list, host, heap_key, table + u64::from(k) * 32, kind)?;
                    if let Some(w) = words.get_mut(start + k as usize) {
                        *w = word;
                    }
                }
                starts.push(Placed { slot, source: Source::Own(start), len: words.len() - start, chunk: 0, offset: 0 });
            }
            if reused {
                replacement_time.end(Cause::Reused);
            } else {
                replacement_time.replacements(!twins.is_empty(), has_bytes, reach as usize > len);
            }
            #[cfg(feature = "diagnostics")]
            if let Some(placed) = starts.last() {
                for &(dword, end, computed) in &table_plan.constant_reads {
                    let k = (dword / 8) as usize;
                    let word = match placed.source {
                        Source::Table(at) => self.built_ref(compute, at).words.get(k).copied(),
                        Source::Own(start) => private.words[start..start + placed.len].get(k).copied(),
                    };
                    if word.is_some_and(|w| w & kelvaroq_shader::emit::CONSTANTS_IN_HEAP != 0)
                        && let Some(View::Constant(address, size)) = crate::submission::descriptor::view(table + k as u64 * 32)
                    {
                        let place = (std::ptr::from_ref(t) as usize, slot, dword);
                        crate::diag::heap_constants::record_constant_reads(place, address, size, end, computed, || program_of(self.pipeline, t));
                    }
                }
            }
        }
        let lone = starts.is_empty();
        let words = private.finish(lone, host.title_null());
        if retain && words.is_empty() && !lone && starts.iter().all(|p| p.chunk == starts[0].chunk)
            && let Some(&view) = self.list_views.get(&(heap_key, starts[0].chunk))
        {
            #[cfg(feature = "diagnostics")]
            let checked = crate::diag::view_targets::any_stale_descriptor();
            #[cfg(not(feature = "diagnostics"))]
            let checked = false;
            if !checked {
                made.extend(starts.iter().map(|p| (p.slot, (p.offset * 8) as u32)));
                return Some(host.gpu_handle(view));
            }
        }
        if lone {
            starts.push(Placed { slot: 0, source: Source::Own(0), len: 1, chunk: 0, offset: 0 });
        }
        if !words.is_empty() {
            let (chunk, offset) = self.put(list, heap_key, host, words)?;
            for p in starts.iter_mut() {
                if let Source::Own(start) = p.source {
                    (p.chunk, p.offset) = (chunk, offset + start as u64 * 4);
                }
            }
        }
        let mut target = starts.iter().find(|p| matches!(p.source, Source::Own(_))).unwrap_or(&starts[0]).chunk;
        for _ in 0..3 {
            let away: usize = starts.iter().filter(|p| p.chunk != target).map(|p| p.len).sum();
            if away == 0 {
                break;
            }
            let (chunk, offset, to) = self.place(list, heap_key, host, away)?;
            let mut at = 0;
            for p in starts.iter_mut().filter(|p| p.chunk != target) {
                {
                    let from: &[u32] = match p.source {
                        Source::Table(table) => &self.built_ref(compute, table).words,
                        Source::Own(start) => &words[start..start + p.len],
                    };
                    unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), to.add(at), p.len) };
                }
                (p.chunk, p.offset) = (chunk, offset + at as u64 * 4);
                if let Source::Table(table) = p.source {
                    let built = self.built_mut(compute, table);
                    (built.chunk, built.offset) = (p.chunk, p.offset);
                    crate::submission::tablefill::add(crate::submission::tablefill::N::Copied, 1);
                }
                at += p.len;
            }
            target = chunk;
        }
        #[cfg(feature = "diagnostics")]
        if crate::diag::view_targets::any_stale_descriptor() {
            for p in starts.iter() {
                let list_words: &[u32] = match p.source {
                    Source::Table(table) => &self.built_ref(compute, table).words,
                    Source::Own(start) => &words[start..start + p.len],
                };
                crate::diag::view_targets::check_slot_list(list_words, |slot| host.cpu(slot).ptr, || program_of(self.pipeline, t));
            }
        }
        let view = match self.list_views.get(&(heap_key, target)) {
            Some(&view) if starts.iter().all(|p| p.chunk == target) => view,
            _ => {
                once!("draw: dropped, a stage's table lists could not be put in one scratch chunk");
                return None;
            }
        };
        if !lone {
            made.extend(starts.iter().map(|p| (p.slot, (p.offset * 8) as u32)));
        }
        Some(host.gpu_handle(view))
    }

    pub(super) fn listed_word(&self, compute: bool, slot: u8, entry: u32) -> Option<u32> {
        let placed = self.scratch.starts.iter().find(|p| p.slot == slot)?;
        let words = match placed.source {
            Source::Table(at) => &self.built_ref(compute, at).words[..],
            Source::Own(start) => &self.scratch.words.words[start..start + placed.len],
        };
        words.get(entry as usize).copied()
    }

    #[cfg(feature = "diagnostics")]
    pub(super) fn listed_slot(&self, compute: bool, slot: u8, entry: u32) -> Option<u32> {
        self.listed_word(compute, slot, entry)
            .filter(|w| w & kelvaroq_shader::emit::CONSTANTS_IN_HEAP == 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn stand<const DIRECT: bool>(
        &mut self,
        list: &HostList,
        host: &crate::submission::descriptor::host::HostHeap,
        heap: &crate::submission::descriptor::Heap,
        heap_key: usize,
        staged_here: bool,
        (table, first, described): (u64, u32, Described),
        now: Counts,
        reads: Reads<'_>,
        built: &mut Built,
    ) -> Option<bool> {
        use crate::submission::tablefill::{self, N};
        let writes = match described {
            Described::Persistent(i) => tablefill::writes(i),
            _ => 0,
        };
        let ground = Ground { part: self.part, list: list.id(), live: self.live.serial(), heap: heap_key, writes };
        let stands = built.stands_on(ground) && built.fills.hold(list);
        let in_heap = entries_in(heap, table);
        let title = |k: u32| (k < in_heap).then_some(first + k);
        let handle = |k: u32| table + u64::from(k) * 32;
        if !stands {
            built.shaped = built.shaped.wrapping_add(1);
            let layout = match described {
                Described::Transient(layout) => layout,
                _ => 0,
            };
            let from_before = std::mem::take(&mut built.prior)
                && layout != 0
                && built.layout == layout
                && built.part == self.part
                && built.list == list.id()
                && built.live == self.live.serial()
                && built.heap == heap_key
                && built.counts.moved == now.moved;
            built.made = false;
            built.fills.clear();
            self.scratch.fills.clear();
            std::mem::swap(&mut built.entries, &mut built.before);
            std::mem::swap(&mut built.bytes, &mut built.before_bytes);
            built.entries.clear();
            built.bytes.clear();
            let count = if DIRECT {
                tablefill::entries_with(described, &mut built.entries, false)
            } else {
                tablefill::entries(described, &mut built.entries)
            }?;
            const SHAPE: u32 = tablefill::INDEX | 3 << tablefill::CLASS_SHIFT;
            let from_before_keys = from_before
                && count == built.count
                && built.entries.len() == built.before.len()
                && built.entries.iter().zip(&built.before).all(|(e, old)| (e ^ old) & SHAPE == 0);
            let from_before = from_before_keys
                && Held {
                    entries: built.entries.len(),
                    records: built.records.len(),
                    words: built.words.len(),
                    at: built.at.len(),
                    count,
                }
                .agree();
            if from_before_keys && !from_before {
                tablefill::add(N::Reshaped, 1);
            }
            let kept_key = unsafe {
                self.kept_key(
                    list,
                    heap_key,
                    staged_here,
                    (table, in_heap),
                    (layout, count),
                    now.moved,
                    &built.entries,
                )
            };
            let table_at = (table, first, layout, count);
            let taken = kept_key.is_some_and(|key| {
                self.take_kept::<DIRECT>(list, host, heap_key, key, table_at, now, built)
            });
            if !taken {
                if !from_before {
                    built.words.clear();
                    built.words.resize(count.max(1) as usize, host.title_null());
                    built.at.clear();
                    built.at.resize(built.words.len(), 0);
                    built.records.clear();
                    built.records.resize(built.entries.len(), None);
                }
                let emptied =
                    (built.counts.buffers, built.counts.textures) != (now.buffers, now.textures);
                let opened = built.counts.objects != now.objects;
                let mut changed = !from_before;
                let (mut carried, mut next_bytes) = (0u64, 0);
                let by_record = staged_here && by_record::on();
                let immutable = layout != 0 && super::stand_enabled();
                let captured = kept_key.is_some()
                    && (immutable || (!DIRECT && tablefill::plan::enabled()));
                let mut counted = census::Build::start(layout, count);
                built.found.clear();
                if from_before {
                    built.found.resize(built.words.len().div_ceil(64), 0);
                }
                let mut pending =
                    Pending::<DIRECT>::begin(&mut built.owing, &mut built.shaped, built.words.len());
                for i in 0..built.entries.len() {
                    let e = built.entries[i];
                    let k = e & tablefill::INDEX;
                    let record = if captured {
                        Some(self.kept_lists.current_record(i))
                    } else {
                        title(k).map(|_| unsafe { (handle(k) as *const [u64; 4]).read_unaligned() })
                    };
                    counted.entry(e & SHAPE, record.as_ref());
                    let before = (from_before && record.is_some() && built.records[i] == record)
                        .then(|| built.before[i]);
                    let was_bytes = from_before && built.before_bytes.get(next_bytes) == Some(&k);
                    next_bytes += usize::from(was_bytes);
                    let carries = |old: u32| match Own::of(old) {
                        Own::None => true,
                        Own::Place => {
                            was_bytes
                                || built.words[k as usize]
                                    & kelvaroq_shader::emit::CONSTANTS_IN_HEAP
                                    != 0
                        }
                        Own::View | Own::Refused => false,
                    };
                    let kept = match before {
                        Some(old) if carries(old) => {
                            #[cfg(feature = "diagnostics")]
                            self.carry_checked(
                                list,
                                title(k),
                                host,
                                heap_key,
                                staged_here,
                                handle(k),
                                old,
                                built.words[k as usize],
                                was_bytes,
                            );
                            built.entries[i] = match Lasts::of(old) {
                                Lasts::Counts if emptied => old | OWED,
                                Lasts::Opening if opened => old | OWED,
                                _ => old,
                            };
                            pending.entry(built.entries[i]);
                            if was_bytes {
                                built.bytes.push(k);
                            }
                            carried += 1;
                            continue;
                        }
                        Some(old) if Own::of(old) != Own::Place => {
                            Some((Own::of(old), built.words[k as usize]))
                        }
                        _ => None,
                    };
                    if from_before {
                        built.found[k as usize / 64] |= 1 << (k % 64);
                    }
                    counted.not_carried(list.id(), record.as_ref(), e);
                    let (kind, read) = (entry_kind(e), reads.has(k));
                    let (entry, named_bytes) = if by_record && kept.is_none() {
                        let snapshot = if immutable { record.as_ref() } else { None };
                        self.entry_by_record(list, title(k), host, heap_key, handle(k), kind, read, snapshot)?
                    } else {
                        match title(k).and_then(|_| bytes_word(list, host, handle(k))) {
                            Some(word) => (Entry::lasting(word, Own::Place), true),
                            None => {
                                let (title, handle) = (title(k), handle(k));
                                let entry = self.list_entry(
                                    list,
                                    title,
                                    host,
                                    heap_key,
                                    staged_here,
                                    handle,
                                    kind,
                                    read,
                                    kept,
                                )?;
                                (entry, false)
                            }
                        }
                    };
                    if named_bytes {
                        built.bytes.push(k);
                    }
                    counted.found(named_bytes);
                    changed |= entry.word != built.words[k as usize];
                    built.words[k as usize] = entry.word;
                    built.at[k as usize] = i as u16 + 1;
                    built.records[i] = record;
                    built.entries[i] = walked(e, &entry);
                    pending.entry(built.entries[i]);
                }
                counted.built(list.id(), described, from_before, carried);
                built.owed = pending.finish(&built.entries);
                if changed {
                    (built.chunk, built.offset) = self.put(list, heap_key, host, &built.words)?;
                }
                (built.part, built.list, built.live, built.heap, built.writes) =
                    (self.part, list.id(), self.live.serial(), heap_key, writes);
                (built.counts, built.count, built.layout, built.made) = (now, count, layout, true);
                built.fills.made(list, &mut self.scratch.fills);
                if let Some(key) = kept_key {
                    self.keep_built(key, now.moved, host.title_null(), built);
                }
                tablefill::add(
                    if matches!(described, Described::Persistent(_)) {
                        N::BuiltPersistent
                    } else {
                        N::BuiltTransient
                    },
                    1,
                );
                tablefill::add(N::Entries, built.entries.len() as u64);
                tablefill::add(N::Bytes, built.bytes.len() as u64);
                if !from_before {
                    return Some(false);
                }
                tablefill::add(N::Carries, 1);
                tablefill::add(N::Carried, carried);
                tablefill::add(N::CarriesInPlace, u64::from(!changed));
            }
        }
        if built.counts.moved != now.moved {
            tablefill::add(N::Retaken, 1);
            census::add(C::Retaken, 1);
            let mut changed = false;
            self.scratch.fills.clear();
            let bytes = byte_slots::ByteSlots::new(&built.bytes, byte_slots::enabled());
            let mut pending =
                Pending::<DIRECT>::begin(&mut built.owing, &mut built.shaped, built.words.len());
            for e in &mut built.entries {
                let k = *e & tablefill::INDEX;
                if bytes.contains(k) {
                    pending.entry(*e);
                    continue;
                }
                let word = &mut built.words[k as usize];
                let kept = match Own::of(*e) {
                    Own::None => None,
                    own => Some((own, *word)),
                };
                let entry =
                    self.list_entry(list, title(k), host, heap_key, staged_here, handle(k), entry_kind(*e), reads.has(k), kept);
                let Some(entry) = entry else {
                    built.made = false;
                    return None;
                };
                changed |= entry.word != *word;
                *word = entry.word;
                *e = walked(*e, &entry);
                pending.entry(*e);
            }
            built.owed = pending.finish(&built.entries);
            built.fills.added(list, &self.scratch.fills);
            if changed {
                let Some(place) = self.put(list, heap_key, host, &built.words) else {
                    built.made = false;
                    return None;
                };
                (built.chunk, built.offset) = place;
            }
            built.counts = now;
            return Some(false);
        }
        built.settle(now, reads, stands, |k, word, kind| self.read_entry(list, title(k), word, handle(k), kind)).count();
        Some(stands)
    }

    #[cfg(feature = "diagnostics")]
    #[allow(clippy::too_many_arguments)]
    fn carry_checked(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::submission::descriptor::host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        old: u32,
        word: u32,
        was_bytes: bool,
    ) {
        use crate::submission::tablefill::{self, N};
        let found = if was_bytes {
            bytes_word(list, host, handle)
        } else {
            self.list_entry(list, title, host, heap_key, staged_here, handle, entry_kind(old), false, None)
                .filter(|e| e.own == Own::of(old))
                .map(|e| e.word)
        };
        tablefill::add(N::CarryCompared, 1);
        if found == Some(word) {
            return;
        }
        let record = crate::submission::descriptor::staged_record(handle);
        if !was_bytes && Own::of(old) == Own::None && crate::submission::descriptor::stage::of_ended_set(word) {
            tablefill::add(N::CarrySetEnded, 1);
            return;
        }
        tablefill::add(N::CarryDifferent, 1);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                handle = format_args!("{handle:#x}"),
                word = format_args!("{word:#x}"),
                found = ?found.map(|w| format!("{w:#x}")),
                was_bytes,
                own = Own::of(old) as u32,
                record = ?record.map(|r| format!("i {:#x} generation {:#x} carried {:x?}", r.i, r.generation, r.carried)),
                quick = ?record.as_ref().and_then(crate::submission::descriptor::stage::quick).map(|q| format!("{:#x} carried {}", q.index, q.carried)),
                "table lists: a list carries for a record another word than a build finds (the first 8 are said)"
            );
        }
    }

    fn built_mut(&mut self, compute: bool, at: At) -> &mut Box<Built> {
        match at {
            At::Slot(slot) => &mut self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => {
                let i = i as usize;
                if self.persistent.len() <= i {
                    self.persistent.resize_with(i + 1, Persistent::default);
                }
                &mut self.persistent[i].built
            }
        }
    }

    fn built_ref(&self, compute: bool, at: At) -> &Built {
        match at {
            At::Slot(slot) => &self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => &self.persistent[i as usize].built,
        }
    }

    fn note_list(&mut self, compute: bool, at: At, room: Option<usize>, made: bool) {
        match at {
            At::Slot(slot) => {
                if let Some(room) = room {
                    self.table_slots[usize::from(compute)][usize::from(slot)].room = room;
                }
            }
            At::Persistent(i) => {
                let p = &mut self.persistent[i as usize];
                if let Some(room) = room {
                    p.room = room;
                }
                p.made = made;
            }
        }
    }

    fn place(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::submission::descriptor::host::HostHeap,
        n: usize,
    ) -> Option<(usize, u64, *mut u32)> {
        let Some((buffer, offset, _, to)) = list.scratch_view_words(n as u64 * 4) else {
            once!("draw: dropped, no scratch memory for a stage's table lists");
            return None;
        };
        let chunk = buffer.as_raw() as usize;
        if !self.list_views.contains_key(&(heap_key, chunk)) {
            let view = self.single(heap_key, host)?;
            let width = unsafe { buffer.GetDesc() }.Width;
            host.raw_at(view, &buffer, 0, width);
            self.list_views.insert((heap_key, chunk), view);
        }
        Some((chunk, offset, to.cast()))
    }

    fn put(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::submission::descriptor::host::HostHeap,
        words: &[u32],
    ) -> Option<(usize, u64)> {
        let (chunk, offset, to) = self.place(list, heap_key, host, words.len())?;
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len()) };
        Some((chunk, offset))
    }
}

fn half_twins(
    heap: &crate::submission::descriptor::Heap,
    live: &crate::submission::descriptor::stage::Live,
    table: u64,
    halves: &[u32],
) -> Vec<(u32, View, View)> {
    let mut twins = Vec::new();
    for &dword in halves {
        let k = dword / 8;
        let handle = table + u64::from(k) * 32;
        let view = if heap.index(handle).is_none() {
            None
        } else if let Some(r) = crate::submission::descriptor::staged_record(handle)
            && let Some(taken) = crate::submission::descriptor::stage::find(&r, live)
        {
            Some(taken.view().clone())
        } else {
            crate::submission::descriptor::view(handle)
        };
        if let Some(twin) = crate::textures::views::halves::looked(view.as_ref())
            && let Some(view) = view
            && !twins.iter().any(|w: &(u32, View, View)| w.0 == k)
        {
            twins.push((k, view, twin));
        }
    }
    twins
}

fn entry_kind(entry: u32) -> ResourceType {
    match entry >> crate::submission::tablefill::CLASS_SHIFT & 3 {
        crate::submission::tablefill::SRV => ResourceType::Srv,
        crate::submission::tablefill::UAV => ResourceType::Uav,
        _ => ResourceType::Cbv,
    }
}

fn walked(entry: u32, found: &Entry) -> u32 {
    entry & !(3 << OWN_SHIFT | OWED | 3 << LASTS_SHIFT | TEXTURE)
        | (found.own as u32) << OWN_SHIFT
        | if found.owed { OWED } else { 0 }
        | (found.lasts as u32) << LASTS_SHIFT
        | if found.texture { TEXTURE } else { 0 }
}

pub(super) const ROOM_KEPT: usize = crate::host::REUSE_CAP_BYTES;

static ROOM: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(crate) fn list_room() -> [u64; 3] {
    std::array::from_fn(|i| ROOM[i].load(std::sync::atomic::Ordering::Relaxed))
}

fn room_bounded() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_LIST_ROOM").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "table lists: {} (KELVAROQ_LIST_ROOM)",
            if on {
                format!(
                    "a list state keeps {} KiB of their room at most across a reset; idle ones deep among the spare \
                     states keep none",
                    ROOM_KEPT >> 10
                )
            } else {
                "every list keeps its room across a reset, for the run".to_owned()
            }
        );
        on
    })
}

pub(super) fn bound_room(
    slots: &mut [Vec<SlotTable>; 2],
    persistent: &mut Vec<Persistent>,
    lent: &mut Option<Box<Built>>,
    most: usize,
) -> usize {
    bound_room_by(slots, persistent, lent, most, room_noted())
}

fn bound_room_by(
    slots: &mut [Vec<SlotTable>; 2],
    persistent: &mut Vec<Persistent>,
    lent: &mut Option<Box<Built>>,
    most: usize,
    noted: bool,
) -> usize {
    use std::sync::atomic::Ordering::Relaxed;
    let mut kept = 0usize;
    let mut keep = |room: usize, b: &mut Built| -> Option<usize> {
        if kept + room <= most || !room_bounded() {
            kept += room;
            return Some(room);
        }
        ROOM[1].fetch_add(1, Relaxed);
        ROOM[2].fetch_add(room as u64, Relaxed);
        b.let_room_go();
        None
    };
    let room_of = |note: usize, b: &Built| -> usize {
        if !noted {
            return b.room();
        }
        #[cfg(feature = "diagnostics")]
        room_checked(note, b);
        note
    };
    for slot in slots.iter_mut().flatten() {
        let room = room_of(slot.room, &slot.built);
        slot.room = keep(room, &mut slot.built).unwrap_or(0);
    }
    let mut last = 0;
    for (i, p) in persistent.iter_mut().enumerate() {
        let room = room_of(p.room, &p.built);
        match keep(room, &mut p.built) {
            Some(room) => {
                p.room = room;
                if room > 0 {
                    last = i + 1;
                }
            }
            None => (p.room, p.made) = (0, false),
        }
    }
    if room_bounded() {
        persistent.truncate(last);
    }
    if let Some(b) = lent.as_mut() {
        keep(b.room(), b);
    }
    kept
}

#[cfg(feature = "diagnostics")]
fn room_checked(note: usize, b: &Built) {
    let room = b.room();
    if room != note && ROOM_NOTED_WRONG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
        tracing::warn!(note, room, "table lists: a list's room noted for its place is not the room it holds (said once, counted)");
    }
}

#[cfg(feature = "diagnostics")]
static ROOM_NOTED_WRONG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn room_noted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_LIST_ROOM_NOTED").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "table lists: {} (KELVAROQ_LIST_ROOM_NOTED)",
            if on {
                "a reset counts their room as noted where it changed, and looks only at those it lets go or that held a list"
            } else {
                "a reset reads every one's vectors for its room, as before"
            }
        );
        on
    })
}

fn bytes_slots_skipped() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_BYTES_SLOTS_SKIP").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "table lists: {} (KELVAROQ_BYTES_SLOTS_SKIP)",
            if on {
                "a stage that takes no entry of a table as a slot alone does not walk its bytes' entries at a bind"
            } else {
                "every bind walks a list's bytes' entries for those its stage takes as a slot alone, as before"
            }
        );
        on
    })
}

fn slot_viewed(built: &Built, every_slot: bool, slot_bits: &[u64], reads: Reads<'_>, walk: bool) -> Vec<(u32, ResourceType)> {
    if !walk && !every_slot && slot_bits.iter().all(|&w| w == 0) {
        return Vec::new();
    }
    built
        .bytes
        .iter()
        .filter(|&&k| {
            let slot = slot_bits.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0);
            (every_slot || slot) && reads.has(k)
        })
        .filter_map(|&k| Some((k, entry_kind(*built.entries.get(usize::from(*built.at.get(k as usize)?).checked_sub(1)?)?))))
        .collect()
}

pub(super) fn room_counted(was: u64, now: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    if now >= was {
        ROOM[0].fetch_add(now - was, Relaxed);
    } else {
        ROOM[0].fetch_sub(was - now, Relaxed);
    }
}

impl Built {
    fn room(&self) -> usize {
        fn of<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        of(&self.entries)
            + of(&self.owing)
            + of(&self.at)
            + of(&self.words)
            + of(&self.bytes)
            + of(&self.records)
            + of(&self.before)
            + of(&self.before_bytes)
            + of(&self.found)
            + self.fills.room()
    }

    fn let_room_go(&mut self) {
        self.made = false;
        self.prior = false;
        self.owed = 0;
        self.entries = Vec::new();
        self.owing = Vec::new();
        self.at = Vec::new();
        self.words = Vec::new();
        self.bytes = Vec::new();
        self.records = Vec::new();
        self.before = Vec::new();
        self.before_bytes = Vec::new();
        self.found = Vec::new();
        self.fills.let_room_go();
    }

    #[cfg(test)]
    fn owe(&mut self) {
        self.shaped = self.shaped.wrapping_add(1);
        self.owing.clear();
        self.owing.resize(self.words.len().div_ceil(64), 0);
        self.owed = 0;
        for &e in &self.entries {
            if e & OWED != 0 {
                let k = (e & crate::submission::tablefill::INDEX) as usize;
                self.owing[k / 64] |= 1 << (k % 64);
                self.owed += 1;
            }
        }
    }

    fn owes(&self, k: u32) -> bool {
        self.owing.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0)
    }
}

#[derive(Clone, Copy)]
struct Held {
    entries: usize,
    records: usize,
    words: usize,
    at: usize,
    count: u32,
}

impl Held {
    fn agree(self) -> bool {
        let words = self.count.max(1) as usize;
        self.records == self.entries && self.words == words && self.at == words
    }
}
