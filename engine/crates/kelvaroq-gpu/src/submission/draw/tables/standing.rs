// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use kelvaroq_shader::ResourceType;

use super::super::State;
use super::super::census::{self, C};
use super::{At, Built, Counts, LASTS_SHIFT, Lasts, OWED, Pending, Reads, entry_kind};
use crate::host::HostList;
use crate::submission::tablefill::{self, Described, N};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ground {
    pub(super) part: u64,
    pub(super) list: u64,
    pub(super) live: u64,
    pub(super) heap: usize,
    pub(super) writes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Settled {
    Built,
    Idle { none_owed: bool },
    Worked(u64),
}

impl Settled {
    pub(super) fn count(self) {
        match self {
            Settled::Built => {}
            Settled::Idle { none_owed } => {
                tablefill::add(N::Found, 1);
                if none_owed {
                    tablefill::add(N::Skipped, 1);
                }
                census::add(C::Stood, 1);
            }
            Settled::Worked(worked) => {
                tablefill::add(N::Worked, 1);
                tablefill::add(N::WorkedEntries, worked);
                census::add(C::StoodWorked, 1);
                census::add(C::Worked, worked);
            }
        }
    }
}

impl Built {
    pub(super) fn stands_on(&self, ground: Ground) -> bool {
        self.made
            && self.part == ground.part
            && self.list == ground.list
            && self.live == ground.live
            && self.heap == ground.heap
            && self.writes == ground.writes
    }

    #[inline]
    pub(super) fn idle(&self, ground: Ground, now: Counts, reads: Reads<'_>) -> Option<Settled> {
        if !self.stands_on(ground) || self.counts != now || !self.found.is_empty() {
            return None;
        }
        if self.owed == 0 {
            return Some(Settled::Idle { none_owed: true });
        }
        if self
            .owing
            .iter()
            .zip(reads.bits)
            .any(|(owing, named)| owing & named != 0)
            || reads.picks.iter().any(|&k| !reads.names(k) && self.owes(k))
        {
            return None;
        }
        Some(Settled::Idle { none_owed: false })
    }

    fn reopen<const DIRECT: bool>(&mut self, emptied: bool, opened: bool) {
        let mut pending =
            Pending::<DIRECT>::begin(&mut self.owing, &mut self.shaped, self.words.len());
        for e in &mut self.entries {
            match Lasts::of(*e) {
                Lasts::Counts if emptied => *e |= OWED,
                Lasts::Opening if opened => *e |= OWED,
                _ => {}
            }
            pending.entry(*e);
        }
        self.owed = pending.finish(&self.entries);
    }

    pub(super) fn settle(
        &mut self,
        now: Counts,
        reads: Reads<'_>,
        stands: bool,
        mut read: impl FnMut(u32, u32, ResourceType) -> Option<Lasts>,
    ) -> Settled {
        if self.counts != now {
            let emptied =
                (self.counts.buffers, self.counts.textures) != (now.buffers, now.textures);
            let opened = self.counts.objects != now.objects;
            if emptied {
                tablefill::add(N::Emptied, 1);
            }
            if opened {
                tablefill::add(N::Opened, 1);
            }
            if super::pending::direct() {
                self.reopen::<true>(emptied, opened);
            } else {
                self.reopen::<false>(emptied, opened);
            }
            self.counts = now;
        }
        if self.owed == 0 {
            self.found.clear();
            return if stands {
                Settled::Idle { none_owed: true }
            } else {
                Settled::Built
            };
        }
        let mut worked = 0;
        let mut work = |built: &mut Built, k: u32| {
            let i = usize::from(built.at[k as usize]) - 1;
            let e = built.entries[i];
            worked += 1;
            if let Some(lasts) = read(k, built.words[k as usize], entry_kind(e)) {
                built.entries[i] = e & !(OWED | 3 << LASTS_SHIFT) | (lasts as u32) << LASTS_SHIFT;
                built.owed -= 1;
                built.owing[k as usize / 64] &= !(1 << (k % 64));
            }
        };
        for at in 0..self.owing.len().min(reads.bits.len()) {
            let mut both =
                self.owing[at] & reads.bits[at] & !self.found.get(at).copied().unwrap_or(0);
            while both != 0 {
                work(self, at as u32 * 64 + both.trailing_zeros());
                both &= both - 1;
            }
        }
        for &k in reads.picks {
            if !reads.names(k)
                && self.owes(k)
                && !self
                    .found
                    .get(k as usize / 64)
                    .is_some_and(|w| w & 1 << (k % 64) != 0)
            {
                work(self, k);
            }
        }
        self.found.clear();
        match (stands, worked) {
            (false, _) => Settled::Built,
            (true, 0) => Settled::Idle { none_owed: false },
            (true, worked) => Settled::Worked(worked),
        }
    }
}

impl State {
    pub(super) fn ground(&self, list: &HostList, heap_key: usize, described: Described) -> Ground {
        let writes = match described {
            Described::Persistent(i) => tablefill::writes(i),
            _ => 0,
        };
        Ground {
            part: self.part,
            list: list.id(),
            live: self.live.serial(),
            heap: heap_key,
            writes,
        }
    }

    pub(super) fn bind_in_place(
        &mut self,
        compute: bool,
        at: At,
        ground: Ground,
        now: Counts,
        reads: Reads<'_>,
    ) -> Option<Settled> {
        let idle = self.built_at(compute, at)?.idle(ground, now, reads)?;
        idle.count();
        tablefill::add(N::Quick, 1);
        self.note_list(compute, at, None, true);
        Some(idle)
    }

    pub(super) fn built_at(&self, compute: bool, at: At) -> Option<&Built> {
        match at {
            At::Slot(slot) => self.table_slots[usize::from(compute)]
                .get(usize::from(slot))
                .map(|s| &*s.built),
            At::Persistent(i) => self.persistent.get(i as usize).map(|p| &*p.built),
        }
    }
}

pub(super) fn quick_path() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = quick_path_from(std::env::var("KELVAROQ_TABLES_FAST_PATH").ok().as_deref());
        tracing::info!(
            "table lists: {} (KELVAROQ_TABLES_FAST_PATH)",
            if on {
                "a bind that finds its table's list standing with nothing owed for its stage reads it in place"
            } else {
                "every bind of a table's list goes through its walk, as before"
            }
        );
        on
    })
}

fn quick_path_from(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}
