// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeSet, HashSet};

use super::super::{FP16_EXPORTS, Lower, Why, packed_half};
use super::element_covering;
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::container::SigElement;
use crate::emit::corner_index_mask;
use crate::io::{Export, Target};
use crate::ir::Value;
use crate::native::{StageIo, Usage};

#[derive(Clone, Copy, Debug)]
pub(in crate::emit::lower) struct OutputWrite {
    pub(in crate::emit::lower) element: usize,
    pub(in crate::emit::lower) column: u8,
    pub(in crate::emit::lower) channel: u8,
    pub(in crate::emit::lower) value: Value,
    pub(in crate::emit::lower) half: Option<bool>,
}

struct StoreForm {
    function: &'static str,
    opcode: u32,
    primitive: bool,
    flat: Option<V>,
    half_targets: u8,
}

mod semantic {
    pub(super) const SV_POSITION: u8 = 3;
    pub(super) const SV_RENDER_TARGET_INDEX: u8 = 4;
    pub(super) const SV_VIEWPORT_INDEX: u8 = 5;
    pub(super) const SV_CLIP_DISTANCE: u8 = 6;
    pub(super) const SV_CULL_DISTANCE: u8 = 7;
    pub(super) const SV_COVERAGE: u8 = 14;
    pub(super) const SV_TARGET: u8 = 16;
    pub(super) const SV_DEPTH: u8 = 17;
    pub(super) const SV_DEPTH_LESS_EQUAL: u8 = 18;
    pub(super) const SV_DEPTH_GREATER_EQUAL: u8 = 19;
    pub(super) const SV_STENCIL_REF: u8 = 20;
}

