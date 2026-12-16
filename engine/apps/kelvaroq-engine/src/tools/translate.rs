// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod checks;
mod counts;
mod execz;
mod program;
mod psv;
mod summary;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use kelvaroq_shader::emit::host::{self, Host};
use kelvaroq_shader::emit::validator::Validator;
use kelvaroq_shader::emit::{self, Vendor};
use kelvaroq_shader::{Container, FourCC, native_programs};
use walkdir::WalkDir;

use crate::tools::shader::{MAX_FILE, Source, sources};
use checks::Checks;
use kelvaroq_hle::modules::graphics::d3d12x::shader_replace;
use program::Comparison;

const DEFAULT_SEEDS: u32 = 16;
const FALLBACK_THREADS: usize = 4;

#[derive(Default)]
struct Tally {
    containers: usize,
    duplicates: usize,
    programs: usize,
    translated: usize,
    instructions: usize,
    structured: usize,
    vector: usize,
    guarded: usize,
    opaque: usize,
    lane_branches: usize,
    uniform_branches: usize,
    tracked: usize,
    loaded: usize,
    built: usize,
    constant: usize,
    dynamic: usize,
    scalar: usize,
    used: usize,
    untraced_used: BTreeMap<String, usize>,
    unlisted: usize,
    io_programs: usize,
    io_raised: usize,
    interpolated: usize,
    vertex_values: usize,
    exports: BTreeMap<&'static str, usize>,
    compressed: usize,
    emit_programs: usize,
    emitted: usize,
    validated: usize,
    pipelines: usize,
    cs_programs: usize,
    cs_emitted: usize,
    cs_validated: usize,
    cs_pipelines: usize,
    ms_programs: usize,
    ms_emitted: usize,
    ms_validated: usize,
    ms_pipelines: usize,
    replaced: usize,
    live_quads: usize,
    live_quad_kills: [usize; 2],
    live_quads_before: usize,
    lds_split: usize,
    lds_meetings: [usize; 2],
    halves: [usize; 12],
    failed: BTreeMap<String, (usize, String)>,
    fired: BTreeMap<&'static str, usize>,
    list: bool,
    lines: Vec<String>,
    exact: Option<u32>,
    exact_counts: [usize; 5],
    exact_example: Option<String>,
    exact_shapes: [[u64; 3]; 2],
    exact_mesh: [u64; 6],
    reciprocals: [usize; 3],
    wave_skip: [usize; 3],
    wave_skip_refused: BTreeMap<&'static str, usize>,
    wave_skip_changed: [usize; 4],
}

impl Tally {
    fn fail(&mut self, reason: String, example: impl FnOnce() -> String) {
        if self.list {
            let e = example();
            self.lines.push(format!("{e}  {reason}"));
            self.failed.entry(reason).or_insert((0, e)).0 += 1;
            return;
        }
        self.failed
            .entry(reason)
            .or_insert_with(|| (0, example()))
            .0 += 1;
    }
}

pub fn run(
    paths: Vec<PathBuf>,
    validate: bool,
    pipelines: bool,
    list: bool,
    exact: bool,
    jobs: Option<usize>,
) -> Result<()> {
    let roots = crate::default_paths(paths)?;
    shader_replace::open().map_err(anyhow::Error::msg)?;
    take_host_profile()?;
    let dll = if validate { find_validator()? } else { None };
    if pipelines {
        Host::new().map_err(anyhow::Error::msg)?;
    }
    let seeds = exact.then(exact_seeds);
    let threads = jobs.unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(FALLBACK_THREADS, usize::from)
    });
    let workers = Workers {
        list,
        seeds,
        validate,
        dll,
        pipelines,
        threads,
    };
    let seen = Mutex::new(HashSet::new());
    let total = Mutex::new(Tally::default());
    for root in &roots {
        for entry in WalkDir::new(root).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let size = entry.metadata().map_or(0, |meta| meta.len());
            if size > MAX_FILE {
                continue;
            }
            if let Ok(data) = std::fs::read(entry.path()) {
                workers.translate_file(entry.path(), &data, &seen, &total);
            }
        }
    }
    let total = total.into_inner().unwrap_or_else(|e| e.into_inner());
    summary::print(total, seeds);
    Ok(())
}

