// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod progress;
pub(super) mod quiet;
mod shipped;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use kelvaroq_core::logging::{PRECOMPILE, PRECOMPILE_WARNINGS};
use kelvaroq_hle::modules::graphics::d3d12x::manifest::{self, BuildId, Manifest};
use kelvaroq_hle::modules::graphics::d3d12x::offline::{self, Counts, ManifestFile, Plan, Taken};
use kelvaroq_hle::modules::graphics::d3d12x;
use progress::{Phase, Progress};

const RELAUNCHED: &str = "KELVAROQ_PRECOMPILE_RELAUNCHED";

fn relaunched() -> bool {
    std::env::var_os(RELAUNCHED).is_some()
}

pub(super) fn start_log() {
    match kelvaroq_core::logging::init_precompile(!relaunched()) {
        Ok(path) => tracing::info!(target: PRECOMPILE, "precompile: log {}", path.display()),
        Err(e) => tracing::warn!("precompile: no log of its own ({e}), it logs to stderr alone"),
    }
    let mut set: Vec<String> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            let value = value.to_string_lossy();
            let value = if value.contains(['\\', '/', ':']) { "<path>".into() } else { value };
            name.starts_with("KELVAROQ_").then(|| format!("{name}={value}"))
        })
        .collect();
    set.sort();
    tracing::info!(
        target: PRECOMPILE,
        "precompile: kelvaroq {} {}{}, variables set: {}",
        env!("CARGO_PKG_VERSION"),
        env!("KELVAROQ_COMMIT"),
        if relaunched() { ", the copy started after the host device's removal" } else { "" },
        if set.is_empty() { "none".to_owned() } else { set.join(" ") }
    );
}

struct Relaunched {
    code: i32,
    done: usize,
    failed: usize,
}

fn counts(line: &str) -> Option<(usize, usize)> {
    let mut words = line.strip_prefix("precompile ")?.split(' ');
    let done = words.next()?.parse().ok()?;
    words.next()?.parse::<usize>().ok()?;
    let failed = words.next()?.parse().ok()?;
    words.next().is_none().then_some((done, failed))
}

fn relaunch(
    made: usize,
    shown: usize,
    total: usize,
    report: &mut impl FnMut(usize, usize) -> io::Result<()>,
    progress: &mut Progress,
) -> Result<Relaunched> {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(std::env::args_os().skip(1))
        .env(RELAUNCHED, "1")
        .env("KELVAROQ_PRECOMPILE_PROGRESS", "0")
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    quiet::for_copy(&mut command);
    let mut child = command.spawn()?;
    tracing::info!(target: PRECOMPILE, pid = child.id(), "precompile: the copy is started");
    let (mut done, mut failed) = (shown, 0);
    let passed = child.stdout.take().map_or(Ok(()), |out| -> io::Result<()> {
        for line in io::BufReader::new(out).lines() {
            let line = line?;
            match counts(&line) {
                Some((d, f)) => {
                    done = done.max((made + d).min(total));
                    failed = f;
                    progress.counts(done, total, failed);
                    report(done, failed)?;
                }
                None => println!("{line}"),
            }
        }
        Ok(())
    });
    if passed.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    passed?;
    let code = status.code().unwrap_or(1);
    tracing::info!(target: PRECOMPILE, code, done, total, failed, "precompile: the copy ended");
    Ok(Relaunched { code, done, failed })
}

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn interrupt(event: u32) -> i32 {
    if matches!(event, 0 | 1) {
        STOP.store(true, Ordering::Release);
        return 1;
    }
    0
}

fn watch_cancel() -> io::Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    unsafe {
        SetConsoleCtrlHandler(Some(interrupt), 1);
        SetConsoleCtrlHandler(None, 0);
    }
    if std::env::var_os("KELVAROQ_DESKTOP_LOG").is_some()
        || std::env::var_os("KELVAROQ_PRECOMPILE_BATCH").is_some_and(|v| v == "0")
    {
        std::thread::Builder::new()
            .name("precompile-input".into())
            .spawn(|| {
                use std::io::BufRead;
                for line in io::stdin().lock().split(b'\n') {
                    let Ok(line) = line else { break };
                    if let Some(n) = thread_line(&line) {
                        quiet::threads(n);
                        tracing::info!(target: PRECOMPILE, threads = n, "precompile: the launcher sets the threads that make pipelines (0: all the PC allows)");
                    } else if let Some(on) = quiet::line(&line) {
                        quiet::set(on);
                    }
                }
                STOP.store(true, Ordering::Release);
            })?;
    }
    Ok(())
}

