// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod launcher;
pub mod prompts;
pub mod resources;
pub mod sandbox;
pub mod tools;

use launcher::{Launcher, Outcome, StartMode};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::time::Duration;

pub const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const READ_LIMIT: Duration = Duration::from_secs(120);
pub(crate) const CHANGE_LIMIT: Duration = Duration::from_secs(150);
const MAX_LINE: usize = 1 << 20;
const MOST_SETTINGS: usize = 64 * 1024;
const START_WAIT: Duration = Duration::from_secs(45);

pub struct Server<'a> {
    pub launcher: Box<dyn Launcher + 'a>,
    pub masks: sandbox::Masks,
    pub version: &'static str,
    pub owner: String,
    start_error: bool,
    out: Box<dyn Write + 'a>,
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
fn reply(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

impl<'a> Server<'a> {
    pub fn new(launcher: Box<dyn Launcher + 'a>, out: Box<dyn Write + 'a>) -> Server<'a> {
        let start_error = std::env::var("KELVAROQ_MCP_START_ERROR").as_deref() != Ok("0");
        Server { launcher, masks: sandbox::Masks::new(), version: VERSIONS[0], owner: new_owner(), start_error, out }
    }
    pub(crate) fn agent(&self, mut args: Vec<String>) -> Vec<String> {
        args.extend(["--json", "--origin", "agent", "--owner", self.owner.as_str()].map(String::from));
        args
    }
    fn send(&mut self, v: &Value) {
        let _ = writeln!(self.out, "{v}");
        let _ = self.out.flush();
    }
    pub fn handle(&mut self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => return Some(error(&Value::Null, -32700, "parse error")),
        };
        if msg.is_array() {
            return Some(error(&Value::Null, -32600, "batches are not taken"));
        }
        let id = msg.get("id").cloned();
        let Some(method) = msg["method"].as_str() else {
            return id.map(|id| error(&id, -32600, "invalid request"));
        };
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            return None;
        };
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools::TOOLS.iter().map(tools::describe).collect::<Vec<_>>()})),
            "tools/call" => self.call(&params),
            "resources/list" => Ok(json!({"resources": resources::list()})),
            "resources/templates/list" => Ok(json!({"resourceTemplates": resources::templates()})),
            "resources/read" => resources::read(self, &params),
            "prompts/list" => Ok(json!({"prompts": prompts::list()})),
            "prompts/get" => prompts::get(&params),
            "logging/setLevel" => Ok(json!({})),
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => reply(&id, r),
            Err((code, message)) => error(&id, code, &message),
        })
    }
    fn initialize(&mut self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or(VERSIONS[0]);
        self.version = VERSIONS.iter().copied().find(|v| *v == asked).unwrap_or(VERSIONS[0]);
        json!({
            "protocolVersion": self.version,
            "capabilities": {"tools": {"listChanged": false}, "resources": {"subscribe": false, "listChanged": false}, "prompts": {"listChanged": false}, "logging": {}},
            "serverInfo": {"name": "kelvaroq", "title": "Kelvaroq", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Kelvaroq's benchmarks on this PC. Read get_status before a job: a benchmark needs the game prepared and past its welcome screens. Plan with bench_plan, start with bench_start (the player is asked in Kelvaroq), follow with job_wait. Respect the noise: a verdict comes only beyond the references' spread, and never call a setting without effect before looking at the captures (compare_shots)."
        })
    }
    fn result(&self, v: Value, is_error: bool) -> Value {
        let masked = self.masks.value(&v);
        let mut r = json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&masked).unwrap_or_default()}], "isError": is_error});
        if self.version >= "2025-06-18" && masked.is_object() {
            r["structuredContent"] = masked;
        }
        r
    }
    fn failure(o: &Outcome, code: Option<i32>) -> Value {
        let e = o.last("error").unwrap_or(&Value::Null);
        let mut said = json!({"code": code, "reason_id": e["reason_id"], "message": e["message"]});
        if let Some(r) = o.last("result").or(o.last("plan")) {
            said["result"] = r.clone();
        }
        said
    }
    fn outcome(&self, o: &Outcome, items: Option<&str>) -> Value {
        let code = o.code.unwrap_or(1);
        if code != 0 {
            return self.result(Self::failure(o, Some(code)), true);
        }
        let mut said = o.last("result").cloned().unwrap_or(json!({}));
        if let Some(kind) = items {
            said = json!({"items": o.all(kind), "result": said});
        }
        self.result(said, false)
    }
    fn run(&self, args: Vec<String>) -> Result<Outcome, (i64, String)> {
        self.launcher.run(&self.agent(args), READ_LIMIT).map_err(|e| (-32603, e))
    }
    fn call(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params["name"].as_str().ok_or((-32602, "name: required".to_string()))?;
        let tool = tools::find(name).ok_or((-32602, format!("unknown tool: {name}")))?;
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        if let Err(e) = tools::check(tool, &args) {
            return Ok(self.result(json!({"code": 2, "reason_id": null, "message": e}), true));
        }
        let progress = params["_meta"]["progressToken"].clone();
        let items = match name {
            "list_games" => Some("game"),
            "list_results" => Some("run"),
            "list_shots" => Some("shot"),
            "list_sessions" => Some("session"),
            "profile_list" => Some("profile"),
            "get_settings_reference" => Some("setting"),
            _ => None,
        };
        if let Some(cli) = tools::change_args(name, &args) {
            let o = self.launcher.run(&self.agent(cli), CHANGE_LIMIT).map_err(|e| (-32603, e))?;
            return Ok(self.outcome(&o, None));
        }
        if let Some(cli) = tools::read_args(name, &args) {
            let o = self.run(cli)?;
            let mut r = self.outcome(&o, items);
            if (name == "get_config" || name == "get_status") && o.code == Some(0) {
                let line = o.last(if name == "get_config" { "config" } else { "status" }).cloned().unwrap_or(json!({}));
                r = self.result(line, false);
            }
            if name == "get_frames" && o.code == Some(0) {
                let mut frames = o.last("result").cloned().unwrap_or(json!({}));
                tools::fit_frames(&mut frames, args["most"].as_u64().map_or(tools::FRAMES_MOST, |n| n as usize));
                r = self.result(frames, false);
            }
            if name == "bench_plan" && o.code == Some(0) {
                r = self.result(o.last("plan").cloned().unwrap_or(json!({})), false);
            }
            return Ok(r);
        }
        match name {
            "validate_settings" | "profile_save" => {
                let input = args["settings"].to_string();
                if input.len() > MOST_SETTINGS {
                    return Ok(self.result(json!({"code": 2, "reason_id": null, "message": "settings: 64 KB at most"}), true));
                }
                let cli = if name == "validate_settings" {
                    vec!["settings".into(), "validate".into(), "-".into()]
                } else {
                    vec!["profile".into(), "save".into(), tools::text(&args, "name").unwrap_or_default(), "--from".into(), "-".into()]
                };
                let limit = if name == "profile_save" { CHANGE_LIMIT } else { READ_LIMIT };
                let o = self.launcher.run_input(&self.agent(cli), input.as_bytes(), limit).map_err(|e| (-32603, e))?;
                Ok(self.outcome(&o, None))
            }
            "profile_apply_to_game" | "profile_restore_game" | "prep_start" | "bench_start" => self.start(name, &args),
            "job_status" => self.job_status(&args),
            "job_wait" => self.job_wait(&args, &progress),
            "job_stop" => {
                let o = self.run(vec!["stop".into(), "--job".into(), tools::text(&args, "job_id").unwrap_or_default()])?;
                Ok(self.outcome(&o, None))
            }
            "get_shot" => self.get_shot(&args),
            "compare_shots" => self.compare_shots(&args),
            _ => Err((-32602, format!("unknown tool: {name}"))),
        }
    }
    fn start(&mut self, name: &str, a: &Value) -> Result<Value, (i64, String)> {
        let job = new_job();
        let mut cli: Vec<String> = match name {
            "bench_start" => tools::bench_args(a),
            "prep_start" => {
                let level = tools::text(a, "level").unwrap_or_else(|| "essential".into());
                if level == "complete" {
                    vec!["warmup".into(), tools::text(a, "game").unwrap_or_default()]
                } else {
                    vec!["prepare".into(), tools::text(a, "game").unwrap_or_default()]
                }
            }
            "profile_apply_to_game" => vec!["settings".into(), "apply".into(), tools::text(a, "game").unwrap_or_default(), "--profile".into(), tools::text(a, "profile").unwrap_or_default()],
            _ => vec!["settings".into(), "restore".into(), tools::text(a, "game").unwrap_or_default()],
        };
        cli.push("--job".into());
        cli.push(job.clone());
        let mode = match (self.start_error, name) {
            (false, _) => StartMode::Legacy,
            (true, "bench_start") => StartMode::Plan,
            (true, _) => StartMode::Job,
        };
        let o = self.launcher.start(&self.agent(cli), START_WAIT, mode).map_err(|e| (-32603, e))?;
        if o.code.is_some_and(|code| code != 0) || (self.start_error && o.last("error").is_some()) {
            let mut said = Self::failure(&o, o.code);
            said["job_id"] = json!(job);
            let mut response = self.result(said, true);
            if !self.start_error && self.version < "2025-06-18" {
                response["structuredContent"] = json!({"job_id": job});
            }
            return Ok(response);
        }
        let plan = o.last("plan");
        let state = if o.code == Some(0) || (self.start_error && o.last("result").is_some()) {
            "done"
        } else if o.last("job").is_some() || (self.start_error && (plan.is_some() || o.last("started").is_some())) {
            "running"
        } else {
            "asking"
        };
        let mut said = json!({"job_id": job, "state": state});
        if let Some(p) = plan {
            said["plan"] = json!({"games": p["games"].as_array().map(|g| g.len()), "references": p["references"], "combinations": p["combinations"], "skipped": p["skipped"]});
            said["eta_s"] = p["estimated_s"].clone();
        }
        if let Some(r) = o.last("result") {
            said["result"] = r.clone();
        }
        if state == "asking" {
            said["message"] = json!("The player is asked in Kelvaroq (refused after 120 s without an answer): follow with job_wait.");
        }
        Ok(self.result(said, false))
    }
    fn job(&self, job: &str, cursor: usize, wait: Option<u64>) -> Result<(Outcome, Value), (i64, String)> {
        let mut cli = vec!["status".to_string(), "--job".into(), job.to_string(), "--cursor".into(), cursor.to_string()];
        if let Some(w) = wait {
            cli.push("--wait".into());
            cli.push(w.to_string());
        }
        let o = self.run(cli)?;
        let line = o.last("job").cloned().unwrap_or(json!({}));
        Ok((o, line))
    }
    fn job_status(&self, a: &Value) -> Result<Value, (i64, String)> {
        let job = tools::text(a, "job_id").unwrap_or_default();
        let (o, line) = self.job(&job, 0, None)?;
        if o.code != Some(0) {
            return Ok(self.outcome(&o, None));
        }
        let events = line["events"].as_array().cloned().unwrap_or_default();
        let mut state = line.clone();
        state["events"] = line["cursor"].clone();
        state["last"] = json!(events.iter().rev().take(5).rev().cloned().collect::<Vec<_>>());
        Ok(self.result(state, false))
    }
    fn job_wait(&mut self, a: &Value, token: &Value) -> Result<Value, (i64, String)> {
        let job = tools::text(a, "job_id").unwrap_or_default();
        let cursor = a["cursor"].as_u64().unwrap_or(0) as usize;
        let wait = a["timeout_s"].as_u64().unwrap_or(45).min(50);
        let (o, line) = self.job(&job, cursor, Some(wait))?;
        if o.code != Some(0) {
            return Ok(self.outcome(&o, None));
        }
        let new = line["events"].as_array().cloned().unwrap_or_default();
        if !token.is_null() {
            for e in new.iter().filter(|e| e["event"] == "game" || e["event"] == "progress") {
                let (k, n) = (e["index"].as_u64().or(e["step"].as_u64()), e["games"].as_u64().or(e["steps"].as_u64()));
                if let Some(k) = k {
                    self.send(&json!({"jsonrpc": "2.0", "method": "notifications/progress",
                        "params": {"progressToken": token, "progress": k, "total": n, "message": format!("game {k}")}}));
                }
            }
        }
        Ok(self.result(json!({"job_id": job, "state": line["state"], "code": line["code"], "reason": line["reason"],
            "events": new, "cursor": line["cursor"]}), false))
    }
    fn image(&self, run: &str, name: &str, width: Option<String>, crop: &Value) -> Result<(Value, Value), Value> {
        let mut cli = vec!["shots".to_string(), "get".into(), run.to_string(), name.to_string()];
        if let Some(w) = width {
            cli.push("--max-width".into());
            cli.push(w);
        }
        if let Some(c) = crop.as_array() {
            cli.push("--crop".into());
            cli.push(c.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","));
        }
        cli.push("--inline".into());
        let o = self.launcher.run(&self.agent(cli), READ_LIMIT).map_err(|e| self.result(json!({"code": 1, "message": e}), true))?;
        if o.code != Some(0) {
            return Err(self.outcome(&o, None));
        }
        let said = o.last("result").cloned().unwrap_or(json!({}));
        let data = said["data"].as_str().unwrap_or_default();
        if !sandbox::base64_ok(data) {
            return Err(self.result(json!({"code": 1, "reason_id": "bad_image", "message": "the launcher gave no image"}), true));
        }
        Ok((json!({"type": "image", "data": data, "mimeType": "image/jpeg"}), json!({"width": said["width"], "height": said["height"]})))
    }
    fn get_shot(&mut self, a: &Value) -> Result<Value, (i64, String)> {
        let run = tools::text(a, "id").unwrap_or_default();
        let name = tools::text(a, "name").unwrap_or_default();
        Ok(match self.image(&run, &name, tools::text(a, "max_width"), &a["crop"]) {
            Ok((img, said)) => json!({"content": [{"type": "text", "text": format!("{run} {name} ({}x{})", said["width"], said["height"])}, img], "isError": false}),
            Err(e) => e,
        })
    }
    fn compare_shots(&mut self, a: &Value) -> Result<Value, (i64, String)> {
        let (ra, rb) = (tools::text(a, "a").unwrap_or_default(), tools::text(a, "b").unwrap_or_default());
        let o = self.run(vec!["shots".into(), "pair".into(), ra.clone(), rb.clone()])?;
        if o.code != Some(0) {
            return Ok(self.outcome(&o, None));
        }
        let said = o.last("result").cloned().unwrap_or(json!({}));
        let pairs = said["pairs"].as_array().cloned().unwrap_or_default();
        let from = a["pair"].as_u64().unwrap_or(0) as usize;
        let mut content = vec![json!({"type": "text", "text": format!("{} pair(s) of captures; pairs {} to {} below", pairs.len(), from, (from + 2).min(pairs.len()))})];
        for pair in pairs.iter().skip(from).take(2) {
            for (run, side) in [(&ra, "a"), (&rb, "b")] {
                let name = pair[side].as_str().unwrap_or_default();
                match self.image(run, name, tools::text(a, "max_width"), &Value::Null) {
                    Ok((img, _)) => {
                        let label = self.masks.text(&format!("{side}: {run} {name} (zone {}, {} h, {})", pair["zone"], pair["hour"], pair["checkpoint"]));
                        content.push(json!({"type": "text", "text": label}));
                        content.push(img);
                    }
                    Err(e) => return Ok(e),
                }
            }
        }
        Ok(json!({"content": content, "isError": false}))
    }
}
fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rest) = (secs / 86400, secs % 86400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}
fn new_owner() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    (0..2)
        .map(|half| {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(nanos);
            h.write_u32(std::process::id());
            h.write_u64(n);
            h.write_u8(half);
            format!("{:016x}", h.finish())
        })
        .collect()
}
fn new_job() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let mix = (nanos ^ std::process::id().rotate_left(16)).wrapping_mul(2_654_435_761);
    format!("job:{}-{:04x}", stamp(), (mix >> 16) & 0xffff)
}

