// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::time::{Duration, Instant};

use super::{
    A, B, DOWN, GUIDE, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, Source, UP, VIEW, X, Y,
};

const BUTTONS: [(&str, u32); 15] = [
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("MENU", MENU),
    ("VIEW", VIEW),
    ("UP", UP),
    ("DOWN", DOWN),
    ("LEFT", LEFT),
    ("RIGHT", RIGHT),
    ("LEFT_SHOULDER", LEFT_SHOULDER),
    ("RIGHT_SHOULDER", RIGHT_SHOULDER),
    ("LEFT_STICK", LEFT_STICK),
    ("RIGHT_STICK", RIGHT_STICK),
    ("GUIDE", GUIDE),
];

const TAP_DURATION: Duration = Duration::from_millis(150);
const LOOK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    Seconds(Duration),
    After(Duration),
    Frame(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Press(u32, Duration),
    Down(u32),
    Up(u32),
    Stick(usize, f32, f32),
    Trigger(usize, f32),
    Unplug,
    Plug,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    when: When,
    what: What,
}

fn button_label(bit: u32) -> &'static str {
    BUTTONS.iter().find(|b| b.1 == bit).map_or("?", |b| b.0)
}

fn side_label(side: usize) -> &'static str {
    if side == 0 { "l" } else { "r" }
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            What::Press(b, held) => write!(f, "press {} {} ms", button_label(b), held.as_millis()),
            What::Down(b) => write!(f, "down {}", button_label(b)),
            What::Up(b) => write!(f, "up {}", button_label(b)),
            What::Stick(s, x, y) => write!(f, "stick {} {x} {y}", side_label(s)),
            What::Trigger(s, v) => write!(f, "trigger {} {v}", side_label(s)),
            What::Unplug => write!(f, "unplug"),
            What::Plug => write!(f, "plug"),
        }
    }
}

fn when(word: &str) -> Result<When, String> {
    if let Some(after) = word.strip_prefix('+') {
        return match when(after) {
            Ok(When::Seconds(d)) => Ok(When::After(d)),
            _ => Err(format!("bad time `{word}` (`+<seconds>s`)")),
        };
    }
    if let Some(frame) = word.strip_prefix('f') {
        frame
            .parse()
            .map(When::Frame)
            .map_err(|_| format!("bad frame `{word}`"))
    } else if let Some(seconds) = word.strip_suffix('s') {
        seconds
            .parse::<f64>()
            .ok()
            .filter(|s| *s >= 0.0)
            .and_then(|s| Duration::try_from_secs_f64(s).ok())
            .map(When::Seconds)
            .ok_or_else(|| format!("bad time `{word}`"))
    } else {
        Err(format!("`{word}` is no time (`<seconds>s`, `+<seconds>s` or `f<frame>`)"))
    }
}

fn button(word: &str) -> Result<u32, String> {
    BUTTONS
        .iter()
        .find(|b| b.0.eq_ignore_ascii_case(word))
        .map(|b| b.1)
        .ok_or_else(|| format!("unknown button `{word}`"))
}

fn side(word: &str) -> Result<usize, String> {
    match word {
        "l" | "L" => Ok(0),
        "r" | "R" => Ok(1),
        _ => Err(format!("`{word}` is neither l nor r")),
    }
}

fn level(word: &str, low: f32) -> Result<f32, String> {
    word.parse::<f32>()
        .ok()
        .filter(|v| (low..=1.0).contains(v))
        .ok_or_else(|| format!("`{word}` is not a number from {low} to 1"))
}

fn what(words: &[&str]) -> Result<What, String> {
    Ok(match words {
        ["press", b] => What::Press(button(b)?, TAP_DURATION),
        ["press", b, ms] => {
            let ms = ms
                .parse::<u64>()
                .ok()
                .filter(|&ms| ms > 0)
                .ok_or_else(|| format!("`{ms}` is no hold in milliseconds"))?;
            What::Press(button(b)?, Duration::from_millis(ms))
        }
        ["down", b] => What::Down(button(b)?),
        ["up", b] => What::Up(button(b)?),
        ["stick", s, x, y] => What::Stick(side(s)?, level(x, -1.0)?, level(y, -1.0)?),
        ["trigger", s, v] => What::Trigger(side(s)?, level(v, 0.0)?),
        ["unplug"] => What::Unplug,
        ["plug"] => What::Plug,
        _ => return Err("not a step (press, down, up, stick, trigger, unplug, plug)".into()),
    })
}

