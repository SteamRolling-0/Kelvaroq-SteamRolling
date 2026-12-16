// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::fmt;

pub const MAGIC: &[u8; 8] = b"KVPSOMAN";
pub const VERSION: u16 = 2;
pub const HEADER_LEN: usize = 48;

pub const INPUT_LAYOUT: u32 = 12;

pub const KNOWN_NAMES: [&[u8]; 7] =
    [b"COLOR", b"POSITION", b"TEXCOORD", b"NORMAL", b"TANGENT", b"BLENDWEIGHT", b"BLENDINDICES"];

pub const FORBIDDEN: [&[u8]; 6] = [b"DXBC", b"DXIL", b"ILDB", b"SPDB", b"RDEF", b"VICPSHD1"];

pub type Field = (u16, u8);

const fn words<const N: usize>() -> [Field; N] {
    let mut f = [(0, 4); N];
    let mut k = 0;
    while k < N {
        f[k] = ((4 * k) as u16, 4);
        k += 1;
    }
    f
}

const fn blend() -> [Field; 82] {
    let mut f = [(0, 4); 82];
    f[1] = (4, 4);
    let mut t = 0;
    while t < 8 {
        let base = 8 + 40 * t;
        let mut k = 0;
        while k < 9 {
            f[2 + 10 * t + k] = ((base + 4 * k) as u16, 4);
            k += 1;
        }
        f[2 + 10 * t + 9] = ((base + 36) as u16, 1);
        t += 1;
    }
    f
}

static BLEND: [Field; 82] = blend();
static WORD: [Field; 1] = words::<1>();
static RASTERIZER: [Field; 11] = words::<11>();
static TARGETS: [Field; 9] = words::<9>();
static SAMPLES: [Field; 2] = words::<2>();
static DEPTH: [Field; 14] = [
    (0, 4),
    (4, 4),
    (8, 4),
    (12, 4),
    (16, 1),
    (17, 1),
    (20, 4),
    (24, 4),
    (28, 4),
    (32, 4),
    (36, 4),
    (40, 4),
    (44, 4),
    (48, 4),
];
static DEPTH1: [Field; 15] = [
    (0, 4),
    (4, 4),
    (8, 4),
    (12, 4),
    (16, 1),
    (17, 1),
    (20, 4),
    (24, 4),
    (28, 4),
    (32, 4),
    (36, 4),
    (40, 4),
    (44, 4),
    (48, 4),
    (52, 4),
];

pub fn fields(kind: u32) -> Option<(usize, &'static [Field])> {
    Some(match kind {
        8 => (332, &BLEND[..]),
        9 | 13 | 14 | 16 => (4, &WORD[..]),
        10 => (44, &RASTERIZER[..]),
        11 => (52, &DEPTH[..]),
        21 => (60, &DEPTH1[..]),
        15 => (36, &TARGETS[..]),
        17 => (12, &SAMPLES[..]),
        _ => return None,
    })
}

pub type Layout = Vec<(Vec<u8>, [u32; 6])>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sub {
    Fields(u8, Vec<u32>),
    Layout(Layout),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Normalized {
    pub shaders: Vec<(u8, u64)>,
    pub state: Option<Vec<Sub>>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }

    fn varint(&mut self, bits: u32) -> Option<u64> {
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            let part = u64::from(b & 0x7f);
            if shift >= 64 || (shift > 0 && part >> (64 - shift) != 0) {
                return None;
            }
            value |= part << shift;
            if bits < 64 && value >> bits != 0 {
                return None;
            }
            if b & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
        }
    }

    fn v32(&mut self) -> Option<u32> {
        self.varint(32).map(|v| v as u32)
    }
}

fn layout(data: &[u8]) -> Option<Layout> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        let name = at.bytes(len)?;
        if name.contains(&0) {
            return None;
        }
        out.push((name.to_vec(), [at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]));
    }
    Some(out)
}

fn value(data: &[u8], (offset, width): Field) -> u32 {
    let at = usize::from(offset);
    match width {
        1 => u32::from(data[at]),
        _ => u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]),
    }
}

