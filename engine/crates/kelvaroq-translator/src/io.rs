// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ShaderError;
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Exit, Inst, Program, Reg, Value, operand_reads};
use crate::native::{ComputeIo, HwStage, NativeProgram, PsInput, StageIo, Usage, VsInput, VsOutput};
use crate::resource::Site;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    VertexId,
    PrimitiveId,
    InstanceId,
    Attribute {
        row: u8,
        channel: u8,
    },
    Barycentric {
        kind: Barycentric,
        index: u8,
    },
    Position(u8),
    FrontFace,
    Ancillary,
    SampleCoverage,
    FixedPosition,
    LineStipple,
    GroupId(u8),
    ThreadIdInGroup(u8),
    GroupInfo,
    MeshGroup,
    MergedWaveInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Barycentric {
    PerspectiveSample,
    PerspectiveCenter,
    PerspectiveCentroid,
    PerspectivePullModel,
    LinearSample,
    LinearCenter,
    LinearCentroid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribute {
    pub usage: Usage,
    pub row: u8,
    pub channel: u8,
    pub high: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interp {
    Vertex { vertex: u8, attribute: Attribute },
    Weighted { attribute: Attribute },
    Interpolated { first: Vec<Site>, barycentric: Barycentric, attribute: Attribute },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Color(u8),
    Depth,
    Null,
    Position(u8),
    Param {
        usage: Usage,
        row: u8,
    },
    Unread,
    Primitive,
    PrimitiveParam {
        usage: Usage,
        row: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub site: Site,
    pub target: Target,
    pub values: [Option<Value>; 4],
    pub compressed: bool,
    pub done: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Io {
    pub inputs: Vec<(Value, Input)>,
    pub interps: Vec<(Site, Interp)>,
    pub exports: Vec<Export>,
    pub initialized_sgprs: Option<u8>,
}

pub const F16_MODIFIERS: &str = "a 16-bit interpolation with op_sel, omod or clamp";

thread_local! {
    static INTERP_HALVES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub fn interp_halves() -> bool {
    INTERP_HALVES.get().unwrap_or_else(|| std::env::var_os("KELVAROQ_INTERP_HALVES").is_none_or(|v| v != "0"))
}

pub fn with_interp_halves<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let before = INTERP_HALVES.replace(Some(on));
    let r = f();
    INTERP_HALVES.set(before);
    r
}

pub fn raise(p: &Program, native: &NativeProgram) -> Result<Io, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: I/O");
    let stage = StageData::of(p, native)?;
    let inputs = p
        .inputs
        .iter()
        .filter_map(|&(reg, value)| stage.loaded_into(reg).map(|input| (value, input)))
        .collect();
    let halves = interp_halves() && native.stage == HwStage::Ps;
    let mut raising = Raising {
        p,
        attributes: stage.attributes,
        params: stage.params,
        halves,
        read_as_data: if halves { first_halves_read(p).into_iter().map(|(site, _)| site).collect() } else { Vec::new() },
        origins: None,
        io: Io {
            inputs,
            initialized_sgprs: stage.initialized_sgprs,
            ..Io::default()
        },
    };
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            raising
                .visit((b, i), inst)
                .map_err(|what| ShaderError::Unsupported { offset: inst.machine.offset, what })?;
        }
    }
    Ok(raising.io)
}

const UNKNOWN_STAGE: &str = "I/O of this stage";
const NO_FIRST_HALF: &str = "an interpolation without its first half";
const HALVES_DIFFER: &str = "interpolation halves of different attributes";
const UNLISTED_ATTRIBUTE: &str = "an interpolated attribute the stage data does not list";
const NOT_AN_ATTRIBUTE: &str = "an interpolation operand";
const UNKNOWN_FORM: &str = "an interpolation form";
const UNLISTED_PARAMETER: &str = "a parameter export the stage data does not list";
const UNKNOWN_TARGET: &str = "an export target";
const GROUP_PER_LANE: &str = "the mesh group input read per lane";

const MESH_GROUP: Reg = Reg::V(5);

struct StageData<'a> {
    loaded: Vec<(Reg, Input)>,
    attributes: &'a [PsInput],
    params: &'a [VsOutput],
    initialized_sgprs: Option<u8>,
}

