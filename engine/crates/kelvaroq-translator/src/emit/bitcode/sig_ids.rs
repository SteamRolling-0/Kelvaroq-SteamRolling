// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Module, Op};

pub(crate) const OUTPUT_STORES: [i64; 2] = [5, 171];
pub(crate) const PRIMITIVE_STORES: [i64; 1] = [172];
pub(crate) const INPUT_READS: [i64; 5] = [4, 87, 88, 89, 137];

pub(crate) fn renumber(m: &mut Module, opcodes: &[i64], map: &[Option<u32>], stores: bool) -> Result<u32, &'static str> {
    let mut gone = Vec::new();
    for b in 0..m.blocks.len() {
        for at in 0..m.blocks[b].body.len() {
            let i = m.blocks[b].body[at];
            let Op::Call(f, args) = &m.insts[i as usize].op else { continue };
            if !m.funcs[*f as usize].name.starts_with("dx.op.") || args.len() < 2 {
                continue;
            }
            if !m.int_value(args[0]).is_some_and(|op| opcodes.contains(&op)) {
                continue;
            }
            let id = m.int_value(args[1]).ok_or("a signature id that is no constant")?;
            match usize::try_from(id).ok().and_then(|id| map.get(id)) {
                Some(Some(new)) => {
                    if i64::from(*new) != id {
                        let c = m.i32(*new);
                        if let Op::Call(_, args) = &mut m.insts[i as usize].op {
                            args[1] = c;
                        }
                    }
                }
                Some(None) if stores => gone.push(i),
                Some(None) => return Err("a read of an input left out"),
                None => return Err("a signature id past the signature"),
            }
        }
    }
    for blk in &mut m.blocks {
        blk.body.retain(|i| !gone.contains(i));
    }
    Ok(gone.len() as u32)
}