pub fn normalize(body: &[u8]) -> Option<Normalized> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = at.u8()?;
        if stage >= 8 {
            return None;
        }
        shaders.push((stage, at.u64()?));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let mut state = Vec::new();
            while !at.0.is_empty() {
                let kind = at.u32()?;
                let len = at.u32()? as usize;
                let data = at.bytes(len)?;
                if kind == INPUT_LAYOUT {
                    if let Some(layout) = layout(data) {
                        state.push(Sub::Layout(layout));
                    }
                } else if let Some((size, fields)) = fields(kind) {
                    let mut whole = vec![0u8; size];
                    let n = data.len().min(size);
                    whole[..n].copy_from_slice(&data[..n]);
                    state.push(Sub::Fields(kind as u8, fields.iter().map(|&f| value(&whole, f)).collect()));
                }
            }
            Some(state)
        }
    };
    Some(Normalized { shaders, state })
}

pub fn body(n: &Normalized) -> Vec<u8> {
    let mut out = vec![n.shaders.len() as u8];
    for &(stage, hash) in &n.shaders {
        out.push(stage);
        out.extend_from_slice(&hash.to_le_bytes());
    }
    let Some(state) = &n.state else {
        out.push(0);
        return out;
    };
    out.push(1);
    for sub in state {
        let (kind, data) = match sub {
            Sub::Layout(layout) => (INPUT_LAYOUT, body_of_layout(layout)),
            Sub::Fields(kind, values) => {
                let kind = u32::from(*kind);
                let (size, fields) = fields(kind).unwrap_or((0, &[][..]));
                let mut data = vec![0u8; size];
                for (&(offset, width), v) in fields.iter().zip(values) {
                    let at = usize::from(offset);
                    data[at..at + usize::from(width)].copy_from_slice(&v.to_le_bytes()[..usize::from(width)]);
                }
                (kind, data)
            }
        };
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
    }
    out
}

pub fn records(after_tag: &[u8]) -> (Vec<(&[u8], Normalized)>, usize) {
    let mut at = Reader(after_tag);
    let mut out = Vec::new();
    let mut whole = 0;
    while let Some(len) = at.u32() {
        let Some(body) = at.bytes(len as usize) else { break };
        let Some(n) = normalize(body) else { break };
        out.push((body, n));
        whole += 4 + body.len();
    }
    (out, whole)
}

pub fn padding_zeroed(body: &[u8]) -> Option<Vec<u8>> {
    let n = normalize(body)?;
    let mut out = body.to_vec();
    let mut at = 1 + 9 * n.shaders.len();
    if n.state.is_none() {
        out.truncate(at + 1);
        return Some(out);
    }
    out[at] = 1;
    at += 1;
    while at < out.len() {
        let kind = u32::from_le_bytes(out[at..at + 4].try_into().ok()?);
        let len = u32::from_le_bytes(out[at + 4..at + 8].try_into().ok()?) as usize;
        at += 8;
        let data = &mut out[at..at + len];
        if kind == INPUT_LAYOUT {
            if body_of_layout(&layout(data)?) != *data {
                return None;
            }
        } else {
            let (size, fields) = fields(kind)?;
            if len != size {
                return None;
            }
            let mut keep = vec![0u8; size];
            for &(offset, width) in fields {
                let (o, w) = (usize::from(offset), usize::from(width));
                keep[o..o + w].copy_from_slice(&data[o..o + w]);
            }
            data.copy_from_slice(&keep);
        }
        at += len;
    }
    Some(out)
}

fn body_of_layout(layout: &Layout) -> Vec<u8> {
    let mut data = (layout.len() as u32).to_le_bytes().to_vec();
    for (name, values) in layout {
        data.extend_from_slice(&(name.len() as u32).to_le_bytes());
        data.extend_from_slice(name);
        for v in values {
            data.extend_from_slice(&v.to_le_bytes());
        }
    }
    data
}

pub fn key_bytes(text: &str) -> Option<[u8; 16]> {
    let text = text.as_bytes();
    if text.len() != 32 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut key = [0u8; 16];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = (digit(text[2 * i])? << 4) | digit(text[2 * i + 1])?;
    }
    Some(key)
}

pub fn key_text(key: &[u8; 16]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    SeriesX,
    SeriesS,
}

impl Console {
    fn code(self) -> u8 {
        match self {
            Console::SeriesX => 1,
            Console::SeriesS => 2,
        }
    }

