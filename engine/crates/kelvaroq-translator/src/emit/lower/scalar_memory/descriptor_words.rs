// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Lower, MEASURED, ONLY_DATA, Val, Why};
use super::scalar_dwords;
use crate::emit::bitcode::{Attr, Bin, V};
use crate::emit::fired;
use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Reg};
use crate::native::{ResourceType, UsedResource};
use crate::resource::{Role, Site, Source};

const VALUELESS: Why = "a descriptor's address or format read as data";

const NOT_READ: Why = "a scalar memory read as data";

const CONSTANT_BUFFER_READ: Why = "a constant buffer's descriptor read as data";

const COPY_DEPTH: u32 = 6;

const TEXTURE_1D: u32 = 1;
const TEXTURE_2D: u32 = 2;
const TEXTURE_3D: u32 = 4;
const TEXTURE_1D_ARRAY: u32 = 6;
const TEXTURE_2D_ARRAY: u32 = 7;

struct Measured<'r> {
    first: u8,
    src: Source,
    props: (u32, u32),
    texture: Option<u32>,
    uav: bool,
    entry: Option<&'r UsedResource>,
    unused: bool,
}

impl<'a> Lower<'a> {
    pub(super) fn descriptor_words(&mut self, inst: &Inst, site: Site) -> Result<(), Why> {
        let Fields::Smem {
            data: Some(Operand::Scalar { code, .. }),
            ..
        } = inst.fields
        else {
            return Err(NOT_READ);
        };
        let count = inst
            .name()
            .strip_prefix("s_load_dword")
            .and_then(scalar_dwords)
            .ok_or(NOT_READ)?;
        let Some(view) = self.measured_view(inst, site, code, count)? else {
            return Ok(());
        };
        if !self.read_as_numbers(site, inst) {
            for &(_, written) in &inst.writes {
                self.vals.insert(written, Val::Missing(VALUELESS));
                self.stale.insert(written);
            }
            return Ok(());
        }
        let made = self.measure_descriptor(inst, site, code, &view)?;
        for k in 0..count {
            let reg = Reg::S(code + k);
            let relative = u32::from(k).wrapping_sub(u32::from(view.first));
            match made.iter().find(|&&(dword, _)| dword == relative) {
                Some(&(_, x)) => self.write(inst, reg, x, None),
                None => self.leave_descriptor_dword(inst, reg),
            }
        }
        Ok(())
    }

