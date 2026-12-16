// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use super::{Manifest, SLOW_MS, format};
use crate::pipeline::{created, make};

#[derive(Debug, Default)]
pub(crate) struct Known {
    pub(crate) drawn: Vec<String>,
    pub(crate) drawn_set: HashSet<String>,
    pub(crate) recurrent: HashSet<String>,
    pub(crate) dispatch_known: bool,
    pub(crate) quads: HashSet<String>,
    pub(crate) cost: HashMap<String, u32>,
    pub(crate) quad_bases: HashMap<String, String>,
}

impl Known {
    pub(crate) fn of(m: &Manifest, family: Option<usize>) -> Known {
        let mut known = Known::default();
        let mut drawn: Vec<(u32, String)> = Vec::new();
        for mark in &m.marks {
            let Some(listed) = created::listed(&m.body(mark.record as usize)) else { continue };
            let key = listed.key();
            if let Some(rank) = mark.drawn {
                drawn.push((rank, key.clone()));
                if make::retention::enabled() && make::retention::recurrent(mark.seen) {
                    known.recurrent.insert(key.clone());
                }
                known.dispatch_known |= listed.shaders.iter().any(|(stage, _)| *stage == "compute");
            }
            if mark.quad {
                known.quads.insert(key.clone());
            }
            let cost = pick(mark.cost, family);
            if cost > 0 {
                known.cost.insert(key.clone(), cost);
            }
            let quad_cost = pick(mark.quad_cost, family);
            if quad_cost > 0 {
                let variant = make::quad_key(&key);
                known.cost.insert(variant.clone(), quad_cost);
                known.quad_bases.insert(key, variant);
            }
        }
        drawn.sort();
        known.drawn = drawn.into_iter().map(|(_, key)| key).collect();
        known.drawn_set = known.drawn.iter().cloned().collect();
        known
    }

    pub(crate) fn slow(&self) -> impl Iterator<Item = (&String, u32)> {
        self.cost.iter().filter(|&(_, &ms)| ms >= SLOW_MS).map(|(key, &ms)| (key, ms))
    }
}

fn pick(costs: [u32; 3], family: Option<usize>) -> u32 {
    family.map(|f| costs[f]).filter(|&ms| ms > 0).unwrap_or_else(|| costs.iter().copied().max().unwrap_or(0))
}

pub(crate) fn family() -> Option<usize> {
    let id = crate::host::adapter_identity()?;
    let (vendor, rest) = id.split_once('-')?;
    (rest.matches('-').count() == 3).then_some(())?;
    format::family_of_vendor(u32::from_str_radix(vendor, 16).ok()?)
}

pub fn host_family() -> Option<usize> {
    family()
}

static SHIPPED: OnceLock<Manifest> = OnceLock::new();

pub(crate) fn shipped() -> Option<&'static Manifest> {
    SHIPPED.get()
}

pub fn use_in_play(m: Manifest) -> bool {
    SHIPPED.set(m).is_ok()
}

pub(crate) fn in_play() -> Option<&'static Known> {
    static KNOWN: OnceLock<Option<Known>> = OnceLock::new();
    KNOWN
        .get_or_init(|| {
            let m = SHIPPED.get()?;
            let began = Instant::now();
            let family = family();
            let known = Known::of(m, family);
            tracing::info!(
                marks = m.marks.len(),
                drawn = known.drawn.len(),
                quad_mask_bases = known.quads.len(),
                slow = known.slow().count(),
                dispatch_known = known.dispatch_known,
                family = family.map_or("other", |f| format::FAMILIES[f]),
                ms = began.elapsed().as_millis() as u64,
                "pipelines: the manifest's drawn pipelines are made and kept before their first draw beside those of \
                 earlier runs, with their quad mask variants; its slow ones are queued first"
            );
            Some(known)
        })
        .as_ref()
}

#[derive(Default)]
pub(crate) struct Order {
    cost: HashMap<String, u32>,
    drawn: HashMap<String, usize>,
    quads: HashSet<String>,
    slow_first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Class {
    Slow,
    Drawn,
    Costed,
    Rest,
}

impl Order {
    pub(crate) fn new(dir: &Path, manifest: Option<&Known>, quads: &HashSet<String>) -> Order {
        let mut order = Order { quads: quads.clone(), slow_first: make::slow::on(), ..Order::default() };
        let mut rank = 0usize;
        let mut drawn = |key: &str, order: &mut Order| {
            if format::key_bytes(key).is_some() && !order.drawn.contains_key(key) {
                order.drawn.insert(key.to_owned(), rank);
                rank += 1;
            }
        };
        let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
        let others = dir.parent().and_then(|d| d.read_dir().ok());
        let mut others: Vec<_> =
            others.into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.as_path() != dir).collect();
        others.sort();
        for file in [super::DRAWN_FILE, super::DISPATCHED_FILE] {
            for folder in std::iter::once(dir).chain(others.iter().map(|p| p.as_path())) {
                for line in read(&folder.join(file)).lines() {
                    drawn(line.trim(), &mut order);
                }
            }
        }
        if let Some(known) = manifest {
            for key in &known.drawn {
                drawn(key, &mut order);
            }
            for (key, &ms) in &known.cost {
                let e = order.cost.entry(key.clone()).or_default();
                *e = (*e).max(ms);
            }
        }
        for line in read(&dir.join(super::SLOW_FILE)).lines() {
            let mut fields = line.split_ascii_whitespace();
            let (Some(key), Some(_), Some(ms)) = (fields.next(), fields.next(), fields.next()) else { continue };
            if let (Some(_), Ok(ms)) = (format::key_bytes(key), ms.parse::<u32>()) {
                let e = order.cost.entry(key.to_owned()).or_default();
                *e = (*e).max(ms);
            }
        }
        order
    }

    pub(crate) fn cost(&self, key: &str) -> u32 {
        self.cost.get(key).copied().unwrap_or(0)
    }

    pub(crate) fn of(&self, key: &str, base: Option<&str>) -> (Class, u64) {
        let cost = self.cost.get(key).copied().unwrap_or(0);
        let lead = base.unwrap_or(key);
        let rank = self.drawn.get(lead).copied().or_else(|| self.quads.contains(lead).then_some(u32::MAX as usize));
        match rank {
            Some(_) if cost >= SLOW_MS => (Class::Slow, u64::from(u32::MAX - cost)),
            Some(rank) => (Class::Drawn, 2 * rank as u64 + u64::from(base.is_some())),
            None if cost > 0 => (Class::Costed, u64::from(u32::MAX - cost)),
            None => (Class::Rest, 0),
        }
    }

    pub(crate) fn queue(&self, key: &str, base: Option<&str>, estimate: u32) -> (Class, u64) {
        let measured = self.cost(key);
        let cost = if measured > 0 { measured } else { estimate };
        if self.slow_first && cost > 0 {
            return (Class::Slow, u64::from(u32::MAX - cost));
        }
        self.of(key, base)
    }
}
