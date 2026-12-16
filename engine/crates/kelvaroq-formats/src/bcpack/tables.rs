// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bc6h::Bc6Block;
use super::bc7::Bc7Block;
use super::facts::SIMPLE_SHAPES;
use super::lanes::Model;
use super::simple::SimpleBlock;
use super::{BUILTIN, Error, TABLES_SIZE};

const MODELS: usize = 128;
const MODELS_PER_GROUP: usize = 16;
const BC7_CONTROLS: usize = 512;
const DICTIONARY_ENTRIES: usize = 255;

#[derive(Clone, Copy)]
pub(super) struct RankTable {
    at: usize,
    len: usize,
}

impl RankTable {
    pub(super) const BC1_COLOUR: RankTable = RankTable { at: 0, len: 256 };
    pub(super) const BC3_ALPHA: RankTable = RankTable::after(Self::BC1_COLOUR, 64);
    pub(super) const BC3_COLOUR: RankTable = RankTable::after(Self::BC3_ALPHA, 256);
    pub(super) const BC4: RankTable = RankTable::after(Self::BC3_COLOUR, 64);
    pub(super) const BC5: RankTable = RankTable::after(Self::BC4, 64);
    const ALL: usize = Self::BC5.at + Self::BC5.len;

    const fn after(previous: RankTable, len: usize) -> RankTable {
        RankTable { at: previous.at + previous.len, len }
    }
}

pub struct Tables {
    models: Box<[Model]>,
    ranks: [u8; RankTable::ALL],
    bc7_controls: Box<[u16]>,
    simple: [Box<[SimpleBlock]>; 4],
    bc6h: Box<[Bc6Block]>,
    bc7: Box<[Bc7Block]>,
    library: Option<fast_bcpack::Tables>,
}

impl Tables {
    pub fn builtin() -> Result<Tables, Error> {
        Self::parse(BUILTIN)
    }

    pub fn parse(bytes: &[u8]) -> Result<Tables, Error> {
        let file: &[u8; TABLES_SIZE] = bytes.try_into().map_err(|_| Error("table file has the wrong size"))?;
        let mut reader = Reader(file);
        let models = (0..MODELS)
            .map(|m| Model::read(reader.words(), m / MODELS_PER_GROUP))
            .collect::<Result<Box<[Model]>, Error>>()?;
        let ranks = reader.take();
        let bc7_controls = (0..BC7_CONTROLS).map(|_| reader.word()).collect();
        let simple = std::array::from_fn(|f| {
            let shape = &SIMPLE_SHAPES[f];
            let ends = shape.end_widths.iter().filter(|&&w| w != 0).count();
            let indices = usize::from(shape.three_bit + shape.two_bit);
            (0..DICTIONARY_ENTRIES).map(|_| reader.simple_entry(ends, indices)).collect()
        });
        let bc6h = (0..DICTIONARY_ENTRIES).map(|_| reader.bc6h_entry()).collect();
        let bc7 = (0..DICTIONARY_ENTRIES).map(|_| reader.bc7_entry()).collect();
        debug_assert!(reader.0.is_empty(), "the table file's parts do not add up to its size");
        let library = fast_bcpack::Tables::parse(bytes).ok();
        Ok(Tables { models, ranks, bc7_controls, simple, bc6h, bc7, library })
    }

    pub(super) fn library(&self) -> Option<&fast_bcpack::Tables> {
        self.library.as_ref()
    }

    pub(super) fn models(&self) -> &[Model] {
        &self.models
    }

    pub(super) fn ranks(&self, table: RankTable) -> &[u8] {
        &self.ranks[table.at..table.at + table.len]
    }

    pub(super) fn bc7_control(&self, n: usize) -> u16 {
        self.bc7_controls[n]
    }

    pub(super) fn simple_dictionary(&self, format: usize) -> &[SimpleBlock] {
        &self.simple[format]
    }

    pub(super) fn bc6h_dictionary(&self) -> &[Bc6Block] {
        &self.bc6h
    }

    pub(super) fn bc7_dictionary(&self) -> &[Bc7Block] {
        &self.bc7
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_first_chunk::<N>().expect("a table file part past the file's end");
        self.0 = rest;
        *head
    }

    fn word(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }

    fn words<const N: usize>(&mut self) -> [u16; N] {
        std::array::from_fn(|_| self.word())
    }

    fn signed_words<const N: usize>(&mut self) -> [i16; N] {
        std::array::from_fn(|_| i16::from_le_bytes(self.take()))
    }

    fn simple_entry(&mut self, ends: usize, indices: usize) -> SimpleBlock {
        let mut block = SimpleBlock::NULL;
        let (end_bytes, rest) = self.0.split_at(ends);
        let (index_bytes, rest) = rest.split_at(indices);
        self.0 = rest;
        block.ends[..ends].copy_from_slice(end_bytes);
        block.indices[..indices].copy_from_slice(index_bytes);
        block
    }

    fn bc6h_entry(&mut self) -> Bc6Block {
        let [_unread] = self.take::<1>();
        let words = self.words::<12>();
        let ends = std::array::from_fn(|e| [words[3 * e], words[3 * e + 1], words[3 * e + 2]]);
        let [mode] = self.take::<1>();
        Bc6Block { ends, mode, indices: self.signed_words() }
    }

    fn bc7_entry(&mut self) -> Bc7Block {
        let control = self.word();
        let ends = std::array::from_fn(|_| self.words::<8>());
        let widths = self.take::<2>();
        let indices = std::array::from_fn(|_| self.signed_words::<16>());
        Bc7Block { control, ends, widths, indices }
    }
}
