use super::{Const, Module, Op, V, for_each_operand, successors};

const UAV: i64 = 1 << 12;
const COHERENT: i64 = 1 << 14;

impl Module {
    fn intrinsic(&self, value: V) -> Option<(i64, &[V])> {
        let V::Inst(i) = value else { return None };
        let Op::Call(_, args) = &self.insts[i as usize].op else {
            return None;
        };
        Some((self.int_value(*args.first()?)?, &args[1..]))
    }

    pub(crate) fn vector_slot(&self, index: V) -> bool {
        if matches!(index, V::Const(_)) || matches!(self.intrinsic(index), Some((118, _))) {
            return false;
        }
        let mut todo = vec![index];
        let mut seen = std::collections::HashSet::new();
        while let Some(v) = todo.pop() {
            let V::Inst(i) = v else { continue };
            if !seen.insert(i) {
                continue;
            }
            match self.intrinsic(v) {
                Some((139, _)) => return true,
                Some((118, _)) => continue,
                _ => for_each_operand(&self.insts[i as usize].op, |arg| todo.push(arg)),
            }
        }
        false
    }

    fn properties(&self, handle: V) -> Option<(i64, V)> {
        let (216, [_, V::Const(p)]) = self.intrinsic(handle)? else {
            return None;
        };
        let Const::Aggregate(fields) = &self.consts[*p as usize].1 else {
            return None;
        };
        Some((self.int_value(V::Const(fields[0]))?, V::Const(fields[1])))
    }

    fn shares_uavs(&self) -> bool {
        let mut entry = vec![None; self.blocks.len()];
        let mut work = vec![(0, 0u8)];
        while let Some((b, mut state)) = work.pop() {
            if entry[b].is_some_and(|old| old >= state) {
                continue;
            }
            entry[b] = Some(state);
            for &i in &self.blocks[b].body {
                match self.intrinsic(V::Inst(i)) {
                    Some((67 | 69 | 140, _)) => state = state.max(1),
                    Some((78 | 79, _)) => {
                        if state == 2 {
                            return true;
                        }
                        state = 1;
                    }
                    Some((80, [mode]))
                        if state == 1
                            && self
                                .int_value(*mode)
                                .is_some_and(|m| m & 1 != 0 && m & 6 != 0) =>
                    {
                        state = 2;
                    }
                    Some((66 | 68 | 139, [h, ..]))
                        if state == 2 && self.properties(*h).is_some_and(|(k, _)| k & UAV != 0) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
            for &next in successors(self.blocks[b].term).iter() {
                work.push((next, state));
            }
        }
        false
    }

    pub(crate) fn coherent_uavs(&mut self) -> bool {
        if !self.func_ids.contains_key("dx.op.barrier") || !self.shares_uavs() {
            return false;
        }
        for i in 0..self.insts.len() {
            let Some((kind, info)) = self.properties(V::Inst(i as u32)) else {
                continue;
            };
            if kind & UAV == 0 {
                continue;
            }
            let Some((_, [_, properties])) = self.intrinsic(V::Inst(i as u32)) else {
                continue;
            };
            let ty = self.type_of(*properties);
            let word = self.i32((kind | COHERENT) as u32);
            let updated = self.aggregate(ty, &[word, info]);
            if let Op::Call(_, args) = &mut self.insts[i].op {
                args[2] = updated;
            }
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn uav_properties(&self) -> Vec<i64> {
        self.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter_map(|&i| self.properties(V::Inst(i)).map(|p| p.0))
            .filter(|kind| kind & UAV != 0)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn first_lane_before_limit(&self) -> bool {
        self.blocks.iter().flat_map(|b| &b.body).any(|&i| {
            let Some((218, [index, sampler, different])) = self.intrinsic(V::Inst(i)) else {
                return false;
            };
            if self.int_value(*sampler) != Some(0) || self.int_value(*different) != Some(0) {
                return false;
            }
            let Some((40, [value, limit])) = self.intrinsic(*index) else {
                return false;
            };
            if self.int_value(*limit) != Some(4095) {
                return false;
            }
            let value = *value;
            matches!(self.intrinsic(value), Some((118, [slot])) if self.vector_slot(*slot))
        })
    }
}
