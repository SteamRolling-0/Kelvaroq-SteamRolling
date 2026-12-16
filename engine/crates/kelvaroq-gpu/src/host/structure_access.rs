// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock};

use super::behind_flights::touches;

pub(crate) type Underlying = Arc<[(usize, usize)]>;

pub(crate) fn ordered() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_RT_QUEUE_ORDER").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "host ray tracing: a build, update or copy on one host queue waits for the other queue's batches that read or \
             write the same structure bytes, and a trace waits for the batches that write them (KELVAROQ_RT_QUEUE_ORDER=0: \
             left to the title's fences)"
        );
        on
    })
}

pub(crate) fn underlying(bytes: impl IntoIterator<Item = (u64, u64)>) -> Underlying {
    crate::memory::shadow::joined(
        bytes
            .into_iter()
            .filter(|&(_, len)| len > 0)
            .map(span)
            .collect(),
    )
    .into()
}

fn span((at, len): (u64, u64)) -> (usize, usize) {
    (at as usize, at.saturating_add(len) as usize)
}

#[derive(Default)]
pub(crate) struct StructureAccess {
    reads: Vec<(usize, usize)>,
    writes: Vec<(usize, usize)>,
    under: Vec<Underlying>,
}

impl StructureAccess {
    pub(super) fn counts(&self) -> [usize; 3] {
        [self.reads.len(), self.writes.len(), self.under.len()]
    }

    pub(crate) fn read(&mut self, at: u64, len: u64) {
        let r = span((at, len));
        if len > 0 && !self.reads.contains(&r) {
            self.reads.push(r);
        }
    }

    pub(crate) fn write(&mut self, at: u64, len: u64) {
        if len > 0 {
            self.writes.push(span((at, len)));
        }
    }

    pub(crate) fn reach(&mut self, under: &Underlying) {
        if !under.is_empty() && !self.under.iter().any(|u| Arc::ptr_eq(u, under)) {
            self.under.push(under.clone());
        }
    }

    pub(crate) fn clear(&mut self) {
        self.reads.clear();
        self.writes.clear();
        self.under.clear();
    }
}

#[derive(Default)]
pub(crate) struct StructureBytes {
    reads: Vec<(usize, usize)>,
    writes: Vec<(usize, usize)>,
    under: Vec<Underlying>,
}

impl StructureBytes {
    pub(crate) fn of<A: std::ops::Deref<Target = StructureAccess>>(
        lists: impl IntoIterator<Item = A>,
    ) -> StructureBytes {
        let mut bytes = StructureBytes::default();
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        for list in lists {
            reads.extend_from_slice(&list.reads);
            writes.extend_from_slice(&list.writes);
            for under in &list.under {
                if !bytes.under.iter().any(|u| Arc::ptr_eq(u, under)) {
                    bytes.under.push(under.clone());
                }
            }
        }
        bytes.reads = crate::memory::shadow::joined(reads);
        bytes.writes = crate::memory::shadow::joined(writes);
        bytes
    }

    pub(crate) fn meet(&self, other: &StructureBytes) -> bool {
        self.writes_into(other) || other.writes_into(self)
    }

    fn writes_into(&self, other: &StructureBytes) -> bool {
        self.writes.iter().any(|&(from, to)| {
            touches(&other.reads, from, to)
                || touches(&other.writes, from, to)
                || other.under.iter().any(|u| touches(u, from, to))
        })
    }
}
