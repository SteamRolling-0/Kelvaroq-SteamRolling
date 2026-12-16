// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;

use super::memo::{Asker, Memo};

fn piece_constants(list: &HostList, address: u64, size: u32) -> Option<Constants> {
    let Some(from) = crate::memory::streamed::card_pieces::readable_unwritten(address, u64::from(size), crate::memory::streamed::card_pieces::Reader::Constants) else {
        crate::host::CARD_CONSTANTS.add(10, 1);
        return None;
    };
    let Some((buffer, offset, _, to)) = list.scratch_view(u64::from(size)) else {
        crate::host::CARD_CONSTANTS.add(11, 1);
        return None;
    };
    let into = unsafe { std::slice::from_raw_parts_mut(to, size as usize) };
    if !crate::host::read_title(from as *const u8, into) {
        return None;
    }
    Some(Constants::At(buffer.to_owned(), offset))
}

pub(super) enum Constants {
    InHeap(u32),
    At(ID3D12Resource, u64),
    Filled(ID3D12Resource, u64),
}

pub(super) fn table_constants(
    list: &HostList,
    host: &crate::submission::descriptor::host::HostHeap,
    memo: &mut Memo,
    address: u64,
    size: u32,
) -> Option<Constants> {
    #[cfg(feature = "diagnostics")]
    use crate::submission::descriptor::host::drawstat;
    if crate::memory::fed_heap::holds(address, u64::from(size))
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && shadow.fed()
    {
        if let Some(units) = host.heap_view(address, size) {
            shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
            crate::host::CONSTANTS_IN_PLACE.add(0, 1);
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::CONSTANTS_OFF_256, u64::from(!address.is_multiple_of(256)));
            return Some(Constants::InHeap(units));
        }
        if shadow.room(address) >= u64::from(size).next_multiple_of(256)
            && let Some(offset) = shadow.offset_in(address).filter(|at| at.is_multiple_of(256))
        {
            shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
            return Some(Constants::At(shadow.buffer.clone(), offset));
        }
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::CONSTANTS_NOT_VIEWED, 1);
    }
    let on_card = |shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, which: usize| {
        shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
        let gpu = shadow.gpu(address);
        let reason = if !gpu.is_multiple_of(256) {
            if address.is_multiple_of(256) {
                crate::host::CARD_CONSTANTS.add(7, 1);
            }
            if shadow.pieces_buffer() {
                crate::host::CARD_CONSTANTS.add(8, 1);
                if let Some(at) = piece_constants(list, address, size) {
                    crate::host::CARD_CONSTANTS.add(9, 1);
                    return Some(at);
                }
            }
            crate::host::CARD_CONSTANTS.add(which + 1, 1);
            "not on 256 bytes of the host buffer"
        } else if shadow.room(address) < u64::from(size).next_multiple_of(256) {
            crate::host::CARD_CONSTANTS.add(which + 2, 1);
            "no room for the view in the host buffer"
        } else if let Some(offset) = shadow.offset_in(address).filter(|at| at.is_multiple_of(256)) {
            crate::host::CARD_CONSTANTS.add(which, 1);
            crate::memory::census_paths::bound(shadow, address, u64::from(size));
            return Some(Constants::At(shadow.buffer.clone(), offset));
        } else {
            "not on 256 bytes of the host buffer's own bytes"
        };
        name_copied_region(shadow, address, size, reason);
        list.card_constants_at(shadow, address, u64::from(size)).map(|(buffer, at)| Constants::At(buffer, at))
    };
    if crate::host::late()
        && crate::host::flights_write(address as usize, address as usize + size as usize)
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && !shadow.writes_stay()
        && crate::host::flights_write_only(&shadow, address as usize, address as usize + size as usize)
        && let Some(at) = on_card(&shadow, 0)
    {
        return Some(at);
    }
    if (crate::memory::regions::owned(address as usize, size as usize) || crate::memory::streamed::card_pieces::holds(address, u64::from(size)))
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && shadow.owned()
        && let Some(at) = on_card(&shadow, 3)
    {
        return Some(at);
    }
    if crate::memory::regions::touches_owned(address as usize, size as usize) {
        crate::memory::regions::refused(crate::memory::regions::Refused::Constants, address as usize, size as usize);
    }
    let (buffer, offset, _, to) = list.scratch_view(u64::from(size))?;
    list.defer_fill(to, address as *const u8, size as usize, crate::host::StepFrom::FillTable);
    #[cfg(feature = "diagnostics")]
    drawstat::add(drawstat::CONSTANTS_FILLED, 1);
    Some(Constants::Filled(buffer.to_owned(), offset))
}

struct RegionNames {
    named: std::sync::Mutex<Vec<u64>>,
    full: std::sync::atomic::AtomicBool,
}

const REGIONS_NAMED: usize = 32;

struct SeenRegions([std::cell::Cell<u64>; 32]);

impl SeenRegions {
    const fn none() -> SeenRegions {
        SeenRegions([const { std::cell::Cell::new(u64::MAX) }; 32])
    }

    fn slot(&self, region: u64) -> &std::cell::Cell<u64> {
        &self.0[(region.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 59) as usize]
    }
}

impl RegionNames {
    const fn new() -> RegionNames {
        RegionNames {
            named: std::sync::Mutex::new(Vec::new()),
            full: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn first_locked(&self, region: u64) -> bool {
        let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        if named.len() < REGIONS_NAMED && !named.contains(&region) {
            named.push(region);
            if named.len() == REGIONS_NAMED {
                self.full.store(true, Ordering::Relaxed);
            }
            return true;
        }
        false
    }

    fn known_no(&self, region: u64, seen: &SeenRegions) -> bool {
        self.full.load(Ordering::Relaxed) || seen.slot(region).get() == region
    }

    fn first_noting(&self, region: u64, seen: &SeenRegions) -> bool {
        let first = self.first_locked(region);
        seen.slot(region).set(region);
        first
    }

    #[cfg(test)]
    fn first(&self, region: u64, seen: &SeenRegions) -> bool {
        !self.known_no(region, seen) && self.first_noting(region, seen)
    }
}

fn name_copied_region(
    shadow: &crate::memory::shadow::Shadow,
    address: u64,
    size: u32,
    reason: &str,
) {
    use crate::submission::record_lean::{self, Count, Piece};
    static COPIED_REGIONS: RegionNames = RegionNames::new();
    thread_local! {
        static SEEN: SeenRegions = const { SeenRegions::none() };
    }
    let region = address >> 16;
    let first = if record_lean::on(Piece::Constants) {
        SEEN.with(|seen| {
            if COPIED_REGIONS.known_no(region, seen) {
                record_lean::count(Count::ConstantsFree, 1);
                return false;
            }
            COPIED_REGIONS.first_noting(region, seen)
        })
    } else {
        COPIED_REGIONS.first_locked(region)
    };
    if first {
        let (start, len) = shadow.span();
        tracing::debug!(
            "constant view: copied on the card ({reason}): title {address:#x}, {size} bytes, {:#x} bytes into \
             the copy of {start:#x}+{len:#x}",
            address - start,
        );
    }
}
