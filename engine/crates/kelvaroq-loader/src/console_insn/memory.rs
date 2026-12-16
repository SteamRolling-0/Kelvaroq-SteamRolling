// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOCACHE, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualQuery,
};

pub(super) static QUERIES: AtomicU64 = AtomicU64::new(0);

pub(super) const PAGE: u64 = 0x1000;
const USES: u32 = 4096;
const PLACES: usize = 4;

#[derive(Clone, Copy)]
struct Region {
    start: usize,
    end: usize,
    uses: u32,
}

#[derive(Clone, Copy)]
struct NextPage {
    rip: u64,
    readable: bool,
    uses: u32,
}

#[derive(Clone, Copy)]
struct Answers {
    regions: [Region; PLACES],
    region_turn: usize,
    pages: [NextPage; PLACES],
    page_turn: usize,
}

fn take_turn(turn: &mut usize) -> usize {
    let place = *turn;
    *turn = (place + 1) % PLACES;
    place
}

impl Answers {
    const NONE: Self = Self {
        regions: [Region {
            start: 0,
            end: 0,
            uses: 0,
        }; PLACES],
        region_turn: 0,
        pages: [NextPage {
            rip: 0,
            readable: false,
            uses: 0,
        }; PLACES],
        page_turn: 0,
    };

    fn region_end(&mut self, address: usize) -> Option<usize> {
        let region = self
            .regions
            .iter_mut()
            .find(|r| r.uses > 0 && (r.start..r.end).contains(&address))?;
        region.uses -= 1;
        Some(region.end)
    }

    fn keep_region(&mut self, start: usize, end: usize) {
        let turn = take_turn(&mut self.region_turn);
        let place = self
            .regions
            .iter()
            .position(|r| r.uses == 0)
            .unwrap_or(turn);
        self.regions[place] = Region {
            start,
            end,
            uses: USES,
        };
    }

    fn next_page(&mut self, rip: u64) -> Option<bool> {
        let answer = self.pages.iter_mut().find(|a| a.uses > 0 && a.rip == rip)?;
        answer.uses -= 1;
        Some(answer.readable)
    }

    fn keep_next_page(&mut self, rip: u64, readable: bool) {
        let place = match self.pages.iter().position(|a| a.rip == rip) {
            Some(own) => own,
            None => take_turn(&mut self.page_turn),
        };
        self.pages[place] = NextPage {
            rip,
            readable,
            uses: USES,
        };
    }
}

thread_local! {
    static ANSWERS: Cell<Answers> = const { Cell::new(Answers::NONE) };
}

fn with_answers<R>(f: impl FnOnce(&mut Answers) -> R) -> Option<R> {
    ANSWERS
        .try_with(|cell| {
            let mut answers = cell.get();
            let result = f(&mut answers);
            cell.set(answers);
            result
        })
        .ok()
}

fn query(address: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    QUERIES.fetch_add(1, Ordering::Relaxed);
    let mut region: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    let written = unsafe { VirtualQuery(address as *const _, &mut region, size) };
    (written != 0).then_some(region)
}

pub(super) fn writable_end(address: usize) -> Option<usize> {
    if let Some(end) = with_answers(|a| a.region_end(address)).flatten() {
        return Some(end);
    }
    let region = query(address)?;
    let protection = region.Protect & !(PAGE_NOCACHE | PAGE_WRITECOMBINE);
    let writable =
        region.State == MEM_COMMIT && matches!(protection, PAGE_READWRITE | PAGE_EXECUTE_READWRITE);
    if !writable {
        return None;
    }
    let start = region.BaseAddress as usize;
    let end = start + region.RegionSize;
    with_answers(|a| a.keep_region(start, end));
    Some(end)
}

pub(super) fn next_page_readable(rip: u64) -> bool {
    if let Some(readable) = with_answers(|a| a.next_page(rip)).flatten() {
        return readable;
    }
    let next = (rip & !(PAGE - 1)).wrapping_add(PAGE);
    let readable = query(next as usize).is_some_and(|r| {
        let reads = matches!(
            r.Protect & 0xFF,
            PAGE_READONLY
                | PAGE_READWRITE
                | PAGE_WRITECOPY
                | PAGE_EXECUTE_READ
                | PAGE_EXECUTE_READWRITE
                | PAGE_EXECUTE_WRITECOPY
        );
        r.State == MEM_COMMIT && r.Protect & PAGE_GUARD == 0 && reads
    });
    with_answers(|a| a.keep_next_page(rip, readable));
    readable
}
