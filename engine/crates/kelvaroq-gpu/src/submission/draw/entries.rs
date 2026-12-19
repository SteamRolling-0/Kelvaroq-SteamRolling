// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::atomic::{AtomicU64, Ordering};

use kelvaroq_shader::ResourceType;

use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;
use crate::submission::descriptor::{DynamicRun, Record, View};

use super::census::{self, C};
use super::constants::{Constants, table_constants};
use super::readable::{Readiness, readable};
use super::tables::{Entry, Lasts, Own};
use super::{HeldResource, State};

pub(super) mod by_record;

#[derive(Default)]
pub(super) struct Seen {
    live: u64,
    list: u64,
    refresh: u64,
    textures: u64,
    opened: u64,
    named: SlotBits,
    read: SlotBits,
    write: SlotBits,
    texture: SlotBits,
    owned_read: SlotBits,
    owned_write: SlotBits,
    object_read: SlotBits,
    pub(super) buffers_emptied: u64,
    pub(super) textures_emptied: u64,
    pub(super) objects_emptied: u64,
}

impl Seen {
    pub(super) fn clear(&mut self) {
        (self.live, self.list, self.refresh, self.textures) = (0, 0, 0, 0);
        self.named.clear();
        self.clear_readiness();
    }

    fn clear_readiness(&mut self) {
        self.read.clear();
        self.write.clear();
        self.texture.clear();
        self.owned_read.clear();
        self.owned_write.clear();
        self.object_read.clear();
        self.buffers_emptied += 1;
        self.textures_emptied += 1;
        self.objects_emptied += 1;
    }

    pub(super) fn begin(&mut self, list: &HostList, live: u64) {
        if self.live != live {
            self.clear();
            self.live = live;
        }
        let id = list.id();
        if self.list != id {
            self.list = id;
            self.clear_readiness();
            self.refresh = list.refresh_key().1;
            self.textures = list.texture_writes();
        }
    }

    fn ready(&mut self, list: &HostList, n: usize, kind: ResourceType, texture: bool) -> Option<Lasts> {
        if texture {
            (kind == ResourceType::Srv && {
                self.textures_now(list);
                self.texture.test(n)
            })
            .then_some(Lasts::Counts)
        } else if kind == ResourceType::Uav {
            if self.owned_write.test(n) {
                return Some(Lasts::List);
            }
            self.refreshes_now(list);
            self.write.test(n).then_some(Lasts::Counts)
        } else {
            if self.owned_read.test(n) {
                return Some(Lasts::List);
            }
            if self.object_read.test(n) {
                return Some(Lasts::Opening);
            }
            self.refreshes_now(list);
            self.read.test(n).then_some(Lasts::Counts)
        }
    }

    fn record_readiness(&mut self, list: &HostList, n: usize, steady: Readiness) {
        match steady {
            Readiness::Held { writes } => {
                self.owned_read.set(n);
                if writes {
                    self.owned_write.set(n);
                }
            }
            Readiness::Object => self.object_read.set(n),
            Readiness::Read | Readiness::Any => {
                self.refreshes_now(list);
                self.read.set(n);
                if matches!(steady, Readiness::Any) {
                    self.textures_now(list);
                    self.write.set(n);
                    self.texture.set(n);
                }
            }
            Readiness::Texture => {
                self.textures_now(list);
                self.texture.set(n);
            }
        }
    }

    pub(super) fn refreshes_now(&mut self, list: &HostList) {
        let epoch = list.refresh_key().1;
        if epoch != self.refresh {
            self.refresh = epoch;
            self.read.clear();
            self.write.clear();
            self.buffers_emptied += 1;
        }
    }

    pub(super) fn textures_now(&mut self, list: &HostList) {
        let writes = list.texture_writes();
        if writes != self.textures {
            self.textures = writes;
            self.texture.clear();
            self.textures_emptied += 1;
        }
    }

