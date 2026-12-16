// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::slice;

use super::Error;
use super::facts::LaneSet;

const SLOTS: u32 = 1 << 16;
const STATE_FLOOR: u32 = 1 << 24;
const BYTES_PER_ROUND: u32 = 8;
const QUIET_ROUNDS: u32 = 3;
const MAX_LANES: usize = 16;
const RESETS: u8 = 0x10;
const LONG_LENGTH: u8 = 0x20;

#[derive(Clone, Copy)]
pub(super) struct Model {
    starts: [u32; 8],
    weights: [u32; 9],
    inverses: [u64; 9],
}

impl Model {
    pub(super) fn read(words: [u16; 9], group: usize) -> Result<Model, Error> {
        let mut model = Model { starts: [SLOTS; 8], weights: [0; 9], inverses: [0; 9] };
        let mut next = 0u32;
        for (bucket, &weight) in words.iter().enumerate().take(group + 2) {
            if weight == 0 {
                return Err(Error("a model has an empty bucket"));
            }
            let weight = u32::from(weight);
            if bucket > 0 {
                model.starts[bucket - 1] = next;
            }
            model.weights[bucket] = weight;
            model.inverses[bucket] = (1u64 << 32).div_ceil(u64::from(weight));
            next += weight << bucket.saturating_sub(1);
        }
        if next != SLOTS {
            return Err(Error("a model does not tile 65536"));
        }
        model.weights[0] -= 1;
        Ok(model)
    }

    #[inline]
    fn decode(&self, x: u32) -> (u8, u32) {
        let slot = x & (SLOTS - 1);
        let high = x >> 16;
        let bucket = self.starts.iter().filter(|&&start| start <= slot).count();
        if bucket == 0 {
            return (0, high.wrapping_mul(self.weights[0]).wrapping_add(slot.wrapping_sub(1)));
        }
        let offset = slot - self.starts[bucket - 1];
        let weight = self.weights[bucket];
        let quotient = ((u64::from(offset) * self.inverses[bucket]) >> 32) as u32;
        let symbol = (1u32 << (bucket - 1)) + quotient;
        let state = high.wrapping_mul(weight).wrapping_add(offset - quotient * weight);
        (symbol as u8, state)
    }
}

pub(super) struct Records {
    symbols: Vec<u8>,
    len: usize,
}

impl Records {
    pub(super) fn each(&self) -> slice::ChunksExact<'_, u8> {
        self.symbols.chunks_exact(self.len)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Header,
    Length,
    LengthHigh,
    Payload,
}

#[derive(Clone, Copy)]
struct Fragment {
    model: u8,
    resets: bool,
    long: bool,
    left: u32,
}

impl Fragment {
    #[inline]
    fn open(width: u8, byte: u8) -> Fragment {
        Fragment {
            model: (width - (byte >> 6)) * 16 + (byte & 15),
            resets: byte & RESETS != 0,
            long: byte & LONG_LENGTH != 0,
            left: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Lane {
    width: u8,
    stage: Stage,
    fragment: Fragment,
    state: u32,
    held: Option<u8>,
    symbol: Option<u8>,
    wants_byte: bool,
    blocked: bool,
}

impl Lane {
    fn new(width: u8) -> Lane {
        Lane {
            width,
            stage: Stage::Header,
            fragment: Fragment { model: 0, resets: false, long: false, left: 0 },
            state: 0,
            held: None,
            symbol: None,
            wants_byte: true,
            blocked: false,
        }
    }

    fn take_turn(&mut self, models: &[Model], dealer: &mut Dealer<'_>, given: bool) -> Option<u8> {
        let round_spent = dealer.round_spent();
        if !self.blocked {
            self.step(models);
        }
        let parked = given && self.symbol.is_some();
        if self.wants_byte
            && !parked
            && let Some(byte) = dealer.deal()
        {
            self.held = Some(byte);
        }
        self.blocked = parked || (self.wants_byte && round_spent);
        if self.blocked { None } else { self.symbol.take() }
    }

    #[inline]
    fn step(&mut self, models: &[Model]) {
        if self.stage == Stage::Payload {
            self.feed(models);
        } else if let Some(byte) = self.held.take() {
            self.wants_byte = true;
            self.stage = self.frame(byte);
        }
    }

    #[inline]
    fn frame(&mut self, byte: u8) -> Stage {
        let fragment = &mut self.fragment;
        match self.stage {
            Stage::Header => {
                *fragment = Fragment::open(self.width, byte);
                Stage::Length
            }
            Stage::Length if fragment.long => {
                fragment.left = u32::from(byte);
                Stage::LengthHigh
            }
            Stage::Length => {
                fragment.left = u32::from(byte) + 1;
                Stage::Payload
            }
            _ => {
                fragment.left = ((u32::from(byte) << 8) | fragment.left) + 257;
                Stage::Payload
            }
        }
    }

    #[inline]
    fn feed(&mut self, models: &[Model]) {
        let fragment = &mut self.fragment;
        let mut x = self.state;
        if x < STATE_FLOOR
            && let Some(byte) = self.held.take()
        {
            fragment.left = fragment.left.wrapping_sub(1);
            x = (x << 8) | u32::from(byte);
        }
        self.wants_byte = fragment.left != 0 && self.held.is_none();
        if x > STATE_FLOOR {
            let (symbol, next) = models[usize::from(fragment.model)].decode(x);
            self.state = next;
            self.symbol = Some(symbol);
        } else if fragment.left != 0 {
            self.state = x;
        } else {
            self.stage = Stage::Header;
            self.wants_byte = self.held.is_none();
            if fragment.resets {
                self.state = 0;
            }
        }
    }
}

struct Dealer<'a> {
    bytes: slice::Iter<'a, u8>,
    dealt: u32,
}

impl Dealer<'_> {
    fn round_spent(&self) -> bool {
        self.dealt >= BYTES_PER_ROUND
    }

    fn deal(&mut self) -> Option<u8> {
        if self.round_spent() {
            return None;
        }
        let byte = *self.bytes.next()?;
        self.dealt += 1;
        Some(byte)
    }
}

struct Position {
    passed: usize,
    first: usize,
    given: u32,
    everyone: u32,
    per_block: usize,
    record: usize,
}

impl Position {
    fn has_given(&self, lane: usize) -> bool {
        self.given & (1 << lane) != 0
    }

