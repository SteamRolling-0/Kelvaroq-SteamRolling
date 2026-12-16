// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use super::sandbox;
use serde_json::{Map, Value, json};

#[derive(Clone, Copy)]
pub enum Kind {
    Game,
    RunId,
    ShotName,
    JobId,
    SessionId,
    ProfileName,
    Int(i64, i64),
    Bool,
    Enum(&'static [&'static str]),
    Settings,
    Factors,
    Crop,
    Zones,
}
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub about: &'static str,
}
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub read_only: bool,
    pub destructive: bool,
    pub open_world: bool,
    pub params: &'static [Param],
}
const fn p(name: &'static str, kind: Kind, required: bool, about: &'static str) -> Param {
    Param { name, kind, required, about }
}
const GAME: Param = p("game", Kind::Game, true, "The game's number in list_games.");
const RUN: Param = p("id", Kind::RunId, true, "A run's id from list_results: run:<folder>, sweep:<folder> or sweep:<folder>/step-<n>.");
const JOB: Param = p("job_id", Kind::JobId, true, "The job's id from bench_start, prep_start or profile_apply_to_game.");
const MATRIX: &[Param] = &[
    GAME,
    p("factors", Kind::Factors, false, "The settings whose values change, by the catalogue's keys (get_settings_reference): {\"upscaler_mode\": [\"quality\", \"performance\"]}."),
    p("set", Kind::Settings, false, "Settings fixed for every game, the references included: {\"upscaler\": \"dlss\"}."),
    p("strategy", Kind::Enum(&["oat", "grid"]), false, "oat (default): one setting at a time from the base; grid: every combination (bounded)."),
    p("order", Kind::Enum(&["interleaved", "random"]), false, "interleaved (default) or random (with seed); references open, recur every 4 values and close the job either way."),
    p("seed", Kind::Int(0, 2_147_483_647), false, "The seed of a random order."),
    p("repeat", Kind::Int(1, 5), false, "Games per combination (default 1)."),
    p("max_games", Kind::Int(1, 24), false, "A lower bound of games for this job (the player's own bound applies anyway)."),
    p("zones", Kind::Zones, false, "The route's zones each game flies (default [1, 2])."),
    p("profile", Kind::ProfileName, false, "A profile's name (profile_list) as the base instead of the game's own settings."),
    p("shots", Kind::Enum(&["default", "all", "off"]), false, "The captures taken (12 at most)."),
];
pub const TOOLS: &[Tool] = &[
    Tool { name: "get_config", title: "This PC", about: "This PC as the engine needs it: cards (VRAM, budget, driver and date, Resizable BAR, DXR, mesh shaders), processor, memory, Windows, displays, hardware scheduling, power plan, battery, and what the engine saw of each game. Nothing that identifies the player or the machine.", read_only: true, destructive: false, open_world: false, params: &[] },
    Tool { name: "list_games", title: "Library", about: "The library's games: number, title, console, shaders' state.", read_only: true, destructive: false, open_world: false, params: &[] },
    Tool { name: "get_status", title: "Status", about: "What runs now (an engine, the launcher's window and its state, an agent's job) and each game's shaders: ready, partial, building or needed; prep_incomplete; the welcome screens passed. A benchmark needs the game prepared and past its welcome screens.", read_only: true, destructive: false, open_world: false, params: &[p("game", Kind::Game, false, "One game's number (default: all).")] },
    Tool { name: "get_settings_reference", title: "Settings reference", about: "The settings' catalogue: each key, its values, default, when it applies, the variable that overrides it, and its constraints (requires). The keys a matrix takes.", read_only: true, destructive: false, open_world: false, params: &[p("scope", Kind::Enum(&["graphics", "title", "all"]), false, "graphics.json's own fields, the title's, or all (default).")] },
    Tool { name: "get_game_settings", title: "A game's settings", about: "A game's settings in effect, the values its file holds that the engine refuses, and the settings an environment variable imposes.", read_only: true, destructive: false, open_world: false, params: &[GAME] },
    Tool { name: "validate_settings", title: "Validate settings", about: "Checks settings key by key (the catalogue's keys and values) and their constraints, without writing anything.", read_only: true, destructive: false, open_world: false, params: &[p("settings", Kind::Settings, true, "{\"upscaler\": \"dlss\", \"upscaler_mode\": \"performance\"}")] },
    Tool { name: "profile_save", title: "Save a profile", about: "Saves the agent's own profile of settings (agent\\profiles, apart from the player's presets): only the fields these settings write. The player is asked first in Kelvaroq, and told when it replaces one.", read_only: false, destructive: true, open_world: false, params: &[p("name", Kind::ProfileName, true, "The profile's name."), p("settings", Kind::Settings, true, "The settings, by the catalogue's keys.")] },
    Tool { name: "profile_list", title: "Profiles", about: "The agent's profiles.", read_only: true, destructive: false, open_world: false, params: &[] },
    Tool { name: "profile_delete", title: "Delete a profile", about: "Deletes one of the agent's profiles (never a preset of the player's). The player is asked first in Kelvaroq.", read_only: false, destructive: true, open_world: false, params: &[p("name", Kind::ProfileName, true, "The profile's name.")] },
    Tool { name: "profile_apply_to_game", title: "Apply a profile to a game", about: "Writes a profile into the game's own settings after a backup (profile_restore_game puts it back). The player is asked first in Kelvaroq; refused without an answer in 120 s.", read_only: false, destructive: true, open_world: false, params: &[GAME, p("profile", Kind::ProfileName, true, "The profile's name.")] },
    Tool { name: "profile_restore_game", title: "Restore a game's settings", about: "Puts back the game's settings as they were before a profile was applied (the latest backup). The player is asked first.", read_only: false, destructive: true, open_world: false, params: &[GAME] },
    Tool { name: "prep_start", title: "Prepare a game", about: "Starts the preparation of a game's shaders (a job: follow it with job_wait). The player is asked first in Kelvaroq.", read_only: false, destructive: false, open_world: false, params: &[GAME, p("level", Kind::Enum(&["essential", "complete"]), false, "essential (default) or complete.")] },
    Tool { name: "bench_plan", title: "Plan a benchmark", about: "The plan of a benchmark job without playing it: its games (a throwaway first, references interleaved, the combinations), what each changes, the combinations skipped and why (a value the base holds is said to be the base's), the minutes. Bounds: 24 games and 90 minutes by default (0 in the player's settings means this default), or the player's lower ones.", read_only: true, destructive: false, open_world: false, params: MATRIX },
    Tool { name: "bench_start", title: "Start a benchmark", about: "Starts a benchmark job (bench_plan's plan): the player is asked first in Kelvaroq, the game takes the screen and the launcher steps aside. Returns the job's id at once; follow it with job_wait. The noise and the drift are measured by the references; a verdict comes only beyond them.", read_only: false, destructive: false, open_world: false, params: MATRIX },
    Tool { name: "job_status", title: "A job's state", about: "A job's state (asking, running, done, interrupted, failed, refused), its step, its code and reason.", read_only: true, destructive: false, open_world: false, params: &[JOB] },
    Tool { name: "job_wait", title: "Wait for a job", about: "Waits up to timeout_s (50 at most) for a job's next events after cursor; returns them, the next cursor and the state. Call again until the state is done, interrupted, failed or refused.", read_only: true, destructive: false, open_world: false, params: &[JOB, p("cursor", Kind::Int(0, 1_000_000), false, "The events already read (0: from the start)."), p("timeout_s", Kind::Int(1, 50), false, "Seconds to wait (default 45).")] },
    Tool { name: "job_stop", title: "Stop a job", about: "Stops this session's own job under way: its game ends as Esc ends it; the job ends interrupted.", read_only: false, destructive: true, open_world: false, params: &[JOB] },
    Tool { name: "list_results", title: "Results", about: "The benchmarks' results, newest first: id, status, figures, marks (origin, automated, sweep and step, throwaway, first_after_prep, driver_busy...).", read_only: true, destructive: false, open_world: false, params: &[p("limit", Kind::Int(1, 500), false, "At most this many (default 50).")] },
    Tool { name: "get_result", title: "A result", about: "A run's results (summary, or full), the settings applied, its marks, its pipelines counted, its captures counted.", read_only: true, destructive: false, open_world: false, params: &[RUN, p("detail", Kind::Enum(&["summary", "full"]), false, "summary (default) or full.")] },
    Tool { name: "compare_results", title: "Compare two results", about: "Two runs compared: refused when they are not comparable (route, save, version, driver, console, output); a difference only beyond the known noise.", read_only: true, destructive: false, open_world: false, params: &[p("a", Kind::RunId, true, "The first run's id."), p("b", Kind::RunId, true, "The second run's id.")] },
    Tool { name: "get_frames", title: "Frame times", about: "A run's frame times by slices (least, mean, most), a histogram, every stutter over 50 and 100 ms with its zone and phase, the card's clocks and the driver's load on the same clock; frames paged with offset and limit. Each list holds 500 items at most by default (most): slices merged into wider ones, the stutters, clocks and probe cut, the items left out counted in truncated; narrow with zone or widen step_ms.", read_only: true, destructive: false, open_world: false, params: &[RUN, p("zone", Kind::Int(1, 16), false, "One zone only."), p("step_ms", Kind::Int(10, 10_000), false, "The slices' width (default 100)."), p("offset", Kind::Int(0, 100_000_000), false, "The first frame of the page."), p("limit", Kind::Int(1, 5000), false, "Frames in the page (none without it)."), p("most", Kind::Int(10, 3000), false, "Items at most in each of slices, stutters, clocks and probe (default 500).")] },
    Tool { name: "list_shots", title: "A run's captures", about: "The captures a run took: name, zone, hour, point.", read_only: true, destructive: false, open_world: false, params: &[RUN] },
    Tool { name: "get_shot", title: "A capture", about: "A capture as an image (1280 pixels wide by default, 1568 at most), cropped from the 1920-pixel original if asked. Only when the player allowed agents to see the captures; the image then goes to the AI's provider.", read_only: true, destructive: false, open_world: false, params: &[RUN, p("name", Kind::ShotName, true, "The capture's name (list_shots)."), p("max_width", Kind::Int(160, 1568), false, "Width at most (default 1280)."), p("crop", Kind::Crop, false, "[x, y, w, h] in the original's pixels.")] },
    Tool { name: "compare_shots", title: "Compare captures", about: "Two runs' captures paired by zone, hour and point, as images side by side (4 images at most a call). Only when the player allowed agents to see the captures. Look at them before calling a setting without effect.", read_only: true, destructive: false, open_world: false, params: &[p("a", Kind::RunId, true, "The first run's id."), p("b", Kind::RunId, true, "The second run's id."), p("pair", Kind::Int(0, 100), false, "Which pair first (default 0)."), p("max_width", Kind::Int(160, 1568), false, "Width at most (default 1280).")] },
    Tool { name: "list_sessions", title: "Measured sessions", about: "The measured sessions (a game played with \"Measure this game\").", read_only: true, destructive: false, open_world: false, params: &[] },
    Tool { name: "get_session", title: "A measured session", about: "A measured session's figures by minute.", read_only: true, destructive: false, open_world: false, params: &[p("id", Kind::SessionId, true, "session:<name> from list_sessions.")] },
    Tool { name: "send_preview", title: "Removed in test.46", about: "Removed in test.46: results stay on this PC.", read_only: true, destructive: false, open_world: false, params: &[RUN] },
    Tool { name: "send_results", title: "Removed in test.46", about: "Removed in test.46: results stay on this PC.", read_only: false, destructive: false, open_world: true, params: &[RUN] },
];
pub const FRAMES_MOST: usize = 500;
pub fn fit_frames(v: &mut Value, most: usize) {
    let most = most.max(1);
    let mut cut = Map::new();
    if let Some(slices) = v["slices"].as_array().filter(|a| a.len() > most).cloned() {
        let k = slices.len().div_ceil(most);
        let f = |s: &Value, key: &str| s[key].as_f64().unwrap_or(0.0);
        let merged: Vec<Value> = slices
            .chunks(k)
            .map(|c| {
                let frames: f64 = c.iter().map(|s| f(s, "frames")).sum();
                let mean = if frames > 0.0 { c.iter().map(|s| f(s, "mean") * f(s, "frames")).sum::<f64>() / frames } else { 0.0 };
                let least = c.iter().map(|s| f(s, "min")).fold(f64::INFINITY, f64::min);
                let peak = c.iter().map(|s| f(s, "max")).fold(0.0, f64::max);
                json!({"t": c[0]["t"], "min": least, "mean": (mean * 100.0).round() / 100.0, "max": peak, "frames": frames as u64})
            })
            .collect();
        cut.insert("slices".into(), json!(slices.len() - merged.len()));
        if let Some(step) = v["step_ms"].as_u64() {
            v["step_ms"] = json!(step * k as u64);
        }
        v["slices"] = Value::Array(merged);
    }
    for key in ["stutters", "clocks", "probe"] {
        if let Some(a) = v[key].as_array_mut().filter(|a| a.len() > most) {
            cut.insert(key.into(), json!(a.len() - most));
            a.truncate(most);
        }
    }
    if !cut.is_empty() {
        v["truncated"] = Value::Object(cut);
    }
}
pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

