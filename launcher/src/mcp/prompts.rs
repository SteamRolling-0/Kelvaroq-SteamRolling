// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::{Value, json};

const RULES: &str = "Rules: (1) Read get_status first: a benchmark needs the game prepared (prep_incomplete false) and past its \
welcome screens. (2) Plan with bench_plan before bench_start; stay within the bounds (24 games and 90 minutes by default, 0 in the player's settings meaning this default, or the player's lower ones). \
(3) The first game of a job is a throwaway, never measured: keep it. (4) A difference counts only beyond the noise the references \
measured; 'unknown' with reason 'drift' means the PC changed during the job: do not conclude. (5) Never call a setting without effect \
before comparing its captures (compare_shots); performance alone says nothing of the picture. (6) The player is asked in Kelvaroq \
before every job: wait with job_wait, never retry a refusal (code 7).";

pub fn list() -> Vec<Value> {
    vec![
        json!({"name": "optimize_for_fps", "title": "Optimize my settings for a frame rate", "description": "Find the best-looking settings that hold a target frame rate on this PC.",
            "arguments": [{"name": "game", "description": "The game's number in list_games", "required": true}, {"name": "target_fps", "description": "The frame rate to hold, for instance 60", "required": true}]}),
        json!({"name": "compare_profiles", "title": "Compare two profiles", "description": "Measure two profiles of settings against each other, with the noise measured.",
            "arguments": [{"name": "game", "description": "The game's number", "required": true}, {"name": "a", "description": "The first profile's name", "required": true}, {"name": "b", "description": "The second profile's name", "required": true}]}),
        json!({"name": "inspect_captures", "title": "Inspect the captures", "description": "Look at two runs' captures side by side and say what changed in the picture.",
            "arguments": [{"name": "a", "description": "The first run's id", "required": true}, {"name": "b", "description": "The second run's id", "required": true}]}),
    ]
}
fn arg(params: &Value, name: &str) -> Result<String, (i64, String)> {
    let v = &params["arguments"][name];
    let s = v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())).ok_or((-32602, format!("{name}: required")))?;
    if s.len() > 80 || s.chars().any(|c| c.is_control()) {
        return Err((-32602, format!("{name}: not a valid value")));
    }
    Ok(s)
}
pub fn get(params: &Value) -> Result<Value, (i64, String)> {
    let name = params["name"].as_str().ok_or((-32602, "name: required".to_string()))?;
    let (description, text) = match name {
        "optimize_for_fps" => {
            let (game, fps) = (arg(params, "game")?, arg(params, "target_fps")?);
            ("Optimize my settings for a frame rate", format!(
                "Find the best-looking settings for game {game} that hold {fps} frames a second on this PC. Read get_config and get_game_settings, \
                 then get_settings_reference for the keys and their constraints. Measure the settings that cost the most first (upscaler and its mode, \
                 ray tracing, frame generation), one at a time (strategy oat), from the game's own settings. Report each setting's measured cost with \
                 its noise, propose a profile (profile_save), and apply it only if I ask (profile_apply_to_game). {RULES}"))
        }
        "compare_profiles" => {
            let (game, a, b) = (arg(params, "game")?, arg(params, "a")?, arg(params, "b")?);
            ("Compare two profiles", format!(
                "Compare the profiles {a} and {b} on game {game}. Use bench_plan with each profile as the base (two jobs, or a matrix whose factors \
                 are the settings they differ by), run them with bench_start, then compare_results on comparable runs only, and compare_shots for \
                 the picture. Say which is faster beyond the noise, and what each costs in the picture. {RULES}"))
        }
        "inspect_captures" => {
            let (a, b) = (arg(params, "a")?, arg(params, "b")?);
            ("Inspect the captures", format!(
                "Compare the captures of runs {a} and {b} (compare_shots; crop with get_shot to look closer). Say for each pair what differs: \
                 sharpness, aliasing, shadows, reflections, ghosting, missing objects. Captures need the player's permission (Settings › AI agents); \
                 if refused, say so and stop. {RULES}"))
        }
        other => return Err((-32602, format!("unknown prompt: {other}"))),
    };
    Ok(json!({"description": description, "messages": [{"role": "user", "content": {"type": "text", "text": text}}]}))
}
