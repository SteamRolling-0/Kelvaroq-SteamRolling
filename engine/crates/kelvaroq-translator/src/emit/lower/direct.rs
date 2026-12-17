// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::Lower;
use crate::emit::shader::{DIRECT_CBVS, DIRECT_ROWS_MAX, USER_DIRECT_ROWS};
use crate::gfx10::{Fields, NULL, Operand};
use crate::native::{ResourceType, RootType};
use crate::resource::{CODE, MEMORY, Site, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Direct {
    pub(super) register: u32,
    pub(super) end: u32,
}

const CBV_BYTES: u32 = 65536;
// Leave room for the row-bias window used by direct CBV reads.
const READ_END: u32 = CBV_BYTES - 16 * DIRECT_ROWS_MAX;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_DIRECT_BINDINGS")
            .is_none_or(|v| v.to_str().map(str::trim) != Some("0"))
    })
}

impl Lower<'_> {
    /// Identifies a fixed descriptor-table entry, excluding dynamic and
    /// per-lane addresses. The resulting key is (descriptor-heap slot, dword).
    pub(super) fn table_place(&self, src: &Source) -> Option<(u8, u32)> {
        let Source::Loaded { load, first } = src else {
            return None;
        };
        if self.x.res.waterfall.loads.contains(load) {
            return None;
        }
        let address = self.scalar.get(load)?;
        if address.dynamic.is_some() {
            return None;
        }
        if matches!(address.param, CODE | MEMORY) {
            return None;
        }
        let root = self.x.native.layout.get(address.param)?;
        if root.root != RootType::Table {
            return None;
        }
        let dword = address.offset.checked_div(4)?.checked_add(u32::from(*first))?;
        Some((root.slot, dword))
    }

    pub(super) fn direct_places(&self) -> BTreeMap<(u8, u32), Direct> {
        if !enabled() {
            return BTreeMap::new();
        }

        // Any non-constant or unsafe read of an entry disqualifies that entry.
        let mut seen: BTreeMap<(u8, u32), (u32, u32, bool)> = BTreeMap::new();
        for (block, instructions) in self.x.p.blocks.iter().enumerate() {
            for (index, inst) in instructions.insts.iter().enumerate() {
                let Some(suffix) = inst.name().strip_prefix("s_buffer_load_dword") else {
                    continue;
                };
                let site: Site = (block, index);
                let Some(src) = self.descriptors.get(&(site, false)).copied() else {
                    continue;
                };
                let Some(place) = self.table_place(src) else {
                    continue;
                };

                let entry = seen.entry(place).or_insert((0, 0, true));
                entry.0 = entry.0.saturating_add(1);
                match self.direct_read_end(inst, site, src, suffix) {
                    Some(end) => entry.1 = entry.1.max(end),
                    None => entry.2 = false,
                }
            }
        }

        let mut candidates: Vec<((u8, u32), u32, u32)> = seen
            .into_iter()
            .filter(|(_, (_, end, safe))| *safe && *end > 0 && *end <= READ_END)
            .map(|(place, (loads, end, _))| (place, loads, end))
            .collect();

        // Prefer entries with the most constant-buffer loads. Break ties
        // deterministically so the same shader always receives the same map.
        candidates.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        candidates.truncate(DIRECT_CBVS);
        candidates.sort_unstable_by_key(|candidate| candidate.0);

        candidates
            .into_iter()
            .enumerate()
            .map(|(register, (place, _, end))| {
                (
                    place,
                    Direct {
                        register: register as u32,
                        end,
                    },
                )
            })
            .collect()
    }

    fn direct_read_end(
        &self,
        inst: &crate::ir::Inst,
        site: Site,
        src: &Source,
        suffix: &str,
    ) -> Option<u32> {
        let count = match suffix {
            "" => 1,
            "x2" => 2,
            "x4" => 4,
            "x8" => 8,
            "x16" => 16,
            _ => return None,
        };

        if self
            .scalar
            .get(&site)
            .is_some_and(|address| matches!(address.param, CODE | MEMORY))
        {
            return None;
        }

        let Source::Loaded { load, .. } = src else {
            return None;
        };
        if self.x.res.waterfall.loads.contains(load)
            || !matches!(self.used_kind(src), Some(used) if used.kind == ResourceType::Cbv)
        {
            return None;
        }

        let Fields::Smem {
            offset, soffset, ..
        } = &inst.fields
        else {
            return None;
        };
        if !matches!(soffset, Operand::Scalar { code: NULL, .. }) {
            return None;
        }

        u32::try_from(*offset).ok()?.checked_add(4 * count)
    }

    pub(super) fn direct_register(&self, src: &Source) -> Option<u32> {
        let Source::Loaded { load, .. } = src else {
            return None;
        };
        if self.x.res.waterfall.loads.contains(load) {
            return None;
        }
        let place = self.table_place(src)?;
        self.direct.get(&place).map(|direct| direct.register)
    }

    pub(super) fn direct_rows(&mut self, register: u32) -> crate::emit::bitcode::V {
        if let Some(rows) = self.direct_rows.get(register as usize).copied().flatten() {
            return rows;
        }

        let word = self.host_word(RootType::Other(USER_DIRECT_ROWS), 0, 0);
        let field = if register == 0 {
            word
        } else {
            let shift = self.s.m.i32(4 * register);
            self.s.m.bin(self.s.entry, crate::emit::bitcode::Bin::LShr, word, shift)
        };
        let mask = self.s.m.i32(DIRECT_ROWS_MAX);
        let rows = self
            .s
            .m
            .bin(self.s.entry, crate::emit::bitcode::Bin::And, field, mask);
        if let Some(slot) = self.direct_rows.get_mut(register as usize) {
            *slot = Some(rows);
        }
        rows
    }

    pub(super) fn direct_cbvs(&self) -> Vec<(u8, u32, u32)> {
        let mut result: Vec<(u32, (u8, u32, u32))> = self
            .direct
            .iter()
            .map(|(&(slot, dword), direct)| {
                (direct.register, (slot, dword / 8, direct.end))
            })
            .collect();
        result.sort_unstable_by_key(|entry| entry.0);
        result.into_iter().map(|entry| entry.1).collect()
    }
}