fn schema_of(kind: Kind, about: &str) -> Value {
    let mut v = match kind {
        Kind::Game => json!({"type": "integer", "minimum": 1, "maximum": 500}),
        Kind::RunId => json!({"type": "string", "pattern": "^(run|sweep):[0-9]{8}-[0-9]{6}(-[a-z0-9]{1,32})?(/(step|run|config)-[0-9]{1,3})?$"}),
        Kind::ShotName => json!({"type": "string", "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$"}),
        Kind::JobId => json!({"type": "string", "pattern": "^job:[0-9]{8}-[0-9]{6}-[0-9a-f]{4}$"}),
        Kind::SessionId => json!({"type": "string", "pattern": "^session:[A-Za-z0-9_.-]{1,80}$"}),
        Kind::ProfileName => json!({"type": "string", "minLength": 1, "maxLength": 40, "pattern": "^[\\p{L}\\p{N} _-]+$"}),
        Kind::Int(a, b) => json!({"type": "integer", "minimum": a, "maximum": b}),
        Kind::Bool => json!({"type": "boolean"}),
        Kind::Enum(values) => json!({"type": "string", "enum": values}),
        Kind::Settings => json!({"type": "object", "maxProperties": 32, "additionalProperties": {"type": "string", "maxLength": 64}, "propertyNames": {"pattern": "^[a-z][a-z0-9_]{0,63}$"}}),
        Kind::Factors => json!({"type": "object", "maxProperties": 8, "propertyNames": {"pattern": "^[a-z][a-z0-9_]{0,63}$"},
            "additionalProperties": {"type": "array", "minItems": 1, "maxItems": 16, "items": {"type": "string", "maxLength": 64}}}),
        Kind::Crop => json!({"type": "array", "minItems": 4, "maxItems": 4, "items": {"type": "integer", "minimum": 0, "maximum": 16384}}),
        Kind::Zones => json!({"type": "array", "minItems": 1, "maxItems": 16, "items": {"type": "integer", "minimum": 1, "maximum": 16}}),
    };
    v["description"] = Value::String(about.to_string());
    v
}
pub fn describe(t: &Tool) -> Value {
    let mut props = Map::new();
    for p in t.params {
        props.insert(p.name.to_string(), schema_of(p.kind, p.about));
    }
    let required: Vec<&str> = t.params.iter().filter(|p| p.required).map(|p| p.name).collect();
    json!({
        "name": t.name,
        "title": t.title,
        "description": t.about,
        "inputSchema": {"type": "object", "properties": props, "required": required, "additionalProperties": false},
        "annotations": {"title": t.title, "readOnlyHint": t.read_only, "destructiveHint": t.destructive, "idempotentHint": t.read_only, "openWorldHint": t.open_world}
    })
}