fn step(line: &str) -> Option<Result<Step, String>> {
    let line = line.split('#').next().unwrap_or_default();
    let words: Vec<&str> = line.split_whitespace().collect();
    let (first, rest) = words.split_first()?;
    Some(when(first).and_then(|when| what(rest).map(|what| Step { when, what })))
}

fn parse(text: &str) -> Result<Vec<Step>, (usize, String)> {
    let mut steps = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if let Some(step) = step(line) {
            steps.push(step.map_err(|e| (i + 1, e))?);
        }
    }
    Ok(steps)
}

fn settle(steps: Vec<Step>, read: Duration) -> Vec<Step> {
    steps
        .into_iter()
        .map(|s| match s.when {
            When::After(d) => Step { when: When::Seconds(read + d), ..s },
            _ => s,
        })
        .collect()
}

struct Follow {
    path: std::path::PathBuf,
    at: u64,
    rest: Vec<u8>,
    looked: Option<Instant>,
}

impl Follow {
    fn appended(&mut self, now: Instant) -> Vec<String> {
        use std::io::{Read, Seek, SeekFrom};
        if self.looked.is_some_and(|t| now < t + LOOK) {
            return Vec::new();
        }
        self.looked = Some(now);
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return Vec::new();
        };
        let len = file.metadata().map_or(self.at, |m| m.len());
        if len < self.at {
            self.at = 0;
            self.rest.clear();
        }
        if len == self.at || file.seek(SeekFrom::Start(self.at)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.read_to_end(&mut bytes) else {
            return Vec::new();
        };
        self.at += read as u64;
        self.rest.extend_from_slice(&bytes);
        let Some(end) = self.rest.iter().rposition(|&b| b == b'\n') else {
            return Vec::new();
        };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        String::from_utf8_lossy(&lines).lines().map(str::to_owned).collect()
    }
}

struct Timeline {
    started: Instant,
    pending: Vec<Step>,
    buttons: u32,
    releases: Vec<(Instant, u32)>,
    sticks: [Option<(f32, f32)>; 2],
    triggers: [Option<f32>; 2],
    unplugged: bool,
}

struct ScriptedPad {
    host: Box<dyn Source>,
    timeline: Timeline,
    unplug_file: Option<std::path::PathBuf>,
    looked: Option<Instant>,
    file_unplugged: bool,
    out: bool,
    follow: Follow,
}

impl ScriptedPad {
    fn follow(&mut self) {
        let now = Instant::now();
        let lines = self.follow.appended(now);
        if lines.is_empty() {
            return;
        }
        let read = now.saturating_duration_since(self.timeline.started);
        for line in lines {
            match step(&line) {
                None => {}
                Some(Ok(step)) => {
                    tracing::info!(line = %line.trim(), process_age_s = format_args!("{:.1}", read.as_secs_f64()), "input script: a line appended");
                    self.timeline.pending.extend(settle(vec![step], read));
                }
                Some(Err(e)) => tracing::warn!(line = %line.trim(), "input script: an appended line skipped: {e}"),
            }
        }
    }
}

impl Timeline {
    fn new(started: Instant, pending: Vec<Step>) -> Self {
        Self {
            started,
            pending,
            buttons: 0,
            releases: Vec::new(),
            sticks: [None; 2],
            triggers: [None; 2],
            unplugged: false,
        }
    }

    fn advance(&mut self, now: Instant, frame: impl FnOnce() -> u64) {
        let buttons = &mut self.buttons;
        self.releases.retain(|&(at, bit)| {
            let due = at <= now;
            if due {
                *buttons &= !bit;
            }
            !due
        });
        if self.pending.is_empty() {
            return;
        }
        let elapsed = now.saturating_duration_since(self.started);
        let frame = frame();
        let due = |s: &Step| match s.when {
            When::Seconds(at) => elapsed >= at,
            When::After(at) => elapsed >= at,
            When::Frame(at) => frame >= at,
        };
        let (due, left): (Vec<Step>, Vec<Step>) =
            std::mem::take(&mut self.pending).into_iter().partition(due);
        self.pending = left;
        for step in due {
            tracing::debug!(
                "input script: frame {frame}, {:.1} s: {}",
                elapsed.as_secs_f64(),
                step.what
            );
            match step.what {
                What::Press(bit, held) => {
                    self.buttons |= bit;
                    self.releases.push((now + held, bit));
                }
                What::Down(bit) => self.buttons |= bit,
                What::Up(bit) => self.buttons &= !bit,
                What::Stick(s, x, y) => self.sticks[s] = (x != 0.0 || y != 0.0).then_some((x, y)),
                What::Trigger(s, v) => self.triggers[s] = (v != 0.0).then_some(v),
                What::Unplug => self.unplugged = true,
                What::Plug => self.unplugged = false,
            }
        }
    }

