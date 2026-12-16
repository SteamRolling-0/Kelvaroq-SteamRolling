// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i128),
    Float(f64),
    Text(String),
    Word(String),
    List(Vec<Value>),
}

impl Value {
    pub fn describe(&self) -> String {
        match self {
            Self::Int(n) => format!("the integer {n}"),
            Self::Float(x) => format!("the float {x:?}"),
            Self::Text(text) => format!("the string {text:?}"),
            Self::Word(word) => format!("the word `{word}`"),
            Self::List(items) => format!("a list of {} values", items.len()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Fact {
    pub value: Value,
    pub line: usize,
}

#[derive(Debug)]
pub struct Facts {
    pub file: String,
    pub entries: BTreeMap<String, Fact>,
}

#[derive(Debug)]
pub struct SyntaxError {
    pub line: usize,
    pub message: String,
}

pub fn read(file: &str, source: &str) -> Result<Facts, SyntaxError> {
    let mut cursor = Cursor { lines: source.lines().enumerate(), rest: "", line: 0 };
    let mut section = String::new();
    let mut entries = BTreeMap::new();
    while let Some(content) = cursor.next_content_line() {
        if let Some(inside) = content.strip_prefix('[') {
            let path = inside.strip_suffix(']').ok_or_else(|| cursor.error("a section must end with `]`"))?;
            if !is_key_path(path) {
                return Err(cursor.error(format!("`{path}` is not a section path")));
            }
            section = path.to_owned();
            continue;
        }
        let (key, value_text) =
            content.split_once('=').ok_or_else(|| cursor.error("a line must be a section, a comment or `key = value`"))?;
        let key = trim_blanks(key);
        if !is_key_path(key) {
            return Err(cursor.error(format!("`{key}` is not a key path")));
        }
        let line = cursor.line;
        cursor.rest = value_text;
        let value = cursor.value()?;
        cursor.skip_blanks();
        if !cursor.rest.is_empty() {
            return Err(cursor.error(format!("only blanks may follow a value, not `{}`", cursor.rest)));
        }
        let path = if section.is_empty() { key.to_owned() } else { format!("{section}.{key}") };
        if entries.contains_key(&path) {
            return Err(SyntaxError { line, message: format!("{path} is given twice") });
        }
        entries.insert(path, Fact { value, line });
    }
    Ok(Facts { file: file.to_owned(), entries })
}

fn is_key_path(path: &str) -> bool {
    path.split('.')
        .all(|segment| !segment.is_empty() && segment.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_')))
}

fn trim_blanks(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r'])
}

struct Cursor<'s> {
    lines: std::iter::Enumerate<std::str::Lines<'s>>,
    rest: &'s str,
    line: usize,
}

impl<'s> Cursor<'s> {
    fn next_content_line(&mut self) -> Option<&'s str> {
        for (index, raw) in self.lines.by_ref() {
            let content = trim_blanks(raw);
            if !content.is_empty() && !content.starts_with('#') {
                self.line = index + 1;
                self.rest = content;
                return Some(content);
            }
        }
        None
    }

    fn error(&self, message: impl Into<String>) -> SyntaxError {
        SyntaxError { line: self.line, message: message.into() }
    }

    fn skip_blanks(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t']);
    }

    fn eat(&mut self, c: char) -> bool {
        match self.rest.strip_prefix(c) {
            Some(after) => {
                self.rest = after;
                true
            }
            None => false,
        }
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) -> &'s str {
        let end = self.rest.find(|c: char| !keep(c)).unwrap_or(self.rest.len());
        let (taken, after) = self.rest.split_at(end);
        self.rest = after;
        taken
    }

    fn skip_in_list(&mut self) -> Result<(), SyntaxError> {
        self.skip_blanks();
        while self.rest.is_empty() {
            if self.next_content_line().is_none() {
                return Err(self.error("a list is never closed by its `]`"));
            }
        }
        Ok(())
    }

    fn value(&mut self) -> Result<Value, SyntaxError> {
        self.skip_blanks();
        match self.rest.chars().next() {
            Some('"') => self.string(),
            Some('[') => self.list(),
            Some('-' | '0'..='9') => self.number(),
            Some('a'..='z') => {
                Ok(Value::Word(self.take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_').to_owned()))
            }
            _ => Err(self.error(format!("a value was expected at `{}`", self.rest))),
        }
    }

    fn list(&mut self) -> Result<Value, SyntaxError> {
        self.eat('[');
        let mut items = Vec::new();
        loop {
            self.skip_in_list()?;
            if self.eat(']') {
                return Ok(Value::List(items));
            }
            items.push(self.value()?);
            self.skip_in_list()?;
            if self.eat(']') {
                return Ok(Value::List(items));
            }
            if !self.eat(',') {
                return Err(self.error(format!("a list item must be followed by `,` or `]`, not `{}`", self.rest)));
            }
        }
    }

    fn string(&mut self) -> Result<Value, SyntaxError> {
        self.eat('"');
        let mut text = String::new();
        let mut chars = self.rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => {
                    self.rest = &self.rest[at + 1..];
                    return Ok(Value::Text(text));
                }
                '\\' => match chars.next() {
                    Some((_, escaped @ ('\\' | '"'))) => text.push(escaped),
                    _ => return Err(self.error("a string may only escape `\\` and `\"`")),
                },
                other => text.push(other),
            }
        }
        Err(self.error("a string must close on its own line"))
    }

    fn number(&mut self) -> Result<Value, SyntaxError> {
        let sign: i128 = if self.eat('-') { -1 } else { 1 };
        let value = if let Some(after) = self.rest.strip_prefix("0x") {
            self.rest = after;
            let digits = self.take_while(|c| c.is_ascii_hexdigit());
            let magnitude = i128::from_str_radix(digits, 16)
                .map_err(|e| self.error(format!("`0x{digits}` is not a hexadecimal integer: {e}")))?;
            Value::Int(sign * magnitude)
        } else {
            let whole = self.take_while(|c| c.is_ascii_digit());
            if whole.is_empty() {
                return Err(self.error("a number needs digits"));
            }
            if self.eat('.') {
                let fraction = self.take_while(|c| c.is_ascii_digit());
                if fraction.is_empty() {
                    return Err(self.error("a float needs digits after its point"));
                }
                let magnitude: f64 =
                    format!("{whole}.{fraction}").parse().map_err(|e| self.error(format!("bad float: {e}")))?;
                Value::Float(if sign < 0 { -magnitude } else { magnitude })
            } else {
                let magnitude: i128 =
                    whole.parse().map_err(|e| self.error(format!("`{whole}` is not an integer: {e}")))?;
                Value::Int(sign * magnitude)
            }
        };
        match self.rest.chars().next() {
            None | Some(' ' | '\t' | ',' | ']') => Ok(value),
            Some(other) => Err(self.error(format!("a number cannot be followed by `{other}`"))),
        }
    }
}
