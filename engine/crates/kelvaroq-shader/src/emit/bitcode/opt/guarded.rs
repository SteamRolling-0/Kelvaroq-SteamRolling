use super::{Bin, Module, Op, Term, V, for_each_operand, map_operands, resolve};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Guard {
    block: usize,
    condition: V,
    taken: bool,
}

#[derive(Clone, Copy, Default)]
struct Uses {
    remaining: usize,
    guard: Option<Guard>,
}

impl Uses {
    fn observe(&mut self, guard: Guard) {
        if *self.guard.get_or_insert(guard) == guard {
            self.remaining -= 1;
        }
    }

    fn required(self, block: usize) -> Option<Guard> {
        self.guard
            .filter(|g| self.remaining == 0 && g.block == block)
    }
}

impl Module {
    pub(super) fn guarded_values(&mut self) {
        let effects = self.effects();
        let mut uses = vec![Uses::default(); self.insts.len()];
        let mut count = |v| {
            if let V::Inst(i) = v {
                uses[i as usize].remaining += 1;
            }
        };
        for block in &self.blocks {
            for &i in block.phis.iter().chain(&block.body) {
                for_each_operand(&self.insts[i as usize].op, &mut count);
            }
            if let Some(Term::CondBr(c, ..)) = block.term {
                count(c);
            }
        }

        let mut replace = vec![None; self.insts.len()];
        let mut changed = false;
        for (block, code) in self.blocks.iter().enumerate() {
            for &i in code.body.iter().rev() {
                let op = &self.insts[i as usize].op;
                let demand = uses[i as usize].required(block);
                let mut observe = |v, guard| {
                    if let V::Inst(j) = v {
                        uses[j as usize].observe(guard);
                    }
                };
                if let Op::Select(c @ V::Inst(_), yes, no) = *op {
                    if let Some(g) = demand {
                        if g.condition == c {
                            let value = if g.taken { yes } else { no };
                            replace[i as usize] = Some(value);
                            observe(value, g);
                            changed = true;
                        } else {
                            for_each_operand(op, |v| observe(v, g));
                        }
                    } else {
                        let guard = |taken| Guard {
                            block,
                            condition: c,
                            taken,
                        };
                        observe(yes, guard(true));
                        observe(no, guard(false));
                    }
                } else if let Some(g) = demand {
                    if let Op::Bin(Bin::Shl | Bin::AShr | Bin::LShr, _, by) = *op
                        && self.int_k(by).is_none()
                    {
                        continue;
                    }
                    if self.speculable(&effects, i) {
                        for_each_operand(op, |v| observe(v, g));
                    }
                }
            }
        }
        if changed {
            for block in &self.blocks {
                for &i in &block.body {
                    if let Some(x) = replace[i as usize] {
                        replace[i as usize] = Some(resolve(&replace, x));
                    } else {
                        map_operands(&mut self.insts[i as usize].op, |v| resolve(&replace, v));
                    }
                }
            }
        }
    }
}
