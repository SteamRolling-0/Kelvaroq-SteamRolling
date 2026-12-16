// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use super::super::shader::{DIRECT_ROWS_MAX, USER_DIRECT_ROWS};
use super::{Bin, CODE, Fields, Lower, MEMORY, NULL, Operand, ResourceType, RootType, Source, V};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Direct {
    pub(super) register: u32,
    pub(super) end: u32,
}

const CBV_BYTES: u32 = 65536;

pub(super) const READ_END: u32 = CBV_BYTES - 16 * DIRECT_ROWS_MAX;

impl Lower<'_> {
    pub(super) fn direct_places(&self) -> BTreeMap<(u8, u32), Direct> {
        if !super::super::direct_bindings() {
            return BTreeMap::new();
        }
        let mut seen: BTreeMap<(u8, u32), (u32, u32, bool)> = BTreeMap::new();
        for (b, block) in self.x.p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                let name = inst.name();
                let Some(rest) = name.strip_prefix("s_buffer_load_dword") else {
                    continue;
                };
                let site = (b, i);
                let Some(src) = self.descriptors.get(&(site, false)).copied() else {
                    continue;
                };
                let Some(place) = self.table_place(src) else {
                    continue;
                };
                let end = self.direct_read_end(inst, site, src, rest);
                let e = seen.entry(place).or_insert((0, 0, true));
                e.0 += 1;
                match end {
                    Some(end) => e.1 = e.1.max(end),
                    None => e.2 = false,
                }
            }
        }
        let mut taken: Vec<((u8, u32), u32, u32)> = seen
            .into_iter()
            .filter(|&(_, (_, end, ok))| ok && end > 0 && end <= READ_END)
            .map(|(place, (loads, end, _))| (place, loads, end))
            .collect();
        taken.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        taken.truncate(super::super::shader::DIRECT_CBVS);
        taken.sort_by_key(|t| t.0);
        taken
            .into_iter()
            .enumerate()
            .map(|(k, (place, _, end))| (place, Direct { register: k as u32, end }))
            .collect()
    }

    fn direct_read_end(&self, inst: &crate::ir::Inst, site: super::Site, src: &Source, rest: &str) -> Option<u32> {
        let count: u32 = match rest {
            "" => 1,
            "x2" => 2,
            "x4" => 4,
            "x8" => 8,
            "x16" => 16,
            _ => return None,
        };
        if self.scalar.get(&site).is_some_and(|a| a.param == CODE || a.param == MEMORY) {
            return None;
        }
        let Source::Loaded { load, .. } = src else {
            return None;
        };
        if self.x.res.waterfall.loads.contains(load) {
            return None;
        }
        if !matches!(self.used_kind(src), Some(u) if u.kind == ResourceType::Cbv) {
            return None;
        }
        let Fields::Smem { offset, soffset, .. } = &inst.fields else {
            return None;
        };
        if !matches!(soffset, Operand::Scalar { code: NULL, .. }) {
            return None;
        }
        let first = u32::try_from(*offset).ok()?;
        first.checked_add(4 * count)
    }

    pub(super) fn direct_rows(&mut self, register: u32) -> V {
        if let Some(rows) = self.direct_rows.get(register as usize).copied().flatten() {
            return rows;
        }
        let word = self.host_word(RootType::Other(USER_DIRECT_ROWS), 0, 0);
        let entry = self.s.entry;
        let field = if register == 0 {
            word
        } else {
            let shift = self.s.m.i32(4 * register);
            self.s.m.bin(entry, Bin::LShr, word, shift)
        };
        let mask = self.s.m.i32(DIRECT_ROWS_MAX);
        let rows = self.s.m.bin(entry, Bin::And, field, mask);
        if let Some(place) = self.direct_rows.get_mut(register as usize) {
            *place = Some(rows);
        }
        rows
    }

    pub(super) fn direct_register(&self, src: &Source) -> Option<u32> {
        let Source::Loaded { load, .. } = src else {
            return None;
        };
        if self.x.res.waterfall.loads.contains(load) {
            return None;
        }
        let place = self.table_place(src)?;
        self.direct.get(&place).map(|d| d.register)
    }

    pub(super) fn direct_cbvs(&self) -> Vec<(u8, u32, u32)> {
        let mut out: Vec<(u32, (u8, u32, u32))> =
            self.direct.iter().map(|(&(slot, dword), d)| (d.register, (slot, dword / 8, d.end))).collect();
        out.sort_unstable_by_key(|o| o.0);
        out.into_iter().map(|o| o.1).collect()
    }
}
