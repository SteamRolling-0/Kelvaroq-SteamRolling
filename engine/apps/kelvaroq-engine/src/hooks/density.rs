// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::hooks::DensityExit;
use kelvaroq_hle::population::{self, Group};

pub(crate) fn exit_stub(opcode: u8, operand: usize, part: usize) -> Vec<u8> {
    let mut stub = Vec::with_capacity(29);
    stub.extend([0x48, 0xB8]);
    stub.extend((operand as u64).to_le_bytes());
    stub.extend([0xC5, 0xFA, opcode, 0x00]);
    stub.extend([0x48, 0xB8]);
    stub.extend((part as u64).to_le_bytes());
    stub.extend([0xC5, 0xFA, 0x59, 0x00]);
    stub.push(0xC3);
    stub
}

unsafe fn place(base: usize, exit: &DensityExit, part: usize) -> Result<(), kelvaroq_loader::DetourError> {
    let stub = exit_stub(exit.opcode(), base + exit.operand(), part);
    unsafe { kelvaroq_loader::call_stub(base + exit.rva, &exit.old, &stub) }
}

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub fn install(blake3_hex: &str, base: usize) {
    if !requested(std::env::var("KELVAROQ_WORLD_DENSITY_HOOKS").ok().as_deref()) {
        return;
    }
    const WITHOUT: &str = "the crowd and traffic options are not available";
    let Some(p) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.population.as_ref()) else {
        tracing::warn!("hook: none for this build (population density totals): {WITHOUT}");
        population::placed(Group::Crowd, false);
        population::placed(Group::Traffic, false);
        return;
    };
    let groups = [
        (Group::Crowd, [("ambient pedestrians", &p.ambient_peds), ("scenario pedestrians", &p.scenario_peds)]),
        (Group::Traffic, [("moving vehicles", &p.vehicles), ("parked vehicles", &p.parked_vehicles)]),
    ];
    for (group, exits) in groups {
        let same = exits.iter().all(|(_, e)| unsafe { std::slice::from_raw_parts((base + e.rva) as *const u8, 8) } == e.old);
        if !same {
            tracing::warn!("hook: the {group:?} density totals are not the code the table names: that option is not available");
            population::placed(group, false);
            continue;
        }
        let mut all = true;
        for (name, exit) in exits {
            match unsafe { place(base, exit, group.cell()) } {
                Ok(()) => tracing::debug!("hook: the {name} density's exit at title+{:#x} scaled by its option", exit.rva),
                Err(e) => {
                    tracing::warn!("hook: the {name} density's exit at title+{:#x} not placed: {e}", exit.rva);
                    all = false;
                }
            }
        }
        population::placed(group, all);
    }
}