fn take_host_profile() -> Result<()> {
    let lanes = std::env::var("KELVAROQ_HOST_MAX_WAVE").ok();
    if let Some(lanes) = lanes.and_then(|value| value.parse::<u32>().ok()) {
        emit::set_host_max_wave(lanes);
    }
    let Ok(maker) = std::env::var("KELVAROQ_HOST_VENDOR") else {
        return Ok(());
    };
    let Some(vendor) = Vendor::parse(&maker) else {
        bail!("KELVAROQ_HOST_VENDOR={maker}: not a maker (nvidia, amd, intel, other, or a hex id)");
    };
    emit::set_host_vendor(vendor);
    Ok(())
}

fn find_validator() -> Result<Option<PathBuf>> {
    let dll = Validator::default_path();
    Validator::load(dll.as_deref()).map_err(anyhow::Error::msg)?;
    summary::print_validator(dll.as_deref().unwrap_or(Path::new("dxil.dll")));
    Ok(dll)
}

fn exact_seeds() -> u32 {
    let given = std::env::var("KELVAROQ_EXACT_SEEDS").ok();
    let given = given.and_then(|value| value.trim().parse::<u32>().ok());
    given.filter(|&seeds| seeds > 0).unwrap_or(DEFAULT_SEEDS)
}

struct Workers {
    list: bool,
    seeds: Option<u32>,
    validate: bool,
    dll: Option<PathBuf>,
    pipelines: bool,
    threads: usize,
}

impl Workers {
    fn translate_file(
        &self,
        path: &Path,
        data: &[u8],
        seen: &Mutex<HashSet<blake3::Hash>>,
        total: &Mutex<Tally>,
    ) {
        let found = sources(data);
        let next = AtomicUsize::new(0);
        let (found, next) = (&found, &next);
        std::thread::scope(|scope| {
            for worker in 0..self.threads.min(found.len()) {
                scope.spawn(move || {
                    if kelvaroq_tracy::ON {
                        kelvaroq_tracy::thread_name(&format!("kelvaroq-translate-{worker}"));
                    }
                    let mut tally = Tally {
                        list: self.list,
                        exact: self.seeds,
                        ..Tally::default()
                    };
                    let mut checks = self.checks();
                    while let Some(source) = found.get(next.fetch_add(1, Ordering::Relaxed)) {
                        translate(source, path, seen, &mut tally, &mut checks);
                    }
                    lock(total).merge(tally);
                });
            }
        });
    }

    fn checks(&self) -> Checks {
        let validator = if self.validate {
            Validator::load(self.dll.as_deref()).ok()
        } else {
            None
        };
        let host = if self.pipelines {
            Host::new().ok().map(|device| (device, host::stub_ps()))
        } else {
            None
        };
        Checks { validator, host }
    }
}

fn translate(
    source: &Source,
    path: &Path,
    seen: &Mutex<HashSet<blake3::Hash>>,
    t: &mut Tally,
    checks: &mut Checks,
) {
    let place = || format!("{}{}", path.display(), source.label());
    let Some(bytes) = source.bytes() else {
        t.fail("corrupt record".to_owned(), place);
        return;
    };
    let digest = blake3::hash(&bytes).to_hex();
    let hash = &digest[..16];
    let _zone = kelvaroq_tracy::zone!("translate (offline)", "{hash}");
    let container_place = || format!("{} #{hash}", place());
    t.containers += 1;
    let parsed = Container::parse(&bytes).ok();
    let found = parsed
        .as_ref()
        .and_then(|c| Some((c, c.part(FourCC::DXIL)?)));
    let Some((container, dxil)) = found else {
        t.fail("no DXIL part (SM5 or older)".to_owned(), container_place);
        return;
    };
    let code = blake3::hash(dxil.data);
    let code_digest = code.to_hex();
    let site = || format!("{} ~{}", container_place(), &code_digest[..8]);
    let first_seen = lock(seen).insert(code);
    if !first_seen {
        t.duplicates += 1;
        if t.list {
            t.lines.push(format!("{}  duplicate", site()));
        }
        return;
    }
    let programs = match native_programs(dxil.data) {
        Ok(programs) => programs,
        Err(error) => {
            t.fail(error.to_string(), site);
            return;
        }
    };
    if program::comparison() == Comparison::Execz {
        execz::compare_container(&bytes, &programs, t, &site);
    }
    program::translate_all(container, hash, &programs, &site, t, checks);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
