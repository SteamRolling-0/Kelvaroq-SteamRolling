// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{Mutex, OnceLock, atomic::Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_AUTO_BREADCRUMB_OP as Op, D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH as MESH,
    D3D12_AUTO_BREADCRUMB_OP_SETMARKER as MARKER,
};

use super::{HostList, flights::Flight, lists::MarkerNotes};
use crate::diag::gpu_markers::ListMarkers;
use crate::submission::queue::host_queues;

fn requested(setting: Option<&str>, dred: impl FnOnce() -> bool) -> bool {
    setting == Some("1") && dred()
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        requested(
            std::env::var("KELVAROQ_ARC_TRAIL_DIAG").ok().as_deref(),
            super::dred_on,
        )
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) slot: u8,
    pub(crate) index: u32,
    pub(crate) address: u64,
    pub(crate) start: u64,
    pub(crate) bytes: u64,
}

impl Source {
    fn contains(&self, va: u64) -> bool {
        va.checked_sub(self.start)
            .is_some_and(|offset| offset < self.bytes)
    }
}

pub(crate) struct Mesh {
    programs: String,
    groups: u32,
    list: u32,
    phase: u32,
    sources: Vec<Source>,
    unavailable: usize,
}

impl Mesh {
    pub(crate) fn new(programs: &str, groups: u32, markers: &ListMarkers) -> Self {
        Self {
            programs: programs.to_owned(),
            groups,
            list: markers.list.load(Ordering::Relaxed),
            phase: markers.phase.load(Ordering::Relaxed),
            sources: Vec::new(),
            unavailable: 0,
        }
    }

    pub(crate) fn add(&mut self, source: Option<Source>) {
        match source {
            Some(s) if !self.sources.contains(&s) => self.sources.push(s),
            Some(_) => {}
            None => self.unavailable += 1,
        }
    }

    fn describe(&self, text: &mut String, fault: Option<u64>) {
        let _ = write!(text, " {} groups={}x1x1", self.programs, self.groups);
        if self.list != 0 {
            let _ = write!(text, " list-pass={}", self.list);
        }
        if self.phase != 0 {
            let _ = write!(text, " phase-pass={}", self.phase);
        }
        let _ = write!(
            text,
            " root SRVs={} unavailable={}",
            self.sources.len(),
            self.unavailable
        );
        if let Some(va) = fault {
            let _ = write!(text, " fault={va:#x}");
            let mut hits = self.sources.iter().filter(|s| s.contains(va));
            match (hits.next(), hits.next()) {
                (Some(s), None) => {
                    let _ = write!(text, " overlap=root{}+{:#x}", s.slot, va - s.start);
                }
                (None, _) if !self.sources.is_empty() => text.push_str(" overlap=none-recorded"),
                _ => text.push_str(" overlap=unknown"),
            }
        } else {
            text.push_str(" fault=unreported overlap=unknown");
        }
        for s in &self.sources {
            let _ = write!(
                text,
                "; root{} index={} guest={:#x} host={:#x}+{:#x}",
                s.slot, s.index, s.address, s.start, s.bytes
            );
        }
    }
}

pub(super) enum Scope<'a> {
    Flights(&'a [&'a Flight]),
    Direct(u64),
}

fn location<'a>(
    mut host: usize,
    flights: impl Iterator<Item = (u64, usize, u64, &'a [usize])>,
) -> Option<String> {
    for (number, queue, fence, order) in flights {
        if let Some(local) = order.get(host) {
            let queue = host_queues::name(queue);
            return Some(format!(
                "submission={number} queue={queue} fence={fence} list={local}"
            ));
        }
        host -= order.len();
    }
    None
}

impl Scope<'_> {
    fn location(&self, host: usize) -> Option<String> {
        match self {
            Self::Direct(number) => Some(format!("submission={number} queue=graphics list={host}")),
            Self::Flights(flights) => location(
                host,
                flights
                    .iter()
                    .map(|f| (f.number, f.queue, f.fence, f.order.as_slice())),
            ),
        }
    }
}

struct Stop {
    id: Option<usize>,
    done: usize,
    count: usize,
    marker: Option<(usize, usize)>,
    fault: Option<u64>,
}

fn marker_at(history: &[Op], command: usize) -> Option<(usize, usize)> {
    let at = command.checked_sub(1)?;
    if history.get(at) != Some(&MARKER) {
        return None;
    }
    let count = |ops: &[Op]| ops.iter().filter(|&&op| op == MARKER).count();
    Some((count(&history[..at]), count(history)))
}

impl Stop {
    fn describe(&self, text: &mut String, notes: Option<&MarkerNotes>) {
        if let Some(notes) = notes
            && let Some((ordinal, total)) = self.marker
            && notes.len() == total
            && let Some(mesh) = notes.mesh(ordinal)
        {
            let _ = write!(text, " marker={ordinal}");
            mesh.describe(text, self.fault);
        } else {
            text.push_str(" marker=unknown programs=unknown overlap=unknown");
        }
    }
}

#[derive(Default)]
pub(super) struct Report {
    occurrences: HashMap<usize, usize>,
    stops: Vec<Stop>,
}

impl Report {
    pub(super) fn record(
        &mut self,
        id: Option<usize>,
        done: usize,
        history: &[Op],
        fault: Option<u64>,
    ) {
        if let Some(id) = id {
            *self.occurrences.entry(id).or_default() += 1;
        }
        if done == 0 || history.get(done) != Some(&MESH) {
            return;
        }
        self.stops.push(Stop {
            id,
            done,
            count: history.len(),
            marker: marker_at(history, done),
            fault,
        });
    }

    pub(super) fn append(self, runs: &[&HostList], scope: Scope<'_>, sections: &mut Vec<String>) {
        self.append_with(
            runs.iter().map(|r| (r.list.breadcrumb_id(), &r.notes)),
            |i| scope.location(i),
            sections,
        );
    }

    fn append_with<'a>(
        self,
        runs: impl Iterator<Item = (usize, &'a Mutex<MarkerNotes>)> + Clone,
        location: impl Fn(usize) -> Option<String>,
        sections: &mut Vec<String>,
    ) {
        for stop in &self.stops {
            let mut line = format!(
                "DispatchMesh first unfinished command={}/{} op={}",
                stop.done, stop.count, MESH.0
            );
            let mut matches = runs
                .clone()
                .enumerate()
                .filter(|(_, (key, _))| Some(*key) == stop.id);
            if let Some(id) = stop.id
                && self.occurrences.get(&id) == Some(&1)
                && let Some((i, (_, notes))) = matches.next()
                && matches.next().is_none()
                && let Some(location) = location(i)
            {
                let _ = write!(line, " host={i} {location}");
                let notes = notes.try_lock().ok();
                stop.describe(&mut line, notes.as_deref());
            } else {
                line.push_str(" host=unknown submission=unknown");
                stop.describe(&mut line, None);
            }
            sections.push(line);
        }
    }
}