impl Lower<'_> {
    pub(in crate::emit::lower) fn lower_export(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let e = *self
            .exports
            .get(&(b, i))
            .ok_or("an export I/O raising did not see")?;
        if e.compressed {
            return Err("a compressed export");
        }
        let guard = self.guard(b, i)?;
        let mesh = self.s.mesh;
        if let (Some(g), None) = (guard, mesh) {
            self.discard_outside_export(b, i, e.done, g)?;
        }
        if mesh.is_some() && e.target == Target::Primitive {
            return self.emit_primitive_indices(e, guard);
        }
        let primitive = matches!(e.target, Target::PrimitiveParam { .. });
        let stores = self.export_stores(e)?;
        let moved = self.early.moved.get(&(b, i)).copied().unwrap_or(0);
        if moved == 0 {
            return self.store_outputs(&stores, primitive, guard);
        }
        let mut kept = Vec::with_capacity(stores.len());
        for store in stores {
            if moved >> store.channel & 1 != 0 {
                self.i32_of(store.value)?;
            } else {
                kept.push(store);
            }
        }
        if kept.is_empty() {
            return Ok(());
        }
        self.store_outputs(&kept, primitive, guard)
    }

    pub(in crate::emit::lower) fn export_stores(&self, e: &Export) -> Result<Vec<OutputWrite>, Why> {
        let stores = self.plan_export_stores(e)?;
        let elements = if matches!(e.target, Target::PrimitiveParam { .. }) {
            &self.s.prims
        } else {
            &self.s.outputs
        };
        if stores
            .iter()
            .any(|s| s.half.is_none() && elements[s.element].half)
        {
            return Err("a 16-bit output the stage data does not mark");
        }
        Ok(stores)
    }

    pub(in crate::emit::lower) fn store_outputs(
        &mut self,
        stores: &[OutputWrite],
        primitive: bool,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let (open, form) = match self.s.mesh {
            Some(mesh) => {
                let flat = self.mesh_index();
                let limit = if primitive {
                    mesh.max_primitives
                } else {
                    mesh.max_vertices
                };
                let guard = if limit > 0 && self.mesh_group_width() > limit {
                    Some(self.mesh_bound_guard(guard, flat, limit))
                } else {
                    guard
                };
                let (function, opcode) = if primitive {
                    ("storePrimitiveOutput", 172)
                } else {
                    ("storeVertexOutput", 171)
                };
                let form = StoreForm {
                    function,
                    opcode,
                    primitive,
                    flat: Some(flat),
                    half_targets: 0,
                };
                (self.begin_guarded(guard), form)
            }
            None => {
                let form = StoreForm {
                    function: "storeOutput",
                    opcode: 5,
                    primitive,
                    flat: None,
                    half_targets: FP16_EXPORTS.get(),
                };
                (None, form)
            }
        };
        for store in stores {
            self.emit_export_store(store, &form)?;
        }
        self.end_guarded(open, &[]);
        Ok(())
    }

    fn discard_outside_export(
        &mut self,
        b: usize,
        i: usize,
        done: bool,
        guard: V,
    ) -> Result<(), Why> {
        let guards = &self.x.st.guards[b];
        let final_follows = self.exports.values().any(|later| {
            let (block, k) = later.site;
            later.done && block == b && k > i && guards.get(k) == Some(&guards[i])
        });
        if !(self.s.pixel && (done || final_follows)) {
            return Err("a conditional export");
        }
        let c = self.cur;
        let on = self.s.m.bool(true);
        let off = self.s.m.bin(c, Bin::Xor, guard, on);
        let void = self.s.t.void;
        self.s.op(c, "discard", Attr::NoUnwind, void, 82, &[off]);
        Ok(())
    }

    fn plan_export_stores(&self, e: &Export) -> Result<Vec<OutputWrite>, Why> {
        let present: Vec<(u8, Value)> = (0u8..)
            .zip(e.values)
            .filter_map(|(ch, v)| Some((ch, v?)))
            .collect();
        if let Target::Param { usage, row } = e.target
            && let Some(r) = self.export_parameter_row(usage, row)
            && let Some(&(two_rows, _)) = self.half_outputs.get(&r)
        {
            return Ok(self.half_export_stores(&present, r, two_rows));
        }
        let elements = if matches!(e.target, Target::PrimitiveParam { .. }) {
            &self.s.prims
        } else {
            &self.s.outputs
        };
        let mut stores = Vec::new();
        for &(ch, value) in &present {
            let place = match e.target {
                Target::Color(n) => elements
                    .iter()
                    .position(|x| x.kind == semantic::SV_TARGET && x.row == Some(u32::from(n)))
                    .map(|id| (id, ch)),
                Target::Position(0) => {
                    first_of_kind(elements, semantic::SV_POSITION).map(|id| (id, ch))
                }
                Target::Depth => depth_place(elements, ch),
                Target::Param { usage, row } | Target::PrimitiveParam { usage, row } => self
                    .export_parameter_row(usage, row)
                    .and_then(|r| element_covering(elements, r, ch)),
                Target::Null | Target::Unread => None,
                Target::Position(n @ (1 | 2)) => distance_place(elements, n, ch)?,
                Target::Position(_) => return Err("clip, cull or point-size exports"),
                Target::Primitive => return Err("a primitive export"),
            };
            if let Some((element, column)) = place {
                stores.push(OutputWrite {
                    element,
                    column,
                    channel: ch,
                    value,
                    half: None,
                });
            }
        }
        Ok(stores)
    }

    fn half_export_stores(
        &self,
        present: &[(u8, Value)],
        r: u8,
        two_rows: bool,
    ) -> Vec<OutputWrite> {
        let outputs = &self.s.outputs;
        let pairs: Vec<(u8, Option<u8>)> = self
            .half_outputs
            .iter()
            .filter(|&(_, &(paired, _))| paired)
            .map(|(&row, &(_, second))| (row, second))
            .collect();
        let mut stores = Vec::new();
        for &(ch, value) in present {
            for high in [false, true] {
                let source = if two_rows {
                    packed_half(outputs, &pairs, r, 2 * ch + u8::from(high))
                } else {
                    (!high).then_some((r, ch))
                };
                let place = source.and_then(|(row, col)| element_covering(outputs, row, col));
                if let Some((element, column)) = place {
                    stores.push(OutputWrite {
                        element,
                        column,
                        channel: ch,
                        value,
                        half: Some(high),
                    });
                }
            }
        }
        stores
    }

    fn export_parameter_row(&self, usage: Usage, row: u8) -> Option<u8> {
        if self.s.mesh.is_some() && usage == Usage::Other(0) {
            self.unclaimed_output_row()
        } else {
            Some(row)
        }
    }

    fn unclaimed_output_row(&self) -> Option<u8> {
        let StageIo::Ms(ms) = &self.x.native.io else {
            return None;
        };
        let claimed: HashSet<u32> = ms
            .outputs
            .iter()
            .filter(|o| o.param & 0x80 == 0 && o.usage != Usage::Other(0))
            .map(|o| u32::from(o.row))
            .collect();
        let unclaimed: BTreeSet<u32> = self
            .s
            .outputs
            .iter()
            .filter(|e| e.kind == 0)
            .filter_map(|e| e.row)
            .filter(|r| !claimed.contains(r))
            .collect();
        let mut rows = unclaimed.into_iter();
        match (rows.next(), rows.next()) {
            (Some(only), None) => u8::try_from(only).ok(),
            _ => None,
        }
    }

    fn emit_export_store(&mut self, store: &OutputWrite, form: &StoreForm) -> Result<(), Why> {
        let mut x = self.i32_of(store.value)?;
        if let Some(high) = store.half {
            let c = self.cur;
            if high {
                let sixteen = self.s.m.i32(16);
                x = self.s.m.bin(c, Bin::LShr, x, sixteen);
            }
            let f32t = self.s.t.f32;
            let wide = self
                .s
                .op(c, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[x]);
            x = self.as_int(wide);
        }
        let elements = if form.primitive {
            &mut self.s.prims
        } else {
            &mut self.s.outputs
        };
        let element = &mut elements[store.element];
        element.usage |= 1 << store.column;
        let (element_kind, row, comp) = (element.kind, element.row, element.comp);
        let (mut value, suffix) = if comp == 9 {
            let made = match store.half {
                None => self.floats.get(&store.value).copied(),
                Some(_) => None,
            };
            (made.unwrap_or_else(|| self.as_float(x)), ".f32")
        } else {
            (x, ".i32")
        };
        let rounded_for_target = suffix == ".f32"
            && store.half.is_none()
            && element_kind == semantic::SV_TARGET
            && row.is_some_and(|n| n < 8 && (form.half_targets >> n) & 1 != 0);
        if rounded_for_target {
            value = self.fp16_export(value);
        }
        let mut args = vec![
            self.s.m.i32(store.element as u32),
            self.s.m.i32(0),
            self.s.m.i8(store.column),
            value,
        ];
        args.extend(form.flat);
        let (c, void) = (self.cur, self.s.t.void);
        self.s.op(
            c,
            &format!("{}{suffix}", form.function),
            Attr::NoUnwind,
            void,
            form.opcode,
            &args,
        );
        Ok(())
    }

    fn emit_primitive_indices(&mut self, e: &Export, guard: Option<V>) -> Result<(), Why> {
        let value = e.values[0].ok_or("a primitive export without its indices")?;
        let packed = self.i32_of(value)?;
        let flat = self.mesh_index();
        let mesh = self.s.mesh.expect("primitive indices in a mesh program");
        let threads = self.mesh_group_width();
        let guard = if threads > mesh.max_primitives {
            Some(self.mesh_bound_guard(guard, flat, mesh.max_primitives))
        } else {
            guard
        };
        let open = self.begin_guarded(guard);
        let c = self.cur;
        let zero = self.s.m.i32(0);
        let mut culled = self.s.m.cmp(c, pred::SLT, packed, zero);
        let written = mesh.max_vertices.min(threads);
        let mut corners = [zero; 3];
        for (k, corner) in (0u32..).zip(corners.iter_mut()) {
            let shift = self.s.m.i32(10 * k);
            let mask = self.s.m.i32(corner_index_mask());
            let moved = self.s.m.bin(c, Bin::LShr, packed, shift);
            *corner = self.s.m.bin(c, Bin::And, moved, mask);
            let count = self.s.m.i32(written);
            let past = self.s.m.cmp(c, pred::IUGE, *corner, count);
            culled = self.s.m.bin(c, Bin::Or, culled, past);
        }
        let mut args = vec![flat];
        for corner in corners {
            args.push(self.s.m.select(c, culled, zero, corner));
        }
        let void = self.s.t.void;
        self.s
            .op(c, "emitIndices", Attr::NoUnwind, void, 169, &args);
        self.end_guarded(open, &[]);
        Ok(())
    }

    fn mesh_bound_guard(&mut self, guard: Option<V>, flat: V, count: u32) -> V {
        let limit = self.s.m.i32(count);
        let c = self.cur;
        let inside = self.s.m.cmp(c, pred::IULT, flat, limit);
        match guard {
            Some(g) => self.s.m.bin(c, Bin::And, g, inside),
            None => inside,
        }
    }

    fn mesh_group_width(&self) -> u32 {
        self.s.threads.map_or(u32::MAX, |t| t[0])
    }
}

