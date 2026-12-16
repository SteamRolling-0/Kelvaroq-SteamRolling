// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Write as _};
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use kelvaroq_hle::{HleResolver, HostPolicy};
use kelvaroq_image::{Image, ImportRef};
use kelvaroq_loader::Provenance;
use object::pe::IMAGE_DOS_SIGNATURE;
use walkdir::WalkDir;

const DLL_WIDTH: usize = 56;
const COLUMNS: [(&str, usize); 5] = [
    ("funcs", 6),
    ("hle", 6),
    ("host", 6),
    ("missing", 8),
    ("images", 7),
];

pub fn run(paths: Vec<PathBuf>, strict: bool, list_missing: bool) -> Result<()> {
    let paths = crate::default_paths(paths)?;
    let policy = if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    };
    let resolver = HleResolver::new(policy);
    let mut census = Census::default();
    for root in &paths {
        for entry in WalkDir::new(root).into_iter().flatten() {
            let path = entry.path();
            if !starts_like_image(path) {
                continue;
            }
            match read_image(path) {
                Ok(image) => census.count_image(&image, &resolver),
                Err(why) => census.unreadable.push((path.to_owned(), why)),
            }
        }
    }
    print!("{}", census.report(list_missing));
    Ok(())
}

fn starts_like_image(path: &Path) -> bool {
    let mut magic = [0; 2];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut magic));
    read.is_ok() && u16::from_le_bytes(magic) == IMAGE_DOS_SIGNATURE
}

fn read_image(path: &Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    Image::parse(&bytes).map_err(|error| error.to_string())
}

#[derive(Default)]
struct Census {
    images: usize,
    unreadable: Vec<(PathBuf, String)>,
    dlls: BTreeMap<String, DllImports>,
    missing: BTreeMap<(String, String), ImageCount>,
}

#[derive(Default)]
struct DllImports {
    symbols: BTreeSet<ImportRef>,
    hle: usize,
    host: usize,
    missing: usize,
    images: ImageCount,
}

#[derive(Default)]
struct ImageCount {
    count: usize,
    last: Option<usize>,
}

impl ImageCount {
    fn note(&mut self, number: usize) {
        if self.last != Some(number) {
            self.last = Some(number);
            self.count += 1;
        }
    }
}

impl Census {
    fn count_image(&mut self, image: &Image, resolver: &HleResolver) {
        let number = self.images;
        self.images += 1;
        for imported in image.imports.iter().chain(&image.delay_imports) {
            let key = imported.dll.to_ascii_lowercase();
            let dll = self.dlls.entry(key.clone()).or_default();
            dll.images.note(number);
            for slot in &imported.entries {
                let class = resolver.classify(&imported.dll, &slot.symbol);
                if class.is_none() {
                    let symbol = (key.clone(), slot.symbol.to_string());
                    self.missing.entry(symbol).or_default().note(number);
                }
                if !dll.symbols.insert(slot.symbol.clone()) {
                    continue;
                }
                match class {
                    Some(Provenance::Hle) => dll.hle += 1,
                    Some(Provenance::Host) => dll.host += 1,
                    None => dll.missing += 1,
                    Some(Provenance::Title) => {
                        unreachable!("the engine's resolver knows no title DLL")
                    }
                }
            }
        }
    }

    fn report(&self, list_missing: bool) -> String {
        let mut out = String::new();
        let unreadable = self.unreadable.len();
        let _ = writeln!(
            out,
            "{} images scanned, {unreadable} unreadable",
            self.images
        );
        for (path, why) in &self.unreadable {
            let _ = writeln!(out, "  skipped {}: {why}", path.display());
        }
        out.push('\n');
        table_row(&mut out, "dll", COLUMNS.iter().map(|(heading, _)| heading));
        let mut totals = [0; 4];
        for (key, dll) in &self.dlls {
            let counts = [dll.symbols.len(), dll.hle, dll.host, dll.missing];
            for (total, count) in totals.iter_mut().zip(counts) {
                *total += count;
            }
            table_row(&mut out, key, counts.into_iter().chain([dll.images.count]));
        }
        table_row(&mut out, "TOTAL", totals);
        if list_missing {
            out.push_str("\nmissing (by number of images using it)\n");
            let mut unresolved: Vec<_> = self.missing.iter().collect();
            unresolved.sort_by_key(|(_, images)| Reverse(images.count));
            for ((dll, symbol), images) in unresolved {
                let _ = writeln!(out, "  {:>4}  {dll}!{symbol}", images.count);
            }
        }
        out
    }
}

fn table_row<T: Display>(out: &mut String, name: &str, cells: impl IntoIterator<Item = T>) {
    let _ = write!(out, "{name:<DLL_WIDTH$}");
    for (cell, (_, width)) in cells.into_iter().zip(COLUMNS) {
        let _ = write!(out, " {cell:>width$}");
    }
    out.push('\n');
}
