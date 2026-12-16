// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;

const LEAF_BITS: u32 = 14;
const LEVEL_BITS: u32 = 9;
const LEAF_BLOCKS: usize = 1 << LEAF_BITS;
const LEAF_WORDS: usize = LEAF_BLOCKS / 64;
const LEVEL_SLOTS: usize = 1 << LEVEL_BITS;
const DIRECTORY_BLOCKS: usize = LEAF_BLOCKS * LEVEL_SLOTS;
pub(crate) const LIMIT: usize = DIRECTORY_BLOCKS * LEVEL_SLOTS;

type Leaf = [u64; LEAF_WORDS];
type Directory = [Option<Box<Leaf>>; LEVEL_SLOTS];
type Root = [Option<Box<Directory>>; LEVEL_SLOTS];

fn made<T>(slot: &mut Option<Box<T>>, make: impl FnOnce() -> T) -> &mut T {
    slot.get_or_insert_with(|| Box::new(make()))
}

fn bits_between(from: usize, to: usize) -> u64 {
    (u64::MAX << from) & (u64::MAX >> (64 - to))
}

fn leaf_pieces(first: usize, last: usize) -> impl Iterator<Item = (usize, usize, usize)> {
    let last = last.min(LIMIT);
    let leaves = if first < last {
        first / LEAF_BLOCKS..last.div_ceil(LEAF_BLOCKS)
    } else {
        0..0
    };
    leaves.map(move |leaf| {
        let base = leaf * LEAF_BLOCKS;
        let lo = first.max(base) - base;
        let hi = last.min(base + LEAF_BLOCKS) - base;
        (base, lo, hi)
    })
}

fn leaf_words(lo: usize, hi: usize) -> impl Iterator<Item = (usize, u64)> {
    (lo / 64..hi.div_ceil(64)).map(move |word| {
        let base = word * 64;
        let bits = bits_between(lo.max(base) - base, hi.min(base + 64) - base);
        (word, bits)
    })
}

fn each_bit(base: usize, mut bits: u64, each: &mut impl FnMut(usize)) {
    while bits != 0 {
        let bit = bits.trailing_zeros() as usize;
        bits ^= 1 << bit;
        each(base + bit);
    }
}

pub(crate) struct BlockBits {
    root: Option<Box<Root>>,
    count: usize,
}

