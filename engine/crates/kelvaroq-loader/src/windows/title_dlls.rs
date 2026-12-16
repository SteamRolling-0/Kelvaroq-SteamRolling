// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::path::Path;

use anyhow::Context as _;

use super::{LoadedImage, load};

pub fn load_title_dlls(
    main: &kelvaroq_image::Image,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> anyhow::Result<Vec<(String, LoadedImage)>> {
    Mapper { title_dir, cache_dir, wanted, met: HashSet::new() }.map_from(imported_dlls(main))
}

pub fn load_title_dll(
    name: &str,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> anyhow::Result<Vec<(String, LoadedImage)>> {
    Mapper { title_dir, cache_dir, wanted, met: HashSet::new() }.map_from([name])
}

fn imported_dlls(image: &kelvaroq_image::Image) -> impl Iterator<Item = &str> {
    image.imports.iter().chain(&image.delay_imports).map(|module| module.dll.as_str())
}

struct Mapper<'a> {
    title_dir: &'a Path,
    cache_dir: &'a Path,
    wanted: &'a dyn Fn(&str) -> bool,
    met: HashSet<String>,
}

struct Open {
    name: String,
    image: LoadedImage,
    needs: std::vec::IntoIter<String>,
}

impl Mapper<'_> {
    fn map_from<'n>(mut self, roots: impl IntoIterator<Item = &'n str>) -> anyhow::Result<Vec<(String, LoadedImage)>> {
        let mut roots = roots.into_iter();
        let mut stack: Vec<Open> = Vec::new();
        let mut done = Vec::new();
        loop {
            let next = match stack.last_mut() {
                Some(top) => top.needs.next(),
                None => match roots.next() {
                    Some(root) => Some(root.to_owned()),
                    None => return Ok(done),
                },
            };
            match next {
                Some(name) => stack.extend(self.open(&name)?),
                None => done.extend(stack.pop().map(|finished| (finished.name, finished.image))),
            }
        }
    }

    fn open(&mut self, name: &str) -> anyhow::Result<Option<Open>> {
        let name = name.to_ascii_lowercase();
        let first = self.met.insert(name.clone());
        let path = self.title_dir.join(&name);
        if !first || !(self.wanted)(&name) || !path.is_file() {
            return Ok(None);
        }
        let shown = path.display();
        let bytes = std::fs::read(&path).with_context(|| format!("reading {shown}"))?;
        let prepared = crate::prepare(&bytes).with_context(|| format!("preparing {shown}"))?;
        let image = load(&prepared, self.cache_dir).with_context(|| format!("loading {shown}"))?;
        let needs: Vec<String> = imported_dlls(&image.info).map(str::to_owned).collect();
        Ok(Some(Open { name, image, needs: needs.into_iter() }))
    }
}
