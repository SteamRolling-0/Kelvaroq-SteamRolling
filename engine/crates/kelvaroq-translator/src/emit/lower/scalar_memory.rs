// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod constant_loads;
mod descriptor_words;

use std::collections::HashMap;

use super::{Lower, Val, Why};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Inst, Reg, Value};
use crate::native::{ResourceType, RootType, UsedResource};
use crate::resource::{CODE, MEMORY, Site, Source};

pub(super) type HandleKey = (usize, Site, u8, bool, (u32, u32));

#[derive(Default)]
pub(super) struct DescriptorState {
    pub(super) handles: HashMap<HandleKey, V>,
    pub(super) code_table: Option<(V, u32, u32)>,
    pub(super) zero_strides: HashMap<Site, V>,
}

const IMMEDIATE_SAMPLERS: usize = 64;

const JOIN_DEPTH: u32 = 8;

#[derive(Clone, Copy)]
pub(super) enum RawOrder {
    MaskFirst,
    UndefFirst,
}

fn scalar_dwords(suffix: &str) -> Option<u8> {
    match suffix {
        "" => Some(1),
        "x2" => Some(2),
        "x4" => Some(4),
        "x8" => Some(8),
        "x16" => Some(16),
        _ => None,
    }
}

impl<'a> Lower<'a> {
    pub(super) fn lower_smem(&mut self, inst: &Inst, site: Site) -> Result<(), Why> {
        match self.scalar.get(&site).copied() {
            Some(address) if address.param == CODE => self.load_code_constants(inst, address),
            Some(address) if address.param == MEMORY => self.memory_smem(inst),
            _ if inst.name().starts_with("s_buffer_load_dword") => {
                self.load_buffer_constants(inst, site)
            }
            _ => self.descriptor_words(inst, site),
        }
    }

    pub(super) fn handle(
        &mut self,
        site: Site,
        src: &Source,
        sampler: bool,
        props: (u32, u32),
    ) -> Result<V, Why> {
        let (index, per_lane) = match *src {
            Source::Loaded { load, first } => {
                let stride = if sampler {
                    None
                } else {
                    self.descriptor_state.zero_strides.get(&site).copied()
                };
                return match stride {
                    Some(stride) => self.no_buffer_slot(src, load, first, props, stride),
                    None => self.loaded_handle(src, load, first, sampler, props, false),
                };
            }
            Source::Constant(ref words) if sampler => return self.immediate_sampler(words, props),
            Source::Constant(_) => return Err("a constant resource descriptor"),
            Source::Built { address, .. } => return self.root_view_handle(address.param, props),
            Source::Phi { block, ref args } => (
                self.descriptor_phi(block, args, sampler, JOIN_DEPTH)?,
                false,
            ),
            Source::Select { scc, ref args } => (self.select_index(scc, args, sampler)?, false),
            Source::Fetched { .. } | Source::Lanes { .. } | Source::LanePhi { .. } => {
                (self.lane_heap_index(src, sampler)?, true)
            }
        };
        let slot = self.listed(src, index, sampler, props);
        Ok(self.s.heap_handle(self.cur, slot, sampler, per_lane, props))
    }