impl<'a> StageData<'a> {
    fn of(p: &Program, native: &'a NativeProgram) -> Result<Self, ShaderError> {
        let (loaded, attributes, params, initialized_sgprs): (_, &[PsInput], &[VsOutput], _) = match (&native.io, native.stage) {
            (StageIo::Ps { inputs, input_addr, .. }, HwStage::Ps) => (pixel_vgprs(*input_addr), inputs.as_slice(), &[], None),
            (StageIo::Vs { inputs, outputs }, HwStage::Vs) => (vertex_vgprs(inputs), &[], outputs.as_slice(), None),
            (StageIo::Cs(cs), HwStage::Cs) => (compute_registers(cs), &[], &[], Some(cs.initialized_sgprs())),
            (StageIo::Ms(ms), HwStage::Ms) => {
                check_mesh_group(p)?;
                (vec![(MESH_GROUP, Input::MeshGroup), (Reg::S(3), Input::MergedWaveInfo)], &[], ms.outputs.as_slice(), None)
            }
            _ => return Err(ShaderError::Unsupported { offset: 0, what: UNKNOWN_STAGE }),
        };
        Ok(StageData { loaded, attributes, params, initialized_sgprs })
    }

    fn loaded_into(&self, reg: Reg) -> Option<Input> {
        self.loaded.iter().find(|l| l.0 == reg).map(|l| l.1)
    }
}

fn pixel_vgprs(input_addr: u32) -> Vec<(Reg, Input)> {
    use Barycentric::*;
    let mut values = Vec::new();
    let weights = |kind, count: u8, values: &mut Vec<Input>| {
        values.extend((0..count).map(|index| Input::Barycentric { kind, index }));
    };
    for bit in (0..16).filter(|bit| input_addr >> bit & 1 != 0) {
        match bit {
            0 => weights(PerspectiveSample, 2, &mut values),
            1 => weights(PerspectiveCenter, 2, &mut values),
            2 => weights(PerspectiveCentroid, 2, &mut values),
            3 => weights(PerspectivePullModel, 3, &mut values),
            4 => weights(LinearSample, 2, &mut values),
            5 => weights(LinearCenter, 2, &mut values),
            6 => weights(LinearCentroid, 2, &mut values),
            7 => values.push(Input::LineStipple),
            8..=11 => values.push(Input::Position(bit - 8)),
            12 => values.push(Input::FrontFace),
            13 => values.push(Input::Ancillary),
            14 => values.push(Input::SampleCoverage),
            _ => values.push(Input::FixedPosition),
        }
    }
    values.into_iter().zip(0..).map(|(input, n)| (Reg::V(n), input)).collect()
}

fn vertex_vgprs(inputs: &[VsInput]) -> Vec<(Reg, Input)> {
    let mut loaded = vec![(Reg::V(0), Input::VertexId), (Reg::V(2), Input::PrimitiveId), (Reg::V(3), Input::InstanceId)];
    for input in inputs {
        for channel in (0..4u8).filter(|c| input.mask >> c & 1 != 0) {
            if let Some(vgpr) = input.vgpr.checked_add(channel) {
                loaded.push((Reg::V(vgpr), Input::Attribute { row: input.row, channel }));
            }
        }
    }
    loaded
}

fn compute_registers(cs: &ComputeIo) -> Vec<(Reg, Input)> {
    let mut loaded: Vec<(Reg, Input)> = (0..cs.thread_id_vgprs()).map(|c| (Reg::V(c), Input::ThreadIdInGroup(c))).collect();
    let (ids, info) = cs.system_sgprs();
    loaded.extend(ids.into_iter().zip(0..).filter_map(|(sgpr, c)| Some((Reg::S(sgpr?), Input::GroupId(c)))));
    loaded.extend(info.map(|sgpr| (Reg::S(sgpr), Input::GroupInfo)));
    loaded
}

fn check_mesh_group(p: &Program) -> Result<(), ShaderError> {
    let mut group: Vec<Value> = p.inputs.iter().filter(|i| i.0 == MESH_GROUP).map(|i| i.1).collect();
    if group.is_empty() {
        return Ok(());
    }
    loop {
        let known = group.len();
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                let carried = || phi.args.iter().zip(&block.preds).any(|(arg, &q)| group.contains(arg) && !laneless(p, q, b));
                if !group.contains(&phi.value) && carried() {
                    group.push(phi.value);
                }
            }
        }
        if group.len() == known {
            break;
        }
    }
    let per_lane = |inst: &Inst| {
        inst.read(MESH_GROUP).is_some_and(|v| group.contains(&v))
            && inst.name() != "v_readfirstlane_b32"
            && (inst.write(MESH_GROUP).is_none() || operand_reads(p, inst).contains(&MESH_GROUP))
    };
    match p.blocks.iter().flat_map(|b| &b.insts).find(|inst| per_lane(inst)) {
        Some(inst) => Err(ShaderError::Unsupported { offset: inst.machine.offset, what: GROUP_PER_LANE }),
        None => Ok(()),
    }
}