fn first_of_kind(elements: &[SigElement], kind: u8) -> Option<usize> {
    elements.iter().position(|e| e.kind == kind)
}

fn depth_place(elements: &[SigElement], ch: u8) -> Option<(usize, u8)> {
    let kinds: &[u8] = match ch {
        0 => &[
            semantic::SV_DEPTH,
            semantic::SV_DEPTH_LESS_EQUAL,
            semantic::SV_DEPTH_GREATER_EQUAL,
        ],
        1 => &[semantic::SV_STENCIL_REF],
        2 => &[semantic::SV_COVERAGE],
        _ => &[],
    };
    kinds
        .iter()
        .find_map(|&k| first_of_kind(elements, k))
        .map(|id| (id, 0))
}

fn distance_place(elements: &[SigElement], n: u8, ch: u8) -> Result<Option<(usize, u8)>, Why> {
    if elements.iter().any(|e| {
        matches!(
            e.kind,
            semantic::SV_RENDER_TARGET_INDEX | semantic::SV_VIEWPORT_INDEX
        )
    }) {
        return Err("render-target or viewport index exports");
    }
    let mut distances: Vec<usize> = (0..elements.len())
        .filter(|&id| {
            matches!(
                elements[id].kind,
                semantic::SV_CLIP_DISTANCE | semantic::SV_CULL_DISTANCE
            )
        })
        .collect();
    distances.sort_by_key(|&id| (elements[id].kind, elements[id].index));
    let k = usize::from(n - 1) * 4 + usize::from(ch);
    Ok(distances
        .iter()
        .flat_map(|&id| (0..elements[id].cols).map(move |col| (id, col)))
        .nth(k))
}
