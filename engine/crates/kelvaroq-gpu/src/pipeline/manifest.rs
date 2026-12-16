// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod format;
pub mod play;
pub mod session;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};

pub use format::{Batch, BuildId, Console, Manifest};

use super::created;

pub(crate) const DRAWN_FILE: &str = "drawn-keys.txt";

pub(crate) const DISPATCHED_FILE: &str = "dispatched-keys.txt";

pub(crate) const SLOW_FILE: &str = "slow-keys.txt";

pub const SLOW_MS: u32 = 1000;

const PAYLOAD_MAX: u32 = 256 << 20;

pub fn to_bytes(m: &Manifest) -> Result<Vec<u8>> {
    let payload = m.payload();
    let mut packed = vec![0u8; zlib_rs::compress_bound(payload.len())];
    let (packed, rc) = zlib_rs::compress_slice(&mut packed, &payload, zlib_rs::DeflateConfig::new(9));
    ensure!(rc == zlib_rs::ReturnCode::Ok, "pipeline manifest: compression failed ({rc:?})");
    let header = format::Header {
        version: format::VERSION,
        console: m.console,
        build: m.build,
        payload_len: u32::try_from(payload.len())?,
        packed_len: u32::try_from(packed.len())?,
    };
    let mut out = header.to_bytes().to_vec();
    out.extend_from_slice(packed);
    Ok(out)
}

pub fn from_bytes(file: &[u8]) -> Result<(Manifest, Vec<u8>)> {
    let header = format::Header::read(file)?;
    ensure!(
        header.payload_len <= PAYLOAD_MAX && u64::from(header.payload_len) <= u64::from(header.packed_len) * 1100 + 1024,
        "pipeline manifest: a payload of {} bytes from {} compressed",
        header.payload_len,
        header.packed_len
    );
    let packed = &file[format::HEADER_LEN..];
    let mut payload = vec![0u8; header.payload_len as usize + 1];
    let mut inflate = zlib_rs::Inflate::new(true, 15);
    let status = inflate
        .decompress(packed, &mut payload, zlib_rs::InflateFlush::NoFlush)
        .map_err(|e| anyhow!("pipeline manifest: the payload does not inflate ({})", e.as_str()))?;
    ensure!(
        status == zlib_rs::Status::StreamEnd
            && inflate.total_out() == u64::from(header.payload_len)
            && inflate.total_in() == packed.len() as u64,
        "pipeline manifest: the payload inflates to {} bytes from {} of {} ({status:?}), its header says {}",
        inflate.total_out(),
        inflate.total_in(),
        packed.len(),
        header.payload_len
    );
    payload.truncate(header.payload_len as usize);
    let m = Manifest::from_payload(header.console, header.build, header.version, &payload)?;
    Ok((m, payload))
}

pub fn read(path: &Path) -> Result<Manifest> {
    let file = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    from_bytes(&file).map(|(m, _)| m).with_context(|| format!("reading {}", path.display()))
}

pub fn write(path: &Path, m: &Manifest) -> Result<usize> {
    let file = to_bytes(m)?;
    let (back, payload) = from_bytes(&file)?;
    ensure!(back == *m, "pipeline manifest: it does not read back as written");
    let problems = format::audit(&file, &payload, m);
    ensure!(problems.is_empty(), "pipeline manifest: not written, the audit failed: {}", problems.join("; "));
    std::fs::write(path, &file).with_context(|| format!("writing {}", path.display()))?;
    Ok(file.len())
}

impl Manifest {
    pub(crate) fn listed(&self) -> Vec<created::Listed> {
        (0..self.records.len()).filter_map(|i| created::listed(&self.body(i))).collect()
    }

    pub fn quad_keys(&self) -> HashSet<String> {
        self.quads.iter().map(format::key_text).collect()
    }

    pub fn drawn_keys(&self) -> Vec<String> {
        self.drawn.iter().map(format::key_text).collect()
    }

    pub fn shader_hashes(&self) -> HashSet<String> {
        self.shaders.iter().map(|&(_, hash)| format!("{hash:016x}")).collect()
    }
}

#[derive(Debug, Default)]
pub struct Gave {
    pub records: usize,
    pub new: usize,
    pub length: usize,
    pub read: usize,
    pub quads: usize,
    pub new_quads: usize,
    pub drawn: usize,
    pub new_drawn: usize,
    pub bad_lines: usize,
}

