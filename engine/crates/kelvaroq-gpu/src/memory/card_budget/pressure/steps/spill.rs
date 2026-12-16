// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const LEAST: u64 = 256 << 20;

pub(crate) fn on_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(crate) fn unexplained(shared: u64, placed: u64, in_place: u64) -> u64 {
    shared.saturating_sub(placed).saturating_sub(in_place)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spill {
    base: Option<u64>,
    held: bool,
}

impl Spill {
    pub(crate) const fn new() -> Spill {
        Spill {
            base: None,
            held: false,
        }
    }

    pub(crate) fn second(&mut self, unexplained: u64, used: u64, target: u64, ceiling: u64) -> u64 {
        if ceiling == 0 {
            *self = Spill::new();
            return 0;
        }
        if used >= ceiling {
            self.held = true;
        } else if used <= target {
            self.held = false;
        }
        let base = match self.base {
            Some(base) if self.held => base.min(unexplained),
            _ => unexplained,
        };
        self.base = Some(base);
        let moved = unexplained - base;
        if moved >= LEAST { moved } else { 0 }
    }

    pub(crate) fn held(&self) -> bool {
        self.held
    }
}
