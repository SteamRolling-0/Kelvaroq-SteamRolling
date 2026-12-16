use std::collections::BTreeMap;

use super::{Bin, HEAP_SIGN, Module, Op, TABLE_BASE, Term, V, for_each_operand, pred};

#[derive(Clone, Copy, Default)]
enum Reader {
    #[default]
    None,
    One(usize, u32),
    Several,
}

impl Reader {
    fn in_block(self, b: usize) -> Option<u32> {
        match self {
            Self::One(block, i) if block == b => Some(i),
            _ => None,
        }
    }
}

struct Address {
    sum: u32,
    index: u32,
    byte: u32,
    offset: u32,
}

impl Module {
    fn readers(&self) -> Vec<Reader> {
        let mut readers = vec![Reader::None; self.insts.len()];
        for (b, block) in self.blocks.iter().enumerate() {
            for &i in block.phis.iter().chain(&block.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(j) = v {
                        let user = &mut readers[j as usize];
                        *user = match user {
                            Reader::None => Reader::One(b, i),
                            _ => Reader::Several,
                        };
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(i), ..)) = block.term {
                readers[i as usize] = Reader::Several;
            }
        }
        readers
    }

    fn table_address(&self, readers: &[Reader], b: usize, sum: u32) -> Option<(V, Address)> {
        let Op::Bin(Bin::Add, base @ V::Inst(_), k) = self.insts[sum as usize].op else {
            return None;
        };
        let (32, offset) = self.int_k(k)? else {
            return None;
        };
        if offset & 7 != 0 {
            return None;
        }
        let index = readers[sum as usize].in_block(b)?;
        let Op::Bin(Bin::LShr, x, five) = self.insts[index as usize].op else {
            return None;
        };
        if x != V::Inst(sum) || self.int_value(five) != Some(5) {
            return None;
        }
        let byte = readers[index as usize].in_block(b)?;
        let Op::Bin(Bin::Shl, y, two) = self.insts[byte as usize].op else {
            return None;
        };
        if y != V::Inst(index) || self.int_value(two) != Some(2) {
            return None;
        }
        Some((
            base,
            Address {
                sum,
                index,
                byte,
                offset: offset as u32,
            },
        ))
    }

    pub(super) fn table_words(&mut self, passes: u32) {
        let readers = self.readers();
        let mut groups = BTreeMap::<V, Vec<Address>>::new();
        for b in 0..self.blocks.len() {
            groups.clear();
            for &i in &self.blocks[b].body {
                if passes & HEAP_SIGN != 0
                    && let Op::Bin(Bin::LShr, word, shift) = self.insts[i as usize].op
                    && self.int_k(shift) == Some((32, 31))
                    && let Some(j) = readers[i as usize].in_block(b)
                    && let Op::Cmp(pred::NE, x, zero) = self.insts[j as usize].op
                    && x == V::Inst(i)
                    && self.int_k(zero) == Some((32, 0))
                {
                    self.insts[j as usize].op = Op::Cmp(pred::SLT, word, zero);
                }
                if passes & TABLE_BASE != 0
                    && let Some((base, address)) = self.table_address(&readers, b, i)
                {
                    groups.entry(base).or_default().push(address);
                }
            }

            for (&base, group) in groups.iter().filter(|(_, group)| group.len() > 1) {
                let first = group[0].sum;
                let shift = self.i32(3);
                let mask = self.i32(0x1fff_fffc);
                self.insts[first as usize].op = Op::Bin(Bin::LShr, base, shift);
                for a in group {
                    let k = self.i32(a.offset >> 3);
                    self.insts[a.index as usize].op = Op::Bin(Bin::Add, V::Inst(first), k);
                    self.insts[a.byte as usize].op = Op::Bin(Bin::And, V::Inst(a.index), mask);
                }
            }
        }
    }
}
