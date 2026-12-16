// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write;
use std::ops::Range;
use std::sync::{OnceLock, atomic::Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_AUTO_BREADCRUMB_OP as Op, D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT as EXECUTE,
    D3D12_AUTO_BREADCRUMB_OP_SETMARKER as MARKER, ID3D12Resource,
};

use super::HostList;
use crate::submission::indirect::{PART_STRIDE, check_record_layout, stride_floor};

const MAX_INPUTS: usize = 256;
const MAX_HOSTS: usize = 4096;
const MAX_STOPS: usize = 8;
const MAX_HISTORY: usize = 65_536;

fn requested(setting: Option<&str>, dred: impl FnOnce() -> bool) -> bool {
    setting == Some("1") && dred()
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        requested(
            std::env::var("KELVAROQ_ARC_INDIRECT_DIAG").ok().as_deref(),
            super::dred_on,
        )
    })
}

#[derive(Clone, Copy)]
pub(super) struct Inputs {
    ordinal: usize,
    layout: (u32, u32, u32),
    arguments: (u64, u64),
    counter: Option<(u64, u64)>,
    split: u32,
    list: u32,
    phase: u32,
}

impl HostList {
    pub(crate) fn note_indirect(
        &self,
        layout: (u32, u32, u32),
        arguments: (&ID3D12Resource, u64),
        counter: Option<(&ID3D12Resource, u64)>,
        split: u32,
    ) {
        let Some(ordinal) = self
            .notes
            .try_lock()
            .ok()
            .and_then(|n| n.len().checked_sub(1))
        else {
            return;
        };
        let Ok(mut deferred) = self.deferred.try_lock() else {
            return;
        };
        let address = |(buffer, offset): (&ID3D12Resource, u64)| {
            (unsafe { buffer.GetGPUVirtualAddress() }, offset)
        };
        capture(&mut deferred.indirect_inputs, || Inputs {
            ordinal,
            layout,
            arguments: address(arguments),
            counter: counter.map(address),
            split,
            list: self.markers.list.load(Ordering::Relaxed),
            phase: self.markers.phase.load(Ordering::Relaxed),
        });
    }

    fn indirect_at(&self, marker: Marker) -> Option<Inputs> {
        let notes = self.notes.try_lock().ok()?.len();
        let deferred = self.deferred.try_lock().ok()?;
        marker.lookup(notes, &deferred.indirect_inputs)
    }
}

fn capture(inputs: &mut Vec<Inputs>, read: impl FnOnce() -> Inputs) {
    if inputs.len() < MAX_INPUTS {
        inputs.push(read());
    }
}

#[derive(Clone, Copy)]
struct Marker {
    ordinal: usize,
    total: usize,
    part: usize,
    executions: usize,
}

impl Marker {
    fn at(history: &[Op], done: usize) -> Option<Self> {
        if history.len() > MAX_HISTORY {
            return None;
        }
        let part = history[..done]
            .iter()
            .rev()
            .take_while(|&&op| op == EXECUTE)
            .count();
        let first = done.checked_sub(part)?;
        let at = first.checked_sub(1)?;
        if history[at] != MARKER {
            return None;
        }
        let count = |ops: &[Op]| ops.iter().filter(|&&op| op == MARKER).count();
        let ordinal = count(&history[..at]);
        let executions = history[first..]
            .iter()
            .take_while(|&&op| op == EXECUTE)
            .count();
        Some(Self {
            ordinal,
            total: count(history),
            part,
            executions,
        })
    }

    fn lookup(self, notes: usize, inputs: &[Inputs]) -> Option<Inputs> {
        if self.total != notes {
            return None;
        }
        let mut matches = inputs.iter().filter(|i| i.ordinal == self.ordinal);
        let input = *matches.next()?;
        let expected = if input.split > 0 {
            input.split as usize
        } else {
            1
        };
        (matches.next().is_none() && self.executions == expected).then_some(input)
    }
}

fn span((base, offset): (u64, u64), bytes: u64) -> Option<Range<u64>> {
    if base == 0 || !base.is_multiple_of(4) {
        return None;
    }
    let start = base.checked_add(offset)?;
    Some(start..start.checked_add(bytes)?)
}

