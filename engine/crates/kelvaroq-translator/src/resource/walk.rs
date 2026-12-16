// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use crate::ShaderError;
use crate::bvh::DESCRIPTOR_TYPE;
use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Reg, Value};
use crate::structure::Structured;

use super::graph::{Graph, Term};
use super::tracer::Tracer;
use super::{Address, BvhNodes, Descriptor, Resources, Role, Site, Source};

#[derive(Debug, Default)]
struct Marks {
    insts: Vec<usize>,
    values: Vec<Value>,
    loads: Vec<Site>,
}

impl Marks {
    fn note(&mut self, inst: usize, values: impl IntoIterator<Item = Value>) {
        if self.insts.last() != Some(&inst) {
            self.insts.push(inst);
        }
        self.values.extend(values);
    }

    fn reads(&self) -> Vec<Value> {
        let mut reads = self.values.clone();
        reads.sort_unstable();
        reads.dedup();
        reads
    }
}

#[derive(Debug, Default)]
struct Notes {
    descriptors: BTreeMap<usize, Marks>,
    offsets: BTreeMap<usize, Marks>,
}

pub(super) fn run(g: &Graph<'_>, lanes: Option<&Structured>) -> Result<Resources, ShaderError> {
    let mut tracer = Tracer::new(g, lanes);
    let mut out = Resources {
        params: g
            .p
            .inputs
            .iter()
            .filter_map(|&(reg, v)| g.param_of(reg).map(|(param, dword)| (v, param, dword)))
            .collect(),
        ..Resources::default()
    };
    let mut notes = Notes::default();
    for (b, block) in g.p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            tracer.enter((b, i));
            tracer
                .visit((b, i), inst, &mut out, &mut notes)
                .map_err(|what| ShaderError::Unsupported {
                    offset: inst.machine.offset,
                    what,
                })?;
        }
    }
    tracer.leave();
    if lanes.is_none() {
        return Ok(out);
    }
    for (b, marks) in &notes.descriptors {
        let proof = tracer
            .prove(*b, &marks.insts, &marks.reads())
            .map_err(|what| ShaderError::Unsupported {
                offset: g.p.blocks[*b].insts[marks.insts[0]].machine.offset,
                what,
            })?;
        out.waterfall.compares.extend(proof.compares);
        out.waterfall.reads.extend(proof.reads);
    }
    for (b, marks) in &notes.offsets {
        if let Ok(proof) = tracer.prove(*b, &marks.insts, &marks.reads()) {
            out.waterfall.compares.extend(proof.compares);
            out.waterfall.reads.extend(proof.reads);
            out.waterfall.loads.extend_from_slice(&marks.loads);
        }
    }
    let mut copied = std::mem::take(&mut tracer.copied);
    copied.sort_unstable();
    copied.dedup();
    out.lane_copied = copied;
    out.root_indexed_views = out
        .descriptors
        .iter()
        .filter(|d| d.role == Role::Resource)
        .filter_map(|d| {
            let Source::Loaded { load, first } = d.source else {
                return None;
            };
            let &(_, address) = out.scalar.iter().find(|(site, _)| *site == load)?;
            g.root_view(address, first)
        })
        .collect();
    Ok(out)
}

impl Graph<'_> {
    fn nodes_in_memory(&self, inst: &Inst, rsrc: &Operand) -> Option<BvhNodes> {
        let Operand::Scalar { code, dwords } = *rsrc else {
            return None;
        };
        if dwords < 4 {
            return None;
        }
        let word = |k: u8| match code
            .checked_add(k)
            .and_then(|c| inst.read(Reg::S(c)))
            .map(|v| self.origin(v))
        {
            Some(Term::Imm(x)) => Some(x),
            _ => None,
        };
        let (word1, word3) = (word(1)?, word(3)?);
        (word3 >> 28 == DESCRIPTOR_TYPE).then_some(BvhNodes::Memory { word1, word3 })
    }
}

impl Tracer<'_> {
    fn visit(
        &mut self,
        site: Site,
        inst: &Inst,
        out: &mut Resources,
        notes: &mut Notes,
    ) -> Result<(), &'static str> {
        let name = inst.name();
        match &inst.fields {
            Fields::Image { rsrc, .. } if name.starts_with("image_bvh") => {
                if let Some(nodes) = self.g.nodes_in_memory(inst, rsrc) {
                    out.bvh.push((site, nodes));
                } else {
                    self.descriptor(site, rsrc, Role::Resource, out, notes)?;
                    out.bvh.push((site, BvhNodes::Resource));
                }
            }
            Fields::Image { rsrc, sampler, .. } => {
                self.descriptor(site, rsrc, Role::Resource, out, notes)?;
                if let Some(sampler) = sampler {
                    self.descriptor(site, sampler, Role::Sampler, out, notes)?;
                }
            }
            Fields::Buffer { rsrc, .. } if !name.ends_with("_inv") => {
                self.descriptor(site, rsrc, Role::Resource, out, notes)?;
            }
            Fields::Smem { base, .. } if name.starts_with("s_buffer_") => {
                self.descriptor(site, base, Role::Resource, out, notes)?;
            }
            Fields::Smem { .. } if name.contains("_load_") || name.contains("_store_") => {
                let found = self.scalar_address(site);
                out.scalar.push((site, self.or_memory(found)?));
            }
            Fields::Flat { .. } if name.starts_with("global_") => {
                let found = self.global_address(site);
                out.scalar.push((site, self.or_memory(found)?));
            }
            _ => {}
        }
        Ok(())
    }

    fn descriptor(
        &mut self,
        site: Site,
        op: &Operand,
        role: Role,
        out: &mut Resources,
        notes: &mut Notes,
    ) -> Result<(), &'static str> {
        let source = self.trace_descriptor(site, op)?;
        if self.lanes.is_some() {
            self.take_notes(site, op, &source, &out.scalar, notes);
        }
        out.descriptors.push(Descriptor { site, role, source });
        Ok(())
    }

    fn take_notes(
        &mut self,
        (b, i): Site,
        op: &Operand,
        source: &Source,
        scalar: &[(Site, Address)],
        notes: &mut Notes,
    ) {
        let g = self.g;
        if let Ok(dwords) = self.operand_dwords((b, i), op) {
            let broadcast: Option<Vec<Value>> = dwords
                .iter()
                .map(|d| d.value().filter(|&v| g.first_lane(v, false).is_some()))
                .collect();
            if let Some(values) = broadcast
                && self.copied_per_lane(&dwords).is_none()
            {
                notes.descriptors.entry(b).or_default().note(i, values);
            }
        }
        if let Source::Loaded { load, .. } = *source
            && scalar.iter().any(|&(site, _)| site == load)
            && let Some(offset) = self.broadcast_offset(load)
        {
            let marks = notes.offsets.entry(b).or_default();
            marks.note(i, [offset]);
            marks.loads.push(load);
        }
    }

    fn broadcast_offset(&mut self, load: Site) -> Option<Value> {
        let g = self.g;
        if !matches!(g.inst(load).fields, Fields::Smem { .. }) {
            return None;
        }
        self.first_lane = true;
        let found = self.scalar_address(load);
        self.first_lane = false;
        let Term::Val(offset) = g.origin(found.ok()?.dynamic?) else {
            return None;
        };
        g.first_lane(offset, false).map(|_| offset)
    }
}
