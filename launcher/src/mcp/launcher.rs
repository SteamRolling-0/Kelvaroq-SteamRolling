// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub code: Option<i32>,
    pub lines: Vec<Value>,
}
impl Outcome {
    pub fn last(&self, event: &str) -> Option<&Value> {
        self.lines.iter().rev().find(|l| l["event"] == event)
    }
    pub fn all(&self, event: &str) -> Vec<Value> {
        self.lines.iter().filter(|l| l["event"] == event).cloned().collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Legacy,
    Job,
    Plan,
}

pub trait Launcher {
    fn run(&self, args: &[String], limit: Duration) -> Result<Outcome, String>;
    fn run_input(&self, args: &[String], input: &[u8], limit: Duration) -> Result<Outcome, String> {
        if input.is_empty() { self.run(args, limit) } else { Err("this launcher takes no standard input".into()) }
    }
    fn start(&self, args: &[String], wait: Duration, mode: StartMode) -> Result<Outcome, String>;
}

pub fn cleaned(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "KELVAROQ_CLI_CREATE_DIRS" | "KELVAROQ_CLI_BENCH_OUTPUT" | "KELVAROQ_CLI_PROFILE_CHANGES") {
        return false;
    }
    ["KELVAROQ_", "BENCHMARK_", "COR_", "CORECLR_", "DOTNET_"].iter().any(|p| upper.starts_with(p)) || upper == "__COMPAT_LAYER"
}
pub fn clean_env(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    vars.filter(|(k, _)| !cleaned(k)).collect()
}

pub struct Real {
    pub exe: PathBuf,
}
impl Real {
    pub fn beside() -> Result<Real, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("Kelvaroq.exe");
        if !exe.is_file() {
            return Err(format!("{} not found beside this program", exe.display()));
        }
        Ok(Real { exe })
    }
    fn command(&self, args: &[String], piped: bool) -> Command {
        let mut c = Command::new(&self.exe);
        c.arg("--cli").args(args).env_clear().envs(clean_env(std::env::vars())).stdin(if piped {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        c
    }
}
fn spawn(command: &mut Command) -> Result<Child, String> {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("starting the launcher: {e}"))
}
fn reader(child: &mut Child) -> mpsc::Receiver<Value> {
    let (tx, rx) = mpsc::sync_channel(16);
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut input = BufReader::new(out);
            for line in (&mut input).lines().map_while(Result::ok) {
                let v = serde_json::from_str::<Value>(&line).unwrap_or(Value::String(line));
                if tx.send(v).is_err() {
                    break;
                }
            }
            drop(tx);
            let _ = std::io::copy(&mut input, &mut std::io::sink());
        });
    }
    rx
}
impl Launcher for Real {
    fn run(&self, args: &[String], limit: Duration) -> Result<Outcome, String> {
        self.run_input(args, &[], limit)
    }
    fn run_input(&self, args: &[String], input: &[u8], limit: Duration) -> Result<Outcome, String> {
        let mut child = spawn(&mut self.command(args, !input.is_empty()))?;
        if let Some(mut stdin) = child.stdin.take() {
            let bytes = input.to_vec();
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&bytes);
            });
        }
        let rx = reader(&mut child);
        let until = Instant::now() + limit;
        let mut out = Outcome::default();
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => out.lines.push(v),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() > until {
                let _ = child.kill();
                return Err(format!("the launcher did not answer within {} s", limit.as_secs()));
            }
        }
        out.code = child.wait().ok().and_then(|s| s.code());
        Ok(out)
    }
    fn start(&self, args: &[String], wait: Duration, mode: StartMode) -> Result<Outcome, String> {
        read_start(&mut self.command(args, false), wait, mode)
    }
}

pub(super) fn read_start(command: &mut Command, wait: Duration, mode: StartMode) -> Result<Outcome, String> {
    let mut child = spawn(command)?;
    let lines = reader(&mut child);
    let (tx, exit) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait().ok().and_then(|s| s.code()));
    });
    Ok(collect_start(lines, exit, wait, mode))
}

fn collect_start(lines: mpsc::Receiver<Value>, exit: mpsc::Receiver<Option<i32>>, wait: Duration, mode: StartMode) -> Outcome {
    const EXIT_GRACE: Duration = Duration::from_secs(2);
    let until = Instant::now() + wait;
    let mut out = Outcome::default();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match lines.recv_timeout(left) {
            Ok(line) => {
                let event = line["event"].as_str();
                let terminal = matches!(event, Some("error" | "result"));
                let ready = matches!(event, Some("plan" | "started")) || (mode == StartMode::Job && event == Some("job"));
                out.lines.push(line);
                if ready || (terminal && mode == StartMode::Legacy) {
                    return out;
                }
                if !terminal {
                    continue;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) if mode == StartMode::Legacy => {
                out.code = exit.recv().ok().flatten();
                return out;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
        drop(lines);
        let grace = EXIT_GRACE.min(until.saturating_duration_since(Instant::now()));
        out.code = exit.recv_timeout(grace).ok().flatten();
        return out;
    }
    if mode != StartMode::Legacy {
        out.code = exit.try_recv().ok().flatten();
    }
    out
}
