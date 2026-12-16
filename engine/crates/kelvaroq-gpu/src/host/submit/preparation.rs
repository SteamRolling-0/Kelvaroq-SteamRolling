// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::host::{Host, HostList, sends::Holding};
use crate::submission::draw::{GateAt, HeapPassWait};
use crate::submission::queue::host_queues::GRAPHICS;

pub(super) struct Preparation {
    heap: HeapPassWait,
    recovery: bool,
}

impl Preparation {
    pub(super) fn start(runs: &[&HostList]) -> Self {
        let mut due = 0;
        let mut recovery = false;
        for list in runs {
            due = due.max(list.heap_pass_due_stamp());
            recovery |= list.needs_gather_recovery();
        }
        let mut heap = HeapPassWait::new(due, recovery);
        heap.at(GateAt::Start);
        Self { heap, recovery }
    }

    pub(super) fn threaded(&self, late: bool, own: bool, queue: usize) -> bool {
        !self.recovery
            && late
            && !own
            && (queue == GRAPHICS
                || (crate::host::ahead::enabled() && !crate::host::compute_queue::enabled()))
    }

    pub(super) fn before_uploads(&mut self) -> bool {
        self.heap.at(GateAt::Uploads)
    }

    pub(super) fn hold_prologue<'a>(&self, host: &'a Host, queue: usize) -> Option<Holding<'a>> {
        (!self.recovery).then(|| host.hold_prologue(queue))
    }
}