fn thread_line(line: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(line).ok()?.trim();
    let mut words = text.split_ascii_whitespace();
    if words.next()? != "threads" {
        return None;
    }
    let n = words.next()?.parse().ok()?;
    words.next().is_none().then_some(n)
}

pub(crate) fn installed_build() -> std::result::Result<BuildId, String> {
    let game = kelvaroq_core::Config::load()
        .ok()
        .and_then(|c| c.game_dir)
        .ok_or("KELVAROQ_GAME_DIR is not set")?;
    let config = std::fs::read_to_string(game.join("MicrosoftGame.config"))
        .map_err(|e| format!("the game folder's MicrosoftGame.config does not read ({})", e.kind()))?;
    let exe = shipped::title_executable(&config)
        .ok_or("the game folder's MicrosoftGame.config names no executable")?;
    crate::tools::manifest::build_id(&game.join(exe))
        .map_err(|_| "the executable MicrosoftGame.config names does not read as an image".to_owned())
}

struct Chosen {
    path: Option<PathBuf>,
    file: Option<ManifestFile>,
    refused: Option<String>,
}

impl Chosen {
    fn find(named: Option<&Path>, console: crate::Console) -> Chosen {
        let Some(path) = offline::manifest_path(named) else {
            return Chosen { path: None, file: None, refused: None };
        };
        let file = match ManifestFile::open(&path) {
            Ok(file) => file,
            Err(e) => {
                return Chosen { path: Some(path), file: None, refused: Some(format!("not read ({e})")) };
            }
        };
        let refused = match &file.manifest {
            Err(why) => Some(format!("it does not read as a manifest ({why})")),
            Ok(m) => {
                let console = manifest::Console::from(console).name();
                shipped::refusal(console, m.console.name(), &m.build, installed_build())
            }
        };
        Chosen { path: Some(path), file: Some(file), refused }
    }

    fn manifest(&self) -> Option<&Manifest> {
        self.file.as_ref().and_then(|f| f.manifest.as_ref().ok())
    }

    fn taken(&self) -> Taken<'_> {
        let Some(file) = &self.file else {
            return Taken::None;
        };
        match (&file.manifest, &self.refused) {
            (Ok(manifest), None) => Taken::Used { manifest, digest: &file.digest },
            _ => Taken::Refused { digest: &file.digest },
        }
    }

    fn line(&self, console: crate::Console, counts: Option<Counts>, added: usize) -> String {
        let Some(path) = &self.path else {
            return format!(
                "precompile: pipeline manifest: none for {} (no --manifest, no {}, none packaged): the cache's list alone",
                manifest::Console::from(console).name(),
                offline::MANIFEST_VAR
            );
        };
        let found = match (&self.file, self.manifest(), counts) {
            (Some(file), Some(m), Some(c)) => format!(
                "{}, file {}, the pipelines of {}: {} records, {} with their shaders saved, {} waiting for them; ",
                m.build,
                file.digest,
                m.console.name(),
                c.total,
                c.buildable,
                c.waiting
            ),
            _ => String::new(),
        };
        let taken = match &self.refused {
            None => format!("used, {added} records added beside the cache's list"),
            Some(why) => format!("refused, {why}: the cache's list alone"),
        };
        format!("precompile: pipeline manifest {}: {found}{taken}", path.display())
    }
}

pub(super) fn lower(threads: Option<usize>, background: bool) -> bool {
    let threads = threads.or_else(|| std::env::var("KELVAROQ_PRECOMPILE_THREADS").ok().and_then(|v| v.trim().parse().ok()));
    if let Some(n) = threads.filter(|&n| n > 0) {
        offline::set_thread_cap(n);
        tracing::info!(target: PRECOMPILE, threads = n, "precompile: at most {n} threads make pipelines");
    }
    let background = background || std::env::var_os("KELVAROQ_PRECOMPILE_BACKGROUND").is_some_and(|v| v == "1");
    if background {
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, PROCESS_MODE_BACKGROUND_BEGIN, SetPriorityClass,
        };
        let (class, mode) = unsafe {
            (SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS), SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN))
        };
        tracing::info!(
            target: PRECOMPILE,
            below_normal = class != 0,
            background_mode = mode != 0,
            "precompile: in the background (below-normal priority, Windows' background mode)"
        );
    }
    background
}