    fn over(&self, pad: PadState) -> PadState {
        let [(left_x, left_y), (right_x, right_y)] = [
            self.sticks[0].unwrap_or((pad.left_x, pad.left_y)),
            self.sticks[1].unwrap_or((pad.right_x, pad.right_y)),
        ];
        PadState {
            buttons: pad.buttons | self.buttons,
            left_trigger: self.triggers[0].unwrap_or(pad.left_trigger),
            right_trigger: self.triggers[1].unwrap_or(pad.right_trigger),
            left_x,
            left_y,
            right_x,
            right_y,
        }
    }
}

#[cfg(test)]
pub(super) fn replay(text: &str) -> impl FnMut(u64) -> Option<PadState> {
    let start = Instant::now();
    let mut timeline = Timeline::new(start, settle(parse(text).unwrap(), Duration::ZERO));
    move |us| {
        timeline.advance(start + Duration::from_micros(us), || 0);
        (!timeline.unplugged).then(|| timeline.over(PadState::default()))
    }
}

impl Source for ScriptedPad {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        let host = self.host.pad(slot);
        if slot != 0 {
            return host;
        }
        self.follow();
        self.timeline
            .advance(Instant::now(), kelvaroq_gpu::submission::frame::current);
        if let Some(file) = &self.unplug_file
            && self.looked.is_none_or(|t| t.elapsed() >= LOOK)
        {
            self.looked = Some(Instant::now());
            self.file_unplugged = file.exists();
        }
        let out = self.timeline.unplugged || self.file_unplugged;
        if out != self.out {
            self.out = out;
            tracing::info!(
                frame = kelvaroq_gpu::submission::frame::current(),
                "input script: slot 0 {}",
                if out { "unplugged" } else { "plugged back" }
            );
        }
        if out {
            return None;
        }
        Some(self.timeline.over(host.unwrap_or_default()))
    }
    fn keys(&mut self) -> Vec<super::KeyState> {
        self.host.keys()
    }
    fn rumbler(&self) -> super::Rumbler {
        self.host.rumbler()
    }
}

fn process_created_at() -> Instant {
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    let now = Instant::now();
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let created = Duration::from_nanos(created.saturating_mul(100));
    let since_1601 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        + Duration::from_secs(11_644_473_600);
    let start = since_1601
        .checked_sub(created)
        .filter(|_| ok != 0 && created != Duration::ZERO)
        .and_then(|age| now.checked_sub(age));
    match start {
        Some(start) => start,
        None => {
            tracing::warn!("input script: no process start time; seconds count from now");
            now
        }
    }
}

pub(super) fn wrap(host: Box<dyn Source>) -> Box<dyn Source> {
    let Some(path) = std::env::var_os("KELVAROQ_INPUT_SCRIPT").filter(|p| !p.is_empty()) else {
        return host;
    };
    let path = std::path::PathBuf::from(path);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            tracing::warn!(path = %path.display(), %e, "input script: not read, none is played");
            return host;
        }
    };
    match parse(&text) {
        Ok(steps) => {
            let started = process_created_at();
            let steps = settle(steps, started.elapsed());
            tracing::info!(
                path = %path.display(),
                steps = steps.len(),
                process_age_s = format_args!("{:.1}", started.elapsed().as_secs_f64()),
                "input script: played on pad slot 0, which is connected from now on"
            );
            if let Some(file) = std::env::var_os("KELVAROQ_PAD_UNPLUG_FILE").filter(|p| !p.is_empty()) {
                tracing::info!(
                    "input script: slot 0 is unplugged while {} exists (KELVAROQ_PAD_UNPLUG_FILE)",
                    std::path::Path::new(&file).display()
                );
            }
            Box::new(ScriptedPad {
                host,
                timeline: Timeline::new(started, steps),
                unplug_file: std::env::var_os("KELVAROQ_PAD_UNPLUG_FILE").filter(|p| !p.is_empty()).map(Into::into),
                looked: None,
                file_unplugged: false,
                out: false,
                follow: Follow { path, at: text.len() as u64, rest: Vec::new(), looked: None },
            })
        }
        Err((line, e)) => {
            tracing::warn!(path = %path.display(), line, "input script: refused, none is played: {e}");
            host
        }
    }
}
