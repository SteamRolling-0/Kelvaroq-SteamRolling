// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

#[path = "build_branding.rs"]
mod branding;
use std::process::Command;
use std::time::SystemTime;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(kelvaroq_pc_bind)");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=kelvaroq-engine=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg-bin=kelvaroq-engine=/EXPORT:D3D12SDKPath,DATA");
    }
    replacements();
    branding::run();
    commit();
}

fn commit() {
    println!("cargo:rerun-if-env-changed=KELVAROQ_COMMIT");
    let given = std::env::var("KELVAROQ_COMMIT").ok().map(|c| c.trim().to_owned()).filter(|c| !c.is_empty());
    let commit = given.or_else(git_commit).unwrap_or_else(|| "source release".to_owned());
    println!("cargo:rustc-env=KELVAROQ_COMMIT={commit}");
}

fn git_commit() -> Option<String> {
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|s| !s.is_empty())
    };
    let commit = git(&["rev-parse", "--short=12", "HEAD"])?;
    let mut watched = vec!["HEAD".to_owned(), "packed-refs".to_owned()];
    watched.extend(git(&["symbolic-ref", "-q", "HEAD"]));
    for name in watched {
        if let Some(path) = git(&["rev-parse", "--git-path", &name]).map(PathBuf::from).filter(|p| p.exists()) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    Some(commit)
}

const STAGE_PROFILES: [(&str, &str); 4] = [("compute", "cs_6_6"), ("pixel", "ps_6_6"), ("vertex", "vs_6_6"), ("mesh", "ms_6_6")];

fn queries_without_skip(text: &str) -> usize {
    text.split("RayQuery<")
        .skip(1)
        .filter(|rest| rest.split('>').next().is_some_and(|flags| !flags.contains("RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES")))
        .count()
}

fn profile_for_stem(name: &str) -> Option<&'static str> {
    let (hash, stage) = name.split_once('.')?;
    if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    STAGE_PROFILES.iter().find(|(s, _)| *s == stage).map(|(_, p)| *p)
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn latest_include_time(dir: &Path, newest: &mut Option<SystemTime>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            latest_include_time(&path, newest);
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("hlsli" | "h")) {
            *newest = (*newest).max(mtime_of(&path));
        }
    }
}

fn dxc() -> PathBuf {
    if let Some(named) = std::env::var_os("DXC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    #[cfg(windows)]
    {
        let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let mut found: Vec<PathBuf> = std::fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|version| version.path().join("x64").join("dxc.exe"))
            .filter(|exe| exe.is_file())
            .collect();
        found.sort();
        if let Some(newest) = found.pop() {
            return newest;
        }
    }
    "dxc".into()
}

const DIAGNOSTICS_DEFINE: &str = "KELVAROQ_RT_COUNTS";

const DIAGNOSTICS_INCLUDE: &str = "rt_counts.hlsli";

const CUT_PREFIX: &str = "KELVAROQ_CUT_";

const CUT_FOLDER: &str = "cut";

fn compile_to_dxil(dxc: &Path, from: &Path, to: &Path, profile: &str, defines: &[&str]) -> Result<(), String> {
    let part = to.with_extension("dxil.part");
    let run = Command::new(dxc)
        .args(["-nologo", "-T", profile, "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"])
        .args(defines.iter().flat_map(|d| ["-D", *d]))
        .arg(from)
        .arg("-Fo")
        .arg(&part)
        .output()
        .map_err(|e| format!("dxc ({}) did not start: {e}; name the compiler in DXC", dxc.display()))?;
    if !run.status.success() {
        return Err(format!("{}:\n{}", from.display(), String::from_utf8_lossy(&run.stderr)));
    }
    std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display()))
}

fn copy_files(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{}: {e}", from.display())).flatten() {
        let path = entry.path();
        let stem = path.file_stem().and_then(|s| s.to_str());
        if !path.is_file() || !stem.is_some_and(|s| profile_for_stem(s).is_some()) {
            continue;
        }
        let into = to.join(entry.file_name());
        std::fs::copy(&path, &into).unwrap_or_else(|e| panic!("{} -> {}: {e}", path.display(), into.display()));
    }
}

fn cut_names(text: &str, folder: &Path) -> Vec<String> {
    fn scan(text: &str, names: &mut Vec<String>) {
        for (at, _) in text.match_indices(CUT_PREFIX) {
            let rest = &text[at + CUT_PREFIX.len()..];
            let named = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
            let end = rest.find(|c: char| !named(c)).unwrap_or(rest.len());
            if end > 0 {
                names.push(rest[..end].to_owned());
            }
        }
    }
    let mut names = Vec::new();
    scan(text, &mut names);
    for line in text.lines().map(str::trim).filter(|l| l.starts_with("#include")) {
        let local = |n: &&str| n.ends_with(".hlsli") && !n.contains(['/', '\\']);
        let Some(included) = line.split('"').nth(1).filter(local) else {
            continue;
        };
        if let Ok(text) = std::fs::read_to_string(folder.join(included)) {
            scan(&text, &mut names);
        }
    }
    names.sort();
    names.dedup();
    names
}