fn key_ok(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && k.as_bytes()[0].is_ascii_lowercase() && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
fn word_ok(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64 && !v.chars().any(|c| c.is_control() || c == ';' || c == '=' || c == ',')
}
pub fn check(t: &Tool, args: &Value) -> Result<(), String> {
    let empty = Map::new();
    let obj = match args {
        Value::Object(o) => o,
        Value::Null => &empty,
        _ => return Err("arguments: an object".into()),
    };
    for k in obj.keys() {
        if !t.params.iter().any(|p| p.name == k) {
            return Err(format!("{k}: not an input of {}", t.name));
        }
    }
    for p in t.params {
        let Some(v) = obj.get(p.name) else {
            if p.required {
                return Err(format!("{}: required", p.name));
            }
            continue;
        };
        let ok = match p.kind {
            Kind::Game => v.as_u64().is_some_and(|n| (1..=500).contains(&n)) || v.as_str().is_some_and(sandbox::game),
            Kind::RunId => v.as_str().is_some_and(sandbox::run_id),
            Kind::ShotName => v.as_str().is_some_and(sandbox::shot_name),
            Kind::JobId => v.as_str().is_some_and(sandbox::job_id),
            Kind::SessionId => v.as_str().is_some_and(sandbox::session_id),
            Kind::ProfileName => v.as_str().is_some_and(sandbox::profile_name),
            Kind::Int(a, b) => v.as_i64().is_some_and(|n| n >= a && n <= b),
            Kind::Bool => v.is_boolean(),
            Kind::Enum(values) => v.as_str().is_some_and(|s| values.contains(&s)),
            Kind::Settings => v.as_object().is_some_and(|o| o.len() <= 32 && o.iter().all(|(k, x)| key_ok(k) && x.as_str().is_some_and(word_ok))),
            Kind::Factors => v.as_object().is_some_and(|o| {
                !o.is_empty()
                    && o.len() <= 8
                    && o.iter().all(|(k, x)| {
                        key_ok(k) && x.as_array().is_some_and(|a| !a.is_empty() && a.len() <= 16 && a.iter().all(|w| w.as_str().is_some_and(word_ok)))
                    })
            }),
            Kind::Crop => v.as_array().is_some_and(|a| a.len() == 4 && a.iter().all(|n| n.as_u64().is_some_and(|n| n <= 16384))) && v[2].as_u64() >= Some(16) && v[3].as_u64() >= Some(16),
            Kind::Zones => v.as_array().is_some_and(|a| !a.is_empty() && a.len() <= 16 && a.iter().all(|n| n.as_u64().is_some_and(|n| (1..=16).contains(&n)))),
        };
        if !ok {
            return Err(format!("{}: not a valid value (see the tool's input schema)", p.name));
        }
    }
    Ok(())
}

pub fn text(v: &Value, key: &str) -> Option<String> {
    match &v[key] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
pub fn bench_args(a: &Value) -> Vec<String> {
    let mut args = vec!["bench".to_string(), text(a, "game").unwrap_or_default()];
    if let Some(f) = a["factors"].as_object() {
        args.push("--matrix".into());
        args.push(Value::Object(f.clone()).to_string());
    }
    if let Some(s) = a["set"].as_object() {
        for (k, v) in s {
            args.push("--set".into());
            args.push(format!("{k}={}", v.as_str().unwrap_or_default()));
        }
    }
    for (name, flag) in [("strategy", "--strategy"), ("order", "--order"), ("seed", "--seed"), ("repeat", "--repeat"), ("max_games", "--max-games"), ("profile", "--profile"), ("shots", "--shots")] {
        if let Some(v) = text(a, name) {
            args.push(flag.into());
            args.push(v);
        }
    }
    if let Some(z) = a["zones"].as_array() {
        args.push("--zones".into());
        args.push(z.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","));
    }
    args
}
pub fn read_args(name: &str, a: &Value) -> Option<Vec<String>> {
    let s = |k: &str| text(a, k).unwrap_or_default();
    let args: Vec<String> = match name {
        "get_config" => vec!["config".into()],
        "list_games" => vec!["list".into()],
        "get_status" => match text(a, "game") {
            Some(g) => vec!["status".into(), g],
            None => vec!["status".into()],
        },
        "get_settings_reference" => vec!["settings".into(), "--scope".into(), text(a, "scope").unwrap_or_else(|| "all".into())],
        "get_game_settings" => vec!["settings".into(), "get".into(), s("game")],
        "profile_list" => vec!["profile".into(), "list".into()],
        "list_results" => {
            let mut v = vec!["results".into(), "list".into()];
            if let Some(l) = text(a, "limit") {
                v.push("--limit".into());
                v.push(l);
            }
            v
        }
        "get_result" => {
            let mut v = vec!["results".into(), "show".into(), s("id")];
            if let Some(d) = text(a, "detail") {
                v.push("--detail".into());
                v.push(d);
            }
            v
        }
        "compare_results" => vec!["results".into(), "compare".into(), s("a"), s("b")],
        "get_frames" => {
            let mut v = vec!["results".into(), "frames".into(), s("id")];
            for (name, flag) in [("zone", "--zone"), ("step_ms", "--step-ms"), ("offset", "--offset"), ("limit", "--limit")] {
                if let Some(x) = text(a, name) {
                    v.push(flag.into());
                    v.push(x);
                }
            }
            v
        }
        "list_shots" => vec!["shots".into(), "list".into(), s("id")],
        "list_sessions" => vec!["sessions".into(), "list".into()],
        "get_session" => vec!["sessions".into(), "show".into(), s("id")],
        "send_preview" => vec!["send".into(), s("id"), "--preview".into()],
        "bench_plan" => {
            let mut v = bench_args(a);
            v.push("--dry-run".into());
            v
        }
        _ => return None,
    };
    Some(args)
}
pub fn change_args(name: &str, a: &Value) -> Option<Vec<String>> {
    let s = |k: &str| text(a, k).unwrap_or_default();
    match name {
        "profile_delete" => Some(vec!["profile".into(), "delete".into(), s("name")]),
        "send_results" => Some(vec!["send".into(), s("id")]),
        _ => None,
    }
}