impl Inputs {
    fn describe(self, part: usize, fault: Option<u64>) -> Option<String> {
        let (kind, stride, max) = self.layout;
        let (stride, max) = if self.split > 0 {
            if kind != 2 || max != 1 || self.counter.is_some() || part >= self.split as usize {
                return None;
            }
            (PART_STRIDE as u32, 1)
        } else {
            (stride, max)
        };
        let (base, offset) = self.arguments;
        let at = offset.checked_add((part as u64).checked_mul(PART_STRIDE)?)?;
        let bytes = check_record_layout((kind, stride, max), at, self.counter.map(|c| c.1))?;
        let args = span((base, at), bytes)?;
        let count = match self.counter {
            Some(c) => Some(span(c, 4)?),
            None => None,
        };
        let payload = u64::from(stride_floor(kind)?);
        let overlap = match fault {
            None => "unknown",
            Some(va) => {
                let argument =
                    args.contains(&va) && (va - args.start) % u64::from(stride) < payload;
                let counter = count.as_ref().is_some_and(|c| c.contains(&va));
                match (argument, counter) {
                    (true, false) => "arguments",
                    (false, true) => "counter",
                    (false, false) => "none",
                    (true, true) => "unknown",
                }
            }
        };
        let mut text = format!(
            "marker={} kind={kind} stride={stride} max={max} payload={payload} arguments=[{:#x},{:#x})",
            self.ordinal, args.start, args.end
        );
        if self.split > 0 {
            let _ = write!(text, " scratch part={}/{}", part + 1, self.split);
        }
        match count {
            Some(c) => {
                let _ = write!(text, " counter=[{:#x},{:#x})", c.start, c.end);
            }
            None => text.push_str(" counter=absent"),
        }
        if self.list != 0 {
            let _ = write!(text, " list-pass={}", self.list);
        }
        if self.phase != 0 {
            let _ = write!(text, " phase-pass={}", self.phase);
        }
        let _ = write!(text, " overlap={overlap}");
        Some(text)
    }
}

struct Stop {
    host: Option<usize>,
    done: usize,
    count: usize,
    marker: Option<Marker>,
}

pub(super) struct Report {
    occurrences: Vec<u8>,
    stops: Vec<Stop>,
    omitted: usize,
}

impl Report {
    pub(super) fn new(hosts: usize) -> Self {
        Self {
            occurrences: vec![0; hosts.min(MAX_HOSTS)],
            stops: Vec::new(),
            omitted: 0,
        }
    }

    pub(super) fn record(&mut self, host: Option<usize>, done: usize, history: &[Op]) {
        if let Some(n) = host.and_then(|i| self.occurrences.get_mut(i)) {
            *n = n.saturating_add(1);
        }
        if done == 0 || history.get(done) != Some(&EXECUTE) {
            return;
        }
        if self.stops.len() == MAX_STOPS {
            self.omitted += 1;
            return;
        }
        self.stops.push(Stop {
            host,
            done,
            count: history.len(),
            marker: Marker::at(history, done),
        });
    }

    pub(super) fn append(self, runs: &[&HostList], fault: Option<u64>, sections: &mut Vec<String>) {
        self.append_with(
            runs.iter().map(|run| run.list.breadcrumb_id()),
            |i, marker| runs[i].indirect_at(marker),
            fault,
            sections,
        );
    }

    fn append_with(
        self,
        ids: impl Iterator<Item = usize> + Clone,
        lookup: impl Fn(usize, Marker) -> Option<Inputs>,
        fault: Option<u64>,
        sections: &mut Vec<String>,
    ) {
        for stop in self.stops {
            let mut line = format!(
                "ExecuteIndirect first unfinished command={}/{}",
                stop.done, stop.count
            );
            let host = stop.host.filter(|&i| {
                self.occurrences.get(i) == Some(&1)
                    && ids
                        .clone()
                        .nth(i)
                        .is_some_and(|id| ids.clone().filter(|&v| v == id).count() == 1)
            });
            if let Some(i) = host {
                let _ = write!(line, " host={i}");
            } else {
                line.push_str(" host=unknown");
            }
            if let Some(va) = fault {
                let _ = write!(line, " fault={va:#x}");
            } else {
                line.push_str(" fault=unreported");
            }
            if let Some((i, marker)) = host.zip(stop.marker)
                && let Some(input) = lookup(i, marker)
                && let Some(detail) = input.describe(marker.part, fault)
            {
                let _ = write!(line, " {detail}");
            } else {
                line.push_str(" arguments=unknown counter=unknown overlap=unknown");
            }
            sections.push(line);
        }
        if self.omitted != 0 {
            sections.push(format!(
                "ExecuteIndirect partial lists omitted={}",
                self.omitted
            ));
        }
    }
}
