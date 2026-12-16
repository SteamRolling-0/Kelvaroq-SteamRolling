// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

pub fn parse(text: &str) -> Result<Json, String> {
    let mut p = Parser { s: text.as_bytes(), i: 0 };
    let v = p.value()?;
    p.space();
    if p.i != p.s.len() {
        return Err(format!("text after the value at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.space();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("'{}' expected at byte {}", c as char, self.i))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.space();
        match self.s.get(self.i).copied() {
            Some(b'{') => {
                self.i += 1;
                let mut fields = Vec::new();
                self.space();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(fields));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.eat(b':')?;
                    fields.push((key, self.value()?));
                    self.space();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(fields));
                        }
                        _ => return Err(format!("',' or '}}' expected at byte {}", self.i)),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.space();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value()?);
                    self.space();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err(format!("',' or ']' expected at byte {}", self.i)),
                    }
                }
            }
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(_) => self.number(),
            None => Err("a value expected at the end".into()),
        }
    }

    fn word(&mut self, w: &str, v: Json) -> Result<Json, String> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(format!("'{w}' expected at byte {}", self.i))
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let begin = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
            self.i += 1;
        }
        let text = std::str::from_utf8(&self.s[begin..self.i]).map_err(|e| e.to_string())?;
        text.parse().map(Json::Num).map_err(|_| format!("a number expected at byte {begin}"))
    }

    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        loop {
            let rest = std::str::from_utf8(&self.s[self.i..]).map_err(|e| e.to_string())?;
            let mut chars = rest.char_indices();
            let Some((_, c)) = chars.next() else { return Err("an unterminated string".into()) };
            self.i += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let e = *self.s.get(self.i).ok_or("an unterminated escape")?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4).ok_or("a short \\u escape")?)
                                .map_err(|e| e.to_string())?;
                            self.i += 4;
                            let n = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                            out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(format!("a bad escape at byte {}", self.i)),
                    }
                }
                c => out.push(c),
            }
        }
    }
}

pub fn colour(s: &str) -> Option<(u32, f32)> {
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some((n, 1.0)),
        8 => Some((n & 0x00ff_ffff, (n >> 24) as f32 / 255.0)),
        _ => None,
    }
}

pub fn name(key: &str, upper: bool) -> String {
    let mut out = String::new();
    for (i, c) in key.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        let c = if c == '-' || c == ' ' { '_' } else { c };
        if upper {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

pub fn rust(root: &Json, tone: &str) -> Result<String, String> {
    let named = root.get("color").and_then(|c| c.get("dark"));
    let mut out = String::new();
    let Json::Obj(fields) = root else { return Err("the tokens are not an object".into()) };
    module(&mut out, fields, tone, named, 0)?;
    Ok(out)
}

fn tone_of(s: &str, tone: &str, named: Option<&Json>) -> Option<String> {
    let (rgb, alpha) = colour(s).or_else(|| {
        let v = named?.get(s)?;
        let v = v.get("value").unwrap_or(v);
        match v {
            Json::Str(c) => colour(c),
            _ => None,
        }
    })?;
    Some(format!("{tone} {{ rgb: 0x{rgb:06X}, alpha: {alpha:?} }}"))
}

fn number(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains('.') || s.contains('e') { s } else { format!("{s}.0") }
}

fn module(out: &mut String, fields: &[(String, Json)], tone: &str, named: Option<&Json>, depth: usize) -> Result<(), String> {
    let pad = "    ".repeat(depth);
    for (key, v) in fields {
        let constant = name(key, true);
        let leaf = |out: &mut String, ty: &str, value: String| {
            let _ = writeln!(out, "{pad}pub const {constant}: {ty} = {value};");
        };
        match v {
            Json::Null => {}
            Json::Bool(b) => leaf(out, "bool", b.to_string()),
            Json::Num(n) => leaf(out, "f32", number(*n)),
            Json::Str(s) => match colour(s) {
                Some(_) => leaf(out, tone, tone_of(s, tone, named).unwrap_or_default()),
                None => leaf(out, "&str", format!("{s:?}")),
            },
            Json::Obj(inner) => {
                if let Some(Json::Str(s)) = v.get("value")
                    && colour(s).is_some()
                {
                    leaf(out, tone, tone_of(s, tone, named).unwrap_or_default());
                    continue;
                }
                let _ = writeln!(out, "{pad}pub mod {} {{", name(key, false));
                module(out, inner, tone, named, depth + 1)?;
                let _ = writeln!(out, "{pad}}}");
            }
            Json::Arr(items) => {
                if items.iter().all(|i| matches!(i, Json::Num(_))) {
                    let values: Vec<String> = items.iter().map(|i| if let Json::Num(n) = i { number(*n) } else { String::new() }).collect();
                    leaf(out, &format!("[f32; {}]", items.len()), format!("[{}]", values.join(", ")));
                } else if items.iter().all(|i| matches!(i, Json::Str(_))) {
                    let values: Vec<String> = items.iter().map(|i| if let Json::Str(s) = i { format!("{s:?}") } else { String::new() }).collect();
                    leaf(out, &format!("[&str; {}]", items.len()), format!("[{}]", values.join(", ")));
                } else if items.iter().all(|i| matches!(i, Json::Arr(p) if p.len() == 2 && matches!((&p[0], &p[1]), (Json::Str(_), Json::Num(_))))) {
                    let mut stops = Vec::new();
                    for i in items {
                        let Json::Arr(p) = i else { continue };
                        let (Json::Str(c), Json::Num(at)) = (&p[0], &p[1]) else { continue };
                        let t = tone_of(c, tone, named).ok_or_else(|| format!("{key}: {c:?} is no colour"))?;
                        stops.push(format!("({t}, {})", number(*at)));
                    }
                    leaf(out, &format!("[({tone}, f32); {}]", stops.len()), format!("[{}]", stops.join(", ")));
                } else if items.iter().all(|i| matches!(i, Json::Obj(_))) {
                    for (n, i) in items.iter().enumerate() {
                        let Json::Obj(inner) = i else { continue };
                        let _ = writeln!(out, "{pad}pub mod {}_{n} {{", name(key, false));
                        module(out, inner, tone, named, depth + 1)?;
                        let _ = writeln!(out, "{pad}}}");
                    }
                } else {
                    return Err(format!("{key}: an array of mixed values"));
                }
            }
        }
    }
    Ok(())
}
