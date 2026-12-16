// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Lower, Why};
use crate::emit::bitcode::{Bin, V, pred};
use crate::gfx10::{Dpp, Fields, Operand};
use crate::ir::{Inst, Reg};

const DPP_OPERAND: Why = "a DPP operand";

#[derive(Clone, Copy)]
enum Pattern {
    Eight(u32),
    Quad(u32),
    RowLeft(u32),
    RowRight(u32),
    RowRotate(u32),
    Flip(u32),
    RowShare(u32),
}

impl Pattern {
    fn of(d: Dpp) -> Option<Self> {
        let ctrl = match d {
            Dpp::Lanes { sel, .. } => return Some(Self::Eight(sel)),
            Dpp::Row { ctrl, .. } => u32::from(ctrl),
        };
        let n = ctrl & 15;
        Some(match ctrl {
            0x000..=0x0FF => Self::Quad(ctrl),
            0x101..=0x10F => Self::RowLeft(n),
            0x111..=0x11F => Self::RowRight(n),
            0x121..=0x12F => Self::RowRotate(n),
            0x140 => Self::Flip(15),
            0x141 => Self::Flip(7),
            0x150..=0x15F => Self::RowShare(n),
            0x160..=0x16F => Self::Flip(n),
            _ => return None,
        })
    }
}

fn quad_pick(ctrl: u32) -> [u32; 4] {
    [0, 1, 2, 3].map(|p| ctrl >> (2 * p) & 3)
}

impl Lower<'_> {
    pub(super) fn dpp(&mut self, inst: &Inst, d: Dpp) -> Result<(V, Option<V>), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("DPP outside the vector ALU")
        };
        let Some(&Operand::Vector { reg, .. }) = v.src.first() else {
            return Err(DPP_OPERAND);
        };
        let read = inst.read(Reg::V(reg)).ok_or(DPP_OPERAND)?;
        let x = self.i32_of(read)?;
        let quad = match d {
            Dpp::Row { ctrl, .. } if ctrl <= 0xFF => Some(u32::from(ctrl)),
            _ => None,
        };
        let mesh_quad = self.s.mesh.is_some() && quad.is_some();
        if !mesh_quad {
            self.allow_cross_lane(quad.is_some())?;
        }
        let pixel_pick = quad.filter(|_| self.s.pixel).map(quad_pick);
        let masks = match d {
            Dpp::Row {
                row_mask,
                bank_mask,
                ..
            } if row_mask != 0xF || bank_mask != 0xF => Some((row_mask, bank_mask)),
            _ => None,
        };
        if let (Some(pick), None) = (pixel_pick, masks) {
            return Ok((self.quad_read(x, pick), None));
        }

        let c = self.cur;
        let lane = self.lane_index();
        let row_start = self.s.m.i32(0xFFFF_FFF0);
        let in_row = self.s.m.i32(15);
        let row = self.s.m.bin(c, Bin::And, lane, row_start);
        let position = self.s.m.bin(c, Bin::And, lane, in_row);
        let pattern = Pattern::of(d).ok_or("a DPP lane pattern")?;
        let (source, inside) = self.dpp_source(pattern, lane, row, position);

        let mut r = if let Some(pick) = pixel_pick {
            self.quad_read(x, pick)
        } else if mesh_quad {
            self.quad_read_at(x, source)
        } else {
            self.read_lane(x, source)
        };
        let mut enable = None;
        if let Some(inside) = inside {
            if matches!(
                d,
                Dpp::Row {
                    bound_ctrl: true,
                    ..
                }
            ) {
                let zero = self.s.m.i32(0);
                r = self.s.m.select(c, inside, r, zero);
            } else {
                enable = Some(inside);
            }
        }
        if let Some((row_mask, bank_mask)) = masks {
            let on = self.dpp_mask_bit(lane, row_mask, bank_mask);
            enable = Some(match enable {
                Some(e) => self.s.m.bin(c, Bin::And, e, on),
                None => on,
            });
        }
        Ok((r, enable))
    }

    fn dpp_source(&mut self, pattern: Pattern, lane: V, row: V, position: V) -> (V, Option<V>) {
        let c = self.cur;
        match pattern {
            Pattern::Eight(sel) => {
                let [field, start, width] = [7, 0xFFFF_FFF8, 3].map(|k| self.s.m.i32(k));
                (
                    self.dpp_picked_lane(lane, sel, (field, start), (Bin::Mul, width)),
                    None,
                )
            }
            Pattern::Quad(ctrl) => {
                let [field, width, start] = [3, 1, 0xFFFF_FFFC].map(|k| self.s.m.i32(k));
                (
                    self.dpp_picked_lane(lane, ctrl, (field, start), (Bin::Shl, width)),
                    None,
                )
            }
            Pattern::RowLeft(n) => {
                let places = self.s.m.i32(n);
                let source = self.s.m.bin(c, Bin::Add, lane, places);
                let room = self.s.m.i32(16 - n);
                let inside = self.s.m.cmp(c, pred::IULT, position, room);
                (source, Some(inside))
            }
            Pattern::RowRight(n) => {
                let places = self.s.m.i32(n);
                let source = self.s.m.bin(c, Bin::Sub, lane, places);
                let inside = self.s.m.cmp(c, pred::IUGE, position, places);
                (source, Some(inside))
            }
            Pattern::RowRotate(n) => {
                let places = self.s.m.i32(n);
                let back = self.s.m.bin(c, Bin::Sub, position, places);
                let in_row = self.s.m.i32(15);
                let around = self.s.m.bin(c, Bin::And, back, in_row);
                (self.s.m.bin(c, Bin::Or, row, around), None)
            }
            Pattern::Flip(bits) => {
                let flipped = self.s.m.i32(bits);
                (self.s.m.bin(c, Bin::Xor, lane, flipped), None)
            }
            Pattern::RowShare(n) => {
                let shared = self.s.m.i32(n);
                (self.s.m.bin(c, Bin::Or, row, shared), None)
            }
        }
    }

    fn dpp_picked_lane(&mut self, lane: V, table: u32, masks: (V, V), scale: (Bin, V)) -> V {
        let ((field, start), (op, width)) = (masks, scale);
        let c = self.cur;
        let place = self.s.m.bin(c, Bin::And, lane, field);
        let shift = self.s.m.bin(c, op, place, width);
        let table = self.s.m.i32(table);
        let picked = self.s.m.bin(c, Bin::LShr, table, shift);
        let picked = self.s.m.bin(c, Bin::And, picked, field);
        let group = self.s.m.bin(c, Bin::And, lane, start);
        self.s.m.bin(c, Bin::Or, group, picked)
    }

    fn dpp_mask_bit(&mut self, lane: V, row_mask: u8, bank_mask: u8) -> V {
        let c = self.cur;
        let [four, two, three] = [4, 2, 3].map(|k| self.s.m.i32(k));
        let m = &mut self.s.m;
        let [row, bank] = [four, two].map(|at| {
            let moved = m.bin(c, Bin::LShr, lane, at);
            m.bin(c, Bin::And, moved, three)
        });
        let masks = [row_mask, bank_mask].map(|k| m.i32(u32::from(k)));
        let [row_on, bank_on] =
            [(masks[0], row), (masks[1], bank)].map(|(mask, n)| m.bin(c, Bin::LShr, mask, n));
        let both = m.bin(c, Bin::And, row_on, bank_on);
        let [one, zero] = [1, 0].map(|k| m.i32(k));
        let bit = m.bin(c, Bin::And, both, one);
        m.cmp(c, pred::NE, bit, zero)
    }
}