#[derive(Debug)]
pub struct Source {
    pub dir: PathBuf,
    pub gave: std::result::Result<Gave, String>,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.gave {
            Err(why) => write!(f, "{}: skipped, {why}", self.dir.display()),
            Ok(g) => {
                write!(
                    f,
                    "{}: {} records, {} new; quad keys {} ({} new); drawn keys {} ({} new)",
                    self.dir.display(),
                    g.records,
                    g.new,
                    g.quads,
                    g.new_quads,
                    g.drawn,
                    g.new_drawn
                )?;
                if g.read != g.length {
                    write!(f, "; read up to byte {} of {}", g.read, g.length)?;
                }
                if g.bad_lines > 0 {
                    write!(f, "; {} lines that are no key", g.bad_lines)?;
                }
                Ok(())
            }
        }
    }
}

pub struct Generated {
    pub manifest: Manifest,
    pub sources: Vec<Source>,
    pub other_lengths: usize,
    pub marked: Marked,
    pub captured: HashSet<format::Normalized>,
}

#[derive(Debug, Default)]
pub struct Marked {
    pub drawn_keys: usize,
    pub drawn_found: usize,
    pub drawn_records: usize,
    pub quad_keys: usize,
    pub quad_found: usize,
    pub slow_keys: usize,
    pub slow_found: usize,
    pub costed_records: usize,
    pub from_manifests: usize,
    pub answers: [usize; 8],
}

impl fmt::Display for Marked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answers: Vec<String> =
            self.answers.iter().enumerate().filter(|(_, n)| **n > 0).map(|(a, n)| format!("{a:03b}: {n}")).collect();
        write!(
            f,
            "drawn keys {} ({} found a record: {} records marked drawn, {} from manifests); quad mask keys {} ({} found); \
             slow keys {} ({} found: {} records with a cost); the card's answers the keys matched (86 115 67 refused, \
             bits 0 1 2): {}",
            self.drawn_keys,
            self.drawn_found,
            self.drawn_records,
            self.from_manifests,
            self.quad_keys,
            self.quad_found,
            self.slow_keys,
            self.slow_found,
            self.costed_records,
            if answers.is_empty() { "none".to_owned() } else { answers.join(", ") }
        )
    }
}

pub fn sources(paths: &[PathBuf], console: Console) -> (Vec<PathBuf>, Vec<String>) {
    let has_list = |dir: &Path| dir.join(created::FILE).is_file();
    let mut found = Vec::new();
    let mut notes = Vec::new();
    for path in paths {
        let own = path.join("pipelines").join(console.name());
        if has_list(path) {
            found.push(path.clone());
        } else if has_list(&own) {
            found.push(own);
        } else {
            let mut children: Vec<PathBuf> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .flatten()
                .flat_map(|e| {
                    let cache = e.path();
                    [cache.join("pipelines").join(console.name()), cache.join(console.name()).join("pipelines").join(console.name())]
                })
                .filter(|dir| has_list(dir))
                .collect();
            if children.is_empty() {
                notes.push(format!("{}: no {} for {}", path.display(), created::FILE, console.name()));
            }
            children.sort();
            found.extend(children);
        }
    }
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for dir in found {
        if seen.insert(std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())) {
            unique.push(dir);
        } else {
            notes.push(format!("{}: the same folder as one before, skipped", dir.display()));
        }
    }
    (unique, notes)
}