fn laneless(p: &Program, from: usize, to: usize) -> bool {
    let block = &p.blocks[from];
    let Exit::Branch { taken, not_taken } = block.exit else {
        return false;
    };
    match block.insts.last().map(Inst::name) {
        Some("s_cbranch_execz") => taken == to && not_taken != to,
        Some("s_cbranch_execnz") => not_taken == to && taken != to,
        _ => false,
    }
}

struct Raising<'a> {
    p: &'a Program,
    attributes: &'a [PsInput],
    params: &'a [VsOutput],
    halves: bool,
    read_as_data: Vec<Site>,
    origins: Option<Origins<'a>>,
    io: Io,
}

struct Pair {
    barycentric: Option<Barycentric>,
    firsts: Vec<Site>,
}

impl<'a> Raising<'a> {
    fn visit(&mut self, site: Site, inst: &Inst) -> Result<(), &'static str> {
        let name = inst.name();
        match &inst.fields {
            Fields::Vintrp { dst, src, attr } => self.interpolate(site, inst, name, *dst, *src, attr),
            Fields::Valu(v) if name.starts_with("v_interp_") => self.interpolate_16(site, inst, name, v),
            Fields::Exp { target, src, compr, done, .. } => {
                let target = self.export_target(*target)?;
                let values = src.map(|s| vgpr_value(inst, s.as_ref()));
                self.io.exports.push(Export { site, target, values, compressed: *compr, done: *done });
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn interpolate(&mut self, site: Site, inst: &Inst, name: &str, dst: Operand, src: Operand, attr: &Operand) -> Result<(), &'static str> {
        let attribute = self.attribute(Some(attr))?;
        match (name, src) {
            ("v_interp_mov_f32", Operand::Const(vertex)) => self.io.interps.push((site, Interp::Vertex { attribute, vertex })),
            ("v_interp_p1_f32", _) => {
                if self.keeps(site) {
                    self.keep(site, attribute);
                }
            }
            ("v_interp_p2_f32", Operand::Vector { reg: j, .. }) => {
                let Operand::Vector { reg: sum, .. } = dst else {
                    return Err(NOT_AN_ATTRIBUTE);
                };
                let pair = self.trace_pair(Some(attr), inst.read(Reg::V(sum)), inst.read(Reg::V(j)))?;
                self.add_pair(site, pair, attribute);
            }
            _ => return Err(UNKNOWN_FORM),
        }
        Ok(())
    }

    fn interpolate_16(&mut self, site: Site, inst: &Inst, name: &str, v: &Valu) -> Result<(), &'static str> {
        if self.halves && (v.opsel != 0 || v.omod != 0 || v.clamp) {
            crate::emit::fired("INTERP-F16-MODS");
            return Err(F16_MODIFIERS);
        }
        let attr = v.src.first();
        match name {
            "v_interp_p1ll_f16" => {
                if self.keeps(site) {
                    let attribute = self.attribute(attr)?;
                    self.keep(site, attribute);
                }
            }
            "v_interp_p2_f16" => {
                let attribute = self.attribute(attr)?;
                let pair = self.trace_pair(attr, vgpr_value(inst, v.src.get(2)), vgpr_value(inst, v.src.get(1)))?;
                self.add_pair(site, pair, attribute);
            }
            _ => return Err(UNKNOWN_FORM),
        }
        Ok(())
    }

