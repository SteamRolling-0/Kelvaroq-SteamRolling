// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{KeyState, PadState, Rumbler, Source};

const HOLD: Duration = Duration::from_millis(200);
const MAX_HOLD: Duration = Duration::from_secs(60);
const MAX_AFTER: Duration = Duration::from_secs(600);
const LOOK: Duration = Duration::from_millis(50);

fn key_code(name: &str) -> Option<u8> {
    let name = name.trim();
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0x6F + n);
    }
    Some(match name {
        "Enter" => 0x0D,
        "Esc" => 0x1B,
        "Tab" => 0x09,
        "Back" => 0x08,
        "Up" => 0x26,
        "Down" => 0x28,
        "Left" => 0x25,
        "Right" => 0x27,
        "Space" => 0x20,
        "Ins" | "Insert" => 0x2D,
        "Home" => 0x24,
        "End" => 0x23,
        "PgUp" => 0x21,
        "PgDn" => 0x22,
        "Ctrl" => 0xA2,
        "Shift" => 0xA0,
        "Slash" | "/" => 0xBF,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => k.as_bytes()[0].to_ascii_uppercase(),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Held {
    from: Instant,
    until: Instant,
    vk: u8,
    said: bool,
}

fn line(text: &str, read: Instant) -> Option<Held> {
    let mut words = text.split_whitespace();
    let vk = key_code(words.next()?)?;
    let mut seconds = |default: Duration, max: Duration| -> Option<Duration> {
        match words.next() {
            None => Some(default),
            Some(word) => Some(Duration::try_from_secs_f64(word.parse().ok()?).ok()?.min(max)),
        }
    };
    let hold = seconds(HOLD, MAX_HOLD)?;
    let after = seconds(Duration::ZERO, MAX_AFTER)?;
    if words.next().is_some() {
        return None;
    }
    let from = read + after;
    Some(Held { from, until: from + hold, vk, said: false })
}

pub fn is_key_line(text: &str) -> bool {
    line(text, Instant::now()).is_some()
}

static FOLLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn keys_file_followed() -> bool {
    FOLLOWED.load(std::sync::atomic::Ordering::Relaxed)
}

struct Follower {
    path: PathBuf,
    at: u64,
    rest: Vec<u8>,
    held: Vec<Held>,
    looked: Option<Instant>,
}

impl Follower {
    fn new(path: PathBuf) -> Self {
        let at = std::fs::metadata(&path).map_or(0, |m| m.len());
        Self { path, at, rest: Vec::new(), held: Vec::new(), looked: None }
    }

    fn look(&mut self, now: Instant) {
        use std::io::{Read, Seek, SeekFrom};
        if self.looked.is_some_and(|t| now < t + LOOK) {
            return;
        }
        self.looked = Some(now);
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return;
        };
        let len = file.metadata().map_or(self.at, |m| m.len());
        if len < self.at {
            self.at = 0;
            self.rest.clear();
        }
        if len == self.at || file.seek(SeekFrom::Start(self.at)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.read_to_end(&mut bytes) else {
            return;
        };
        self.at += read as u64;
        self.rest.extend_from_slice(&bytes);
        let Some(end) = self.rest.iter().rposition(|&b| b == b'\n') else {
            return;
        };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        for text in String::from_utf8_lossy(&lines).lines().map(str::trim).filter(|l| !l.is_empty()) {
            match line(text, now) {
                Some(held) => self.held.push(held),
                None => tracing::warn!(line = %text, "KELVAROQ_KEYS_FILE: not a key line, skipped"),
            }
        }
    }

    fn held(&mut self, now: Instant, down: &mut Vec<u8>) {
        self.held.retain(|h| now < h.until);
        for h in self.held.iter_mut().filter(|h| h.from <= now) {
            if !std::mem::replace(&mut h.said, true) {
                tracing::info!(vk = format_args!("{:#04x}", h.vk), "scripted keys: a key of KELVAROQ_KEYS_FILE goes down");
            }
            if !down.contains(&h.vk) {
                down.push(h.vk);
            }
        }
    }
}

pub(crate) fn script_only() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_INPUT_SCRIPT_ONLY").is_some_and(|v| v == "1");
        if on {
            tracing::info!(
                "input: KELVAROQ_INPUT_SCRIPT_ONLY=1: the real keyboard, mouse and pads are ignored; only scripted keys reach the title and the layer"
            );
        }
        on
    })
}

pub(crate) fn benchmark() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let run = std::env::var_os("BENCHMARK_RUN_DIR").is_some_and(|v| !v.is_empty());
        let real = std::env::var_os("KELVAROQ_BENCH_REAL_INPUT").is_some_and(|v| v == "1");
        if run && !real {
            tracing::info!(
                "input: a benchmark runs: the real pads, keyboard and mouse are ignored; only the scenario drives the \
                 title, and Escape ends the run; the layer's keys (the panel's two, F10) and its menu still \
                 answer, the title never gets them (KELVAROQ_BENCH_REAL_INPUT=1 keeps the real input)"
            );
        }
        run && !real
    })
}

pub(crate) fn real_input_kept() -> bool {
    script_only() || benchmark()
}

const ESCAPE: u8 = 0x1B;

struct Silenced {
    host: Box<dyn Source>,
    quits: bool,
    escape_down: bool,
    quit: Box<dyn FnMut() + Send>,
    notice: Option<PathBuf>,
    asked: bool,
    looked: Option<Instant>,
    every: Duration,
}

