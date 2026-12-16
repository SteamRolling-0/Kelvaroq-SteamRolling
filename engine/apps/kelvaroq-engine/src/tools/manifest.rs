// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::hash::Hash;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use kelvaroq_hle::modules::graphics::d3d12x::manifest::{self, BuildId, Console, format};

pub(crate) fn run(
    console: Console,
    out: &Path,
    title: Option<&Path>,
    against: Option<&Path>,
    shared: &[PathBuf],
    paths: &[PathBuf],
) -> Result<()> {
    kelvaroq_core::ensure_outside_repo(out)?;
    let is_manifest = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("kvm"));
    let (files, folders): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(is_manifest);
    let mut read = Vec::new();
    for file in &files {
        let m = manifest::read(file)?;
        println!(
            "{}: a manifest of {}, {} records, {} marks ({})",
            file.display(),
            m.console.name(),
            m.records.len(),
            m.marks.len(),
            m.build
        );
        read.push((file, m));
    }
    let build = match title {
        Some(exe) => build_id(exe)?,
        None => read.first().map(|(_, m)| m.build).filter(|b| read.iter().all(|(_, m)| m.build == *b)).unwrap_or_default(),
    };
    if build.is_known() {
        println!("build: {build}");
    } else {
        println!("build: unknown (no --title, and no earlier manifest of one build)");
    }
    let mut earlier = Vec::new();
    for (file, m) in read {
        if m.console != console {
            println!("{}: of {}, skipped", file.display(), m.console.name());
        } else if m.build.is_known() && build.is_known() && m.build != build {
            println!("{}: of another build ({}), skipped", file.display(), m.build);
        } else {
            earlier.push(m);
        }
    }
    let mut players = HashSet::new();
    for file in shared_files(shared)? {
        let m = manifest::read(&file)?;
        if m.console != console || (m.build.is_known() && build.is_known() && m.build != build) {
            println!("{}: a shared manifest of another console or build, skipped", file.display());
            continue;
        }
        players.extend((0..m.records.len()).map(|i| m.normalized(i)));
        earlier.push(m);
    }
    let (dirs, notes) = manifest::sources(&folders, console);
    for note in notes {
        println!("{note}");
    }
    let other = match console {
        Console::SeriesX => Console::SeriesS,
        Console::SeriesS => Console::SeriesX,
    };
    let (evidence, _) = manifest::sources(&folders, other);
    let generated = manifest::generate(console, build, &dirs, &evidence, &earlier)?;
    for source in &generated.sources {
        println!("{source}");
    }
    println!("{} folders of {}: their drawn, quad mask and slow keys taken for the marks", evidence.len(), other.name());
    println!("marks: {}", generated.marked);
    let m = &generated.manifest;
    if let Some(path) = against {
        let old = manifest::read(path)?;
        println!("against {}: {}", path.display(), manifest::diff(&old, m));
    }
    let length = manifest::write(out, m)?;
    let forms: Vec<_> = (0..m.records.len()).map(|i| m.normalized(i)).collect();
    let shared_records = shared_count(&forms, &players, &generated.captured);
    let counts = out.with_file_name(format!("pipelines-{}.json", console.name()));
    std::fs::write(&counts, counts_json(forms.len(), shared_records))
        .with_context(|| format!("writing {}", counts.display()))?;
    println!(
        "{}: {} records, {shared_records} brought by the players' shared pipelines",
        counts.display(),
        forms.len()
    );
    println!(
        "{}: {} records, {} shaders, {} names, {} layouts, {} states, {} quad keys, {} drawn keys, {} marks ({} drawn, {} quad, {} with a cost)",
        out.display(),
        m.records.len(),
        m.shaders.len(),
        m.names.len(),
        m.layouts.len(),
        m.states.len(),
        m.quads.len(),
        m.drawn.len(),
        m.marks.len(),
        m.marks.iter().filter(|k| k.drawn.is_some()).count(),
        m.marks.iter().filter(|k| k.quad).count(),
        m.marks.iter().filter(|k| k.cost != [0; 3] || k.quad_cost != [0; 3]).count()
    );
    if generated.other_lengths > 0 {
        println!(
            "{} records with a subobject of another length than its type's: kept as the graphics state reads them",
            generated.other_lengths
        );
    }
    let sections = m.sections();
    let sizes: Vec<String> =
        format::SECTIONS.iter().zip(&sections).map(|(name, s)| format!("{name} {}", s.len())).collect();
    let names: Vec<String> = m.names.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect();
    println!(
        "sizes: {}; payload {}, file {length} bytes; strings: {}",
        sizes.join(", "),
        sections.iter().map(Vec::len).sum::<usize>(),
        names.join(" ")
    );
    Ok(())
}

