// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};

use crate::facts::{Fact, Facts, Value};

#[derive(Clone, Copy)]
pub struct Int {
    name: &'static str,
    signed: bool,
    bits: Option<u32>,
}

impl Int {
    pub const U8: Self = Self { name: "u8", signed: false, bits: Some(8) };
    pub const U16: Self = Self { name: "u16", signed: false, bits: Some(16) };
    pub const U32: Self = Self { name: "u32", signed: false, bits: Some(32) };
    pub const U64: Self = Self { name: "u64", signed: false, bits: Some(64) };
    pub const I32: Self = Self { name: "i32", signed: true, bits: Some(32) };
    pub const USIZE: Self = Self { name: "usize", signed: false, bits: None };
    pub const ISIZE: Self = Self { name: "isize", signed: true, bits: None };

    fn bounds(self, pointer_bits: u32) -> (i128, i128) {
        let bits = self.bits.unwrap_or(pointer_bits);
        if self.signed {
            let half = 1i128 << (bits - 1);
            (-half, half - 1)
        } else {
            (0, (1i128 << bits) - 1)
        }
    }
}

#[derive(Clone, Copy)]
pub enum Shape {
    Int(Int),
    Below(usize),
    IndexOf(&'static str),
    Float,
    Bool,
    Text,
    BuildDigest,
    SliceOf(&'static Shape),
    ArrayOf(&'static Shape, usize),
    Tuple(&'static [Shape]),
    Keyed(&'static Record),
    Row(&'static Record),
    Sections(&'static Record, Option<usize>),
    Choice(&'static Choice),
    Optional(&'static Shape),
}

impl Shape {
    fn expected(&self) -> String {
        match self {
            Self::Int(int) => format!("an integer that fits {}", int.name),
            Self::Below(bound) => format!("an index below {bound}"),
            Self::IndexOf(key) => format!("an index into the sections of {key}"),
            Self::Float => "a number written with a point".to_owned(),
            Self::Bool => "`true` or `false`".to_owned(),
            Self::Text => "a string".to_owned(),
            Self::BuildDigest => "the digest of the build file".to_owned(),
            Self::SliceOf(_) => "a list".to_owned(),
            Self::ArrayOf(_, count) => format!("a list of {count} values"),
            Self::Tuple(shapes) => format!("a list of {} values", shapes.len()),
            Self::Row(record) => format!("a list of {} values", record.fields.len()),
            Self::Choice(choice) => {
                let words: Vec<&str> = choice.variants.iter().map(|v| v.word).collect();
                format!("one of {}", words.join(", "))
            }
            Self::Keyed(_) | Self::Sections(..) | Self::Optional(_) => "keys under this one".to_owned(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Form {
    Struct(&'static str),
    Tuple,
}

pub struct Field {
    pub key: &'static str,
    pub shape: Shape,
    pub doc: &'static str,
}

pub struct Record {
    pub form: Form,
    pub doc: &'static str,
    pub derives: &'static str,
    pub fields: &'static [Field],
}

pub enum Data {
    Unit,
    Tuple(&'static [Shape]),
    Named(&'static [Field]),
}

pub struct Variant {
    pub word: &'static str,
    pub doc: &'static str,
    pub data: Data,
}

pub struct Choice {
    pub path: &'static str,
    pub doc: &'static str,
    pub derives: &'static str,
    pub variants: &'static [Variant],
}

pub struct VariantTexts {
    pub choice: &'static Choice,
    pub method: &'static str,
    pub doc: &'static str,
    pub texts: &'static [(&'static str, &'static str)],
}

pub const fn field(key: &'static str, shape: Shape, doc: &'static str) -> Field {
    Field { key, shape, doc }
}

pub const fn variant(word: &'static str, data: Data, doc: &'static str) -> Variant {
    Variant { word, doc, data }
}

#[derive(Debug)]
pub struct Error {
    pub file: String,
    pub line: Option<usize>,
    pub key: String,
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        if !self.key.is_empty() {
            write!(f, ": {}", self.key)?;
        }
        write!(f, ": {}", self.message)
    }
}

fn spelled_in<'p>(path: &'p str, module: &str) -> &'p str {
    match path.strip_prefix(module).and_then(|rest| rest.strip_prefix("::")) {
        Some(name) if !name.contains("::") => name,
        _ => path,
    }
}

pub fn variant_name(word: &str) -> String {
    let mut name = String::with_capacity(word.len());
    for part in word.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            name.push(first.to_ascii_uppercase());
            name.push_str(chars.as_str());
        }
    }
    name
}

pub fn rust_type(shape: &Shape, module: &str, lifetime: &str) -> String {
    match shape {
        Shape::Int(int) => int.name.to_owned(),
        Shape::Below(_) | Shape::IndexOf(_) => "usize".to_owned(),
        Shape::Float => "f64".to_owned(),
        Shape::Bool => "bool".to_owned(),
        Shape::Text | Shape::BuildDigest => format!("&{lifetime}str"),
        Shape::SliceOf(inner) => format!("&{lifetime}[{}]", rust_type(inner, module, lifetime)),
        Shape::ArrayOf(inner, count) => format!("[{}; {count}]", rust_type(inner, module, lifetime)),
        Shape::Tuple(shapes) => tuple_type(shapes.iter(), module, lifetime),
        Shape::Keyed(record) | Shape::Row(record) => record_type(record, module, lifetime),
        Shape::Sections(record, None) => format!("&{lifetime}[{}]", record_type(record, module, lifetime)),
        Shape::Sections(record, Some(count)) => format!("[{}; {count}]", record_type(record, module, lifetime)),
        Shape::Choice(choice) => spelled_in(choice.path, module).to_owned(),
        Shape::Optional(inner) => format!("Option<{}>", rust_type(inner, module, lifetime)),
    }
}

fn tuple_type<'s>(shapes: impl Iterator<Item = &'s Shape>, module: &str, lifetime: &str) -> String {
    let parts: Vec<String> = shapes.map(|shape| rust_type(shape, module, lifetime)).collect();
    format!("({})", parts.join(", "))
}

fn record_type(record: &Record, module: &str, lifetime: &str) -> String {
    match record.form {
        Form::Struct(path) => spelled_in(path, module).to_owned(),
        Form::Tuple => tuple_type(record.fields.iter().map(|f| &f.shape), module, lifetime),
    }
}

#[derive(Clone, Copy)]
enum Declared {
    Record(&'static Record, &'static str),
    Choice(&'static Choice),
}

pub fn declare_types(out: &mut String, module: &str, roots: &[Shape]) {
    let mut found: Vec<Declared> = Vec::new();
    let mut seen = BTreeSet::new();
    for root in roots {
        collect(root, module, &mut found, &mut seen);
    }
    for declared in found {
        match declared {
            Declared::Record(record, name) => {
                write_doc(out, "", record.doc);
                let _ = writeln!(out, "#[derive({})]\npub struct {name} {{", record.derives);
                for field in record.fields {
                    write_doc(out, "    ", field.doc);
                    let _ = writeln!(out, "    pub {}: {},", field.key, rust_type(&field.shape, module, "'static "));
                }
                out.push_str("}\n\n");
            }
            Declared::Choice(choice) => {
                write_doc(out, "", choice.doc);
                let _ = writeln!(out, "#[derive({})]\npub enum {} {{", choice.derives, spelled_in(choice.path, module));
                for variant in choice.variants {
                    write_doc(out, "    ", variant.doc);
                    let name = variant_name(variant.word);
                    match &variant.data {
                        Data::Unit => {
                            let _ = writeln!(out, "    {name},");
                        }
                        Data::Tuple(shapes) => {
                            let _ = writeln!(out, "    {name}{},", tuple_type(shapes.iter(), module, "'static "));
                        }
                        Data::Named(fields) => {
                            let _ = writeln!(out, "    {name} {{");
                            for field in *fields {
                                write_doc(out, "        ", field.doc);
                                let _ = writeln!(out, "        {}: {},", field.key, rust_type(&field.shape, module, "'static "));
                            }
                            out.push_str("    },\n");
                        }
                    }
                }
                out.push_str("}\n\n");
            }
        }
    }
}

fn collect(shape: &Shape, module: &str, found: &mut Vec<Declared>, seen: &mut BTreeSet<&'static str>) {
    let in_module = |path: &str| spelled_in(path, module) != path;
    match *shape {
        Shape::SliceOf(inner) | Shape::ArrayOf(inner, _) | Shape::Optional(inner) => collect(inner, module, found, seen),
        Shape::Tuple(shapes) => shapes.iter().for_each(|s| collect(s, module, found, seen)),
        Shape::Keyed(record) | Shape::Row(record) | Shape::Sections(record, _) => {
            if let Form::Struct(path) = record.form {
                if !seen.insert(path) {
                    return;
                }
                if in_module(path) {
                    found.push(Declared::Record(record, spelled_in(path, module)));
                }
            }
            for field in record.fields {
                collect(&field.shape, module, found, seen);
            }
        }
        Shape::Choice(choice) => {
            if !seen.insert(choice.path) {
                return;
            }
            if in_module(choice.path) {
                found.push(Declared::Choice(choice));
            }
            for variant in choice.variants {
                match &variant.data {
                    Data::Unit => {}
                    Data::Tuple(shapes) => shapes.iter().for_each(|s| collect(s, module, found, seen)),
                    Data::Named(fields) => fields.iter().for_each(|f| collect(&f.shape, module, found, seen)),
                }
            }
        }
        _ => {}
    }
}

pub fn declare_variant_texts(out: &mut String, module: &str, method: &VariantTexts) {
    let choice = method.choice;
    for (word, _) in method.texts {
        assert!(choice.variants.iter().any(|v| v.word == *word), "schema: {} has no variant `{word}`", choice.path);
    }
    let _ = writeln!(out, "impl {} {{", spelled_in(choice.path, module));
    write_doc(out, "    ", method.doc);
    let _ = writeln!(out, "    pub const fn {}(self) -> Option<&'static str> {{", method.method);
    out.push_str("        match self {\n");
    for variant in choice.variants {
        let fields = match variant.data {
            Data::Unit => "",
            Data::Tuple(_) => "(..)",
            Data::Named(_) => " { .. }",
        };
        let answer = match method.texts.iter().find(|(word, _)| *word == variant.word) {
            Some((_, text)) => format!("Some({text:?})"),
            None => "None".to_owned(),
        };
        let _ = writeln!(out, "            Self::{}{fields} => {answer},", variant_name(variant.word));
    }
    out.push_str("        }\n    }\n}\n\n");
}

pub fn write_doc(out: &mut String, indent: &str, doc: &str) {
    let width = LINE_WIDTH.saturating_sub(indent.len() + 4).max(40);
    for (index, paragraph) in doc.split('\n').enumerate() {
        if index > 0 {
            let _ = writeln!(out, "{indent}///");
        }
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let breakable = !word.starts_with(['-', '+', '*', '#', '>', '|']) && !word.trim_end_matches('.').bytes().all(|b| b.is_ascii_digit());
            if !line.is_empty() && line.len() + 1 + word.len() > width && breakable {
                let _ = writeln!(out, "{indent}/// {line}");
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if line.is_empty() {
            let _ = writeln!(out, "{indent}///");
        } else {
            let _ = writeln!(out, "{indent}/// {line}");
        }
    }
}

const LINE_WIDTH: usize = 100;

pub enum Expr {
    Atom(String),
    Group { head: String, open: char, items: Vec<(Option<&'static str>, Expr)> },
}

impl Expr {
    fn group(head: impl Into<String>, open: char, items: Vec<(Option<&'static str>, Expr)>) -> Self {
        Self::Group { head: head.into(), open, items }
    }

    fn flat(&self, out: &mut String) {
        match self {
            Self::Atom(text) => out.push_str(text),
            Self::Group { head, open, items } => {
                let (open, close, inner) = Self::brackets(*open, items.is_empty());
                out.push_str(head);
                out.push_str(open);
                for (index, (name, item)) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    if let Some(name) = name {
                        out.push_str(name);
                        out.push_str(": ");
                    }
                    item.flat(out);
                }
                if head.is_empty() && open == "(" && items.len() == 1 {
                    out.push(',');
                }
                out.push_str(inner);
                out.push_str(close);
            }
        }
    }

    fn brackets(open: char, empty: bool) -> (&'static str, &'static str, &'static str) {
        match open {
            '{' if empty => (" {", "}", ""),
            '{' => (" { ", "}", " "),
            '[' => ("[", "]", ""),
            _ => ("(", ")", ""),
        }
    }

    pub fn write(&self, out: &mut String, indent: usize) {
        let mut one_line = String::new();
        self.flat(&mut one_line);
        let Self::Group { head, open, items } = self else {
            out.push_str(&one_line);
            return;
        };
        if indent + one_line.len() <= LINE_WIDTH || items.is_empty() {
            out.push_str(&one_line);
            return;
        }
        let (open_text, close, _) = Self::brackets(*open, false);
        out.push_str(head);
        out.push_str(open_text.trim_end());
        out.push('\n');
        let inner = " ".repeat(indent + 4);
        let flats: Vec<String> = items
            .iter()
            .map(|(_, item)| {
                let mut text = String::new();
                item.flat(&mut text);
                text
            })
            .collect();
        let room = LINE_WIDTH - inner.len();
        if items.iter().all(|(name, _)| name.is_none()) && flats.iter().all(|text| text.len() < room / 2) {
            let mut line = String::new();
            for text in flats {
                if !line.is_empty() && line.len() + 1 + text.len() + 1 > room {
                    out.push_str(&format!("{inner}{line}\n"));
                    line.clear();
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&text);
                line.push(',');
            }
            out.push_str(&format!("{inner}{line}\n"));
        } else {
            for (name, item) in items {
                out.push_str(&inner);
                if let Some(name) = name {
                    out.push_str(name);
                    out.push_str(": ");
                }
                item.write(out, indent + 4);
                out.push_str(",\n");
            }
        }
        out.push_str(&" ".repeat(indent));
        out.push_str(close);
    }
}

fn int_literal(n: i128) -> String {
    if (0..10).contains(&n) || n < 0 { n.to_string() } else { format!("{n:#X}") }
}

pub struct Reader<'f> {
    facts: &'f Facts,
    module: &'static str,
    pointer_bits: u32,
    digest: Option<String>,
    read: BTreeSet<String>,
}

impl<'f> Reader<'f> {
    pub fn new(facts: &'f Facts, module: &'static str, pointer_bits: u32) -> Self {
        Self { facts, module, pointer_bits, digest: None, read: BTreeSet::new() }
    }

    pub fn set_module(&mut self, module: &'static str) {
        self.module = module;
    }

    pub fn set_build_digest(&mut self, digest: &str) {
        self.digest = Some(digest.to_owned());
    }

    pub fn error(&self, key: &str, line: Option<usize>, message: impl Into<String>) -> Error {
        Error { file: self.facts.file.clone(), line, key: key.to_owned(), message: message.into() }
    }

    pub fn has_under(&self, prefix: &str) -> bool {
        let start = format!("{prefix}.");
        self.facts.entries.range(start.clone()..).next().is_some_and(|(key, _)| key.starts_with(&start))
    }

    pub fn take(&mut self, key: &str) -> Option<&'f Fact> {
        let facts = self.facts;
        let fact = facts.entries.get(key)?;
        self.read.insert(key.to_owned());
        Some(fact)
    }

    pub fn first_unread(&self) -> Option<(&'f str, &'f Fact)> {
        let facts = self.facts;
        facts.entries.iter().find(|(key, _)| !self.read.contains(*key)).map(|(key, fact)| (key.as_str(), fact))
    }

    pub fn render(&mut self, shape: &Shape, key: &str) -> Result<Expr, Error> {
        match shape {
            Shape::Keyed(record) => self.keyed(record, key),
            Shape::Sections(record, count) => {
                let found = self.count_sections(key)?;
                if let Some(count) = count.filter(|&count| count != found) {
                    return Err(self.error(key, None, format!("{count} numbered sections are needed, {found} are given")));
                }
                let items = (0..found)
                    .map(|index| Ok((None, self.keyed(record, &format!("{key}.{index}"))?)))
                    .collect::<Result<Vec<_>, Error>>()?;
                Ok(Expr::group(if count.is_some() { "" } else { "&" }, '[', items))
            }
            Shape::Optional(inner) => {
                if self.facts.entries.contains_key(key) {
                    Ok(Expr::group("Some", '(', vec![(None, self.render(inner, key)?)]))
                } else {
                    Ok(Expr::Atom("None".to_owned()))
                }
            }
            Shape::BuildDigest => {
                let digest = self.digest.clone().ok_or_else(|| self.error(key, None, "no build digest is known here"))?;
                Ok(Expr::Atom(format!("{digest:?}")))
            }
            _ => {
                let fact = self.take(key).ok_or_else(|| self.error(key, None, "this key is required"))?;
                self.convert(shape, &fact.value, key, fact.line)
            }
        }
    }

    fn keyed(&mut self, record: &Record, prefix: &str) -> Result<Expr, Error> {
        let mut items = Vec::with_capacity(record.fields.len());
        for field in record.fields {
            items.push((Some(field.key), self.render(&field.shape, &format!("{prefix}.{}", field.key))?));
        }
        Ok(self.record_expr(record, items))
    }

    fn record_expr(&self, record: &Record, items: Vec<(Option<&'static str>, Expr)>) -> Expr {
        match record.form {
            Form::Struct(path) => Expr::group(spelled_in(path, self.module), '{', items),
            Form::Tuple => Expr::group("", '(', items.into_iter().map(|(_, expr)| (None, expr)).collect()),
        }
    }

    pub fn count_sections(&self, key: &str) -> Result<usize, Error> {
        let prefix = format!("{key}.");
        let mut numbers = BTreeSet::new();
        for (path, fact) in self.facts.entries.range(prefix.clone()..).take_while(|(path, _)| path.starts_with(&prefix)) {
            let segment = path[prefix.len()..].split('.').next().unwrap_or_default();
            let canonical = segment == "0" || (!segment.starts_with('0') && segment.bytes().all(|b| b.is_ascii_digit()));
            let number = segment.parse::<usize>().ok().filter(|_| canonical);
            let number =
                number.ok_or_else(|| self.error(path, Some(fact.line), format!("`{segment}` is not a section number of {key}")))?;
            numbers.insert(number);
        }
        if let Some(gap) = (0..numbers.len()).find(|n| !numbers.contains(n)) {
            return Err(self.error(key, None, format!("the numbered sections skip {key}.{gap}")));
        }
        Ok(numbers.len())
    }

    fn convert(&mut self, shape: &Shape, value: &Value, key: &str, line: usize) -> Result<Expr, Error> {
        let wrong = |reader: &Self| reader.error(key, Some(line), format!("{} was expected, not {}", shape.expected(), value.describe()));
        let within = |reader: &Self, items: &[Value], count: usize| {
            if items.len() == count { Ok(()) } else { Err(wrong(reader)) }
        };
        match (shape, value) {
            (Shape::Int(int), Value::Int(n)) => {
                let (least, most) = int.bounds(self.pointer_bits);
                if !(least..=most).contains(n) {
                    return Err(self.error(key, Some(line), format!("{n} does not fit {}", int.name)));
                }
                Ok(Expr::Atom(int_literal(*n)))
            }
            (Shape::Below(bound), Value::Int(n)) => self.index(*n, *bound, key, line),
            (Shape::IndexOf(sections), Value::Int(n)) => {
                let bound = self.count_sections(sections)?;
                self.index(*n, bound, key, line)
            }
            (Shape::Float, Value::Float(x)) => Ok(Expr::Atom(format!("{x:?}"))),
            (Shape::Bool, Value::Word(word)) if word == "true" || word == "false" => Ok(Expr::Atom(word.clone())),
            (Shape::Text, Value::Text(text)) => Ok(Expr::Atom(format!("{text:?}"))),
            (Shape::SliceOf(inner), Value::List(items)) => Ok(Expr::group("&", '[', self.items(inner, items, key, line)?)),
            (Shape::ArrayOf(inner, count), Value::List(items)) => {
                within(self, items, *count)?;
                Ok(Expr::group("", '[', self.items(inner, items, key, line)?))
            }
            (Shape::Tuple(shapes), Value::List(items)) => {
                within(self, items, shapes.len())?;
                let parts = self.zip(shapes.iter().map(|s| (None, s)), items, key, line)?;
                Ok(Expr::group("", '(', parts))
            }
            (Shape::Row(record), Value::List(items)) => {
                within(self, items, record.fields.len())?;
                let parts = self.zip(record.fields.iter().map(|f| (Some(f.key), &f.shape)), items, key, line)?;
                Ok(self.record_expr(record, parts))
            }
            (Shape::Choice(choice), Value::Word(word)) => {
                let variant = choice.variants.iter().find(|v| v.word == word).ok_or_else(|| wrong(self))?;
                if !matches!(variant.data, Data::Unit) {
                    return Err(self.error(key, Some(line), format!("`{word}` needs its fields: [{word}, …]")));
                }
                Ok(Expr::Atom(format!("{}::{}", spelled_in(choice.path, self.module), variant_name(word))))
            }
            (Shape::Choice(choice), Value::List(items)) => {
                let Some((Value::Word(word), fields)) = items.split_first() else { return Err(wrong(self)) };
                let variant = choice.variants.iter().find(|v| v.word == word).ok_or_else(|| wrong(self))?;
                let head = format!("{}::{}", spelled_in(choice.path, self.module), variant_name(word));
                let (open, parts) = match &variant.data {
                    Data::Unit => return Err(self.error(key, Some(line), format!("`{word}` has no fields: write it bare"))),
                    Data::Tuple(shapes) => {
                        if fields.len() != shapes.len() {
                            return Err(self.error(key, Some(line), format!("`{word}` has {} fields", shapes.len())));
                        }
                        ('(', self.zip(shapes.iter().map(|s| (None, s)), fields, key, line)?)
                    }
                    Data::Named(named) => {
                        if fields.len() != named.len() {
                            return Err(self.error(key, Some(line), format!("`{word}` has {} fields", named.len())));
                        }
                        ('{', self.zip(named.iter().map(|f| (Some(f.key), &f.shape)), fields, key, line)?)
                    }
                };
                Ok(Expr::group(head, open, parts))
            }
            _ => Err(wrong(self)),
        }
    }

    fn index(&self, n: i128, bound: usize, key: &str, line: usize) -> Result<Expr, Error> {
        if !(0..bound as i128).contains(&n) {
            return Err(self.error(key, Some(line), format!("index {n} is out of 0..{bound}")));
        }
        Ok(Expr::Atom(int_literal(n)))
    }

    fn items(&mut self, inner: &Shape, items: &[Value], key: &str, line: usize) -> Result<Vec<(Option<&'static str>, Expr)>, Error> {
        let shapes = std::iter::repeat_n((None, inner), items.len());
        self.zip(shapes, items, key, line)
    }

    fn zip<'s>(
        &mut self,
        shapes: impl Iterator<Item = (Option<&'static str>, &'s Shape)>,
        items: &[Value],
        key: &str,
        line: usize,
    ) -> Result<Vec<(Option<&'static str>, Expr)>, Error> {
        shapes
            .zip(items)
            .enumerate()
            .map(|(position, ((name, shape), item))| Ok((name, self.convert(shape, item, &format!("{key}[{position}]"), line)?)))
            .collect()
    }
}

pub fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
