// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod pages;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{Ordering, fence};
use std::sync::{Arc, LazyLock};

use super::{Cause, Entry, KEPT, Shadow};
use pages::{Edit, Pages, Sample};

fn selected(setting: Option<&str>) -> bool {
    setting == Some("1")
}

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| selected(std::env::var("KELVAROQ_COPIES_ANSWERS").ok().as_deref()));
    *ON
}

static PAGES: Pages = Pages::new();

pub(super) fn changing<C>(
    map: &BTreeMap<(u64, usize), Entry<C>>,
    key: (u64, usize),
    end: u64,
    cause: Cause,
) -> Option<Edit<'static>> {
    enabled().then(|| PAGES.edit(map, key, end, cause))
}

pub(super) fn remove<C>(
    map: &mut BTreeMap<(u64, usize), Entry<C>>,
    key: (u64, usize),
) -> Option<Entry<C>> {
    let _edit = changing(map, key, key.0, Cause::Remove);
    map.remove(&key)
}

pub(super) fn uploading(map: &super::Buffers, start: u64) -> Option<Edit<'static>> {
    if !enabled() {
        return None;
    }
    let (key, entry) = map
        .range((start, 0)..=(start, usize::MAX))
        .find(|(_, e)| e.taken)?;
    Some(PAGES.edit(map, *key, entry.end, Cause::Store))
}

struct Answer<'a, T> {
    from: u64,
    until: u64,
    end: u64,
    copy: Rc<Arc<T>>,
    sample: Sample<'a>,
}

struct Cache<'a, T> {
    slots: Vec<Answer<'a, T>>,
    next: usize,
}

impl<'a, T> Cache<'a, T> {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            next: 0,
        }
    }

    fn keep(
        &mut self,
        pages: &'a Pages,
        address: u64,
        (start, from, until, end): (u64, u64, u64, u64),
        copy: &Arc<T>,
    ) {
        let page = address & !0xffff;
        let from = from.max(page);
        let until = until.min(end).min(page.saturating_add(1 << 16));
        if from >= until {
            return;
        }
        let Some(sample) = pages.sample(start, address) else {
            return;
        };
        let answer = Answer {
            from,
            until,
            end,
            copy: Rc::new(copy.clone()),
            sample,
        };
        if self.slots.len() < KEPT {
            self.slots.push(answer);
        } else {
            self.slots[self.next] = answer;
            self.next = (self.next + 1) % KEPT;
        }
    }

    fn get(&self, address: u64, end: u64, usable: impl Fn(&T) -> bool) -> Option<Rc<Arc<T>>> {
        for slot in &self.slots {
            if slot.from <= address && address < slot.until && end <= slot.end {
                let copy = slot.copy.clone();
                if !usable(&copy) {
                    continue;
                }
                fence(Ordering::AcqRel);
                if slot.sample.valid() {
                    return Some(copy);
                }
            }
        }
        None
    }
}

thread_local! {
    static CACHE: RefCell<Cache<'static, Shadow>> = const { RefCell::new(Cache::new()) };
}

fn usable(shadow: &Shadow) -> bool {
    shadow.uploaded.as_ref().is_none_or(|o| o.in_class())
}

pub(super) fn cached(address: u64, end: u64) -> Option<Rc<Arc<Shadow>>> {
    CACHE.with_borrow(|cache| cache.get(address, end, usable))
}

pub(super) fn discard_stale() {
    CACHE.with_borrow_mut(|cache| {
        cache.slots.retain(|a| a.sample.valid() && usable(&a.copy));
    });
}

pub(super) fn remember(
    address: u64,
    start: u64,
    from: u64,
    until: u64,
    entry: &Entry,
    shadow: &Arc<Shadow>,
) {
    let eligible = match (&entry.object, &shadow.uploaded) {
        (Some(object), Some(owner)) => Arc::ptr_eq(object, owner) && object.in_class(),
        (None, None) => !super::counts_small(shadow),
        _ => false,
    };
    if eligible && !shadow.window && !shadow.pieces {
        CACHE.with_borrow_mut(|cache| {
            cache.keep(&PAGES, address, (start, from, until, entry.end), shadow)
        });
    }
}