fn shared_files(shared: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in shared {
        if path.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(path)
                .with_context(|| format!("reading {}", path.display()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("kvm")))
                .collect();
            inside.sort();
            files.extend(inside);
        } else {
            files.push(path.clone());
        }
    }
    Ok(files)
}

fn shared_count<K: Hash + Eq>(records: &[K], players: &HashSet<K>, captured: &HashSet<K>) -> usize {
    records.iter().filter(|r| players.contains(*r) && !captured.contains(*r)).count()
}

fn counts_json(total: usize, shared: usize) -> String {
    format!("{{\"total\": {total}, \"shared\": {shared}}}\n")
}

pub(crate) fn delta(
    console: crate::Console,
    cache: Option<PathBuf>,
    named: Option<&Path>,
    sent: Option<&Path>,
    family: Option<&str>,
    out: &Path,
) -> Result<()> {
    use kelvaroq_hle::modules::graphics::d3d12x::offline;
    kelvaroq_core::ensure_outside_repo(out)?;
    let nothing = |why: &str| {
        println!("pipelines-delta 0 0 {why}");
        Ok(())
    };
    let root = match cache {
        Some(root) => root,
        None => kelvaroq_core::Config::load()?.cache_dir,
    };
    let dir = root.join(console.pipeline_subdir());
    if !dir.join("created-pipelines.bin").is_file() {
        return nothing("no-list");
    }
    let Ok(build) = crate::precompile::installed_build() else {
        return nothing("unknown-build");
    };
    let which: Console = console.into();
    let family = match family {
        Some("nvidia") => 0,
        Some("amd") => 1,
        Some("intel") => 2,
        Some(other) => anyhow::bail!("no family {other} (nvidia, amd or intel)"),
        None => match kelvaroq_hle::modules::graphics::d3d12x::manifest::play::host_family() {
            Some(f) => f,
            None => return nothing("other-card"),
        },
    };
    let mut known = Vec::new();
    if let Some(path) = offline::manifest_path(named)
        && let Ok(m) = manifest::read(&path)
        && m.console == which
        && (!m.build.is_known() || m.build == build)
    {
        known.push(m);
    }
    if let Some(folder) = sent {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kvm"))
                && let Ok(m) = manifest::read(&path)
                && m.console == which
                && m.build == build
            {
                known.push(m);
            }
        }
    }
    let d = manifest::delta(which, build, &dir, family, &known)?;
    if d.records.is_empty() {
        return nothing("nothing-new");
    }
    manifest::write(out, &d)?;
    println!("pipelines-delta {} {}", d.records.len(), d.marks.len());
    Ok(())
}

pub(crate) fn build_id(exe: &Path) -> Result<BuildId> {
    let data = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let info = kelvaroq_image::Image::parse(&data).with_context(|| format!("parsing {}", exe.display()))?;
    let mut build = BuildId::default();
    if let Some(cv) = &info.codeview {
        build.image_guid = cv.guid;
        build.image_age = cv.age;
    }
    let config = exe.parent().unwrap_or(Path::new(".")).join("MicrosoftGame.config");
    if let Ok(text) = std::fs::read_to_string(&config) {
        build.package = package_version(&text).unwrap_or_default();
    }
    Ok(build)
}

fn package_version(text: &str) -> Option<[u16; 4]> {
    let start = text.find("<Identity")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let (at, _) = tag
        .match_indices("Version=\"")
        .find(|&(at, _)| tag[..at].ends_with(|c: char| c.is_ascii_whitespace()))?;
    let value = &tag[at + "Version=\"".len()..];
    let value = &value[..value.find('"')?];
    let mut parts = value.split('.').map(|p| p.parse::<u16>().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}