pub(crate) fn manifest_for_play(console: crate::Console) {
    let chosen = Chosen::find(None, console);
    let name = manifest::Console::from(console).name();
    let Some(path) = chosen.path.clone() else {
        tracing::info!("pipelines: no manifest of pipeline keys for {name} (none packaged, no {})", offline::MANIFEST_VAR);
        return;
    };
    let Chosen { file, refused, .. } = chosen;
    match (file.map(|f| f.manifest), refused) {
        (Some(Ok(m)), None) => {
            let (records, marks, drawn) =
                (m.records.len(), m.marks.len(), m.marks.iter().filter(|k| k.drawn.is_some()).count());
            let build = m.build;
            let taken = manifest::play::use_in_play(m);
            tracing::info!(
                records,
                marks,
                drawn,
                taken,
                "pipelines: the manifest of pipeline keys {} ({build}) is the run's: its drawn pipelines are made and kept \
                 before their first draw",
                path.display()
            );
        }
        (_, why) => tracing::info!(
            "pipelines: the manifest of pipeline keys {} is not the run's: {}",
            path.display(),
            why.unwrap_or_else(|| "it does not read".to_owned())
        ),
    }
}

pub(super) fn run(
    cache: Option<PathBuf>,
    check: bool,
    console: crate::Console,
    manifest: Option<PathBuf>,
) -> Result<()> {
    offline::for_preparation();
    if !check {
        kelvaroq_hle::settings::watch_driver_cache(None, true);
    }
    let ran = precompile(cache, check, console, manifest.as_deref());
    if !check && let Err(e) = &ran {
        tracing::error!(target: PRECOMPILE, "precompile: ended with an error: {e:#}");
    }
    if !check {
        kelvaroq_hle::settings::driver_cache_last_check();
    }
    ran
}

