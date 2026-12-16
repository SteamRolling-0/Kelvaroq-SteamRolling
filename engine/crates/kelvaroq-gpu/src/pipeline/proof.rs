// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use kelvaroq_shader::emit::{HostProfile, HostShader, Vendor};

use super::manifest::Manifest;
use super::translator::{self, Prune};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Program {
    pub stage: &'static str,
    pub hash: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub profile: HostProfile,
    pub queries: bool,
}

impl Form {
    pub fn all() -> Vec<Form> {
        let mut all = Vec::new();
        for vendor in Vendor::ALL {
            for wave32 in [true, false] {
                for queries in [true, false] {
                    all.push(Form { profile: HostProfile { vendor, wave32 }, queries });
                }
            }
        }
        all
    }

    pub fn name(self) -> String {
        let maker = match self.profile.vendor {
            Vendor::Other => "other",
            Vendor::Nvidia => "nvidia",
            Vendor::Amd => "amd",
            Vendor::Intel => "intel",
        };
        let lanes = if self.profile.wave32 { 32 } else { 64 };
        let queries = if self.queries { "rq" } else { "norq" };
        format!("{maker}-{lanes}-{queries}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Variant {
    pub quad: bool,
    pub rows: bool,
    pub fp16: u8,
    pub pruned: bool,
    pub unpinned: bool,
}

impl Variant {
    pub const TRANSLATION: Variant = Variant { quad: false, rows: false, fp16: 0, pruned: false, unpinned: false };

    pub fn suffix(self) -> String {
        let mut out = String::new();
        if self.rows {
            out.push_str(".rows");
        }
        if self.fp16 != 0 {
            out.push_str(&format!(".fp16-{:02x}", self.fp16));
        }
        if self.unpinned {
            out.push_str(".unpinned");
        }
        if self.quad {
            out.push_str(".quad");
        }
        out
    }
}

pub fn begin() -> Result<(), String> {
    const VARIANTS: [&str; 3] = ["KELVAROQ_FP16_EXPORTS", "KELVAROQ_MESH_OUTPUT_PRUNE", "KELVAROQ_WAVE_PIN_RETRY"];
    let set: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .filter(|name| {
            name.starts_with("KELVAROQ_SHADER_")
                || translator::chosen().switches().contains(&name.as_str())
                || VARIANTS.contains(&name.as_str())
        })
        .collect();
    if !set.is_empty() {
        return Err(format!("switches that change a translation are set: {}", set.join(" ")));
    }
    if translator::chosen().counts_sites() {
        return Err("the translator is built with its diagnostics: not the players' translations".to_owned());
    }
    if !crate::host::without_device() {
        return Err("the host device was asked for already: the translations would take its settings".to_owned());
    }
    use crate::submission::descriptor::host::{title_end, view_heap_size};
    let views = view_heap_size();
    translator::set_view_heap_limit(views - 1);
    translator::set_view_title_limit(title_end(views));
    crate::raytracing::structures::queries();
    Ok(())
}

pub fn use_form(form: Form) {
    translator::set_host_vendor(form.profile.vendor);
    translator::set_host_max_wave(if form.profile.wave32 { 32 } else { 64 });
    translator::set_host_queries(form.queries);
    assert_eq!(translator::chosen().host_profile(), form.profile, "the translation's host profile");
}

pub fn translator() -> (&'static str, &'static [u8; 32]) {
    let translator = translator::chosen();
    (translator.name(), translator.identity())
}

pub fn pipelines_of_list(pipelines: &Path) -> std::io::Result<Vec<Vec<Program>>> {
    Ok(super::created::offline_list(pipelines)?.iter().map(programs).collect())
}

pub fn pipelines_of_manifest(manifest: &Manifest) -> Vec<Vec<Program>> {
    manifest.listed().iter().map(programs).collect()
}

fn programs(listed: &super::created::Listed) -> Vec<Program> {
    listed.shaders.iter().map(|shader| Program { stage: shader.0, hash: shader.1.clone() }).collect()
}

type LeftOut<'a> = Option<&'a Prune>;

fn one(container: &[u8], prune: LeftOut<'_>, v: Variant) -> Result<HostShader, String> {
    super::translate(container, v.quad, prune, v.fp16, v.rows).map(|t| t.host)
}

fn rows_asked(stage: &str) -> bool {
    matches!(stage, "vertex" | "pixel" | "mesh") && translator::chosen().user_data_dynamic_row()
}

pub fn translate(stage: &str, container: &[u8]) -> Vec<(Variant, Result<HostShader, String>)> {
    let translation = one(container, None, Variant::TRANSLATION);
    let Ok(base) = &translation else {
        return vec![(Variant::TRANSLATION, translation)];
    };
    let mut made = Vec::new();
    match stage {
        "pixel" => made = pixel_variants(container, None, base, rows_asked(stage)),
        "vertex" | "mesh" if rows_asked(stage) => {
            let v = Variant { rows: true, ..Variant::TRANSLATION };
            made.push((v, one(container, None, v)));
        }
        "compute" if translator::chosen().pinned_wave(&base.dxil).is_some() => {
            let v = Variant { unpinned: true, ..Variant::TRANSLATION };
            made.push((v, super::shader_cache::host_shader_wave_retry(container, true)));
        }
        _ => {}
    }
    made.push((Variant::TRANSLATION, translation));
    made
}

fn patched_targets(container: &[u8]) -> u8 {
    use kelvaroq_shader::{Container, FourCC, native::StageIo};
    Container::parse(container)
        .ok()
        .and_then(|c| kelvaroq_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
        .map_or(0u8, |programs| {
            programs
                .iter()
                .filter_map(|p| match &p.io {
                    StageIo::Ps { patches, .. } => Some(patches),
                    _ => None,
                })
                .flatten()
                .filter(|patch| patch.mrt < 8)
                .fold(0, |mask, patch| mask | 1 << patch.mrt)
        })
}

fn pixel_variants(container: &[u8], prune: LeftOut<'_>, plain: &HostShader, rows: bool) -> Vec<(Variant, Result<HostShader, String>)> {
    let pruned = prune.is_some();
    let variant = |fp16: u8, quad: bool, rows: bool| Variant { quad, rows, fp16, pruned, unpinned: false };
    let dxil = |made: &Result<HostShader, String>| made.as_ref().ok().map(|h| h.dxil.clone());
    let all = (variant(0xff, false, false), one(container, prune, variant(0xff, false, false)));
    let patched = patched_targets(container);
    let mut checked =
        (patched != 0 && patched != 0xff).then(|| (variant(patched, false, false), one(container, prune, variant(patched, false, false))));
    let of_patched = match (&checked, patched) {
        (Some((_, made)), _) => dxil(made),
        (None, 0) => Some(plain.dxil.clone()),
        (None, _) => dxil(&all.1),
    };
    let targets = if dxil(&all.1) == of_patched {
        patched
    } else {
        (0..8)
            .map(|n| 1u8 << n)
            .filter(|&m| dxil(&one(container, prune, variant(m, false, false))).as_deref() != Some(plain.dxil.as_slice()))
            .fold(0, |t, m| t | m)
    };
    let mut made = Vec::new();
    for fp16 in (0..=255u8).filter(|m| m & !targets == 0) {
        for rows in [false, true].into_iter().take(1 + usize::from(rows)) {
            for quad in [false, true] {
                let v = variant(fp16, quad, rows);
                if v == variant(0, false, false) || v == all.0 {
                    continue;
                }
                match checked.take() {
                    Some(known) if known.0 == v => made.push(known),
                    other => {
                        checked = other;
                        made.push((v, one(container, prune, v)));
                    }
                }
            }
        }
    }
    made.push(all);
    made.extend(checked);
    made
}

pub fn translate_pruned(mesh: &[u8], pixel: &[u8]) -> Vec<(&'static str, Variant, Result<HostShader, String>)> {
    let translator = translator::chosen();
    let (Ok(ms), Ok(ps)) = (one(mesh, None, Variant::TRANSLATION), one(pixel, None, Variant::TRANSLATION)) else {
        return Vec::new();
    };
    if translator.mesh_output_size(&ms.dxil).is_none_or(|size| size <= translator.mesh_output_limit()) {
        return Vec::new();
    }
    let Some(prune) = translator.unread_outputs(mesh, &ms.dxil, &ps.dxil) else {
        return Vec::new();
    };
    let mut made = Vec::new();
    for rows in [false, true].into_iter().take(1 + usize::from(rows_asked("mesh"))) {
        let v = Variant { rows, pruned: true, ..Variant::TRANSLATION };
        made.push(("mesh", v, one(mesh, Some(&prune), v)));
    }
    let plain = Variant { pruned: true, ..Variant::TRANSLATION };
    let translation = one(pixel, Some(&prune), plain);
    if let Ok(p) = &translation {
        made.extend(pixel_variants(pixel, Some(&prune), p, rows_asked("pixel")).into_iter().map(|(v, r)| ("pixel", v, r)));
    }
    made.push(("pixel", plain, translation));
    made
}

pub fn planned(stage: &str, container: &[u8]) -> usize {
    let rows = 1 + usize::from(rows_asked(stage));
    match stage {
        "pixel" => (1usize << patched_targets(container).count_ones()) * 2 * rows + 1,
        "vertex" | "mesh" => rows,
        _ => 1,
    }
}

pub fn kept_apart(form: Form, container: &[u8]) -> bool {
    form.queries || translator::chosen().differs_without_queries(container)
}