fn key_lines(dir: &Path, file: &str) -> std::io::Result<Vec<String>> {
    match std::fs::read_to_string(dir.join(file)) {
        Ok(text) => Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn generate(
    console: Console,
    build: BuildId,
    dirs: &[PathBuf],
    evidence: &[PathBuf],
    earlier: &[Manifest],
) -> Result<Generated> {
    let mut builder = format::Builder::new(console, build);
    let mut sources = Vec::new();
    let mut captured = HashSet::new();
    let (mut unread, mut changed, mut other_lengths) = (0usize, 0usize, 0usize);
    let other = match console {
        Console::SeriesX => Console::SeriesS,
        Console::SeriesS => Console::SeriesX,
    };
    for dir in dirs {
        let skip = |why: String| Source { dir: dir.clone(), gave: Err(why) };
        if dir.file_name().is_some_and(|n| n == other.name()) {
            sources.push(skip(format!("a folder of {}", other.name())));
            continue;
        }
        let bytes = match std::fs::read(dir.join(created::FILE)) {
            Ok(bytes) => bytes,
            Err(e) => {
                sources.push(skip(format!("{}: {e}", created::FILE)));
                continue;
            }
        };
        let Some(after_tag) = bytes.strip_prefix(created::TAG) else {
            sources.push(skip(format!("{} is of another format (an older one)", created::FILE)));
            continue;
        };
        let (records, read) = format::records(after_tag);
        let mut gave =
            Gave { records: records.len(), length: bytes.len(), read: created::TAG.len() + read, ..Gave::default() };
        for (body, n) in &records {
            if created::listed(body).is_none() {
                unread += 1;
                continue;
            }
            captured.insert(n.clone());
            if !builder.push(n, Batch::Unknown) {
                continue;
            }
            gave.new += 1;
            let back = format::body(n);
            if format::normalize(&back).as_ref() != Some(n) || created::listed(&back).is_none() {
                changed += 1;
            }
            match format::padding_zeroed(body) {
                Some(zeroed) if zeroed != back => changed += 1,
                Some(_) => {}
                None => other_lengths += 1,
            }
        }
        for (file, quad) in [(created::QUADS_FILE, true), (DRAWN_FILE, false)] {
            let lines = key_lines(dir, file).with_context(|| format!("reading {}", dir.join(file).display()))?;
            for line in &lines {
                let added = if quad { builder.quad(line) } else { builder.drawn(line) };
                match added {
                    None => gave.bad_lines += 1,
                    Some(fresh) => {
                        let (seen, new) =
                            if quad { (&mut gave.quads, &mut gave.new_quads) } else { (&mut gave.drawn, &mut gave.new_drawn) };
                        *seen += 1;
                        *new += usize::from(fresh);
                    }
                }
            }
        }
        sources.push(Source { dir: dir.clone(), gave: Ok(gave) });
    }
    let mut taken: Vec<(usize, format::Mark, usize)> = Vec::new();
    for m in earlier {
        ensure!(m.console == console, "pipeline manifest: a manifest of {} given for {}", m.console.name(), console.name());
        let drawn_total = m.marks.iter().filter(|k| k.drawn.is_some()).count();
        for i in 0..m.records.len() {
            let (at, _) = builder.push_at(&m.normalized(i), m.records[i].batch());
            if let Some(mark) = m.mark(i) {
                taken.push((at, mark.clone(), drawn_total));
            }
        }
    }
    ensure!(
        unread == 0 && changed == 0,
        "pipeline manifest: not made: {unread} records read here and not by the list's reader, {changed} that would \
         not come back as they were"
    );
    let mut runs = Evidence::default();
    for dir in dirs.iter().chain(evidence) {
        runs.read(dir).with_context(|| format!("reading the keys beside {}", dir.display()))?;
    }
    let marked = mark(&mut builder, &runs, &taken, 0);
    let manifest = builder.finish();
    let (back, _) = from_bytes(&to_bytes(&manifest)?)?;
    ensure!(
        back == manifest && back.listed().len() == manifest.records.len(),
        "pipeline manifest: not made: it does not read back as written"
    );
    Ok(Generated { manifest, sources, other_lengths, marked, captured })
}

#[derive(Default)]
struct Evidence {
    drawn: HashMap<String, (u32, f64)>,
    quads: HashSet<String>,
    slow: HashMap<String, (u32, Option<String>)>,
}

impl Evidence {
    fn read(&mut self, dir: &Path) -> Result<()> {
        self.read_drawn(&key_lines(dir, DRAWN_FILE)?);
        self.read_drawn(&key_lines(dir, DISPATCHED_FILE)?);
        self.read_rest(dir)
    }

    fn read_drawn(&mut self, drawn: &[String]) {
        let drawn: Vec<&String> = drawn.iter().filter(|k| format::key_bytes(k).is_some()).collect();
        let mut seen_here = HashSet::new();
        for (at, key) in drawn.iter().enumerate() {
            if !seen_here.insert(*key) {
                continue;
            }
            let place = at as f64 / drawn.len() as f64;
            let e = self.drawn.entry((*key).clone()).or_insert((0, place));
            e.0 += 1;
            e.1 = e.1.min(place);
        }
    }

    fn read_rest(&mut self, dir: &Path) -> Result<()> {
        for key in key_lines(dir, created::QUADS_FILE)? {
            if format::key_bytes(&key).is_some() {
                self.quads.insert(key);
            }
        }
        for line in key_lines(dir, SLOW_FILE)? {
            let mut fields = line.split_ascii_whitespace();
            let (Some(key), Some(base), Some(ms)) = (fields.next(), fields.next(), fields.next()) else { continue };
            let (Some(_), Ok(ms)) = (format::key_bytes(key), ms.parse::<u32>()) else { continue };
            let base = (base != "-" && format::key_bytes(base).is_some()).then(|| base.to_owned());
            let e = self.slow.entry(key.to_owned()).or_insert((0, base));
            e.0 = e.0.max(ms);
        }
        Ok(())
    }
}

fn stand_ins_named(n: &format::Normalized) -> u8 {
    let mut used = 0u8;
    for sub in n.state.iter().flatten() {
        if let format::Sub::Fields(15, formats) = sub {
            for &f in formats.iter().take(8) {
                let f = crate::textures::resource::pc_format(f);
                if let Some(i) = crate::textures::resource::STAND_INS.iter().position(|&(s, _)| s == f) {
                    used |= 1 << i;
                }
            }
        }
    }
    used
}

fn mark(builder: &mut format::Builder, runs: &Evidence, taken: &[(usize, format::Mark, usize)], family: usize) -> Marked {
    let records = builder.records();
    let mut by_key: HashMap<String, Vec<(usize, u8)>> = HashMap::new();
    for (i, n) in records.iter().enumerate() {
        let Some(listed) = created::listed(&format::body(n)) else { continue };
        let used = stand_ins_named(n);
        for answers in 0u8..8 {
            if answers & !used != 0 {
                continue;
            }
            crate::textures::resource::assume_refused(Some(answers));
            let at = by_key.entry(listed.key()).or_default();
            if !at.iter().any(|&(j, _)| j == i) {
                at.push((i, answers));
            }
        }
    }
    crate::textures::resource::assume_refused(None);
    let mut marked = Marked {
        drawn_keys: runs.drawn.len(),
        quad_keys: runs.quads.len(),
        slow_keys: runs.slow.len(),
        ..Marked::default()
    };
    let mut drawn: HashMap<usize, (f64, u32)> = HashMap::new();
    for (key, &(runs_seen, place)) in &runs.drawn {
        let Some(found) = by_key.get(key) else { continue };
        marked.drawn_found += 1;
        marked.answers[usize::from(found[0].1)] += 1;
        for &(i, _) in found {
            let e = drawn.entry(i).or_insert((place, 0));
            e.0 = e.0.min(place);
            e.1 += runs_seen;
        }
    }
    for (i, mark, total) in taken {
        if let Some(rank) = mark.drawn {
            marked.from_manifests += 1;
            let place = f64::from(rank) / (*total).max(1) as f64;
            let e = drawn.entry(*i).or_insert((place, 0));
            e.0 = e.0.min(place);
            e.1 = e.1.max(mark.seen.max(1));
        }
        let m = builder.mark(*i);
        m.quad |= mark.quad;
        for f in 0..3 {
            m.cost[f] = m.cost[f].max(mark.cost[f]);
            m.quad_cost[f] = m.quad_cost[f].max(mark.quad_cost[f]);
        }
    }
    let mut order: Vec<(usize, f64, u32)> = drawn.into_iter().map(|(i, (place, seen))| (i, place, seen)).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    marked.drawn_records = order.len();
    for (rank, &(i, _, seen)) in order.iter().enumerate() {
        let m = builder.mark(i);
        m.drawn = Some(rank as u32);
        m.seen = seen;
    }
    for key in &runs.quads {
        if let Some(found) = by_key.get(key) {
            marked.quad_found += 1;
            for &(i, _) in found {
                builder.mark(i).quad = true;
            }
        }
    }
    let mut costed = HashSet::new();
    for (key, (ms, base)) in &runs.slow {
        let (found, variant) = match base {
            None => (by_key.get(key), false),
            Some(base) => (by_key.get(base), true),
        };
        let Some(found) = found else { continue };
        marked.slow_found += 1;
        for &(i, _) in found {
            costed.insert(i);
            let m = builder.mark(i);
            let cost = if variant { &mut m.quad_cost[family] } else { &mut m.cost[family] };
            *cost = (*cost).max((*ms).max(1));
        }
    }
    marked.costed_records = costed.len();
    marked
}

pub fn delta(console: Console, build: BuildId, dir: &Path, family: usize, known: &[Manifest]) -> Result<Manifest> {
    ensure!(family < format::FAMILIES.len(), "pipeline manifest: no family {family}");
    let mut builder = format::Builder::new(console, build);
    let bytes = std::fs::read(dir.join(created::FILE)).with_context(|| format!("reading {}", dir.join(created::FILE).display()))?;
    let after_tag = bytes.strip_prefix(created::TAG).context("pipeline manifest: the list is of another format")?;
    let (records, _) = format::records(after_tag);
    for (body, n) in &records {
        if created::listed(body).is_some() {
            builder.push(n, Batch::Unknown);
        }
    }
    let mut runs = Evidence::default();
    runs.read(dir).with_context(|| format!("reading the keys beside {}", dir.display()))?;
    mark(&mut builder, &runs, &[], family);
    let own = builder.finish();
    let mut said: HashMap<format::Normalized, format::Mark> = HashMap::new();
    for m in known.iter().filter(|m| m.console == console) {
        for i in 0..m.records.len() {
            let e = said.entry(m.normalized(i)).or_default();
            if let Some(k) = m.mark(i) {
                e.drawn = e.drawn.or(k.drawn);
                e.quad |= k.quad;
                for f in 0..3 {
                    e.cost[f] = e.cost[f].max(k.cost[f]);
                    e.quad_cost[f] = e.quad_cost[f].max(k.quad_cost[f]);
                }
            }
        }
    }
    let mut out = format::Builder::new(console, build);
    let mut drawn: Vec<(u32, usize)> = Vec::new();
    for i in 0..own.records.len() {
        let n = own.normalized(i);
        let mine = own.mark(i).cloned().unwrap_or_default();
        let new = match said.get(&n) {
            None => true,
            Some(k) => {
                (mine.drawn.is_some() && k.drawn.is_none())
                    || (mine.quad && !k.quad)
                    || (mine.cost[family] > 0 && k.cost[family] == 0)
                    || (mine.quad_cost[family] > 0 && k.quad_cost[family] == 0)
            }
        };
        if !new {
            continue;
        }
        let (at, _) = out.push_at(&n, own.records[i].batch());
        if mine.is_empty() {
            continue;
        }
        let m = out.mark(at);
        m.quad = mine.quad;
        m.cost = mine.cost;
        m.quad_cost = mine.quad_cost;
        if let Some(rank) = mine.drawn {
            drawn.push((rank, at));
        }
    }
    drawn.sort();
    for (rank, (_, at)) in drawn.into_iter().enumerate() {
        let m = out.mark(at);
        m.drawn = Some(rank as u32);
        m.seen = 1;
    }
    let delta = out.finish();
    let (back, payload) = from_bytes(&to_bytes(&delta)?)?;
    ensure!(back == delta, "pipeline manifest: the delta does not read back as written");
    let problems = format::audit(&to_bytes(&delta)?, &payload, &delta);
    ensure!(problems.is_empty(), "pipeline manifest: the delta fails the audit: {}", problems.join("; "));
    Ok(delta)
}

#[derive(Debug, Default)]
pub struct Diff {
    pub records: usize,
    pub records_lost: usize,
    pub drawn: usize,
    pub drawn_lost: usize,
    pub quads: usize,
    pub costed: usize,
}

impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "new: {} records, {} drawn, {} with their quad mask variant drawn, {} with a cost; no longer there: {} records, {} drawn",
            self.records, self.drawn, self.quads, self.costed, self.records_lost, self.drawn_lost
        )
    }
}

pub fn diff(old: &Manifest, new: &Manifest) -> Diff {
    let forms = |m: &Manifest| -> HashMap<format::Normalized, Option<format::Mark>> {
        (0..m.records.len()).map(|i| (m.normalized(i), m.mark(i).cloned())).collect()
    };
    let (before, after) = (forms(old), forms(new));
    let mut d = Diff::default();
    for (n, mark) in &after {
        let was = before.get(n);
        if was.is_none() {
            d.records += 1;
        }
        let was = was.cloned().flatten().unwrap_or_default();
        let now = mark.clone().unwrap_or_default();
        d.drawn += usize::from(now.drawn.is_some() && was.drawn.is_none());
        d.quads += usize::from(now.quad && !was.quad);
        d.costed += usize::from(now.cost != [0; 3] && was.cost == [0; 3]);
    }
    for (n, mark) in &before {
        let now = after.get(n);
        d.records_lost += usize::from(now.is_none());
        d.drawn_lost += usize::from(
            mark.as_ref().is_some_and(|m| m.drawn.is_some()) && !now.cloned().flatten().is_some_and(|m| m.drawn.is_some()),
        );
    }
    d
}