    fn from_code(code: u8) -> Option<Console> {
        match code {
            1 => Some(Console::SeriesX),
            2 => Some(Console::SeriesS),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Console::SeriesX => "series-x",
            Console::SeriesS => "series-s",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildId {
    pub package: [u16; 4],
    pub image_guid: [u8; 16],
    pub image_age: u32,
}

impl BuildId {
    pub fn is_known(&self) -> bool {
        *self != BuildId::default()
    }
}

impl fmt::Display for BuildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.package;
        let guid: String = self.image_guid.iter().map(|b| format!("{b:02x}")).collect();
        write!(f, "package {a}.{b}.{c}.{d}, executable {guid} age {}", self.image_age)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Batch {
    #[default]
    Unknown,
    Start,
    World,
    Late,
}

impl Batch {
    fn bits(self) -> u8 {
        match self {
            Batch::Unknown => 0,
            Batch::Start => 1,
            Batch::World => 2,
            Batch::Late => 3,
        }
    }

    fn from_bits(bits: u8) -> Batch {
        match bits & 3 {
            1 => Batch::Start,
            2 => Batch::World,
            3 => Batch::Late,
            _ => Batch::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stored {
    Fields(u8, Vec<u32>),
    Layout(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub flags: u8,
    pub shaders: Vec<u32>,
    pub state: Option<u32>,
}

impl Entry {
    pub fn batch(&self) -> Batch {
        Batch::from_bits(self.flags >> 1)
    }
}

pub const FAMILIES: [&str; 3] = ["NVIDIA", "AMD", "Intel"];

pub fn family_of_vendor(vendor: u32) -> Option<usize> {
    match vendor {
        0x10de => Some(0),
        0x1002 | 0x1022 => Some(1),
        0x8086 => Some(2),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mark {
    pub record: u32,
    pub drawn: Option<u32>,
    pub quad: bool,
    pub seen: u32,
    pub cost: [u32; 3],
    pub quad_cost: [u32; 3],
}

impl Mark {
    fn bits(&self) -> u8 {
        u8::from(self.drawn.is_some())
            | u8::from(self.quad) << 1
            | u8::from(self.cost != [0; 3]) << 2
            | u8::from(self.quad_cost != [0; 3]) << 3
    }

    pub fn is_empty(&self) -> bool {
        self.bits() == 0 && self.seen == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError(pub String);

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pipeline manifest: {}", self.0)
    }
}

impl std::error::Error for FormatError {}

fn error(what: impl Into<String>) -> FormatError {
    FormatError(what.into())
}

fn cut() -> FormatError {
    error("payload cut short or malformed")
}

fn count(at: &mut Reader<'_>) -> Result<usize, FormatError> {
    let n = at.v32().ok_or_else(cut)? as usize;
    if n > at.0.len() {
        return Err(error("a count past the payload's end"));
    }
    Ok(n)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u16,
    pub console: Console,
    pub build: BuildId,
    pub payload_len: u32,
    pub packed_len: u32,
}

impl Header {
    pub fn to_bytes(self) -> [u8; HEADER_LEN] {
        let mut out = [0u8; HEADER_LEN];
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&self.version.to_le_bytes());
        out[10] = self.console.code();
        for (i, part) in self.build.package.iter().enumerate() {
            out[12 + 2 * i..14 + 2 * i].copy_from_slice(&part.to_le_bytes());
        }
        out[20..36].copy_from_slice(&self.build.image_guid);
        out[36..40].copy_from_slice(&self.build.image_age.to_le_bytes());
        out[40..44].copy_from_slice(&self.payload_len.to_le_bytes());
        out[44..48].copy_from_slice(&self.packed_len.to_le_bytes());
        out
    }

    pub fn read(file: &[u8]) -> Result<Header, FormatError> {
        let head = file.get(..HEADER_LEN).ok_or_else(|| error("shorter than its header"))?;
        if &head[..8] != MAGIC {
            return Err(error("not a pipeline manifest"));
        }
        let u16_at = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let version = u16_at(8);
        if !(1..=VERSION).contains(&version) {
            return Err(error(format!("format version {version}, this reader takes 1 to {VERSION}")));
        }
        let console = Console::from_code(head[10]).ok_or_else(|| error(format!("console {}", head[10])))?;
        if head[11] != 0 {
            return Err(error("reserved header byte set"));
        }
        let mut image_guid = [0u8; 16];
        image_guid.copy_from_slice(&head[20..36]);
        let header = Header {
            version,
            console,
            build: BuildId { package: [u16_at(12), u16_at(14), u16_at(16), u16_at(18)], image_guid, image_age: u32_at(36) },
            payload_len: u32_at(40),
            packed_len: u32_at(44),
        };
        if file.len() != HEADER_LEN + header.packed_len as usize {
            return Err(error(format!(
                "{} bytes, its header says {}",
                file.len(),
                HEADER_LEN + header.packed_len as usize
            )));
        }
        Ok(header)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub console: Console,
    pub build: BuildId,
    pub shaders: Vec<(u8, u64)>,
    pub names: Vec<Vec<u8>>,
    pub layouts: Vec<Vec<(u32, [u32; 6])>>,
    pub states: Vec<Vec<Stored>>,
    pub records: Vec<Entry>,
    pub quads: Vec<[u8; 16]>,
    pub drawn: Vec<[u8; 16]>,
    pub marks: Vec<Mark>,
}

fn put(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

pub const SECTIONS: [&str; 8] = ["shaders", "names", "layouts", "states", "records", "quads", "drawn", "marks"];

impl Manifest {
    pub fn normalized(&self, i: usize) -> Normalized {
        let entry = &self.records[i];
        let shaders = entry.shaders.iter().map(|&s| self.shaders[s as usize]).collect();
        let state = entry.state.map(|s| {
            self.states[s as usize]
                .iter()
                .map(|sub| match sub {
                    Stored::Fields(kind, values) => Sub::Fields(*kind, values.clone()),
                    Stored::Layout(l) => Sub::Layout(
                        self.layouts[*l as usize]
                            .iter()
                            .map(|&(name, values)| (self.names[name as usize].clone(), values))
                            .collect(),
                    ),
                })
                .collect()
        });
        Normalized { shaders, state }
    }

    pub fn body(&self, i: usize) -> Vec<u8> {
        body(&self.normalized(i))
    }

    pub fn sections(&self) -> [Vec<u8>; 8] {
        let mut shaders = Vec::new();
        put(&mut shaders, self.shaders.len() as u64);
        shaders.extend(self.shaders.iter().map(|&(stage, _)| stage));
        for &(_, hash) in &self.shaders {
            shaders.extend_from_slice(&hash.to_le_bytes());
        }

        let mut names = Vec::new();
        put(&mut names, self.names.len() as u64);
        for name in &self.names {
            put(&mut names, name.len() as u64);
            names.extend_from_slice(name);
        }

        let mut layouts = Vec::new();
        put(&mut layouts, self.layouts.len() as u64);
        for layout in &self.layouts {
            put(&mut layouts, layout.len() as u64);
            for &(name, values) in layout {
                put(&mut layouts, name.into());
                for v in values {
                    put(&mut layouts, v.into());
                }
            }
        }

        let mut states = Vec::new();
        put(&mut states, self.states.len() as u64);
        for state in &self.states {
            put(&mut states, state.len() as u64);
            for sub in state {
                match sub {
                    Stored::Layout(l) => {
                        states.push(INPUT_LAYOUT as u8);
                        put(&mut states, (*l).into());
                    }
                    Stored::Fields(kind, values) => {
                        states.push(*kind);
                        let fields = fields(u32::from(*kind)).map_or(&[][..], |(_, f)| f);
                        for (&(_, width), &v) in fields.iter().zip(values) {
                            if width == 1 {
                                states.push(v as u8);
                            } else {
                                put(&mut states, v.into());
                            }
                        }
                    }
                }
            }
        }

        let mut records = Vec::new();
        put(&mut records, self.records.len() as u64);
        records.extend(self.records.iter().map(|r| r.flags));
        records.extend(self.records.iter().map(|r| r.shaders.len() as u8));
        let mut before: HashMap<(usize, usize), i64> = HashMap::new();
        for r in &self.records {
            for (slot, &s) in r.shaders.iter().enumerate() {
                let last = before.entry((r.shaders.len(), slot)).or_insert(0);
                put(&mut records, zigzag(i64::from(s) - *last));
                *last = i64::from(s);
            }
        }
        let mut last = 0i64;
        for state in self.records.iter().filter_map(|r| r.state) {
            put(&mut records, zigzag(i64::from(state) - last));
            last = i64::from(state);
        }

        let keys = |list: &[[u8; 16]]| {
            let mut out = Vec::new();
            put(&mut out, list.len() as u64);
            for key in list {
                out.extend_from_slice(key);
            }
            out
        };
        let mut marks = Vec::new();
        put(&mut marks, self.marks.len() as u64);
        let mut next = 0u64;
        for mark in &self.marks {
            put(&mut marks, u64::from(mark.record).saturating_sub(next));
            next = u64::from(mark.record) + 1;
            marks.push(mark.bits());
            if let Some(rank) = mark.drawn {
                put(&mut marks, rank.into());
            }
            put(&mut marks, mark.seen.into());
            for (costs, bit) in [(&mark.cost, 4), (&mark.quad_cost, 8)] {
                if mark.bits() & bit != 0 {
                    for &ms in costs {
                        put(&mut marks, ms.into());
                    }
                }
            }
        }
        [shaders, names, layouts, states, records, keys(&self.quads), keys(&self.drawn), marks]
    }

    pub fn mark(&self, i: usize) -> Option<&Mark> {
        self.marks.binary_search_by_key(&i, |m| m.record as usize).ok().map(|at| &self.marks[at])
    }

    pub fn payload(&self) -> Vec<u8> {
        self.sections().concat()
    }

    pub fn from_payload(console: Console, build: BuildId, version: u16, payload: &[u8]) -> Result<Manifest, FormatError> {
        let mut at = Reader(payload);

        let n = count(&mut at)?;
        let stages = at.bytes(n).ok_or_else(cut)?;
        if stages.iter().any(|&s| s >= 8) {
            return Err(error("a shader stage past 7"));
        }
        let mut shaders = Vec::with_capacity(n);
        for &stage in stages {
            shaders.push((stage, at.u64().ok_or_else(cut)?));
        }

        let n = count(&mut at)?;
        let mut names = Vec::with_capacity(n);
        for _ in 0..n {
            let len = count(&mut at)?;
            let name = at.bytes(len).ok_or_else(cut)?;
            if name.contains(&0) {
                return Err(error("a semantic name holds a zero byte"));
            }
            names.push(name.to_vec());
        }

        let n = count(&mut at)?;
        let mut layouts = Vec::with_capacity(n);
        for _ in 0..n {
            let elements = count(&mut at)?;
            let mut layout = Vec::with_capacity(elements);
            for _ in 0..elements {
                let name = at.v32().ok_or_else(cut)?;
                if name as usize >= names.len() {
                    return Err(error(format!("name index {name} of {}", names.len())));
                }
                let mut values = [0u32; 6];
                for v in &mut values {
                    *v = at.v32().ok_or_else(cut)?;
                }
                layout.push((name, values));
            }
            layouts.push(layout);
        }

        let n = count(&mut at)?;
        let mut states = Vec::with_capacity(n);
        for _ in 0..n {
            let subs = count(&mut at)?;
            let mut state = Vec::with_capacity(subs);
            for _ in 0..subs {
                let kind = at.u8().ok_or_else(cut)?;
                if u32::from(kind) == INPUT_LAYOUT {
                    let l = at.v32().ok_or_else(cut)?;
                    if l as usize >= layouts.len() {
                        return Err(error(format!("layout index {l} of {}", layouts.len())));
                    }
                    state.push(Stored::Layout(l));
                    continue;
                }
                let (_, fields) = fields(u32::from(kind)).ok_or_else(|| error(format!("subobject type {kind}")))?;
                let mut values = Vec::with_capacity(fields.len());
                for &(_, width) in fields {
                    let v = if width == 1 { at.u8().map(u32::from) } else { at.v32() };
                    values.push(v.ok_or_else(cut)?);
                }
                state.push(Stored::Fields(kind, values));
            }
            states.push(state);
        }

        let n = count(&mut at)?;
        let flags = at.bytes(n).ok_or_else(cut)?;
        let counts = at.bytes(n).ok_or_else(cut)?;
        if flags.iter().any(|&f| f & !7 != 0) {
            return Err(error("record flags past bit 2"));
        }
        let mut before: HashMap<(usize, usize), i64> = HashMap::new();
        let mut records = Vec::with_capacity(n);
        for (&flags, &shader_count) in flags.iter().zip(counts) {
            let mut indices = Vec::with_capacity(usize::from(shader_count));
            for slot in 0..usize::from(shader_count) {
                let last = before.entry((usize::from(shader_count), slot)).or_insert(0);
                let s = last.checked_add(unzigzag(at.varint(64).ok_or_else(cut)?)).ok_or_else(cut)?;
                if s < 0 || s as usize >= shaders.len() {
                    return Err(error(format!("shader index {s} of {}", shaders.len())));
                }
                *last = s;
                indices.push(s as u32);
            }
            records.push(Entry { flags, shaders: indices, state: None });
        }
        let mut last = 0i64;
        for r in records.iter_mut().filter(|r| r.flags & 1 != 0) {
            let s = last.checked_add(unzigzag(at.varint(64).ok_or_else(cut)?)).ok_or_else(cut)?;
            if s < 0 || s as usize >= states.len() {
                return Err(error(format!("state index {s} of {}", states.len())));
            }
            last = s;
            r.state = Some(s as u32);
        }

        let mut keys = || -> Result<Vec<[u8; 16]>, FormatError> {
            let n = count(&mut at)?;
            (0..n).map(|_| at.bytes(16).and_then(|k| k.try_into().ok()).ok_or_else(cut)).collect()
        };
        let quads = keys()?;
        let drawn = keys()?;
        let mut marks = Vec::new();
        if version >= 2 {
            let n = count(&mut at)?;
            let mut next = 0u64;
            for _ in 0..n {
                let record = next.checked_add(at.varint(32).ok_or_else(cut)?).ok_or_else(cut)?;
                if record >= records.len() as u64 {
                    return Err(error(format!("a mark of record {record} of {}", records.len())));
                }
                next = record + 1;
                let bits = at.u8().ok_or_else(cut)?;
                if bits & !0xf != 0 {
                    return Err(error("mark bits past bit 3"));
                }
                let drawn = if bits & 1 != 0 { Some(at.v32().ok_or_else(cut)?) } else { None };
                let seen = at.v32().ok_or_else(cut)?;
                let mut costs = [[0u32; 3]; 2];
                for (i, bit) in [4u8, 8].into_iter().enumerate() {
                    if bits & bit != 0 {
                        for ms in &mut costs[i] {
                            *ms = at.v32().ok_or_else(cut)?;
                        }
                        if costs[i] == [0; 3] {
                            return Err(error("a cost bit with no cost"));
                        }
                    }
                }
                marks.push(Mark { record: record as u32, drawn, quad: bits & 2 != 0, seen, cost: costs[0], quad_cost: costs[1] });
            }
        }
        if !at.0.is_empty() {
            return Err(error(format!("{} bytes after the last section", at.0.len())));
        }
        Ok(Manifest { console, build, shaders, names, layouts, states, records, quads, drawn, marks })
    }
}

pub fn audit(file: &[u8], payload: &[u8], m: &Manifest) -> Vec<String> {
    let mut problems = Vec::new();
    for name in &m.names {
        if !KNOWN_NAMES.contains(&name.as_slice()) {
            problems.push(format!("semantic name {:?} is not a known one", String::from_utf8_lossy(name)));
        }
    }
    for (what, bytes) in [("file", file), ("payload", payload)] {
        for mark in FORBIDDEN {
            if bytes.windows(mark.len()).any(|w| w == mark) {
                problems.push(format!("{:?} in the {what}", String::from_utf8_lossy(mark)));
            }
        }
    }
    problems
}

pub struct Builder {
    manifest: Manifest,
    shaders: HashMap<(u8, u64), u32>,
    names: HashMap<Vec<u8>, u32>,
    layouts: HashMap<Vec<(u32, [u32; 6])>, u32>,
    states: HashMap<Vec<Stored>, u32>,
    records: HashMap<(bool, Vec<u32>, Option<u32>), u32>,
    quads: HashSet<[u8; 16]>,
    drawn: HashSet<[u8; 16]>,
    marks: HashMap<u32, Mark>,
}

fn index_of<K: std::hash::Hash + Eq>(map: &mut HashMap<K, u32>, list_len: usize, key: K) -> (u32, bool) {
    let next = list_len as u32;
    let mut fresh = false;
    let i = *map.entry(key).or_insert_with(|| {
        fresh = true;
        next
    });
    (i, fresh)
}

impl Builder {
    pub fn new(console: Console, build: BuildId) -> Builder {
        Builder {
            manifest: Manifest {
                console,
                build,
                shaders: Vec::new(),
                names: Vec::new(),
                layouts: Vec::new(),
                states: Vec::new(),
                records: Vec::new(),
                quads: Vec::new(),
                drawn: Vec::new(),
                marks: Vec::new(),
            },
            shaders: HashMap::new(),
            names: HashMap::new(),
            layouts: HashMap::new(),
            states: HashMap::new(),
            records: HashMap::new(),
            quads: HashSet::new(),
            drawn: HashSet::new(),
            marks: HashMap::new(),
        }
    }

    pub fn push(&mut self, n: &Normalized, batch: Batch) -> bool {
        self.push_at(n, batch).1
    }

    pub fn push_at(&mut self, n: &Normalized, batch: Batch) -> (usize, bool) {
        let m = &mut self.manifest;
        let mut shaders = Vec::with_capacity(n.shaders.len());
        for &s in &n.shaders {
            let (i, fresh) = index_of(&mut self.shaders, m.shaders.len(), s);
            if fresh {
                m.shaders.push(s);
            }
            shaders.push(i);
        }
        let state = n.state.as_ref().map(|state| {
            let mut stored = Vec::with_capacity(state.len());
            for sub in state {
                stored.push(match sub {
                    Sub::Fields(kind, values) => Stored::Fields(*kind, values.clone()),
                    Sub::Layout(layout) => {
                        let mut elements = Vec::with_capacity(layout.len());
                        for (name, values) in layout {
                            let (i, fresh) = index_of(&mut self.names, m.names.len(), name.clone());
                            if fresh {
                                m.names.push(name.clone());
                            }
                            elements.push((i, *values));
                        }
                        let (i, fresh) = index_of(&mut self.layouts, m.layouts.len(), elements.clone());
                        if fresh {
                            m.layouts.push(elements);
                        }
                        Stored::Layout(i)
                    }
                });
            }
            let (i, fresh) = index_of(&mut self.states, m.states.len(), stored.clone());
            if fresh {
                m.states.push(stored);
            }
            i
        });
        let next = m.records.len() as u32;
        let (i, fresh) = index_of(&mut self.records, next as usize, (state.is_some(), shaders.clone(), state));
        if !fresh {
            return (i as usize, false);
        }
        m.records.push(Entry { flags: u8::from(state.is_some()) | (batch.bits() << 1), shaders, state });
        (i as usize, true)
    }

    pub fn records(&self) -> Vec<Normalized> {
        (0..self.manifest.records.len()).map(|i| self.manifest.normalized(i)).collect()
    }

    pub fn len(&self) -> usize {
        self.manifest.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.manifest.records.is_empty()
    }

    pub fn mark(&mut self, i: usize) -> &mut Mark {
        assert!(i < self.manifest.records.len(), "a mark of a record not added");
        self.marks.entry(i as u32).or_insert_with(|| Mark { record: i as u32, ..Mark::default() })
    }

    pub fn quad(&mut self, key: &str) -> Option<bool> {
        let key = key_bytes(key)?;
        let fresh = self.quads.insert(key);
        if fresh {
            self.manifest.quads.push(key);
        }
        Some(fresh)
    }

    pub fn drawn(&mut self, key: &str) -> Option<bool> {
        let key = key_bytes(key)?;
        let fresh = self.drawn.insert(key);
        if fresh {
            self.manifest.drawn.push(key);
        }
        Some(fresh)
    }

    pub fn finish(mut self) -> Manifest {
        let mut marks: Vec<Mark> = self.marks.into_values().filter(|m| !m.is_empty()).collect();
        marks.sort_by_key(|m| m.record);
        self.manifest.marks = marks;
        self.manifest
    }
}