    pub(super) fn objects_now(&mut self) {
        let opened = crate::memory::buffer_objects::opened();
        if opened != self.opened {
            self.opened = opened;
            self.object_read.clear();
            self.objects_emptied += 1;
        }
    }
}

#[derive(Clone, Copy)]
enum Sight {
    Table,
    Carried,
    Fallback,
    Made,
    First,
    Repeat,
}

#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
fn count_sight(sight: Sight) {
    #[cfg(feature = "diagnostics")]
    crate::submission::descriptor::host::drawstat::add(crate::submission::descriptor::host::drawstat::SIGHTS + sight as usize, 1);
}

#[derive(Default)]
struct SlotBits {
    words: Vec<u64>,
    set: Vec<u32>,
}

impl SlotBits {
    fn test(&self, n: usize) -> bool {
        self.words.get(n / 64).is_some_and(|w| w & 1 << (n % 64) != 0)
    }

    fn set(&mut self, n: usize) {
        let at = n / 64;
        if at >= self.words.len() {
            self.words.resize(at + 1, 0);
        }
        if self.words[at] == 0 {
            self.set.push(at as u32);
        }
        self.words[at] |= 1 << (n % 64);
    }

    fn clear(&mut self) {
        for at in self.set.drain(..) {
            self.words[at as usize] = 0;
        }
    }
}

const SINGLE_SLOT_BATCH: u32 = 16;

#[cfg(feature = "diagnostics")]
fn report_repeat_gap(what: &str, at: u64, note: u64) {
    use crate::submission::descriptor::host::drawstat;
    drawstat::add(drawstat::REPEAT_DIFFERENT, 1);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            note,
            "bind path check: {what} was skipped as a repeat but its list does not have it (the first 16 are said)"
        );
    }
}

