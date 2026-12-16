// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use kelvaroq_shader::HwStage;
use kelvaroq_shader::emit::host::{self, Host};
use kelvaroq_shader::emit::validator::Validator;
use kelvaroq_shader::emit::{HostShader, SLOT_SHIFTS};

use super::Tally;
use super::counts::Step;

const DUMP_NAME: usize = 100;

pub(super) struct Checks {
    pub(super) validator: Option<Validator>,
    pub(super) host: Option<(Host, HostShader)>,
}

pub(super) fn check(
    mut shader: HostShader,
    t: &mut Tally,
    checks: &mut Checks,
    label: &dyn Fn() -> String,
) {
    if t.list {
        note_bindings(&shader, t, &label());
    }
    let dump = dump_folder();
    let dump_file = |extension: &str| {
        let folder = dump.as_ref()?;
        Some(folder.join(format!("{}.{extension}", dump_name(&label()))))
    };
    if t.list
        && let Some(path) = dump_file("dxil")
    {
        let _ = std::fs::write(path, &shader.dxil);
    }
    if let Some((device, pixel)) = &checks.host {
        match make_pipeline(device, pixel, &shader) {
            Ok(()) => {
                t.bump(shader.stage, Step::Pipeline);
                if t.list {
                    t.lines.push(format!("{}  pipeline created", label()));
                }
            }
            Err(why) => t.fail(format!("pipeline: {why}"), label),
        }
    }
    if let Some(validator) = &mut checks.validator {
        match validator.validate(&mut shader.dxil) {
            Ok(()) => {
                t.bump(shader.stage, Step::Validated);
                if t.list {
                    t.lines.push(format!("{}  validated", label()));
                }
            }
            Err(text) => {
                let first = text.lines().find(|line| line.contains("error"));
                let first = first.or_else(|| text.lines().next()).unwrap_or_default();
                if let Some(path) = dump_file("txt") {
                    let _ = std::fs::write(path, format!("{}\n{text}\n", label()));
                }
                t.fail(format!("validator: {first}"), label);
            }
        }
    }
}

fn note_bindings(shader: &HostShader, t: &mut Tally, label: &str) {
    if !shader.half_views.is_empty() {
        t.lines.push(format!(
            "{label}  moves halves as unsigned integers through table places {:?} ({} accesses)",
            shader.half_views, shader.half_accesses
        ));
    }
    if !shader.slot_views.is_empty() {
        t.lines.push(format!(
            "{label}  takes as a view's slot alone the table entries (table, entry) {:?}",
            shader.slot_views
        ));
    }
    if shader.root_srvs.contains(&SLOT_SHIFTS) {
        t.lines
            .push(format!("{label}  adds raw view shifts (t{SLOT_SHIFTS})"));
    }
}

fn make_pipeline(device: &Host, pixel: &HostShader, shader: &HostShader) -> Result<(), String> {
    match shader.stage {
        HwStage::Vs => device.pipeline(shader, pixel).map(drop),
        HwStage::Cs => device.compute_pipeline(shader).map(drop),
        HwStage::Ms => device.mesh_pipeline(shader, pixel).map(drop),
        _ => {
            let vertex = host::stub_vs(shader)?;
            device.pipeline(&vertex, shader).map(drop)
        }
    }
}

fn dump_folder() -> Option<PathBuf> {
    std::env::var_os("KELVAROQ_EMIT_DUMP").map(PathBuf::from)
}

fn dump_name(label: &str) -> String {
    let name: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    name[name.len().saturating_sub(DUMP_NAME)..].to_owned()
}