    fn attribute(&self, op: Option<&Operand>) -> Result<Attribute, &'static str> {
        let Some(&Operand::Attr { index, chan, high }) = op else {
            return Err(NOT_AN_ATTRIBUTE);
        };
        let input = self.attributes.iter().find(|a| a.attr == index).ok_or(UNLISTED_ATTRIBUTE)?;
        Ok(Attribute { usage: input.usage, row: input.row, channel: chan, high })
    }

    fn keeps(&self, site: Site) -> bool {
        self.halves && self.read_as_data.binary_search(&site).is_ok()
    }

    fn keep(&mut self, site: Site, attribute: Attribute) {
        if !self.has_interp(site) {
            crate::emit::fired("INTERP-HALVES");
            self.io.interps.push((site, Interp::Weighted { attribute }));
        }
    }

    fn trace_pair(&mut self, attr: Option<&Operand>, sum: Option<Value>, j: Option<Value>) -> Result<Pair, &'static str> {
        let sum = sum.ok_or(NO_FIRST_HALF)?;
        let firsts = self.origins().first_halves(sum)?;
        let mut barycentric = match j.and_then(|j| self.input_of(j)) {
            Some(Input::Barycentric { kind, index: 1 }) => Some(kind),
            _ => None,
        };
        for &(b, i) in &firsts {
            let (first_attr, weight) = first_half_operands(&self.p.blocks[b].insts[i]).ok_or(NO_FIRST_HALF)?;
            if Some(&first_attr) != attr {
                return Err(HALVES_DIFFER);
            }
            if let Some(kind) = barycentric
                && weight.and_then(|w| self.input_of(w)) != Some(Input::Barycentric { kind, index: 0 })
            {
                barycentric = None;
            }
        }
        Ok(Pair { barycentric, firsts })
    }

    fn add_pair(&mut self, site: Site, pair: Pair, attribute: Attribute) {
        let interp = match pair.barycentric {
            Some(barycentric) => Interp::Interpolated { attribute, barycentric, first: pair.firsts },
            None => {
                for &first in &pair.firsts {
                    if !self.has_interp(first) {
                        self.io.interps.push((first, Interp::Weighted { attribute }));
                    }
                }
                Interp::Weighted { attribute }
            }
        };
        self.io.interps.push((site, interp));
    }

    fn export_target(&self, target: u8) -> Result<Target, &'static str> {
        Ok(match target {
            0..=7 => Target::Color(target),
            8 => Target::Depth,
            9 => Target::Null,
            12..=16 => Target::Position(target - 12),
            20 => Target::Primitive,
            32 if self.params.is_empty() => Target::Unread,
            32..=63 => {
                let out = self.params.iter().find(|o| o.param & 0x7F == target - 32).ok_or(UNLISTED_PARAMETER)?;
                let (usage, row) = (out.usage, out.row);
                if out.param & 0x80 != 0 { Target::PrimitiveParam { usage, row } } else { Target::Param { usage, row } }
            }
            _ => return Err(UNKNOWN_TARGET),
        })
    }

    fn input_of(&self, value: Value) -> Option<Input> {
        self.io.inputs.iter().find(|i| i.0 == value).map(|i| i.1)
    }

    fn has_interp(&self, site: Site) -> bool {
        self.io.interps.iter().any(|i| i.0 == site)
    }

    fn origins(&mut self) -> &Origins<'a> {
        let p = self.p;
        self.origins.get_or_insert_with(|| Origins::of(p))
    }
}

fn vgpr_value(inst: &Inst, op: Option<&Operand>) -> Option<Value> {
    match op {
        Some(&Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
        _ => None,
    }
}

fn first_half_operands(inst: &Inst) -> Option<(Operand, Option<Value>)> {
    match (&inst.fields, inst.name()) {
        (&Fields::Vintrp { src: Operand::Vector { reg, .. }, attr, .. }, "v_interp_p1_f32") => Some((attr, inst.read(Reg::V(reg)))),
        (Fields::Valu(v), "v_interp_p1ll_f16") => match v.src.as_slice() {
            &[attr, Operand::Vector { reg, .. }, ..] => Some((attr, inst.read(Reg::V(reg)))),
            _ => None,
        },
        _ => None,
    }
}

struct Origins<'a>(std::collections::HashMap<Value, Origin<'a>>);

enum Origin<'a> {
    Written(Site),
    Joined(&'a [Value]),
}

impl<'a> Origins<'a> {
    fn of(p: &'a Program) -> Self {
        let count = p.blocks.iter().map(|b| b.phis.len() + b.insts.iter().map(|i| i.writes.len()).sum::<usize>()).sum();
        let mut origins = std::collections::HashMap::with_capacity(count);
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                origins.insert(phi.value, Origin::Joined(&phi.args));
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for &(_, value) in &inst.writes {
                    origins.insert(value, Origin::Written((b, i)));
                }
            }
        }
        Origins(origins)
    }

    fn first_halves(&self, sum: Value) -> Result<Vec<Site>, &'static str> {
        let mut sites = Vec::new();
        let mut walked: Vec<Value> = Vec::new();
        let mut todo = vec![sum];
        while let Some(value) = todo.pop() {
            match self.0.get(&value) {
                Some(&Origin::Written(site)) => {
                    if !sites.contains(&site) {
                        sites.push(site);
                    }
                }
                Some(Origin::Joined(args)) => {
                    if !walked.contains(&value) {
                        walked.push(value);
                        todo.extend(args.iter().rev());
                    }
                }
                None => return Err(NO_FIRST_HALF),
            }
        }
        Ok(sites)
    }
}

fn first_half_value(inst: &Inst) -> Option<Value> {
    let dst = match (&inst.fields, inst.name()) {
        (Fields::Vintrp { dst, .. }, "v_interp_p1_f32") => *dst,
        (Fields::Valu(v), "v_interp_p1ll_f16") => v.dst?,
        _ => return None,
    };
    match dst {
        Operand::Vector { reg, .. } => inst.write(Reg::V(reg)),
        _ => None,
    }
}