impl Silenced {
    fn player_asked(&mut self) -> bool {
        let Some(notice) = &self.notice else { return false };
        let now = Instant::now();
        if self.looked.is_none_or(|at| now.duration_since(at) >= self.every) {
            self.looked = Some(now);
            let asked = notice.exists();
            if asked != self.asked {
                tracing::info!(
                    asked,
                    "input: the launcher's notice that the benchmark waits for the player: the real input {} the title",
                    if asked { "reaches" } else { "is kept from" }
                );
                self.asked = asked;
            }
        }
        self.asked
    }
}

impl Source for Silenced {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        if self.player_asked() { self.host.pad(slot) } else { None }
    }
    fn keys(&mut self) -> Vec<KeyState> {
        if self.player_asked() {
            return self.host.keys();
        }
        let keys = self.host.keys();
        let menu = kelvaroq_gpu::overlay::menu_visible();
        if self.quits {
            let down = !menu && keys.iter().any(|k| k.virtual_key == ESCAPE);
            if down && !self.escape_down {
                (self.quit)();
            }
            self.escape_down = down;
        }
        if self.quits {
            let p = crate::settings::profile::current();
            layer_keys(keys, menu, [p.cycle_key, p.hotkey])
        } else {
            Vec::new()
        }
    }
    fn rumbler(&self) -> Rumbler {
        self.host.rumbler()
    }
}

fn layer_keys(keys: Vec<KeyState>, menu: bool, panel: [u8; 2]) -> Vec<KeyState> {
    const F10: u8 = 0x79;
    keys.into_iter()
        .filter(|k| menu || k.virtual_key == F10 || (k.virtual_key != 0 && panel.contains(&k.virtual_key)))
        .collect()
}

pub(super) fn real(host: Box<dyn Source>) -> Box<dyn Source> {
    if !real_input_kept() {
        return host;
    }
    let quit = || {
        tracing::info!("input: Escape during the benchmark: the run ends (the window's close)");
        crate::modules::system::lifecycle::close_window();
    };
    let in_benchmark = benchmark() && !script_only();
    let notice = in_benchmark
        .then(|| std::env::var_os("BENCHMARK_RUN_DIR"))
        .flatten()
        .map(|dir| PathBuf::from(dir).join("bench-notice.json"));
    Box::new(Silenced {
        host,
        quits: in_benchmark,
        escape_down: false,
        quit: Box::new(quit),
        notice,
        asked: false,
        looked: None,
        every: Duration::from_millis(500),
    })
}

struct Harness {
    inner: Box<dyn Source>,
    keys: Vec<(Duration, u8)>,
    start: Option<Instant>,
    file: Option<Follower>,
    polled: Option<Instant>,
    input_time: Duration,
    was_held: bool,
}

impl Source for Harness {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        self.inner.pad(slot)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        let mut keys = self.inner.keys();
        let now = Instant::now();
        let held = kelvaroq_gpu::pipeline::holding_input();
        let last = self.polled.replace(now);
        if let Some(last) = last
            && !held
            && !self.was_held
        {
            self.input_time += now - last;
        }
        if held != self.was_held {
            tracing::info!(held, input_s = format_args!("{:.1}", self.input_time.as_secs_f64()), "scripted keys: the layer {} the title's input; KELVAROQ_KEYS' clock {}", if held { "holds" } else { "gives back" }, if held { "stands" } else { "runs again" });
            self.was_held = held;
        }
        if self.start.is_none() {
            self.start = Some(now);
            tracing::info!(keys = self.keys.len(), "scripted keys: KELVAROQ_KEYS counts the title's input time from its first poll");
        }
        let mut down = Vec::new();
        if self.start.is_some() && !held {
            let t = self.input_time;
            for &(at, vk) in &self.keys {
                if t >= at && t < at + HOLD && !down.contains(&vk) {
                    down.push(vk);
                }
            }
        }
        if let Some(file) = &mut self.file {
            file.look(now);
            file.held(now, &mut down);
        }
        for vk in down {
            if !keys.iter().any(|k| k.virtual_key == vk) {
                keys.push(KeyState { virtual_key: vk, ..Default::default() });
            }
        }
        keys
    }

    fn rumbler(&self) -> Rumbler {
        self.inner.rumbler()
    }
}

pub(super) fn wrap(inner: Box<dyn Source>) -> Box<dyn Source> {
    let list = std::env::var("KELVAROQ_KEYS").unwrap_or_default();
    let keys: Vec<(Duration, u8)> = list
        .split(',')
        .filter_map(|entry| {
            let (at, key) = entry.split_once(':')?;
            Some((Duration::try_from_secs_f64(at.trim().parse().ok()?).ok()?, key_code(key)?))
        })
        .collect();
    let file = std::env::var_os("KELVAROQ_KEYS_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
    if keys.is_empty() && file.is_none() {
        return inner;
    }
    tracing::info!(keys = keys.len(), file = ?file, "scripted keys (KELVAROQ_KEYS, KELVAROQ_KEYS_FILE) on the keyboard's share of the input");
    let file = file.map(Follower::new);
    FOLLOWED.store(file.is_some(), std::sync::atomic::Ordering::Relaxed);
    Box::new(Harness { inner, keys, start: None, file, polled: None, input_time: Duration::ZERO, was_held: false })
}
