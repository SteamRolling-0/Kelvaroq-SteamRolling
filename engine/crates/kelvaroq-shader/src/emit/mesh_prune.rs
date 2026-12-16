// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::container::{MESH_OUTPUT_LIMIT, SigElement, mesh_output_bytes};
use crate::dxbc::{Container, FourCC, u32_at};

pub fn mesh_output_prune() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_MESH_OUTPUT_PRUNE").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutputPrune {
    names: BTreeSet<(String, u32)>,
}

impl OutputPrune {
    #[cfg(test)]
    pub(crate) fn of(names: impl IntoIterator<Item = (String, u32)>) -> Self {
        Self { names: names.into_iter().map(|(n, i)| (n.to_ascii_uppercase(), i)).collect() }
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn describe(&self) -> String {
        self.names.iter().map(|(n, i)| format!("{n}{i}")).collect::<Vec<_>>().join(",")
    }

    pub fn key(&self) -> Vec<u8> {
        let mut out = b"pruned outputs".to_vec();
        for (n, i) in &self.names {
            out.extend_from_slice(n.as_bytes());
            out.push(0);
            out.extend_from_slice(&i.to_le_bytes());
        }
        out
    }

    pub(crate) fn drops(&self, e: &SigElement) -> bool {
        e.kind == 0 && self.names.contains(&(e.name.to_ascii_uppercase(), e.index))
    }
}

thread_local! {
    static PRUNE: std::cell::RefCell<Option<Arc<OutputPrune>>> = const { std::cell::RefCell::new(None) };
}

pub fn with_pruned_outputs<T>(prune: Arc<OutputPrune>, compile: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<OutputPrune>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PRUNE.set(self.0.take());
        }
    }
    let _restore = Restore(PRUNE.replace(Some(prune)));
    compile()
}

pub(crate) fn pruned_outputs() -> Option<Arc<OutputPrune>> {
    PRUNE.with_borrow(Clone::clone)
}

pub static MESH_OUTPUT_PRUNE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

fn new_ids(prune: &OutputPrune, list: &[SigElement]) -> Vec<Option<u32>> {
    let mut next = 0;
    list.iter()
        .map(|e| {
            (!prune.drops(e)).then(|| {
                next += 1;
                next - 1
            })
        })
        .collect()
}

fn keep(list: &mut Vec<SigElement>, map: &[Option<u32>]) -> usize {
    let before = list.len();
    let mut ids = map.iter();
    list.retain(|_| ids.next().is_some_and(Option::is_some));
    before - list.len()
}

pub(crate) fn leave_out(s: &mut super::shader::Shader) -> Result<usize, &'static str> {
    use super::bitcode::sig_ids::{INPUT_READS, OUTPUT_STORES, PRIMITIVE_STORES, renumber};
    let Some(prune) = pruned_outputs() else {
        return Ok(0);
    };
    let mut n = 0;
    if s.pixel {
        let map = new_ids(&prune, &s.inputs);
        renumber(&mut s.m, &INPUT_READS, &map, false)?;
        n += keep(&mut s.inputs, &map);
    } else if s.mesh.is_some() {
        let map = new_ids(&prune, &s.outputs);
        renumber(&mut s.m, &OUTPUT_STORES, &map, true)?;
        n += keep(&mut s.outputs, &map);
        let map = new_ids(&prune, &s.prims);
        renumber(&mut s.m, &PRIMITIVE_STORES, &map, true)?;
        n += keep(&mut s.prims, &map);
    }
    if n > 0 {
        MESH_OUTPUT_PRUNE[0].fetch_add(1, Relaxed);
        MESH_OUTPUT_PRUNE[1].fetch_add(n as u64, Relaxed);
        super::fired("OUT-1");
    }
    Ok(n)
}

fn part(bytes: &[u8], fourcc: FourCC) -> Option<Vec<SigElement>> {
    let c = Container::parse(bytes).ok()?;
    match c.part(fourcc) {
        Some(p) => super::signature(p.data).ok(),
        None => Some(Vec::new()),
    }
}

pub fn mesh_output_size(dxil: &[u8]) -> Option<u64> {
    let c = Container::parse(dxil).ok()?;
    let psv = c.part(FourCC::PSV0)?.data;
    let at = |k: usize| psv.get(4 + k..6 + k).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    Some(mesh_output_bytes(&part(dxil, FourCC::OSG1)?, &part(dxil, FourCC::PSG1)?, at(12)?, at(14)?))
}

pub const fn mesh_output_limit() -> u64 {
    MESH_OUTPUT_LIMIT
}