fn cut_forms(
    files: &[PathBuf],
    out: &Path,
    base: &[&str],
    include: Option<SystemTime>,
    switched: bool,
    compiler: &mut Option<PathBuf>,
) -> Vec<String> {
    let mut failed = Vec::new();
    let mut made: Vec<PathBuf> = Vec::new();
    for path in files.iter().filter(|p| p.extension().is_some_and(|e| e == "hlsl")) {
        let (Some(name), Some(folder)) = (path.file_stem().and_then(|s| s.to_str()), path.parent()) else {
            continue;
        };
        let Some(profile) = profile_for_stem(name) else {
            continue;
        };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        for cut in cut_names(&text, folder) {
            let into = out.join(CUT_FOLDER).join(format!("KELVAROQ_{cut}"));
            if let Err(e) = std::fs::create_dir_all(&into) {
                failed.push(format!("{}: {e}", into.display()));
                continue;
            }
            let to = into.join(format!("{name}.dxil"));
            made.push(to.clone());
            if matches!(cut.as_str(), "SHADOW_ATLAS_ORDER" | "WIDE_TILES" | "SHADOW_LOOPS") {
                let shipped = folder.with_file_name("replace-dxil").join(CUT_FOLDER)
                    .join(format!("KELVAROQ_{cut}")).join(format!("{name}.dxil"));
                if shipped.is_file() {
                    if let Err(e) = std::fs::copy(&shipped, &to) {
                        failed.push(format!("{} -> {}: {e}", shipped.display(), to.display()));
                    }
                    continue;
                }
            }
            let other_build = switched && text.contains(DIAGNOSTICS_INCLUDE);
            let from = mtime_of(path);
            if !other_build && mtime_of(&to).is_some_and(|t| Some(t) >= from && Some(t) >= include) {
                continue;
            }
            let define = format!("{CUT_PREFIX}{cut}");
            let defines: Vec<&str> = base.iter().copied().chain([define.as_str()]).collect();
            if let Err(e) = compile_to_dxil(compiler.get_or_insert_with(dxc), path, &to, profile, &defines) {
                failed.push(e);
            }
        }
    }
    let folders = std::fs::read_dir(out.join(CUT_FOLDER)).into_iter().flatten().flatten().map(|e| e.path());
    for folder in folders {
        for stale in std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()) {
            if stale.extension().is_some_and(|e| e == "dxil") && !made.contains(&stale) {
                let _ = std::fs::remove_file(&stale);
            }
        }
    }
    failed
}

fn replacements() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let shaders = repo.join("shaders");
    let sources = shaders.join("replace");
    let out = repo.join("target").join("shader-replace");
    let diagnostics = std::env::var_os("CARGO_FEATURE_DIAGNOSTICS").is_some();
    println!("cargo:rerun-if-changed={}", shaders.display());
    println!("cargo:rerun-if-changed={}", out.display());
    println!("cargo:rerun-if-env-changed=DXC");
    let Ok(entries) = std::fs::read_dir(&sources) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let unskipped: Vec<String> = files
        .iter()
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("hlsl" | "hlsli")))
        .filter_map(|p| {
            let n = queries_without_skip(&std::fs::read_to_string(p).ok()?);
            (n > 0).then(|| format!("{}: {n}", p.display()))
        })
        .collect();
    assert!(
        unskipped.is_empty(),
        "replacement shaders: RayQuery templates without RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES (docs/engine/building.md):\n{}",
        unskipped.join("\n")
    );
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let dxc_runs = Command::new(dxc()).arg("--version").output().is_ok_and(|o| o.status.success());
    if !dxc_runs {
        let built = shaders.join("replace-dxil");
        println!("cargo:warning=no dxc: the replacement shaders are copied from {}", built.display());
        copy_files(&built, &out);
        let cut = out.join(CUT_FOLDER);
        let _ = std::fs::remove_dir_all(&cut);
        let stored = std::fs::read_dir(built.join(CUT_FOLDER)).into_iter().flatten().flatten().map(|e| e.path());
        for folder in stored.filter(|p| p.is_dir()) {
            let into = cut.join(folder.file_name().expect("a folder's name"));
            std::fs::create_dir_all(&into).unwrap_or_else(|e| panic!("{}: {e}", into.display()));
            copy_files(&folder, &into);
        }
        if diagnostics {
            copy_files(&built.join("diagnostics"), &out);
        }
        return;
    }
    let stamp = repo.join("target").join("shader-replace.build");
    let made_for = if diagnostics { "diagnostics" } else { "player" };
    let switched = !std::fs::read_to_string(&stamp).is_ok_and(|was| was.trim() == made_for);
    let mut include = None;
    latest_include_time(&shaders, &mut include);
    let mut compiler: Option<PathBuf> = None;
    let mut failed: Vec<String> = Vec::new();
    let base: &[&str] = if diagnostics { &[DIAGNOSTICS_DEFINE] } else { &[] };
    failed.extend(cut_forms(&files, &out, base, include, switched, &mut compiler));
    for path in &files {
        let (Some(name), Some(kind)) =
            (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|e| e.to_str()))
        else {
            continue;
        };
        if !matches!(kind, "hlsl" | "views" | "interface") {
            continue;
        }
        let Some(profile) = profile_for_stem(name) else {
            failed.push(format!("{}: not named <16 hex digits>.<compute|pixel|vertex|mesh>.{kind}", path.display()));
            continue;
        };
        let from = mtime_of(path);
        if kind != "hlsl" {
            let to = out.join(format!("{name}.{kind}"));
            if mtime_of(&to) < from
                && let Err(e) = std::fs::copy(path, &to)
            {
                failed.push(format!("{}: {e}", to.display()));
            }
            continue;
        }
        let to = out.join(format!("{name}.dxil"));
        let other_build = switched && std::fs::read_to_string(path).is_ok_and(|text| text.contains(DIAGNOSTICS_INCLUDE));
        if !other_build && mtime_of(&to).is_some_and(|made| Some(made) >= from && Some(made) >= include) {
            continue;
        }
        if let Err(e) = compile_to_dxil(compiler.get_or_insert_with(dxc), path, &to, profile, base) {
            failed.push(e);
        }
    }
    assert!(failed.is_empty(), "replacement shaders:\n{}", failed.join("\n"));
    if switched {
        std::fs::write(&stamp, made_for).unwrap_or_else(|e| panic!("{}: {e}", stamp.display()));
    }
}