fn precompile(
    cache: Option<PathBuf>,
    check: bool,
    console: crate::Console,
    named: Option<&Path>,
) -> Result<()> {
    if !check {
        crate::preflight::check(crate::preflight::For::Precompile);
    }
    let root = match cache {
        Some(path) => path,
        None => kelvaroq_core::Config::load()?.cache_dir,
    };
    let pipelines = root.join(console.pipeline_subdir());
    let shared = kelvaroq_core::store::shared_dir(&root);
    let shaders = shared.as_deref().unwrap_or(&root).join(kelvaroq_core::store::TRANSLATIONS);
    kelvaroq_core::ensure_outside_repo(&shaders)?;
    kelvaroq_core::ensure_outside_repo(&pipelines)?;
    kelvaroq_hle::device::console::set(console.into());
    let mut progress = if check {
        None
    } else {
        std::fs::create_dir_all(&pipelines)?;
        let path = progress::path_for(&pipelines);
        if let Some(parent) = path.as_deref().and_then(|p| p.parent()) {
            std::fs::create_dir_all(parent)?;
        }
        let progress = Progress::new(path)?;
        watch_cancel()?;
        Some(progress)
    };
    if !check {
        tracing::info!(
            target: PRECOMPILE,
            "precompile: console {}, cache {}",
            console.pipeline_subdir(),
            pipelines.display()
        );
    }
    if let Some(shared) = shared {
        kelvaroq_core::ensure_outside_repo(&shared)?;
        crate::shared_store::migrate(&root, &pipelines, &shared, !check);
        d3d12x::use_shared_store(shared);
    }
    d3d12x::use_pipeline_cache(pipelines.clone());
    d3d12x::use_shader_cache(shaders);
    let chosen = Chosen::find(named, console);
    let plan = Plan::load(chosen.taken())?;
    let counts = chosen.manifest().map(|m| plan.manifest_counts(m));
    tracing::info!(target: PRECOMPILE, "{}", chosen.line(console, counts, plan.added()));
    let total = plan.outstanding();
    let Some(ref mut progress) = progress else {
        let total = if total == 0 { 0 } else { plan.buildable() };
        if total == 0 {
            plan.finish()?;
        }
        println!("{}", shipped::check_line(total));
        if let Some(e) = plan.essential() {
            println!("precompile scope essential {total} {}", e.total);
        }
        if named.is_some() {
            let c = counts.filter(|_| chosen.refused.is_none()).unwrap_or_default();
            println!("{}", shipped::manifest_line(c.total, c.buildable, c.waiting));
        }
        return Ok(());
    };

    let mut out = io::stdout().lock();
    if let Some(e) = plan.essential() {
        writeln!(out, "precompile scope essential {total} {}", e.total)?;
    }
    let mut report = |done, failed| -> io::Result<()> {
        writeln!(out, "precompile {done} {total} {failed}")?;
        out.flush()
    };
    report(0, 0)?;
    progress.threads(plan.active_threads());
    progress.at_work(plan.at_work());
    progress.time_left(Some(plan.time_left()));
    progress.counts(0, total, 0);
    progress.phase(Phase::Building)?;
    if total > 0 {
        d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    }
    let mut last = Instant::now();
    let mut built = plan.build(&STOP, |done, failed| {
        if done == total || last.elapsed() >= Duration::from_millis(200) {
            progress.at_work(plan.at_work());
            progress.time_left(Some(plan.time_left()));
            progress.counts(done, total, failed);
            report(done, failed)?;
            last = Instant::now();
        }
        Ok(())
    })?;
    let mut copy = None;
    if built.left() > 0 {
        if relaunched() || STOP.load(Ordering::Acquire) {
            built.give_up();
        } else {
            tracing::warn!(
                target: PRECOMPILE,
                left = built.left(),
                "precompile: the host device was removed ({}): the jobs left go to a copy of this process, on a new device",
                built.removed().unwrap_or("no reason given")
            );
            match relaunch(built.done - built.failed, built.done, total, &mut report, progress) {
                Ok(ran) => copy = Some(ran),
                Err(e) => {
                    tracing::warn!(target: PRECOMPILE, "precompile: no copy ran ({e:#}): the jobs left failed");
                    built.give_up();
                }
            }
        }
    }
    let (done, failed) = copy.as_ref().map_or((built.done, built.failed), |c| (c.done, c.failed));
    let waiting = if copy.is_none() { built.waiting_for_containers().min(failed) } else { 0 };
    let failed = failed - waiting;
    progress.counts(done, total, failed);
    progress.phase(Phase::Saving)?;
    let cancelled = done < total && STOP.load(Ordering::Acquire);
    let failure = match &copy {
        Some(c) => !cancelled && (c.code != 0 || failed > 0 || done < total),
        None => failed > 0,
    };
    if copy.is_none() && !cancelled && failed == 0 {
        plan.finish()?;
    }
    if waiting > 0 {
        tracing::info!(
            target: PRECOMPILE,
            waiting,
            "precompile: {waiting} pipelines wait for shaders the title gives at its first entry into the world: they are made then, behind the world curtain, and by the next precompile"
        );
    }
    progress.phase(if cancelled {
        Phase::Cancelled
    } else if failure {
        Phase::Failed
    } else {
        Phase::Done
    })?;
    report(done, failed)?;
    let (logged, not_logged) = kelvaroq_core::logging::precompile_lines();
    let copied = copy.as_ref().map_or(String::new(), |c| {
        format!("; the copy on a new device ended with exit code {}: {done} of {total} done, {failed} failed", c.code)
    });
    tracing::info!(
        target: PRECOMPILE,
        "precompile: summary: {built}{copied}; {}; warning lines: {logged} logged, {not_logged} past the first {PRECOMPILE_WARNINGS} not logged",
        if cancelled { "cancelled" } else if failure { "failed" } else { "done" }
    );
    if let Some(c) = copy {
        if c.code != 0 {
            std::process::exit(c.code);
        }
        return Ok(());
    }
    ensure!(
        cancelled || failed == 0,
        "{failed} of {total} pipelines could not be cached"
    );
    Ok(())
}