impl Default for BlockBits {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockBits {
    pub(crate) const fn new() -> Self {
        Self {
            root: None,
            count: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    fn leaf(&self, block: usize) -> Option<&Leaf> {
        if block >= LIMIT {
            return None;
        }
        let leaf = block / LEAF_BLOCKS;
        let directory = self.root.as_ref()?[leaf / LEVEL_SLOTS].as_ref()?;
        directory[leaf % LEVEL_SLOTS].as_deref()
    }

    fn leaf_mut(&mut self, block: usize) -> Option<&mut Leaf> {
        if block >= LIMIT {
            return None;
        }
        let leaf = block / LEAF_BLOCKS;
        let directory = self.root.as_mut()?[leaf / LEVEL_SLOTS].as_mut()?;
        directory[leaf % LEVEL_SLOTS].as_deref_mut()
    }

    fn leaf_made(&mut self, block: usize) -> &mut Leaf {
        let leaf = block / LEAF_BLOCKS;
        let (at_root, at_directory) = (leaf / LEVEL_SLOTS, leaf % LEVEL_SLOTS);
        let root = made(&mut self.root, || [const { None }; LEVEL_SLOTS]);
        let directory = made(&mut root[at_root], || [const { None }; LEVEL_SLOTS]);
        made(&mut directory[at_directory], || [0; LEAF_WORDS])
    }

    pub(crate) fn contains(&self, block: usize) -> bool {
        let Some(leaf) = self.leaf(block) else {
            return false;
        };
        (leaf[block % LEAF_BLOCKS / 64] >> (block % 64)) & 1 != 0
    }

    pub(crate) fn insert(&mut self, block: usize) -> bool {
        if block >= LIMIT {
            return false;
        }
        let bit = 1u64 << (block % 64);
        let word = &mut self.leaf_made(block)[block % LEAF_BLOCKS / 64];
        let new = *word & bit == 0;
        *word |= bit;
        self.count += usize::from(new);
        new
    }

    pub(crate) fn remove(&mut self, block: usize) -> bool {
        let bit = 1u64 << (block % 64);
        let Some(leaf) = self.leaf_mut(block) else {
            return false;
        };
        let word = &mut leaf[block % LEAF_BLOCKS / 64];
        let had = *word & bit != 0;
        *word &= !bit;
        self.count -= usize::from(had);
        had
    }

    pub(crate) fn insert_span(&mut self, first: usize, last: usize) {
        for (base, lo, hi) in leaf_pieces(first, last) {
            let leaf = self.leaf_made(base);
            let mut added = 0;
            for (word, bits) in leaf_words(lo, hi) {
                added += (bits & !leaf[word]).count_ones() as usize;
                leaf[word] |= bits;
            }
            self.count += added;
        }
    }

    pub(crate) fn holds_all(&self, first: usize, last: usize) -> bool {
        if first >= last {
            return true;
        }
        if last > LIMIT || last - first > self.count {
            return false;
        }
        leaf_pieces(first, last).all(|(base, lo, hi)| {
            let Some(leaf) = self.leaf(base) else {
                return false;
            };
            let mut words = leaf_words(lo, hi);
            words.all(|(word, bits)| leaf[word] & bits == bits)
        })
    }

    fn visit(&self, first: usize, last: usize, mut hit: impl FnMut(usize, u64) -> bool) -> bool {
        if self.count == 0 {
            return false;
        }
        for (base, lo, hi) in leaf_pieces(first, last) {
            let Some(leaf) = self.leaf(base) else {
                continue;
            };
            for (word, bits) in leaf_words(lo, hi) {
                let held = leaf[word] & bits;
                if held != 0 && hit(base + word * 64, held) {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn walk(&self, first: usize, last: usize, mut each: impl FnMut(usize)) {
        self.visit(first, last, |base, bits| {
            each_bit(base, bits, &mut each);
            false
        });
    }

    #[cfg(test)]
    pub(crate) fn first_in(&self, first: usize, last: usize) -> Option<usize> {
        let mut found = None;
        self.visit(first, last, |base, bits| {
            found = Some(base + bits.trailing_zeros() as usize);
            true
        });
        found
    }

    pub(crate) fn take_span(
        &mut self,
        first: usize,
        last: usize,
        mut each: impl FnMut(usize),
    ) -> usize {
        let Some(root) = self.root.as_deref_mut() else {
            return 0;
        };
        let mut taken = 0;
        for (base, lo, hi) in leaf_pieces(first, last) {
            let leaf = base / LEAF_BLOCKS;
            let directory_slot = &mut root[leaf / LEVEL_SLOTS];
            let Some(directory) = directory_slot.as_deref_mut() else {
                continue;
            };
            let leaf_slot = &mut directory[leaf % LEVEL_SLOTS];
            let Some(words) = leaf_slot.as_deref_mut() else {
                continue;
            };
            for (word, bits) in leaf_words(lo, hi) {
                let held = words[word] & bits;
                words[word] &= !bits;
                taken += held.count_ones() as usize;
                each_bit(base + word * 64, held, &mut each);
            }
            if words.iter().all(|&word| word == 0) {
                *leaf_slot = None;
                if directory.iter().all(Option::is_none) {
                    *directory_slot = None;
                }
            }
        }
        self.count -= taken;
        taken
    }

    #[cfg(test)]
    pub(crate) fn nodes(&self) -> (usize, usize) {
        let mut nodes = (0, 0);
        for directory in self.root.iter().flat_map(|root| root.iter().flatten()) {
            nodes.0 += 1;
            nodes.1 += directory.iter().flatten().count();
        }
        nodes
    }
}

pub(crate) enum BlockSet {
    Tree(BTreeSet<usize>),
    Bits(BlockBits),
}

impl BlockSet {
    pub(crate) const fn tree() -> Self {
        Self::Tree(BTreeSet::new())
    }

    pub(crate) fn new(bits: bool) -> Self {
        if bits {
            Self::Bits(BlockBits::new())
        } else {
            Self::tree()
        }
    }

    pub(crate) fn is_bits(&self) -> bool {
        matches!(self, Self::Bits(_))
    }

    pub(crate) fn contains(&self, block: usize) -> bool {
        match self {
            Self::Tree(set) => set.contains(&block),
            Self::Bits(bits) => bits.contains(block),
        }
    }

    pub(crate) fn insert(&mut self, block: usize) -> bool {
        match self {
            Self::Tree(set) => set.insert(block),
            Self::Bits(bits) => bits.insert(block),
        }
    }

    pub(crate) fn remove(&mut self, block: usize) -> bool {
        match self {
            Self::Tree(set) => set.remove(&block),
            Self::Bits(bits) => bits.remove(block),
        }
    }

    pub(crate) fn insert_span(&mut self, first: usize, last: usize) {
        match self {
            Self::Tree(set) => set.extend(first..last),
            Self::Bits(bits) => bits.insert_span(first, last),
        }
    }

    pub(crate) fn holds_all(&self, first: usize, last: usize) -> bool {
        match self {
            Self::Tree(set) => set.range(first..last).count() == last - first,
            Self::Bits(bits) => bits.holds_all(first, last),
        }
    }

    pub(crate) fn listed(&self, first: usize, last: usize) -> Vec<usize> {
        match self {
            Self::Tree(set) => set.range(first..last).copied().collect(),
            Self::Bits(bits) => {
                let mut listed = Vec::new();
                bits.walk(first, last, |block| listed.push(block));
                listed
            }
        }
    }

    pub(crate) fn take_span(
        &mut self,
        first: usize,
        last: usize,
        mut each: impl FnMut(usize),
    ) -> usize {
        match self {
            Self::Tree(set) => {
                let listed: Vec<usize> = set.range(first..last).copied().collect();
                for &block in &listed {
                    set.remove(&block);
                    each(block);
                }
                listed.len()
            }
            Self::Bits(bits) => bits.take_span(first, last, each),
        }
    }

    pub(crate) fn clear_span(&mut self, first: usize, last: usize) -> usize {
        self.take_span(first, last, |_| {})
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Tree(set) => set.len(),
            Self::Bits(bits) => bits.len(),
        }
    }

    #[cfg(test)]
    pub(crate) fn first_in(&self, first: usize, last: usize) -> Option<usize> {
        match self {
            Self::Tree(set) => set.range(first..last).next().copied(),
            Self::Bits(bits) => bits.first_in(first, last),
        }
    }
}

pub(crate) enum FewBlocks {
    Held(usize, [usize; 2]),
    Spilled(Vec<usize>),
}

impl Default for FewBlocks {
    fn default() -> Self {
        Self::Held(0, [0; 2])
    }
}

impl FewBlocks {
    pub(crate) fn as_slice(&self) -> &[usize] {
        match self {
            Self::Held(count, blocks) => &blocks[..*count],
            Self::Spilled(blocks) => blocks.as_slice(),
        }
    }

    pub(crate) fn insert(&mut self, block: usize) -> bool {
        let Err(at) = self.as_slice().binary_search(&block) else {
            return false;
        };
        match self {
            Self::Held(count, blocks) if *count < blocks.len() => {
                blocks.copy_within(at..*count, at + 1);
                blocks[at] = block;
                *count += 1;
            }
            Self::Held(_, blocks) => {
                let mut spilled = blocks.to_vec();
                spilled.insert(at, block);
                *self = Self::Spilled(spilled);
            }
            Self::Spilled(blocks) => blocks.insert(at, block),
        }
        true
    }

    pub(crate) fn remove(&mut self, block: usize) -> bool {
        let Ok(at) = self.as_slice().binary_search(&block) else {
            return false;
        };
        match self {
            Self::Held(count, blocks) => {
                blocks.copy_within(at + 1..*count, at);
                *count -= 1;
            }
            Self::Spilled(blocks) => {
                blocks.remove(at);
            }
        }
        true
    }
}

pub(crate) enum Peers {
    Tree(BTreeSet<usize>),
    Few(FewBlocks),
}

impl Peers {
    pub(crate) fn new(bits: bool) -> Self {
        if bits {
            Self::Few(FewBlocks::default())
        } else {
            Self::Tree(BTreeSet::new())
        }
    }

    pub(crate) fn insert(&mut self, block: usize) -> bool {
        match self {
            Self::Tree(set) => set.insert(block),
            Self::Few(few) => few.insert(block),
        }
    }

    pub(crate) fn remove(&mut self, block: usize) -> bool {
        match self {
            Self::Tree(set) => set.remove(&block),
            Self::Few(few) => few.remove(block),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Tree(set) => set.is_empty(),
            Self::Few(few) => few.as_slice().is_empty(),
        }
    }

    pub(crate) fn iter(&self) -> PeerIter<'_> {
        match self {
            Self::Tree(set) => PeerIter::Tree(set.iter()),
            Self::Few(few) => PeerIter::Few(few.as_slice().iter()),
        }
    }
}

pub(crate) enum PeerIter<'a> {
    Tree(std::collections::btree_set::Iter<'a, usize>),
    Few(std::slice::Iter<'a, usize>),
}

impl Iterator for PeerIter<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        match self {
            Self::Tree(blocks) => blocks.next().copied(),
            Self::Few(blocks) => blocks.next().copied(),
        }
    }
}
