// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::gfx10::Dpp;

const QUAD_PERM_LAST: u16 = 0x0FF;
const ROW_SHL: u16 = 0x100;
const ROW_SHR: u16 = 0x110;
const ROW_ROR: u16 = 0x120;
const ROW_MIRROR: u16 = 0x140;
const ROW_HALF_MIRROR: u16 = 0x141;
const ROW_SHARE: u16 = 0x150;
const ROW_XMASK: u16 = 0x160;

const ROW: usize = 16;

#[derive(Debug, Clone, Copy)]
pub(super) enum Route {
    Row {
        moves: RowMove,
        rows: u8,
        banks: u8,
        bound: bool,
    },
    Eight(u32),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum RowMove {
    Quad(u16),
    Left(usize),
    Right(usize),
    Rotate(usize),
    Mirror,
    HalfMirror,
    Share(usize),
    Xmask(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fetch {
    Lane(usize),
    Zero,
    Skip,
}

impl Route {
    pub(super) fn decode(dpp: Dpp) -> Option<Route> {
        let (ctrl, row_mask, bank_mask, bound) = match dpp {
            Dpp::Lanes { sel, .. } => return Some(Route::Eight(sel)),
            Dpp::Row {
                ctrl,
                row_mask,
                bank_mask,
                bound_ctrl,
                ..
            } => (ctrl, row_mask, bank_mask, bound_ctrl),
        };
        let n = usize::from(ctrl % 16);
        let moves = match (ctrl, ctrl - ctrl % 16) {
            (0..=QUAD_PERM_LAST, _) => RowMove::Quad(ctrl),
            (ROW_MIRROR, _) => RowMove::Mirror,
            (ROW_HALF_MIRROR, _) => RowMove::HalfMirror,
            (_, ROW_SHL) if n > 0 => RowMove::Left(n),
            (_, ROW_SHR) if n > 0 => RowMove::Right(n),
            (_, ROW_ROR) if n > 0 => RowMove::Rotate(n),
            (_, ROW_SHARE) => RowMove::Share(n),
            (_, ROW_XMASK) => RowMove::Xmask(n),
            _ => return None,
        };
        Some(Route::Row {
            moves,
            rows: row_mask,
            banks: bank_mask,
            bound,
        })
    }

    pub(super) fn fetch(self, lane: usize) -> Fetch {
        match self {
            Route::Eight(sel) => {
                let pick = (sel >> (3 * (lane % 8))) as usize % 8;
                Fetch::Lane(lane - lane % 8 + pick)
            }
            Route::Row {
                moves,
                rows,
                banks,
                bound,
            } => {
                let row_on = ((rows >> (lane / ROW % 4)) & 1) != 0;
                let bank_on = ((banks >> (lane % ROW / 4)) & 1) != 0;
                if !(row_on && bank_on) {
                    return Fetch::Skip;
                }
                match moves.source(lane) {
                    Some(from) => Fetch::Lane(from),
                    None if bound => Fetch::Zero,
                    None => Fetch::Skip,
                }
            }
        }
    }
}

impl RowMove {
    fn source(self, lane: usize) -> Option<usize> {
        let (start, at) = (lane - lane % ROW, lane % ROW);
        let position = match self {
            RowMove::Quad(sel) => at - at % 4 + (usize::from(sel) >> (2 * (at % 4))) % 4,
            RowMove::Left(n) if at + n < ROW => at + n,
            RowMove::Left(_) => return None,
            RowMove::Right(n) => at.checked_sub(n)?,
            RowMove::Rotate(n) => (at + ROW - n) % ROW,
            RowMove::Mirror => ROW - 1 - at,
            RowMove::HalfMirror => at - at % 8 + (7 - at % 8),
            RowMove::Share(n) => n,
            RowMove::Xmask(n) => at ^ n,
        };
        Some(start + position)
    }
}

pub(super) fn exchange(select: u64, lane: usize) -> usize {
    let position = (select >> (4 * (lane % ROW))) as usize % ROW;
    let other_row = ((lane / ROW) ^ 1) * ROW;
    other_row + position
}
