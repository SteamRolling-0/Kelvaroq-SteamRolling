// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;

const SHADER_READS: [u16; 12] = [
    0x3FF, 0x1F7, 0x077, 0x1F7, 0x0F7, 0x3F7, 0x007, 0x037, 0x077, 0x077, 0x1F7, 0x037,
];

const UNORDERED_READS: [u16; 9] = [
    0x3FF, 0x1FF, 0x007, 0x01F, 0x00F, 0x03F, 0x003, 0x00F, 0x01F,
];

const ADDRESS_WORDS: u16 = 0b11 << 10;

const RESOURCE_PADDING: [usize; 2] = [1, 13];

pub(crate) fn read_words(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> ([u32; 14], [u32; 16]) {
    let mut r = *resource;
    for w in RESOURCE_PADDING {
        r[w] = 0;
    }
    let reads = if unordered { UNORDERED_READS.get(desc[1] as usize) } else { SHADER_READS.get(desc[1] as usize) };
    let keep = reads.copied().unwrap_or(0x3FF) | ADDRESS_WORDS;
    let mut d = [0u32; 16];
    for (w, word) in d.iter_mut().enumerate() {
        if keep & (1 << w) != 0 {
            *word = desc[w];
        }
    }
    (r, d)
}

pub(crate) const AGE_FRAMES: u64 = 3600;

pub(crate) const CAP: usize = 1 << 18;

pub(crate) const CLOCK_CAP: usize = 1 << 20;

pub(crate) const CAP_LEAST: usize = 1 << 12;

pub(crate) const LOOKS: usize = 8;

pub(crate) struct Ownerless {
    line: VecDeque<u32>,
    pub(crate) made: u64,
    pub(crate) aged: u64,
    pub(crate) spared: u64,
    pub(crate) most: usize,
}

impl Ownerless {
    pub(crate) const fn new() -> Self {
        Ownerless { line: VecDeque::new(), made: 0, aged: 0, spared: 0, most: 0 }
    }

    pub(crate) fn len(&self) -> usize {
        self.line.len()
    }

    pub(crate) fn bytes(&self) -> u64 {
        (self.line.capacity() * size_of::<u32>()) as u64
    }

    pub(crate) fn made(&mut self, i: u32) {
        self.line.push_back(i);
        self.made += 1;
        self.most = self.most.max(self.line.len());
    }

    pub(crate) fn clock(
        &mut self,
        cap: usize,
        mut referenced: impl FnMut(u32) -> bool,
        staged: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        if self.line.len() < cap {
            return None;
        }
        let mut first_unstaged = None;
        for offset in 0..self.line.len() {
            let &i = self.line.front()?;
            let hit = referenced(i);
            if !staged(i) {
                if !hit {
                    self.aged += 1;
                    return self.line.pop_front();
                }
                first_unstaged.get_or_insert(offset);
            }
            self.line.rotate_left(1);
            self.spared += 1;
        }
        self.line.rotate_left(first_unstaged.unwrap_or(0));
        self.aged += 1;
        self.line.pop_front()
    }

    pub(crate) fn past_cap(&mut self, cap: usize, now: u64, age: u64, last_read: impl Fn(u32) -> u64, out: &mut Vec<u32>) {
        for _ in 0..LOOKS {
            if self.line.len() <= cap {
                return;
            }
            let Some(i) = self.line.pop_front() else { return };
            if last_read(i).saturating_add(age) > now {
                self.line.push_back(i);
                self.spared += 1;
            } else {
                out.push(i);
                self.aged += 1;
            }
        }
    }
}