fn read_inputs(pixel_dxil: &[u8]) -> Option<BTreeSet<(String, u32)>> {
    let c = Container::parse(pixel_dxil).ok()?;
    let isg1 = c.part(FourCC::ISG1)?.data;
    let count = u32_at(isg1, 0).ok()? as usize;
    let base = u32_at(isg1, 4).ok()? as usize;
    let mut out = BTreeSet::new();
    for i in 0..count {
        let at = base + 32 * i;
        let name_at = u32_at(isg1, at + 4).ok()? as usize;
        let name = isg1.get(name_at..)?.split(|&b| b == 0).next()?;
        if *isg1.get(at + 25)? != 0 {
            out.insert((String::from_utf8_lossy(name).to_ascii_uppercase(), u32_at(isg1, at + 8).ok()?));
        }
    }
    Some(out)
}

pub fn unread_outputs(mesh: &[u8], mesh_dxil: &[u8], pixel_dxil: &[u8]) -> Option<OutputPrune> {
    if mesh_output_size(mesh_dxil)? <= MESH_OUTPUT_LIMIT {
        return None;
    }
    let read = read_inputs(pixel_dxil)?;
    let (vertex, primitive) = (part(mesh, FourCC::OSG1)?, part(mesh, FourCC::PSG1)?);
    let names: BTreeSet<(String, u32)> = vertex
        .iter()
        .chain(&primitive)
        .filter(|e| e.kind == 0)
        .map(|e| (e.name.to_ascii_uppercase(), e.index))
        .filter(|k| !read.contains(k))
        .collect();
    (!names.is_empty()).then_some(OutputPrune { names })
}

fn made_by_the_host(kind: u8) -> bool {
    matches!(kind, 10 | 12..=15 | 28)
}

fn link(pre: &[u8], ps: &[u8]) -> Option<(Vec<SigElement>, Vec<SigElement>)> {
    let mut outputs = part(pre, FourCC::OSG1)?;
    outputs.extend(part(pre, FourCC::PSG1)?);
    Some((outputs, part(ps, FourCC::ISG1)?))
}

fn link_key(e: &SigElement) -> (u8, String, u32) {
    let name = if e.kind == 0 { e.name.to_ascii_uppercase() } else { String::new() };
    (e.kind, name, e.index)
}

pub fn rows_differ(pre: &[u8], ps: &[u8]) -> u32 {
    let Some((outputs, inputs)) = link(pre, ps) else {
        return 0;
    };
    let mut differ = 0;
    for i in inputs.iter().filter(|e| e.row.is_some() && !made_by_the_host(e.kind)) {
        if let Some(o) = outputs.iter().find(|o| link_key(o) == link_key(i))
            && (o.row, o.col) != (i.row, i.col)
        {
            differ += 1;
        }
    }
    differ
}

pub fn inputs_unlinked(pre: &[u8], ps: &[u8]) -> Option<u32> {
    let (outputs, inputs) = link(pre, ps)?;
    let unlinked = inputs
        .iter()
        .filter(|i| i.kind == 0 && i.row.is_some())
        .filter(|i| !outputs.iter().any(|o| link_key(o) == link_key(i)))
        .count();
    Some(unlinked as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, index: u32, kind: u8, row: u32, col: u8, cols: u8, half: bool) -> SigElement {
        SigElement {
            name: name.into(),
            index,
            kind,
            comp: 9,
            interp: 0,
            row: Some(row),
            col,
            cols,
            usage: 0,
            half,
        }
    }

    #[test]
    fn named_elements_of_arbitrary_semantics_are_left_out_and_the_others_renumbered() {
        let mut list = vec![
            el("SV_Position", 0, 3, 0, 0, 4, false),
            el("TEXCOORD", 0, 0, 1, 0, 4, false),
            el("TEXCOORD", 1, 0, 2, 0, 2, true),
            el("TEXCOORD", 2, 0, 2, 2, 2, false),
        ];
        let prune = OutputPrune::of([("texcoord".to_owned(), 1), ("SV_Position".to_owned(), 0), ("TEXCOORD".to_owned(), 0)]);
        let map = new_ids(&prune, &list);
        assert_eq!(map, [Some(0), None, None, Some(1)]);
        assert_eq!(keep(&mut list, &map), 2);
        assert_eq!(list.iter().map(|e| (e.index, e.row)).collect::<Vec<_>>(), [(0, Some(0)), (2, Some(2))]);
        assert_eq!(prune.describe(), "SV_POSITION0,TEXCOORD0,TEXCOORD1");
        assert_ne!(prune.key(), OutputPrune::of([("TEXCOORD".to_owned(), 1)]).key());
    }

    #[test]
    fn the_scope_ends_with_its_closure() {
        assert!(pruned_outputs().is_none());
        let prune = Arc::new(OutputPrune::of([("TEXCOORD".to_owned(), 4)]));
        let inside = with_pruned_outputs(prune.clone(), pruned_outputs);
        assert_eq!(inside.as_deref(), Some(&*prune));
        assert!(pruned_outputs().is_none());
    }
}