    pub(super) fn used_kind(&self, src: &Source) -> Option<&'a UsedResource> {
        let native = self.x.native;
        match src {
            Source::Phi { args, .. } | Source::Select { args, .. } | Source::Lanes { args, .. } => {
                self.used_kind(args.first()?)
            }
            Source::LanePhi { args, .. } => {
                args.iter().flatten().find_map(|arg| self.used_kind(arg))
            }
            Source::Built { address, .. } => {
                let param = native.layout.get(address.param)?;
                native.used.iter().find(|range| {
                    range.root == RootType::Descriptor && range.user_data == param.user_data
                })
            }
            Source::Loaded { load, first } | Source::Fetched { load, first } => {
                let address = self.scalar.get(load)?;
                let param = native.layout.get(address.param)?;
                if param.root != RootType::Table {
                    return None;
                }
                let dword = address.offset / 4 + u32::from(*first);
                native
                    .used
                    .iter()
                    .filter(|range| {
                        range.root == RootType::Table
                            && range.user_data == param.user_data
                            && range.table_offset_dwords <= dword
                    })
                    .max_by_key(|range| range.table_offset_dwords)
            }
            Source::Constant(_) => None,
        }
    }

    pub(super) fn loaded_handle(
        &mut self,
        src: &Source,
        load: Site,
        first: u8,
        sampler: bool,
        props: (u32, u32),
        own: bool,
    ) -> Result<V, Why> {
        let key = (self.cur, load, first, sampler, props);
        if !own && let Some(&kept) = self.descriptor_state.handles.get(&key) {
            return Ok(kept);
        }
        let index = if own && crate::emit::bitcode::opt::handle_index_kind() {
            self.heap_index_here(load, first, sampler)?
        } else {
            self.heap_index(load, first, sampler)?
        };
        let slot = self.listed(src, index, sampler, props);
        let per_lane = own || self.x.res.waterfall.loads.contains(&load);
        let made = self.s.heap_handle(self.cur, slot, sampler, per_lane, props);
        if !own {
            self.descriptor_state.handles.insert(key, made);
        }
        Ok(made)
    }

    pub(super) fn select_index(
        &mut self,
        scc: Value,
        args: &[Source],
        sampler: bool,
    ) -> Result<V, Why> {
        let [
            Source::Loaded {
                load: set,
                first: set_first,
            },
            Source::Loaded {
                load: clear,
                first: clear_first,
            },
        ] = args
        else {
            return Err("a descriptor chosen by a condition");
        };
        let Val::Bit(condition) = self.get(scc)? else {
            return Err("SCC without a value");
        };
        let when_set = self.heap_index(*set, *set_first, sampler)?;
        let when_clear = self.heap_index(*clear, *clear_first, sampler)?;
        Ok(self.s.m.select(self.cur, condition, when_set, when_clear))
    }

    pub(super) fn descriptor_phi(
        &mut self,
        block: usize,
        args: &[Source],
        sampler: bool,
        depth: u32,
    ) -> Result<V, Why> {
        const WHY: Why = "a descriptor chosen by control flow";
        let p = self.x.p;
        let mut incoming = Vec::with_capacity(args.len());
        for (&from, arg) in p.blocks[block].preds.iter().zip(args) {
            let Some(at) = self.descriptor_arrival(from, block, WHY)? else {
                continue;
            };
            let index = match *arg {
                Source::Loaded { load, first } => {
                    let here = std::mem::replace(&mut self.cur, at);
                    let index = self.heap_index(load, first, sampler);
                    self.cur = here;
                    index?
                }
                Source::Phi {
                    block: inner,
                    ref args,
                } if depth > 0 => self.descriptor_phi(inner, args, sampler, depth - 1)?,
                _ => return Err(WHY),
            };
            incoming.push((index, at));
        }
        let join = self.block[block].ok_or(WHY)?;
        let i32t = self.s.t.i32;
        let phi = self.s.m.phi(join, i32t);
        self.s.m.set_phi(phi, incoming);
        Ok(phi)
    }

    pub(super) fn lane_heap_index(&mut self, src: &Source, sampler: bool) -> Result<V, Why> {
        match src {
            &Source::Loaded { load, first } => self.heap_index(load, first, sampler),
            &Source::Fetched { load, first } => self.fetched_heap_index(load, first, sampler),
            Source::Lanes { mask: picker, args } | Source::Select { scc: picker, args } => {
                let [when_set, when_clear] = args.as_slice() else {
                    return Err("a descriptor chosen per lane");
                };
                let condition = if matches!(src, Source::Lanes { .. }) {
                    let lanes = *self
                        .x
                        .st
                        .masks
                        .get(picker)
                        .ok_or("a descriptor chosen per lane by an untracked mask")?;
                    self.boolean(lanes, self.cur)?
                } else {
                    match self.get(*picker)? {
                        Val::Bit(bit) => bit,
                        _ => return Err("SCC without a value"),
                    }
                };
                let on = self.lane_heap_index(when_set, sampler)?;
                let off = self.lane_heap_index(when_clear, sampler)?;
                Ok(self.s.m.select(self.cur, condition, on, off))
            }
            Source::LanePhi { block, args } => self.lane_phi_index(*block, args, sampler),
            Source::Constant(_) | Source::Built { .. } | Source::Phi { .. } => {
                Err("a per-lane descriptor from neither a heap load nor a choice of them")
            }
        }
    }

    pub(super) fn heap_index_here(
        &mut self,
        load: Site,
        first: u8,
        sampler: bool,
    ) -> Result<V, Why> {
        const WHY: Why = "a descriptor load";
        let root = self.descriptor_heap_root(load)?;
        let p = self.x.p;
        let reader = &p.blocks[load.0].insts[load.1];
        let Fields::Smem {
            base: Operand::Scalar { code, .. },
            offset,
            soffset,
            ..
        } = reader.fields
        else {
            return Err(WHY);
        };
        let base = reader.read(Reg::S(code)).ok_or(WHY)?;
        let mut address = self.i32_of(base)?;
        let step = self
            .s
            .m
            .i32((offset as u32).wrapping_add(4 * u32::from(first)));
        address = self.s.m.bin(self.cur, Bin::Add, address, step);
        if !matches!(soffset, Operand::Scalar { code: NULL, .. }) {
            let added = self.operand(reader, &soffset)?;
            address = self.s.m.bin(self.cur, Bin::Add, address, added);
        }
        Ok(self.heap_slot(root, address, sampler))
    }

    pub(super) fn code_table_dword(&mut self, byte: V) -> Result<V, Why> {
        let (table, start, len) = self.code_constants_table()?;
        let [start, two, last] = [start, 2, len - 1].map(|k| self.s.m.i32(k));
        let c = self.cur;
        let from_start = self.s.m.bin(c, Bin::Sub, byte, start);
        let index = self.s.m.bin(c, Bin::LShr, from_start, two);
        let beyond = self.s.m.cmp(c, pred::IUGT, index, last);
        let kept = self.s.m.select(c, beyond, last, index);
        let at = self.s.m.element(c, table, kept);
        Ok(self.s.m.load(c, at))
    }

    pub(super) fn cbv_dword(&mut self, handle: V, byte: V) -> V {
        let c = self.cur;
        let four = self.s.m.i32(4);
        let row = self.s.m.bin(c, Bin::LShr, byte, four);
        let cbuf_ret = self.s.t.cbuf_ret;
        let line = self.s.op(
            c,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            cbuf_ret,
            59,
            &[handle, row],
        );
        let [two, three] = [2, 3].map(|k| self.s.m.i32(k));
        let dword = self.s.m.bin(c, Bin::LShr, byte, two);
        let column = self.s.m.bin(c, Bin::And, dword, three);
        self.row_element(line, column)
    }

    pub(super) fn built_view_offset(&mut self, src: &Source) -> Result<(u32, Option<V>), Why> {
        let Source::Built { address, .. } = src else {
            return Ok((0, None));
        };
        let mut computed = address.dynamic.map(|v| self.i32_of(v)).transpose()?;
        if let Some(bias) = self.root_bias(address.param) {
            computed = Some(match computed {
                Some(term) => self.s.m.bin(self.cur, Bin::Add, term, bias),
                None => bias,
            });
        }
        Ok((address.offset, computed))
    }

    pub(super) fn byte_of_dword(&mut self, start: V, k: u32) -> V {
        let step = self.s.m.i32(4 * k);
        self.s.m.bin(self.cur, Bin::Add, start, step)
    }

    pub(super) fn raw_view_dword(&mut self, h: V, at: V, order: RawOrder) -> V {
        let i32t = self.s.t.i32;
        let (mask, undef) = match order {
            RawOrder::MaskFirst => {
                let mask = self.s.m.i8(1);
                (mask, self.s.m.undef(i32t))
            }
            RawOrder::UndefFirst => {
                let undef = self.s.m.undef(i32t);
                (self.s.m.i8(1), undef)
            }
        };
        let align = self.s.m.i32(4);
        let c = self.cur;
        let res_ret = self.s.t.res_ret;
        let args = [h, at, undef, mask, align];
        let line = self
            .s
            .op(c, "rawBufferLoad.f32", Attr::ReadOnly, res_ret, 139, &args);
        let first = self.s.m.extract(c, line, 0);
        self.as_int(first)
    }

    fn row_element(&mut self, line: V, column: V) -> V {
        let numbers = [1, 2, 3].map(|k| self.s.m.i32(k));
        let c = self.cur;
        let mut picked = self.s.m.extract(c, line, 0);
        for (k, number) in (1..).zip(numbers) {
            let later = self.s.m.extract(c, line, k);
            let named = self.s.m.cmp(c, pred::EQ, column, number);
            picked = self.s.m.select(c, named, later, picked);
        }
        picked
    }

    fn immediate_sampler(&mut self, words: &[u32], props: (u32, u32)) -> Result<V, Why> {
        let words: [u32; 4] = words
            .get(..4)
            .and_then(|head| head.try_into().ok())
            .ok_or("a sampler constant")?;
        let comparison = props.0 & 0x8000 != 0;
        let agreeing = if comparison {
            self.s.cmp_samplers
        } else {
            !self.s.cmp_samplers
        };
        let bound =
            (0..self.samplers.len()).find(|&n| agreeing >> n & 1 != 0 && self.samplers[n] == words);
        let n = match bound {
            Some(n) => n,
            None => self.bind_immediate_sampler(words, comparison)?,
        };
        Ok(self.s.sampler_handle(self.cur, n as u32))
    }

    fn bind_immediate_sampler(&mut self, words: [u32; 4], comparison: bool) -> Result<usize, Why> {
        let n = self.samplers.len();
        if n >= IMMEDIATE_SAMPLERS {
            return Err("more than 64 immediate samplers");
        }
        self.samplers.push(words);
        self.s.cmp_samplers |= u64::from(comparison) << n;
        Ok(n)
    }

    fn root_view_handle(&mut self, param: usize, props: (u32, u32)) -> Result<V, Why> {
        let native = self.x.native;
        let root = native
            .layout
            .get(param)
            .ok_or("a descriptor built around a table in the code")?;
        let kind = native
            .used
            .iter()
            .find(|range| range.user_data == root.user_data)
            .map(|range| range.kind);
        if root.root != RootType::Descriptor {
            return Err("a typed root view");
        }
        match (kind, props.0) {
            (Some(ResourceType::Cbv) | None, 13) => Ok(self.s.root_cbv_handle(root.slot)),
            (Some(ResourceType::Srv), 11) => Ok(self.s.root_srv_handle(root.slot)),
            (Some(ResourceType::Uav), 11 | 0x100b) => Ok(self.s.root_uav_handle(root.slot)),
            (Some(ResourceType::Srv), 0x100b) => Err("a write through a root SRV"),
            _ => Err("a typed root view"),
        }
    }

    fn descriptor_heap_root(&self, load: Site) -> Result<RootType, Why> {
        let address = self
            .scalar
            .get(&load)
            .ok_or("an untracked descriptor load")?;
        match self
            .x
            .native
            .layout
            .get(address.param)
            .map(|param| param.root)
        {
            Some(root @ (RootType::Table | RootType::ResourceHeap | RootType::SamplerHeap)) => {
                Ok(root)
            }
            _ => Err("a descriptor outside the heaps"),
        }
    }

    fn fetched_heap_index(&mut self, load: Site, first: u8, sampler: bool) -> Result<V, Why> {
        const WHY: Why = "a per-lane descriptor load";
        let root = self.descriptor_heap_root(load)?;
        let p = self.x.p;
        let reader = &p.blocks[load.0].insts[load.1];
        let Fields::Flat {
            addr: Some(Operand::Vector { reg, .. }),
            saddr,
            offset,
            ..
        } = reader.fields
        else {
            return Err(WHY);
        };
        let lane = reader.read(Reg::V(reg)).ok_or(WHY)?;
        let mut address = self.i32_of(lane)?;
        if let Some(Operand::Scalar { code, .. }) = saddr
            && code != NULL
        {
            let base = reader.read(Reg::S(code)).ok_or(WHY)?;
            let base = self.i32_of(base)?;
            address = self.s.m.bin(self.cur, Bin::Add, base, address);
        }
        let step = self
            .s
            .m
            .i32((i32::from(offset) as u32).wrapping_add(4 * u32::from(first)));
        address = self.s.m.bin(self.cur, Bin::Add, address, step);
        Ok(self.heap_slot(root, address, sampler))
    }

    fn lane_phi_index(
        &mut self,
        block: usize,
        args: &[Option<Source>],
        sampler: bool,
    ) -> Result<V, Why> {
        let join = self.block[block].ok_or("a per-lane descriptor chosen by control flow")?;
        let p = self.x.p;
        let mut incoming = Vec::with_capacity(args.len());
        for (&from, arg) in p.blocks[block].preds.iter().zip(args) {
            let Some(at) = self.descriptor_arrival(
                from,
                block,
                "a per-lane descriptor joined from a later block",
            )?
            else {
                continue;
            };
            let index = match arg {
                Some(arg) => {
                    let here = std::mem::replace(&mut self.cur, at);
                    let index = self.lane_heap_index(arg, sampler);
                    self.cur = here;
                    index?
                }
                None => self.s.m.i32(0),
            };
            incoming.push((index, at));
        }
        let i32t = self.s.t.i32;
        let phi = self.s.m.phi(join, i32t);
        self.s.m.set_phi(phi, incoming);
        Ok(phi)
    }

    fn descriptor_arrival(&self, from: usize, to: usize, why: Why) -> Result<Option<usize>, Why> {
        if self.block[from].is_none() {
            return Ok(None);
        }
        let tail = self.tail[from].ok_or(why)?;
        Ok(Some(self.edges.get(&(from, to)).copied().unwrap_or(tail)))
    }

    fn code_constants_table(&mut self) -> Result<(V, u32, u32), Why> {
        if let Some(made) = self.descriptor_state.code_table {
            return Ok(made);
        }
        let x = self.x;
        let built = x
            .res
            .descriptors
            .iter()
            .flat_map(|d| d.source.leaves())
            .filter_map(|leaf| match leaf {
                Source::Built { address, .. } => Some(*address),
                _ => None,
            });
        let mut start = x
            .res
            .scalar
            .iter()
            .map(|&(_, address)| address)
            .chain(built)
            .filter(|address| address.param == CODE)
            .map(|address| address.offset & !3)
            .min()
            .ok_or("a code table")?;
        let code = &x.native.code;
        let end =
            x.p.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .map(|i| (i.machine.offset + 4 * i.machine.words.len()) as u32)
                .max()
                .unwrap_or(0);
        if (end as usize) < code.len() {
            start = start.max(end & !3);
        }
        let bytes = code
            .get(start as usize..)
            .filter(|rest| !rest.is_empty())
            .ok_or("a code table past the code")?;
        let mut words = Vec::with_capacity(bytes.len().div_ceil(4));
        for chunk in bytes.chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            words.push(self.s.m.i32(u32::from_le_bytes(word)));
        }
        let len = words.len() as u32;
        let i32t = self.s.t.i32;
        let ty = self.s.m.array(len, i32t);
        let init = self.s.m.aggregate(ty, &words);
        let table = self.s.m.constant_global("code", init);
        self.descriptor_state.code_table = Some((table, start, len));
        Ok((table, start, len))
    }
}