pub fn serve() -> std::io::Result<()> {
    let launcher: Box<dyn Launcher> = match launcher::Real::beside() {
        Ok(l) => Box::new(l),
        Err(e) => {
            eprintln!("kelvaroq mcp: {e}");
            return Ok(());
        }
    };
    let mut server = Server::new(launcher, Box::new(std::io::stdout()));
    eprintln!(
        "kelvaroq mcp: ready (stdio only; {}) KELVAROQ_MCP_START_ERROR={}",
        VERSIONS.join(", "),
        u8::from(server.start_error)
    );
    serve_on(std::io::stdin().lock(), &mut server)
}

fn next_line(r: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    buf.clear();
    let (mut over, mut any) = (false, false);
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            return Ok(any.then_some(!over));
        }
        any = true;
        let newline = chunk.iter().position(|b| *b == b'\n');
        let take = newline.map_or(chunk.len(), |i| i + 1);
        if !over {
            let body = &chunk[..newline.unwrap_or(take)];
            if buf.len() + body.len() > MAX_LINE {
                over = true;
                buf.clear();
            } else {
                buf.extend_from_slice(body);
            }
        }
        r.consume(take);
        if newline.is_some() {
            return Ok(Some(!over));
        }
    }
}

pub(crate) fn serve_on(mut reader: impl BufRead, server: &mut Server) -> std::io::Result<()> {
    let mut buf = Vec::new();
    while let Some(whole) = next_line(&mut reader, &mut buf)? {
        let answer = if !whole {
            Some(error(&Value::Null, -32700, "line too long"))
        } else {
            match std::str::from_utf8(&buf) {
                Err(_) => Some(error(&Value::Null, -32700, "invalid UTF-8")),
                Ok(line) if line.trim().is_empty() => None,
                Ok(line) => server.handle(line),
            }
        };
        if let Some(answer) = answer {
            server.send(&answer);
        }
    }
    Ok(())
}

pub fn print_config(kind: &str) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().to_string();
    Ok(match kind {
        "claude-desktop" => serde_json::to_string_pretty(&json!({"mcpServers": {"kelvaroq": {"command": exe, "args": ["mcp"]}}})).unwrap_or_default(),
        "claude-code" => format!("claude mcp add kelvaroq -- \"{exe}\" mcp"),
        "generic" => serde_json::to_string_pretty(&json!({"name": "kelvaroq", "transport": "stdio", "command": exe, "args": ["mcp"]})).unwrap_or_default(),
        other => return Err(format!("--print-config: claude-desktop, claude-code or generic, not {other}")),
    })
}
