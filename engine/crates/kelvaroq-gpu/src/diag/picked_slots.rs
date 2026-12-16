// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_tracy::Tally;

pub(crate) type ListingViewName = (u8, u32);

pub(crate) struct PickWatch {
    pub(crate) hash: String,
    pub(crate) user: u32,
    pub(crate) heap_view: ListingViewName,
    pub(crate) offsets: Vec<u32>,
    pub(crate) constants: Option<(ListingViewName, u32)>,
}

fn parse_view_name(text: &str) -> Option<ListingViewName> {
    let (slot, dword) = text.strip_prefix('s')?.split_once('+')?;
    Some((slot.parse().ok()?, dword.parse().ok()?))
}

fn parse(text: &str) -> Option<PickWatch> {
    let mut parts = text.split(':');
    let hash = parts.next().filter(|h| !h.is_empty())?.to_ascii_lowercase();
    let user = parts.next()?.strip_prefix('u')?.parse().ok()?;
    let heap_view = parse_view_name(parts.next()?)?;
    let offsets = parts.next()?.split(',').map(|o| o.parse().ok()).collect::<Option<Vec<u32>>>()?;
    let constants = match parts.next() {
        Some(c) => {
            let (view, byte) = c.split_once('@')?;
            Some((parse_view_name(view)?, byte.parse().ok()?))
        }
        None => None,
    };
    (!offsets.is_empty() && parts.next().is_none()).then_some(PickWatch { hash, user, heap_view, offsets, constants })
}

pub(crate) fn load_pick_watch() -> Option<&'static PickWatch> {
    static PICK_WATCH: OnceLock<Option<PickWatch>> = OnceLock::new();
    PICK_WATCH
        .get_or_init(|| {
            let text = std::env::var("KELVAROQ_WATCH_PICKS").ok()?;
            let watch = parse(text.trim());
            match &watch {
                Some(w) => tracing::debug!(
                    program = %w.hash,
                    user = w.user,
                    offsets = ?w.offsets,
                    "picks watch (KELVAROQ_WATCH_PICKS): the slots this program's draws pick by index, and what each \
                     holds at the draw's recording, are logged when they change"
                ),
                None => tracing::warn!(
                    text,
                    "KELVAROQ_WATCH_PICKS: is <hash>:u<n>:s<slot>+<dword>:<offset>[,<offset>...][:s<slot>+<dword>@<byte>] \
                     (numbers decimal): not watched"
                ),
            }
            watch
        })
        .as_ref()
}

pub(crate) fn read_guest_value<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_title(at as *const u8, bytes).then_some(v)
}

type PickState = (u32, (u64, usize, u64, u8));

static LAST_PICK_STATES: Tally<(u64, u32), PickState> = Tally::new();
static LAST_LOGGED_FLOATS: Tally<u64, [u32; 4]> = Tally::new();

static PICK_LINES_LOGGED: AtomicU64 = AtomicU64::new(0);
const MOST: u64 = 20_000;

fn claim_log_line() -> bool {
    let n = PICK_LINES_LOGGED.fetch_add(1, Relaxed);
    if n == MOST {
        tracing::debug!("picks watch: {MOST} lines said, no more");
    }
    n < MOST
}

pub(crate) fn store_pick_state(table: u64, offset: u32, slot: u32, key: (u64, usize, u64, u8)) -> bool {
    LAST_PICK_STATES.with(|picks| picks.insert((table, offset), (slot, key)) != Some((slot, key)))
}

pub(crate) fn log_pick_change(program: &str, table: u64, offset: u32, slot: u32, holds: &str) {
    if claim_log_line() {
        tracing::debug!(
            frame = crate::submission::frame::current(),
            presented = crate::submission::queue::presented(),
            program,
            table = format_args!("{table:#x}"),
            offset,
            slot,
            "picks watch: {holds}"
        );
    }
}

pub(crate) fn watch_pick_floats(program: &str, table: u64, values: [f32; 4]) {
    let bits = values.map(f32::to_bits);
    let below = values.iter().any(|v| !(*v >= 1.0));
    let changed = LAST_LOGGED_FLOATS.with(|said| {
        let changed = match (below, said.get(&table)) {
            (true, was) => was != Some(&bits),
            (false, was) => was.is_some(),
        };
        if changed {
            if below {
                said.insert(table, bits);
            } else {
                said.remove(&table);
            }
        }
        changed
    });
    if !changed {
        return;
    }
    if claim_log_line() {
        tracing::debug!(
            frame = crate::submission::frame::current(),
            presented = crate::submission::queue::presented(),
            program,
            table = format_args!("{table:#x}"),
            "picks watch: the draw's four floats are {values:?}{}",
            if below { " (one below 1)" } else { " (all 1 or more again)" }
        );
    }
}