pub fn first_halves_read(p: &Program) -> Vec<(Site, Vec<Site>)> {
    let firsts: Vec<(Site, Value)> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| {
            block
                .insts
                .iter()
                .enumerate()
                .filter_map(move |(i, inst)| first_half_value(inst).map(|v| ((b, i), v)))
        })
        .collect();
    if firsts.is_empty() {
        return Vec::new();
    }
    let uses = Uses::of(p);
    firsts
        .into_iter()
        .filter_map(|(site, value)| {
            let read = uses.read(value);
            (!read.is_empty()).then_some((site, read))
        })
        .collect()
}

struct Uses {
    readers: std::collections::HashMap<Value, Vec<Site>>,
    joins: std::collections::HashMap<Value, Vec<Value>>,
}

impl Uses {
    fn of(p: &Program) -> Self {
        let mut uses = Uses {
            readers: Default::default(),
            joins: Default::default(),
        };
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                for &a in &phi.args {
                    uses.joins.entry(a).or_default().push(phi.value);
                }
            }
            for (i, inst) in block.insts.iter().enumerate() {
                let sum = second_half_sum(inst);
                let operands = operand_reads(p, inst);
                for &(reg, value) in &inst.reads {
                    if Some(reg) != sum && operands.contains(&reg) {
                        let at = uses.readers.entry(value).or_default();
                        if !at.contains(&(b, i)) {
                            at.push((b, i));
                        }
                    }
                }
            }
        }
        uses
    }

    fn read(&self, value: Value) -> Vec<Site> {
        let mut seen = vec![value];
        let mut todo = vec![value];
        let mut read = Vec::new();
        while let Some(v) = todo.pop() {
            for &r in self.readers.get(&v).into_iter().flatten() {
                if !read.contains(&r) {
                    read.push(r);
                }
            }
            for &j in self.joins.get(&v).into_iter().flatten() {
                if !seen.contains(&j) {
                    seen.push(j);
                    todo.push(j);
                }
            }
        }
        read.sort_unstable();
        read
    }
}

fn second_half_sum(inst: &Inst) -> Option<Reg> {
    match (&inst.fields, inst.name()) {
        (Fields::Valu(v), "v_interp_p2_f16") => match v.src.get(2) {
            Some(&Operand::Vector { reg, .. }) => Some(Reg::V(reg)),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HalvesCensus {
    pub forms: usize,
    pub f16: usize,
    pub f16_opsel: usize,
    pub f16_omod: usize,
    pub f16_clamp: usize,
    pub f16_abs_neg: usize,
    pub f16_high: usize,
    pub firsts: usize,
    pub read: Vec<(Site, Vec<&'static str>)>,
    pub kept: usize,
    pub kept_readers: Vec<&'static str>,
}

pub fn halves_census(p: &Program) -> HalvesCensus {
    let mut c = HalvesCensus::default();
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let name = inst.name();
        if !name.starts_with("v_interp_") {
            continue;
        }
        c.forms += 1;
        c.firsts += usize::from(first_half_value(inst).is_some());
        if let Fields::Valu(v) = &inst.fields
            && name.ends_with("_f16")
        {
            c.f16 += 1;
            c.f16_opsel += usize::from(v.opsel != 0);
            c.f16_omod += usize::from(v.omod != 0);
            c.f16_clamp += usize::from(v.clamp);
            c.f16_abs_neg += usize::from(v.abs != 0 || v.neg != 0);
            c.f16_high += usize::from(matches!(v.src.first(), Some(Operand::Attr { high: true, .. })));
        }
    }
    let uses = Uses::of(p);
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let (Some(sum), Fields::Valu(v)) = (second_half_sum(inst), &inst.fields) else {
            continue;
        };
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            continue;
        };
        if Reg::V(reg) != sum {
            continue;
        }
        c.kept += 1;
        for (b, i) in inst.write(sum).map(|w| uses.read(w)).unwrap_or_default() {
            let name = p.blocks[b].insts[i].name();
            if !c.kept_readers.contains(&name) {
                c.kept_readers.push(name);
            }
        }
    }
    c.read = first_halves_read(p)
        .into_iter()
        .map(|(site, readers)| {
            let names = readers.iter().map(|&(b, i)| p.blocks[b].insts[i].name()).collect();
            (site, names)
        })
        .collect();
    c
}

#[cfg(test)]
mod halves_tests;

#[cfg(test)]
mod contract_tests;