    fn measured_view(
        &mut self,
        inst: &Inst,
        site: Site,
        code: u8,
        count: u8,
    ) -> Result<Option<Measured<'a>>, Why> {
        let at_load = Source::Loaded {
            load: site,
            first: 0,
        };
        if let Some((user, first)) = self
            .descriptor_use(site)
            .or_else(|| self.twin_descriptor_use(site, inst))
        {
            return self.view_by_use(inst, site, user, first).map(Some);
        }
        if let Some(entry) = self.counted_view(site, u32::from(count)) {
            return Ok(Some(Measured {
                first: 0,
                src: at_load,
                props: (11, 0),
                texture: None,
                uav: false,
                entry: Some(entry),
                unused: false,
            }));
        }
        if self.x.res.lane_copied.contains(&site)
            && let Some(address) = self.scalar.get(&site).copied()
        {
            for k in 0..count {
                let x = self.s.m.i32(address.offset / 4 + u32::from(k));
                self.write(inst, Reg::S(code + k), x, None);
            }
            return Ok(None);
        }
        if self.loads_a_sampler(site) {
            self.mark_stale(inst);
            return Err("a sampler's descriptor read as data");
        }
        if let Some((props, texture, uav, entry)) =
            self.unused_descriptor_kind(inst, site, code, u32::from(count))
        {
            if count == 4 || uav {
                fired("BUF-1");
            }
            return Ok(Some(Measured {
                first: 0,
                src: at_load,
                props,
                texture,
                uav,
                entry,
                unused: true,
            }));
        }
        if count <= 4
            && let Some((low, high)) = self.view_address(site, true)
        {
            self.write(inst, Reg::S(code), low, None);
            if count >= 2 {
                self.write(inst, Reg::S(code + 1), high, None);
            }
            for k in 2..count {
                self.leave_descriptor_dword(inst, Reg::S(code + k));
            }
            return Ok(None);
        }
        let entry = self.used_kind(&at_load);
        if !MEASURED.get() || count != 8 || entry.is_some_and(|e| e.kind != ResourceType::Srv) {
            return Err(ONLY_DATA);
        }
        Ok(Some(Measured {
            first: 0,
            src: at_load,
            props: (TEXTURE_2D, 0x409),
            texture: Some(TEXTURE_2D),
            uav: false,
            entry,
            unused: false,
        }))
    }

    fn view_by_use(
        &mut self,
        inst: &Inst,
        site: Site,
        user: Site,
        first: u8,
    ) -> Result<Measured<'a>, Why> {
        let p = self.x.p;
        let consumer = &p.blocks[user.0].insts[user.1];
        let name = consumer.name();
        let src = Source::Loaded { load: site, first };
        let entry = self.used_kind(&src);
        let entry_is = |kind: ResourceType| entry.is_some_and(|e| e.kind == kind);
        let uav = name.contains("store") || name.contains("atomic") || entry_is(ResourceType::Uav);
        let view = if uav { 0x1000 } else { 0 };
        let (props, texture) = match consumer.fields {
            Fields::Image { .. } if name.starts_with("image_bvh") => ((11, 0), None),
            Fields::Image { dim, .. } => {
                let kind = image_kind(dim).ok_or("an image dimension (cube or MSAA)")?;
                ((kind | view, 0x409), Some(kind))
            }
            Fields::Buffer { .. } => {
                let typed = name.starts_with("buffer_load_format")
                    || name.starts_with("buffer_store_format");
                let props = if !typed {
                    (11 | view, 0)
                } else if self.half_place(&src, consumer).is_some() {
                    (10 | view, 0x405)
                } else {
                    (10 | view, 0x409)
                };
                if entry_is(ResourceType::Cbv) {
                    self.mark_stale(inst);
                    return Err(CONSTANT_BUFFER_READ);
                }
                (props, None)
            }
            Fields::Smem { .. } if entry_is(ResourceType::Srv) => ((11, 0), None),
            Fields::Smem { .. } => {
                self.mark_stale(inst);
                return Err(CONSTANT_BUFFER_READ);
            }
            _ => return Err(NOT_READ),
        };
        Ok(Measured {
            first,
            src,
            props,
            texture,
            uav,
            entry,
            unused: false,
        })
    }

    fn measure_descriptor(
        &mut self,
        inst: &Inst,
        site: Site,
        code: u8,
        view: &Measured<'a>,
    ) -> Result<Vec<(u32, V)>, Why> {
        self.note_slot(&view.src);
        let h = match view.texture {
            None => self.size_handle(site, &view.src, view.props)?,
            Some(_) => self.handle(site, &view.src, false, view.props)?,
        };
        let i32t = self.s.t.i32;
        let dimensions = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
        let level = if view.texture.is_some() && !view.uav {
            self.s.m.i32(0)
        } else {
            self.s.m.undef(i32t)
        };
        let sizes = self.s.op(
            self.cur,
            "getDimensions",
            Attr::ReadOnly,
            dimensions,
            72,
            &[h, level],
        );
        match view.texture {
            Some(kind) => Ok(self.image_descriptor_words(sizes, kind, view.uav)),
            None => self.buffer_descriptor_words(inst, site, code, view, sizes),
        }
    }

    fn image_descriptor_words(&mut self, sizes: V, kind: u32, uav: bool) -> Vec<(u32, V)> {
        let c = self.cur;
        let one = self.s.m.i32(1);
        let width = self.s.m.extract(c, sizes, 0);
        let (height, depth) = match kind {
            TEXTURE_1D => (one, one),
            TEXTURE_2D => (self.s.m.extract(c, sizes, 1), one),
            TEXTURE_1D_ARRAY => (one, self.s.m.extract(c, sizes, 1)),
            _ => {
                let height = self.s.m.extract(c, sizes, 1);
                (height, self.s.m.extract(c, sizes, 2))
            }
        };
        let levels = if uav {
            one
        } else {
            self.s.m.extract(c, sizes, 3)
        };
        let [width, height, depth, levels] =
            [width, height, depth, levels].map(|size| self.s.m.bin(c, Bin::Sub, size, one));
        let [at_30, at_2, at_14, at_16, low_14] = [30, 2, 14, 16, 0x3FFF].map(|k| self.s.m.i32(k));
        let word1 = self.s.m.bin(c, Bin::Shl, width, at_30);
        let width_high = self.s.m.bin(c, Bin::LShr, width, at_2);
        let width_high = self.s.m.bin(c, Bin::And, width_high, low_14);
        let height_bits = self.s.m.bin(c, Bin::Shl, height, at_14);
        let word2 = self.s.m.bin(c, Bin::Or, width_high, height_bits);
        let fixed = self.s.m.i32(0xFAC | image_type(kind) << 28);
        let last_level = self.s.m.bin(c, Bin::Shl, levels, at_16);
        let word3 = self.s.m.bin(c, Bin::Or, fixed, last_level);
        vec![(1, word1), (2, word2), (3, word3), (4, depth)]
    }

    fn buffer_descriptor_words(
        &mut self,
        inst: &Inst,
        site: Site,
        code: u8,
        view: &Measured<'a>,
        sizes: V,
    ) -> Result<Vec<(u32, V)>, Why> {
        let raw = view.props.0 & 0xFF == 11;
        let mut records = self.s.m.extract(self.cur, sizes, 0);
        if raw && let Some(shift) = self.view_shift(&view.src)? {
            let c = self.cur;
            let i32t = self.s.t.i32;
            let larger = self
                .s
                .op(c, "binary.i32", Attr::ReadNone, i32t, 39, &[records, shift]);
            records = self.s.m.bin(c, Bin::Sub, larger, shift);
        }
        let stride = view.entry.map_or(0, |e| e.stride);
        if raw && stride > 1 {
            let stride = self.s.m.i32(stride);
            records = self.s.m.bin(self.cur, Bin::UDiv, records, stride);
        }
        let mut made = vec![(2, records)];
        let first = code.wrapping_add(view.first);
        let computed = [first, first.wrapping_add(1)]
            .into_iter()
            .filter_map(|reg| inst.write(Reg::S(reg)))
            .any(|v| self.computed_with(v, COPY_DEPTH));
        if view.first == 0
            && (computed || view.unused)
            && let Some((low, high)) = self.view_address(site, computed)
        {
            made.extend([(0, low), (1, high)]);
        }
        Ok(made)
    }

    fn descriptor_use(&self, load: Site) -> Option<(Site, u8)> {
        let p = self.x.p;
        let mut any = None;
        for d in &self.x.res.descriptors {
            if d.role != Role::Resource {
                continue;
            }
            let Some(first) = d.source.leaves().into_iter().find_map(|leaf| match *leaf {
                Source::Loaded { load: from, first } if from == load => Some(first),
                _ => None,
            }) else {
                continue;
            };
            if !matches!(
                p.blocks[d.site.0].insts[d.site.1].fields,
                Fields::Smem { .. }
            ) {
                return Some((d.site, first));
            }
            any.get_or_insert((d.site, first));
        }
        any
    }

    fn twin_descriptor_use(&self, site: Site, inst: &Inst) -> Option<(Site, u8)> {
        let address = self.scalar.get(&site)?;
        let p = self.x.p;
        self.x
            .res
            .scalar
            .iter()
            .filter(|&&(other, at)| {
                other != site
                    && at == *address
                    && p.blocks[other.0].insts[other.1].name() == inst.name()
            })
            .find_map(|&(other, _)| self.descriptor_use(other))
    }

    fn loads_a_sampler(&self, site: Site) -> bool {
        self.x.res.descriptors.iter().any(|d| {
            d.role == Role::Sampler
                && d.source
                    .leaves()
                    .into_iter()
                    .any(|leaf| matches!(*leaf, Source::Loaded { load, .. } if load == site))
        })
    }

    fn mark_stale(&mut self, inst: &Inst) {
        self.stale
            .extend(inst.writes.iter().map(|&(_, written)| written));
    }

    fn leave_descriptor_dword(&mut self, inst: &Inst, reg: Reg) {
        if let Some(written) = inst.write(reg) {
            self.vals.insert(written, Val::Missing(VALUELESS));
            self.stale.insert(written);
        }
    }
}

fn image_kind(dim: u8) -> Option<u32> {
    match dim {
        0 => Some(TEXTURE_1D),
        1 => Some(TEXTURE_2D),
        2 => Some(TEXTURE_3D),
        4 => Some(TEXTURE_1D_ARRAY),
        5 => Some(TEXTURE_2D_ARRAY),
        _ => None,
    }
}

fn image_type(kind: u32) -> u32 {
    match kind {
        TEXTURE_1D => 8,
        TEXTURE_2D => 9,
        TEXTURE_3D => 10,
        TEXTURE_1D_ARRAY => 12,
        _ => 13,
    }
}
