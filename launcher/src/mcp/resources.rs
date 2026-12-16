// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use super::{Server, sandbox};
use serde_json::{Value, json};
use std::time::Duration;

pub fn list() -> Vec<Value> {
    vec![
        json!({"uri": "kelvaroq://reference/settings.md", "name": "settings.md", "title": "Settings reference", "mimeType": "text/markdown", "description": "Every setting, its values, when it applies and its constraints."}),
        json!({"uri": "kelvaroq://reference/variables.md", "name": "variables.md", "title": "Variables", "mimeType": "text/markdown", "description": "The engine's variables an agent may set: none in this version."}),
        json!({"uri": "kelvaroq://reference/schema.json", "name": "schema.json", "title": "Command line schema", "mimeType": "application/json", "description": "Every JSON line's keys, the exit codes, the reasons, the constraints."}),
        json!({"uri": "kelvaroq://config", "name": "config", "title": "This PC", "mimeType": "application/json"}),
        json!({"uri": "kelvaroq://runs", "name": "runs", "title": "Results", "mimeType": "application/json"}),
    ]
}
pub fn templates() -> Vec<Value> {
    vec![
        json!({"uriTemplate": "kelvaroq://games/{n}/capabilities", "name": "capabilities", "title": "What the engine saw of a game", "mimeType": "application/json"}),
        json!({"uriTemplate": "kelvaroq://games/{n}/settings", "name": "game-settings", "title": "A game's settings", "mimeType": "application/json"}),
        json!({"uriTemplate": "kelvaroq://runs/{id}/results", "name": "results", "title": "A run's results", "mimeType": "application/json"}),
        json!({"uriTemplate": "kelvaroq://runs/{id}/frames.csv?offset={offset}&limit={limit}", "name": "frames", "title": "A run's frames (pages of 5000 lines at most)", "mimeType": "text/csv"}),
        json!({"uriTemplate": "kelvaroq://runs/{id}/shots/{name}", "name": "shot", "title": "A capture (with the player's permission)", "mimeType": "image/jpeg"}),
        json!({"uriTemplate": "kelvaroq://sweeps/{id}", "name": "sweep", "title": "A sweep or a matrix", "mimeType": "application/json"}),
        json!({"uriTemplate": "kelvaroq://jobs/{id}/log", "name": "job-log", "title": "A job's events", "mimeType": "application/x-ndjson"}),
    ]
}
fn text(uri: &str, mime: &str, body: String) -> Value {
    json!({"contents": [{"uri": uri, "mimeType": mime, "text": body}]})
}
fn query(q: &str, key: &str) -> Option<usize> {
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).and_then(|(_, v)| v.parse().ok()))
}
pub fn read(s: &mut Server, params: &Value) -> Result<Value, (i64, String)> {
    let uri = params["uri"].as_str().ok_or((-32602, "uri: required".to_string()))?.to_string();
    let rest = uri.strip_prefix("kelvaroq://").ok_or((-32602, "not a kelvaroq:// resource".to_string()))?;
    let (path, q) = rest.split_once('?').unwrap_or((rest, ""));
    let parts: Vec<&str> = path.split('/').collect();
    let cli = |s: &mut Server, args: Vec<String>| -> Result<super::launcher::Outcome, (i64, String)> {
        let o = s.launcher.run(&s.agent(args), Duration::from_secs(120)).map_err(|e| (-32603, e))?;
        if o.code != Some(0) {
            let e = o.last("error").cloned().unwrap_or(json!({}));
            return Err((-32003, format!("{}: {}", e["reason_id"].as_str().unwrap_or("refused"), e["message"].as_str().unwrap_or(""))));
        }
        Ok(o)
    };
    let json_of = |s: &Server, v: &Value| serde_json::to_string_pretty(&s.masks.value(v)).unwrap_or_default();
    let not_found = || (-32002, format!("resource not found: {uri}"));
    match parts.as_slice() {
        ["reference", "schema.json"] => {
            let o = cli(s, vec!["schema".into()])?;
            Ok(text(&uri, "application/json", json_of(s, o.last("schema").unwrap_or(&json!({})))))
        }
        ["reference", "settings.md"] => {
            let o = cli(s, vec!["settings".into()])?;
            let mut md = String::from("# Kelvaroq settings\n\n| Key | Values | Applies | Variable | Requires |\n| --- | --- | --- | --- | --- |\n");
            for v in o.all("setting") {
                let choices: Vec<String> = v["choices"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default();
                let shown = if choices.len() > 12 { format!("{} … {}", choices[..3].join(", "), choices.last().cloned().unwrap_or_default()) } else { choices.join(", ") };
                let requires: Vec<String> = v["requires"].as_array().map(|a| a.iter().map(|r| format!("{} ({})", r["needs"].as_str().unwrap_or(""), r["why"].as_str().unwrap_or(""))).collect()).unwrap_or_default();
                md.push_str(&format!("| `{}` | {} | {} | {} | {} |\n", v["key"].as_str().unwrap_or(""), shown, v["applies"].as_str().unwrap_or(""), v["variable"].as_str().unwrap_or("—"), requires.join("; ")));
            }
            Ok(text(&uri, "text/markdown", md))
        }
        ["reference", "variables.md"] => Ok(text(&uri, "text/markdown",
            "# Kelvaroq variables for agents\n\nNone in this version: an agent sets the game's settings (get_settings_reference), never an engine variable \
             (`forbidden_variable`). A heavy instrumentation variable in the player's own environment refuses a job (`heavy_instrumentation`).\n".into())),
        ["config"] => {
            let o = cli(s, vec!["config".into()])?;
            Ok(text(&uri, "application/json", json_of(s, o.last("config").unwrap_or(&json!({})))))
        }
        ["games", n, what] if sandbox::game(n) && (*what == "capabilities" || *what == "settings") => {
            if *what == "settings" {
                let o = cli(s, vec!["settings".into(), "get".into(), n.to_string()])?;
                return Ok(text(&uri, "application/json", json_of(s, o.last("result").unwrap_or(&json!({})))));
            }
            let o = cli(s, vec!["config".into()])?;
            let caps = o.last("config").and_then(|c| c["games"].as_array().and_then(|g| g.iter().find(|x| x["number"].to_string() == *n).cloned()));
            Ok(text(&uri, "application/json", json_of(s, &caps.map(|g| g["capabilities"].clone()).unwrap_or(Value::Null))))
        }
        ["runs"] => {
            let o = cli(s, vec!["results".into(), "list".into()])?;
            Ok(text(&uri, "application/json", json_of(s, &json!(o.all("run")))))
        }
        ["runs", id, "results"] => {
            let id = id.replace("%2F", "/").replace("%3A", ":");
            if !sandbox::run_id(&id) {
                return Err(not_found());
            }
            let o = cli(s, vec!["results".into(), "show".into(), id])?;
            Ok(text(&uri, "application/json", json_of(s, o.last("result").unwrap_or(&json!({})))))
        }
        ["runs", id, "frames.csv"] => {
            let id = id.replace("%2F", "/").replace("%3A", ":");
            if !sandbox::run_id(&id) {
                return Err(not_found());
            }
            let offset = query(q, "offset").unwrap_or(0);
            let limit = query(q, "limit").unwrap_or(sandbox::MOST_PAGE_LINES).clamp(1, sandbox::MOST_PAGE_LINES);
            let (mut head, mut lines, mut at) = (String::new(), Vec::<String>::new(), offset);
            while lines.len() < limit {
                let want = (limit - lines.len()).min(1000);
                let o = cli(s, vec!["results".into(), "csv".into(), id.clone(), "--offset".into(), at.to_string(), "--limit".into(), want.to_string()])?;
                let page = o.last("result").cloned().unwrap_or(json!({}));
                head = page["header"].as_str().unwrap_or_default().to_string();
                lines.extend(page["lines"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)));
                match page["next"].as_u64() {
                    Some(next) if (next as usize) > at => at = next as usize,
                    _ => break,
                }
            }
            lines.truncate(limit);
            Ok(text(&uri, "text/csv", format!("{head}\n{}\n", lines.join("\n"))))
        }
        ["runs", id, "shots", name] => {
            let id = id.replace("%2F", "/").replace("%3A", ":");
            if !sandbox::run_id(&id) || !sandbox::shot_name(name) {
                return Err(not_found());
            }
            match s.image(&id, name, None, &Value::Null) {
                Ok((img, _)) => Ok(json!({"contents": [{"uri": uri, "mimeType": "image/jpeg", "blob": img["data"]}]})),
                Err(e) => Err((-32003, e["content"][0]["text"].as_str().unwrap_or("refused").to_string())),
            }
        }
        ["sweeps", id] => {
            let id = id.replace("%3A", ":");
            let id = if id.starts_with("sweep:") { id } else { format!("sweep:{id}") };
            if !sandbox::run_id(&id) {
                return Err(not_found());
            }
            let o = cli(s, vec!["results".into(), "show".into(), id])?;
            Ok(text(&uri, "application/json", json_of(s, o.last("result").unwrap_or(&json!({})))))
        }
        ["jobs", id, "log"] => {
            let id = id.replace("%3A", ":");
            let id = if id.starts_with("job:") { id } else { format!("job:{id}") };
            if !sandbox::job_id(&id) {
                return Err(not_found());
            }
            let o = cli(s, vec!["status".into(), "--job".into(), id, "--cursor".into(), "0".into()])?;
            let events = o.last("job").map(|j| j["events"].as_array().cloned().unwrap_or_default()).unwrap_or_default();
            let lines: Vec<String> = events.iter().map(|e| s.masks.value(e).to_string()).collect();
            Ok(text(&uri, "application/x-ndjson", lines.join("\n")))
        }
        _ => Err(not_found()),
    }
}