impl State {
    pub(super) fn read_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        word: u32,
        handle: u64,
        kind: ResourceType,
    ) -> Option<Lasts> {
        use crate::submission::descriptor::stage;
        if title.is_none() {
            return Some(Lasts::List);
        }
        if let Some(r) = crate::submission::descriptor::staged_record(handle)
            && let Some(q) = stage::quick(&r)
            && q.index == word
            && let Some(n) = stage::numbered(word)
        {
            if self.seen.named.test(n)
                && let Some(lasts) = self.seen.ready(list, n, kind, q.texture)
            {
                #[cfg(feature = "diagnostics")]
                self.verify_repeat(list, &r, !q.texture);
                count_sight(Sight::Repeat);
                return Some(lasts);
            }
            if let Some(taken) = stage::find(&r, &self.live)
                && taken.index() == word
            {
                return match readable(list, kind, taken.view(), Some(&taken)) {
                    Some(steady) if self.seen.named.test(n) => {
                        self.seen.record_readiness(list, n, steady);
                        Some(steady.lasts())
                    }
                    _ => None,
                };
            }
        }
        match crate::submission::descriptor::view(handle) {
            Some(View::Constant(..)) | None => Some(Lasts::List),
            Some(view) => readable(list, kind, &view, None).map(Readiness::lasts),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn list_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::submission::descriptor::host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
    ) -> Option<Entry> {
        use super::record_census::{Cause, Timer};
        let time = Timer::start();
        let record = title.and_then(|_| crate::submission::descriptor::staged_record(handle));
        let entry = self.entry_found(
            list,
            title,
            host,
            heap_key,
            staged_here,
            handle,
            record,
            kind,
            read,
            kept,
        );
        census::called(entry.as_ref(), host.title_null());
        time.end(Cause::Translate);
        entry
    }

    #[allow(clippy::too_many_arguments)]
    fn entry_found(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::submission::descriptor::host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        record: Option<Record>,
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
    ) -> Option<Entry> {
        use crate::submission::descriptor::stage::{self, Found, Got};
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::drawstat;
        let count = |_what: usize| {
            #[cfg(feature = "diagnostics")]
            drawstat::add(_what, 1);
        };
        #[cfg(feature = "diagnostics")]
        let (staged_kind, constant_kind, single_kind, null_kind, elsewhere_kind) =
            (drawstat::LIST_STAGED, drawstat::LIST_CONSTANT, drawstat::LIST_SINGLE, drawstat::LIST_NULL, drawstat::LIST_ELSEWHERE);
        #[cfg(feature = "diagnostics")]
        let constant_made_kind = drawstat::CONSTANTS_MADE;
        #[cfg(not(feature = "diagnostics"))]
        let (staged_kind, constant_kind, single_kind, null_kind, elsewhere_kind, constant_made_kind) = (0, 0, 0, 0, 0, 0);
        let kept_as = |own: Own| kept.and_then(|(was, word)| (was == own).then_some(word));
        let as_constants = || {
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::CONSTANTS_OTHER_RECORD, u64::from(kind == ResourceType::Cbv));
        };
        if title.is_none() {
            count(null_kind);
            return Some(Entry::lasting(host.title_null(), Own::None));
        }
        if staged_here
            && let Some(r) = &record
            && let Some(q) = stage::quick(r)
            && let Some(n) = stage::numbered(q.index)
            && self.seen.named.test(n)
        {
            let ready = self.seen.ready(list, n, kind, q.texture);
            if ready.is_some() || !read {
                #[cfg(feature = "diagnostics")]
                self.verify_repeat(list, r, read && !q.texture);
                count_sight(if q.carried { Sight::Carried } else { Sight::Table });
                count_sight(Sight::Repeat);
                count(staged_kind);
                as_constants();
                census::add(C::CallsFast, 1);
                return Some(Entry::staged(q.index, ready, q.texture));
            }
        }
        let after = |view: &View, staged: Option<&stage::Taken>| {
            if read { readable(list, kind, view, staged) } else { None }
        };
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::clear();
        let null_read = |_view: &View| {
            #[cfg(feature = "diagnostics")]
            if read {
                crate::diag::null_views::record_null_entry(crate::diag::null_views::keep_buffer_reason(crate::diag::null_views::last_null_reason()), 0, 0, _view);
            }
        };
        let view = match record {
            Some(r) if staged_here => match stage::take(&r, &self.live) {
                Got::Staged(taken) => {
                    #[cfg(feature = "diagnostics")]
                    let why = taken.why();
                    #[cfg(not(feature = "diagnostics"))]
                    let why = 0;
                    #[cfg(feature = "diagnostics")]
                    if read {
                        crate::diag::null_views::record_null_entry(crate::diag::null_views::keep_buffer_reason(why), 0, 0, taken.view());
                    }
                    let index = taken.index();
                    let n = stage::numbered(index);
                    count_sight(match (taken.made, taken.found) {
                        (true, _) => Sight::Made,
                        (false, Found::Table) => Sight::Table,
                        (false, Found::Carried) => Sight::Carried,
                        (false, Found::Fallback) => Sight::Fallback,
                    });
                    match n {
                        Some(n) if self.seen.named.test(n) => count_sight(Sight::Repeat),
                        _ => {
                            count_sight(Sight::First);
                            if let Some(n) = n {
                                self.seen.named.set(n);
                            }
                        }
                    }
                    let texture = crate::submission::descriptor::host::is_texture_view(taken.view());
                    let mut ready = n.and_then(|n| self.seen.ready(list, n, kind, texture));
                    if ready.is_none()
                        && let Some(steady) = after(taken.view(), Some(&taken))
                        && let Some(n) = n
                        && why == 0
                    {
                        self.seen.record_readiness(list, n, steady);
                        // Only recording can turn a miss into a hit. Recheck the
                        // access kind here: a read need not satisfy a UAV write.
                        ready = self.seen.ready(list, n, kind, texture);
                    }
                    count(staged_kind);
                    as_constants();
                    return Some(Entry::staged(index, ready, texture));
                }
                Got::Direct(view) | Got::Other(view) => Some(view),
                Got::Refused(view) => {
                    null_read(&view);
                    let index = match kept_as(Own::Refused) {
                        Some(index) => index,
                        None => {
                            let index = self.single(heap_key, host)?;
                            host.make_null_for(index, &view);
                            index
                        }
                    };
                    let steady = after(&view, None);
                    count(single_kind);
                    as_constants();
                    return Some(Entry::single(index, steady, Own::Refused));
                }
                Got::Gone => None,
            },
            _ => {
                let view = crate::submission::descriptor::view(handle);
                if record.is_some() && view.as_ref().is_some_and(|v| !matches!(v, View::Constant(..))) {
                    count(elsewhere_kind);
                }
                view
            }
        };
        let constants = |word: u32| Some(Entry::lasting(word, Own::Place));
        if matches!(view, Some(View::Constant(..)))
            && let Some(word) = kept_as(Own::Place)
        {
            count(constant_kind);
            return constants(word);
        }
        match view {
            Some(View::Constant(address, size)) if address == 0 || size == 0 => {
                let index = self.null_constants(heap_key, host)?;
                count(constant_kind);
                #[cfg(feature = "diagnostics")]
                drawstat::add(drawstat::CONSTANTS_NULL, 1);
                constants(index)
            }
            Some(View::Constant(address, size)) => match table_constants(list, host, &mut self.memo, address, size) {
                Some(Constants::InHeap(units)) => {
                    count(constant_kind);
                    #[cfg(feature = "diagnostics")]
                    {
                        list.heap_constants(address, size, self.pipeline);
                        drawstat::add(drawstat::CONSTANTS_OTHER_KIND, u64::from(kind != ResourceType::Cbv));
                    }
                    constants(kelvaroq_shader::emit::CONSTANTS_IN_HEAP | units)
                }
                Some(placed @ (Constants::At(..) | Constants::Filled(..))) => {
                    if matches!(placed, Constants::Filled(..)) && super::stand_enabled() {
                        self.scratch.fills.push((address as usize, size as usize));
                    }
                    let (Constants::At(buffer, offset) | Constants::Filled(buffer, offset)) = placed
                    else {
                        unreachable!("matched as a place in an engine buffer")
                    };
                    let index = self.single(heap_key, host)?;
                    host.raw_at(index, &buffer, offset, u64::from(size).next_multiple_of(256));
                    host.note_constants(index, unsafe { buffer.GetGPUVirtualAddress() } + offset, address, size);
                    count(constant_kind);
                    count(constant_made_kind);
                    constants(index)
                }
                None => {
                    count(null_kind);
                    Some(Entry::lasting(host.title_null(), Own::None))
                }
            },
            Some(view) => {
                let index = match kept_as(Own::View) {
                    Some(index) => index,
                    None => {
                        let index = self.single(heap_key, host)?;
                        if let Some(resource) = host.make_held(index, &view) {
                            self.held.push(HeldResource(resource));
                        }
                        index
                    }
                };
                null_read(&view);
                let steady = after(&view, None);
                count(single_kind);
                as_constants();
                Some(Entry::single(index, steady, Own::View))
            }
            None => {
                once!("table entry: one its layout names holds no view, it is given the null slot");
                count(null_kind);
                Some(Entry::lasting(host.title_null(), Own::None))
            }
        }
    }

    pub(super) fn named_ready(
        &mut self,
        list: &HostList,
        word: u32,
        kind: ResourceType,
        texture: bool,
    ) -> Option<Lasts> {
        let n = crate::submission::descriptor::stage::numbered(word)?;
        if !self.seen.named.test(n) {
            return None;
        }
        self.seen.ready(list, n, kind, texture)
    }

    pub(super) fn view_entry(
        &mut self,
        list: &HostList,
        host: &crate::submission::descriptor::host::HostHeap,
        heap_key: usize,
        handle: u64,
        kind: ResourceType,
    ) -> Option<u32> {
        let Some(view) = crate::submission::descriptor::view(handle) else {
            return Some(host.title_null());
        };
        let index = self.single(heap_key, host)?;
        if let Some(resource) = host.make_held(index, &view) {
            self.held.push(HeldResource(resource));
        }
        readable(list, kind, &view, None);
        crate::submission::tablefill::add(crate::submission::tablefill::N::ByteViews, 1);
        Some(index)
    }

    pub(super) fn twin_entry(
        &mut self,
        list: &HostList,
        host: &crate::submission::descriptor::host::HostHeap,
        heap_key: usize,
        view: &View,
        twin: &View,
        kind: ResourceType,
    ) -> Option<u32> {
        let index = self.single(heap_key, host)?;
        if let Some(resource) = host.make_held(index, twin) {
            self.held.push(HeldResource(resource));
        }
        readable(list, kind, view, None);
        crate::textures::views::halves::add(crate::textures::views::halves::N::Twins, 1);
        Some(index)
    }

    #[cfg(feature = "diagnostics")]
    fn verify_repeat(&self, list: &HostList, r: &crate::submission::descriptor::Record, refreshed: bool) {
        use crate::submission::descriptor::host::drawstat;
        drawstat::add(drawstat::REPEAT_COMPARED, 1);
        let Some(taken) = crate::submission::descriptor::stage::find(r, &self.live) else {
            return;
        };
        let Some(((shadow, address, len), _, _)) = taken.answer().filter(|_| refreshed) else {
            return;
        };
        if !shadow.refresh_asked(list, address, len) {
            report_repeat_gap("a staged buffer view's refresh or its copy's hold", address, list.refresh_key().1);
        }
        if let Some(object) = shadow.object()
            && object.in_class()
            && self.seen.opened == crate::memory::buffer_objects::opened()
            && object.lock_open()
            && !list.noted_open_use(object)
        {
            report_repeat_gap("a buffer object's use under an open write lock", address, self.seen.opened);
        }
    }

    fn null_constants(&mut self, heap_key: usize, host: &crate::submission::descriptor::host::HostHeap) -> Option<u32> {
        if let Some(&index) = self.list_views.get(&(heap_key, 0)) {
            return Some(index);
        }
        let index = self.single(heap_key, host)?;
        host.null_raw_at(index);
        self.list_views.insert((heap_key, 0), index);
        Some(index)
    }

    pub(super) fn single(&mut self, heap_key: usize, host: &crate::submission::descriptor::host::HostHeap) -> Option<u32> {
        if self.singles.0 != heap_key {
            self.singles = (heap_key, Vec::new());
        }
        if let Some(index) = self.singles.1.pop() {
            return Some(index);
        }
        let (first, n) = match host.dynamic(SINGLE_SLOT_BATCH) {
            Some(first) => (first, SINGLE_SLOT_BATCH),
            None => (host.dynamic(1)?, 1),
        };
        self.dynamic.push(DynamicRun::new(heap_key, host, first, n));
        #[cfg(feature = "diagnostics")]
        crate::submission::descriptor::host::drawstat::add(crate::submission::descriptor::host::drawstat::LIST_SINGLES, u64::from(n));
        self.singles.1.extend((first + 1..first + n).rev());
        Some(first)
    }
}

pub(super) fn bytes_word(list: &HostList, host: &crate::submission::descriptor::host::HostHeap, handle: u64) -> Option<u32> {
    let r = crate::submission::descriptor::staged_record(handle)?;
    bytes_word_of(list, host, &r)
}

fn bytes_word_of(
    list: &HostList,
    host: &crate::submission::descriptor::host::HostHeap,
    r: &Record,
) -> Option<u32> {
    let (at, len) = crate::submission::descriptor::stage::carried_bytes(r)?;
    let units = host.heap_view(at, len)?;
    let copy = crate::memory::fed_heap::copy_holding(at, u64::from(len))?;
    copy.refresh(list, at, u64::from(len), Ask::sized(Who::TableSrv, u64::from(len)));
    Some(kelvaroq_shader::emit::BYTES_IN_HEAP | units)
}