    fn put(&mut self, symbols: &mut [u8], lane: usize, symbol: u8) {
        symbols[self.first + lane * self.per_block] = symbol;
        self.given |= 1 << lane;
    }

    fn advance(&mut self) -> bool {
        if self.given != self.everyone {
            return false;
        }
        self.passed += 1;
        self.first += if self.passed.is_multiple_of(self.per_block) { self.record - self.per_block + 1 } else { 1 };
        self.given = 0;
        true
    }
}

pub(super) fn unpack(set: &LaneSet, src: &[u8], blocks: usize, models: &[Model]) -> Result<Records, Error> {
    let record = set.count * set.per_block;
    let mut symbols = vec![0u8; blocks * record];
    let mut all_lanes = [Lane::new(0); MAX_LANES];
    for (lane, &width) in all_lanes.iter_mut().zip(&set.widths) {
        lane.width = width;
    }
    let lanes = &mut all_lanes[..set.count];
    let mut position = Position {
        passed: 0,
        first: 0,
        given: 0,
        everyone: (1 << set.count) - 1,
        per_block: set.per_block,
        record,
    };
    let mut dealer = Dealer { bytes: src.iter(), dealt: 0 };
    let mut quiet = 0;
    while position.passed < blocks * set.per_block {
        dealer.dealt = 0;
        let mut moved = false;
        for (j, lane) in lanes.iter_mut().enumerate() {
            if let Some(symbol) = lane.take_turn(models, &mut dealer, position.has_given(j)) {
                position.put(&mut symbols, j, symbol);
                moved = true;
            }
        }
        moved |= position.advance();
        quiet = if moved || dealer.dealt > 0 { 0 } else { quiet + 1 };
        if quiet > QUIET_ROUNDS {
            return Err(Error("the stream ends early or is corrupt"));
        }
    }
    Ok(Records { symbols, len: record })
}

pub(super) fn unpack_fast(set: &LaneSet, src: &[u8], blocks: usize, models: &[Model]) -> Result<Records, Error> {
    let per_block = set.per_block;
    let record = set.count * per_block;
    let mut symbols = vec![0u8; blocks * record];
    let mut all_lanes = [Lane::new(0); MAX_LANES];
    for (lane, &width) in all_lanes.iter_mut().zip(&set.widths) {
        lane.width = width;
    }
    let lanes = &mut all_lanes[..set.count];
    let everyone: u32 = (1 << set.count) - 1;
    let positions = blocks * per_block;
    let mut passed = 0usize;
    let mut first = 0usize;
    let mut given = 0u32;
    let mut next = 0usize;
    let mut quiet = 0u32;
    while passed < positions {
        let mut dealt = 0u32;
        let mut moved = false;
        for (j, lane) in lanes.iter_mut().enumerate() {
            let gave = given & (1 << j) != 0;
            if lane.blocked && gave && lane.symbol.is_some() {
                continue;
            }
            let round_spent = dealt >= BYTES_PER_ROUND;
            if !lane.blocked {
                lane.step(models);
            }
            let parked = gave && lane.symbol.is_some();
            if lane.wants_byte
                && !parked
                && !round_spent
                && let Some(&byte) = src.get(next)
            {
                lane.held = Some(byte);
                next += 1;
                dealt += 1;
            }
            lane.blocked = parked || (lane.wants_byte && round_spent);
            if !lane.blocked
                && let Some(symbol) = lane.symbol.take()
            {
                symbols[first + j * per_block] = symbol;
                given |= 1 << j;
                moved = true;
            }
        }
        if given == everyone {
            passed += 1;
            first += if passed.is_multiple_of(per_block) { record - per_block + 1 } else { 1 };
            given = 0;
            moved = true;
        }
        quiet = if moved || dealt > 0 { 0 } else { quiet + 1 };
        if quiet > QUIET_ROUNDS {
            return Err(Error("the stream ends early or is corrupt"));
        }
    }
    Ok(Records { symbols, len: record })
}
