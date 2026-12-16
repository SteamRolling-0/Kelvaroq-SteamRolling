// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod exports;
mod interpolation;

pub(super) use exports::OutputWrite;

use std::collections::{HashMap, HashSet};

use super::{Lower, Stop, Val, Why};
use crate::emit::bitcode::{Attr, Bin, Cast};
use crate::emit::container::SigElement;
use crate::emit::shader::USER_GROUP_BASE;
use crate::io::{Barycentric, Input};
use crate::ir::{PARKED, Reg, Value};
use crate::native::RootType;

pub(super) type PackedLayout = Vec<(u8, Vec<(u8, u8, u8, u8)>)>;

#[derive(Default)]
pub(super) struct StageState {
    pub(super) outgoing: HashSet<Value>,
}

const LAST_GENERAL_SGPR: u8 = 105;

pub(super) fn interp_mode(kind: Barycentric) -> Option<u8> {
    use Barycentric as B;
    let mode = match kind {
        B::PerspectivePullModel => return None,
        B::LinearSample => 7,
        B::PerspectiveSample => 6,
        B::LinearCentroid => 5,
        B::LinearCenter => 4,
        B::PerspectiveCentroid => 3,
        B::PerspectiveCenter => 2,
    };
    Some(mode)
}

impl Lower<'_> {
    pub(super) fn load_inputs(&mut self) -> Result<(), Stop> {
        let x = self.x;
        let raised: HashMap<Value, Input> = x.io.inputs.iter().copied().collect();
        for &(reg, v) in &x.p.inputs {
            let input = raised.get(&v).copied();
            let val = match (reg, input) {
                (Reg::S(_), _) if self.params.contains_key(&v) => continue,
                (Reg::V(_), Some(Input::Barycentric { .. })) => continue,
                (Reg::Scc, _) => Val::Missing("SCC on entry"),
                (_, Some(input)) => self.hardware_input_value(input),
                (Reg::V(_), None) => Val::I32(self.s.m.i32(0)),
                (Reg::S(code), None) if self.sgpr_starts_zero(code) => Val::I32(self.s.m.i32(0)),
                (Reg::S(_), None) => Val::Missing("a hardware SGPR input"),
            };
            self.vals.insert(v, val);
        }
        Ok(())
    }

    fn sgpr_starts_zero(&self, code: u8) -> bool {
        let past_defined = self
            .x
            .io
            .initialized_sgprs
            .is_some_and(|defined| (defined..=LAST_GENERAL_SGPR).contains(&code));
        past_defined || code >= PARKED
    }

    fn hardware_input_value(&mut self, input: Input) -> Val {
        let found = match input {
            Input::VertexId => self.system_element(1).map(|id| (id, 0)),
            Input::InstanceId => self.system_element(2).map(|id| (id, 0)),
            Input::Position(c) => self.system_element(3).map(|id| (id, c)),
            Input::FrontFace => self.system_element(13).map(|id| (id, 0)),
            Input::Attribute { row, channel } => self
                .find_input(row, channel)
                .ok_or("a vertex input the signature lacks"),
            other => return self.computed_input_value(other),
        };
        match found {
            Ok((id, _)) if self.s.inputs[id].half => Val::Missing("a 16-bit input"),
            Ok((id, col)) => self.load_any_input(id, col),
            Err(why) => Val::Missing(why),
        }
    }

    fn computed_input_value(&mut self, input: Input) -> Val {
        match input {
            Input::Barycentric { kind, index } => self.barycentric(kind, index),
            Input::ThreadIdInGroup(c) => self.thread_in_group(c),
            Input::GroupId(c) => self.group_id_input(c),
            Input::MeshGroup => self.mesh_group_input(),
            Input::MergedWaveInfo => self.wave_rank_input(),
            Input::PrimitiveId => Val::Missing("the primitive id"),
            Input::GroupInfo => Val::Missing("the thread-group info SGPR"),
            Input::Ancillary
            | Input::SampleCoverage
            | Input::FixedPosition
            | Input::LineStipple => Val::Missing("a pixel system input"),
            Input::VertexId
            | Input::InstanceId
            | Input::Position(_)
            | Input::FrontFace
            | Input::Attribute { .. } => unreachable!("an input a signature element holds"),
        }
    }

    fn group_id_input(&mut self, c: u8) -> Val {
        let id = self.dispatch_id("groupId.i32", 94, c);
        match id {
            Val::I32(id) if self.one_row_group() => {
                let base = self.host_word(RootType::Other(USER_GROUP_BASE), 0, 0);
                let entry = self.s.entry;
                Val::I32(self.s.m.bin(entry, Bin::Add, id, base))
            }
            other => other,
        }
    }

    fn mesh_group_input(&mut self) -> Val {
        match self.dispatch_id("groupId.i32", 94, 0) {
            Val::I32(group) => {
                let stride = self.s.m.i32(self.x.mesh_stride);
                let entry = self.s.entry;
                Val::I32(self.s.m.bin(entry, Bin::Mul, group, stride))
            }
            other => other,
        }
    }

    fn wave_rank_input(&mut self) -> Val {
        let flat = self.mesh_index();
        let lanes_log2 = self.guest_wave().trailing_zeros();
        let lanes_log2 = self.s.m.i32(lanes_log2);
        let entry = self.s.entry;
        let rank = self.s.m.bin(entry, Bin::LShr, flat, lanes_log2);
        let field = self.s.m.i32(24);
        Val::I32(self.s.m.bin(entry, Bin::Shl, rank, field))
    }

    fn system_element(&mut self, kind: u8) -> Result<usize, Why> {
        let next_row = self
            .s
            .inputs
            .iter()
            .filter_map(|e| e.row)
            .max()
            .map_or(0, |last| last + 1);
        match self.s.inputs.iter().position(|e| e.kind == kind) {
            Some(id) => {
                let element = &mut self.s.inputs[id];
                if kind != 3 && element.row.is_none() {
                    element.row = Some(next_row);
                }
                Ok(id)
            }
            None if kind >= 3 => Err("a pixel system input the signature lacks"),
            None => {
                let name = match kind {
                    1 => "SV_VertexID",
                    _ => "SV_InstanceID",
                };
                self.s.inputs.push(SigElement {
                    name: name.into(),
                    index: 0,
                    kind,
                    comp: 5,
                    interp: 0,
                    row: Some(next_row),
                    col: 0,
                    cols: 1,
                    usage: 0,
                    half: false,
                });
                Ok(self.s.inputs.len() - 1)
            }
        }
    }

    pub(super) fn find_input(&self, row: u8, channel: u8) -> Option<(usize, u8)> {
        element_covering(&self.s.inputs, row, channel)
    }

    pub(super) fn load_any_input(&mut self, id: usize, col: u8) -> Val {
        let comp = {
            let element = &mut self.s.inputs[id];
            element.usage |= 1 << col;
            element.comp
        };
        let t = &self.s.t;
        let i32t = t.i32;
        let (ty, overload, widen) = match comp {
            1 => (t.i1, ".i1", Some(Cast::ZExt)),
            9 => (t.f32, ".f32", Some(Cast::Bitcast)),
            _ => (i32t, ".i32", None),
        };
        let element_id = self.s.m.i32(id as u32);
        let row = self.s.m.i32(0);
        let column = self.s.m.i8(col);
        let vertex_axis = self.s.m.undef(i32t);
        let entry = self.s.entry;
        let loaded = self.s.op(
            entry,
            &format!("loadInput{overload}"),
            Attr::ReadNone,
            ty,
            4,
            &[element_id, row, column, vertex_axis],
        );
        Val::I32(match widen {
            Some(cast) => self.s.m.cast(entry, cast, loaded, i32t),
            None => loaded,
        })
    }
}

fn element_covering(elements: &[SigElement], row: u8, col: u8) -> Option<(usize, u8)> {
    let row = u32::from(row);
    elements.iter().enumerate().find_map(|(id, e)| {
        if e.row != Some(row) {
            return None;
        }
        let within = col.checked_sub(e.col)?;
        (within < e.cols).then_some((id, within))
    })
}
