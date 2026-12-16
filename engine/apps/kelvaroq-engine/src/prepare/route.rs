// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use kelvaroq_hle::modules::graphics::d3d12x::prepare;
use kelvaroq_hle::modules::input::gameinput::{is_key_line, keys_file_followed};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Signal {
    Created(u64),
    Quiet(Duration),
    Draws(u64),
    Frames(u64),
    Input,
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Signal::Created(n) => write!(f, "created {n}"),
            Signal::Quiet(d) => write!(f, "quiet {}", d.as_secs_f64()),
            Signal::Draws(n) => write!(f, "draws {n}"),
            Signal::Frames(n) => write!(f, "frames {n}"),
            Signal::Input => write!(f, "input"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    Key(String),
    Wait(Duration),
    Until(Signal, Option<Duration>),
}

pub(super) fn read(path: &Path) -> Result<Vec<(usize, Step)>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading the route {}", path.display()))?;
    parse(&text, is_key_line).map_err(|(line, e)| anyhow!("the route {}, line {line}: {e}", path.display()))
}

fn seconds(word: &str) -> Result<Duration, String> {
    word.parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
        .ok_or_else(|| format!("`{word}` is no number of seconds"))
}

fn count(word: &str) -> Result<u64, String> {
    word.parse::<u64>().map_err(|_| format!("`{word}` is no whole number"))
}

fn signal(words: &[&str]) -> Result<Signal, String> {
    Ok(match words {
        ["created", n] => Signal::Created(count(n)?),
        ["quiet", s] => Signal::Quiet(seconds(s)?),
        ["draws", n] => Signal::Draws(count(n)?),
        ["frames", n] => Signal::Frames(count(n)?),
        ["input"] => Signal::Input,
        _ => return Err("not a signal (created <n>, quiet <s>, draws <n>, frames <n>, input)".into()),
    })
}

fn step(line: &str, key: &impl Fn(&str) -> bool) -> Result<Option<Step>, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    Ok(Some(match words.as_slice() {
        [] => return Ok(None),
        ["wait", s] => Step::Wait(seconds(s)?),
        ["wait", ..] => return Err("`wait <s>`".to_owned()),
        ["until", signal_words @ .., "max", s] => Step::Until(signal(signal_words)?, Some(seconds(s)?)),
        ["until", rest @ ..] => Step::Until(signal(rest)?, None),
        _ if key(line) => Step::Key(words.join(" ")),
        _ => return Err("neither a key line (`<key> [<hold s> [<after s>]]`) nor `wait` or `until`".to_owned()),
    }))
}

fn parse(text: &str, key: impl Fn(&str) -> bool) -> Result<Vec<(usize, Step)>, (usize, String)> {
    let mut steps = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if let Some(step) = step(line, &key).map_err(|e| (i + 1, e))? {
            steps.push((i + 1, step));
        }
    }
    Ok(steps)
}

pub(super) fn play(steps: Vec<(usize, Step)>, keys: PathBuf) -> Result<()> {
    std::thread::Builder::new()
        .name("kelvaroq-prepare-route".into())
        .spawn(move || {
            tracing::info!(steps = steps.len(), "prepare: route: started");
            for (line, step) in steps {
                match step {
                    Step::Key(text) => press(line, &text, &keys),
                    Step::Wait(d) => std::thread::sleep(d),
                    Step::Until(signal, most) => until(line, signal, most),
                }
            }
            tracing::info!("prepare: route: every step is played");
        })
        .context("starting the route's thread")?;
    Ok(())
}

fn press(line: usize, text: &str, keys: &Path) {
    let began = Instant::now();
    let mut said = false;
    while !keys_file_followed() || prepare::signals().holding_input {
        if !said && began.elapsed() >= Duration::from_secs(10) {
            said = true;
            tracing::info!(line, "prepare: route: a key waits for the title's input");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let written = std::fs::OpenOptions::new()
        .append(true)
        .open(keys)
        .and_then(|mut file| file.write_all(format!("{text}\n").as_bytes()));
    match written {
        Ok(()) => tracing::info!(line, "prepare: route: key {text}"),
        Err(e) => tracing::warn!(line, "prepare: route: key {text} not written to the keys file: {e}"),
    }
}

fn until(line: usize, signal: Signal, most: Option<Duration>) {
    let began = Instant::now();
    let frames = prepare::signals().frames;
    let _ = prepare::take_most_draws();
    let mut draws = 0;
    loop {
        let s = prepare::signals();
        draws = draws.max(prepare::take_most_draws());
        let holds = match signal {
            Signal::Created(n) => s.created >= n,
            Signal::Quiet(d) => s.since_creation.is_some_and(|quiet| quiet >= d),
            Signal::Draws(n) => draws >= n,
            Signal::Frames(n) => s.frames.saturating_sub(frames) >= n,
            Signal::Input => !s.holding_input,
        };
        if holds {
            tracing::info!(line, "prepare: route: until {signal}: met after {:.1} s", began.elapsed().as_secs_f64());
            return;
        }
        if let Some(most) = most
            && began.elapsed() >= most
        {
            tracing::warn!(
                line,
                created = s.created,
                frames = s.frames.saturating_sub(frames),
                most_draws = draws,
                "prepare: route: until {signal}: not met in {:.1} s, the route goes on",
                most.as_secs_f64()
            );
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
