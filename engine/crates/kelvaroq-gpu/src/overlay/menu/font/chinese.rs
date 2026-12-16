// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Font, Script, Style, family, load, slot, system_face, system_fonts};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use windows::Win32::Graphics::DirectWrite::{IDWriteFontCollection, IDWriteFontFace};
use windows::core::{PCWSTR, w};

const CATALOG: &str = include_str!("../../../../../kelvaroq-hle/src/settings/locales/zh-CN.json");
const REGENERATION: &str =
    include_str!("../../../../../kelvaroq-hle/src/settings/regeneration.json");
const FAMILIES: &[PCWSTR] = &[
    w!("Microsoft YaHei UI"),
    w!("Microsoft YaHei"),
    w!("DengXian"),
    w!("SimHei"),
    w!("SimSun"),
    w!("Noto Sans CJK SC"),
];

pub(super) fn characters() -> &'static [char] {
    static EXTRA: OnceLock<Vec<char>> = OnceLock::new();
    EXTRA.get_or_init(|| {
        CATALOG
            .chars()
            .chain(REGENERATION.chars())
            .chain("简体中文".chars())
            .filter(|&c| !c.is_ascii() && slot(c).is_none())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    })
}

fn select() -> Option<usize> {
    static SELECTED: OnceLock<Option<usize>> = OnceLock::new();
    *SELECTED.get_or_init(|| {
        let (_, collection) = system_fonts().ok()?;
        let codes: Vec<u32> = characters().iter().copied().map(u32::from).collect();
        let selected = FAMILIES.iter().position(|name| {
            let Some((family, _)) = family(&collection, &[*name]) else {
                return false;
            };
            system_face(&family, 400)
                .and_then(|face| load(face, &codes))
                .is_ok_and(|loaded| !loaded.indices.contains(&0))
        });
        if selected.is_none() {
            tracing::warn!("overlay: no system face covers simplified Chinese, using English");
        }
        selected
    })
}

pub fn chinese_available() -> bool {
    select().is_some()
}

pub(super) fn face(collection: &IDWriteFontCollection) -> Option<IDWriteFontFace> {
    let (family, _) = family(collection, &[FAMILIES[select()?]])?;
    system_face(&family, 400).ok()
}

impl Font {
    pub(crate) fn chinese_lines(
        &self,
        style: Style,
        text: &str,
        width: f32,
    ) -> Option<Vec<String>> {
        if self.script != Script::Chinese {
            return None;
        }
        let mut lines = Vec::new();
        let mut line = String::new();
        let mut start = 0;
        let mut previous = ' ';
        for (i, c) in text
            .char_indices()
            .chain(std::iter::once((text.len(), '\n')))
        {
            if i > start
                && (c == '\n'
                    || (!"。，、：？！）”".contains(c)
                        && !"（“".contains(previous)
                        && (previous.is_whitespace() || c >= '、' || previous >= '、')))
            {
                let piece = &text[start..i];
                let end = line.len();
                line.push_str(piece);
                if end > 0 && self.measure(style, line.trim_end(), 0.0) > width {
                    lines.push(line[..end].trim_end().to_owned());
                    line.clear();
                    line.push_str(piece.trim_start());
                }
                start = i;
            }
            previous = c;
        }
        if !line.is_empty() {
            lines.push(line.trim_end().to_owned());
        }
        Some(lines)
    }
}
