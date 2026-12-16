// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use crate::engine_process::{self, Child};
use anyhow::Result;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Read};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{sync::mpsc, thread};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::preload::visual::tf;
use crate::preload::{Progress, Window};

fn needed(bytes: &[u8]) -> Option<u32> {
    std::str::from_utf8(bytes).ok()?.lines().find_map(|line| {
        line.trim()
            .strip_prefix("precompile-check ")?
            .trim()
            .parse()
            .ok()
    })
}

fn skipped(get: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    get("KELVAROQ_PIPELINE_PRECOMPILE").is_some_and(|v| v == "0")
        || get("KELVAROQ_SKIP_PRELOAD").is_some_and(|v| v == "1")
}

pub(crate) fn before_play(configure: &impl Fn() -> Result<Command>, extra: &[&str]) -> Result<()> {
    if skipped(|key| std::env::var_os(key)) {
        return Ok(());
    }
    let mut check = configure()?;
    check.args(["precompile", "--check"]).args(extra);
    let mut check = worker(check)?;
    drop(check.input);
    let mut bytes = Vec::new();
    check.output.read_to_end(&mut bytes)?;
    let status = check.child.wait()?;
    let Some(total) = status
        .success()
        .then(|| needed(&bytes))
        .flatten()
        .filter(|&v| v > 0)
    else {
        return Ok(());
    };
    let mut window = Window::open()?;
    let mut command = configure()?;
    command.arg("precompile").args(extra);
    let child = worker(command)?;
    crate::native::journal_state(&format!("preparing 0 {total}"));
    let mut shown = 0;
    let result = follow(child, total, |tick| {
        window.run(|skip| {
            let (progress, close) = tick(skip)?;
            if progress.done != shown {
                shown = progress.done;
                crate::native::journal_state(&format!(
                    "preparing {} {}",
                    progress.done, progress.total
                ));
            }
            Ok((progress, close))
        })
    });
    if std::env::var_os("KELVAROQ_LAUNCHER_UI").is_some_and(|v| v == "1")
        && std::env::var_os("KELVAROQ_LAUNCHER_DIAGNOSTICS").is_none_or(|v| v != "0")
        && let Some(home) = std::env::var_os("APPDATA")
    {
        let path = std::path::Path::new(&home).join("Kelvaroq/precompile.log");
        let _ = std::fs::remove_file(&path);
        if let Ok(mut file) = std::fs::File::options()
            .create_new(true)
            .write(true)
            .open(path)
        {
            use std::io::Write;
            match &result {
                Ok(p) => {
                    let _ = writeln!(
                        file,
                        "precompile done={} total={} failed={}",
                        p.done, p.total, p.failed
                    );
                }
                Err(_) => {
                    let _ = writeln!(file, "precompile total={total} exit=failed");
                }
            }
        }
    }
    result.map(|_| ())
}

struct Worker {
    child: Child,
    input: PipeWriter,
    output: PipeReader,
}

fn worker(mut command: Command) -> std::io::Result<Worker> {
    let (stdin, input) = std::io::pipe()?;
    let (output, stdout) = std::io::pipe()?;
    let stderr = std::fs::File::create("NUL")?;
    let child =
        engine_process::spawn(&mut command, [&stdin, &stdout, &stderr], CREATE_NO_WINDOW.0)?;
    Ok(Worker {
        child,
        input,
        output,
    })
}

type Tick<'a> = dyn FnMut(bool) -> Result<(Progress, bool)> + 'a;

fn follow(
    worker: Worker,
    total: u32,
    show: impl FnOnce(&mut Tick<'_>) -> Result<()>,
) -> Result<Progress> {
    let Worker {
        mut child,
        input,
        output,
    } = worker;
    let mut input = Some(input);
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(value) = Progress::parse(&line) {
                let _ = tx.send(value);
            }
        }
    });
    let mut value = Progress {
        done: 0,
        total,
        failed: 0,
    };
    let mut finished = None;
    let shown = show(&mut |skip| {
        if skip {
            input.take();
        }
        let read_all = reader.is_finished();
        for update in rx.try_iter() {
            value = update;
        }
        if finished.is_none() && read_all && child.try_wait()?.is_some() {
            finished = Some(Instant::now());
        }
        let close = finished.is_some_and(|t| skip || t.elapsed() > Duration::from_millis(380));
        Ok((value, close))
    });
    drop(input);
    let status = child.wait()?;
    let _ = reader.join();
    shown?;
    anyhow::ensure!(status.success(), "{}", tf("cliPreloadExit", &[&status]));
    Ok(rx.try_iter().last().unwrap_or(value))
}
