// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

pub(crate) fn check_line(buildable: usize) -> String {
    format!("precompile-check {buildable}")
}

pub(crate) fn manifest_line(total: usize, buildable: usize, waiting: usize) -> String {
    format!("precompile-manifest {total} {buildable} {waiting}")
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pattern = format!("{name}=\"");
    let (at, _) = tag.match_indices(&pattern).find(|&(at, _)| tag[..at].ends_with(|c: char| c.is_ascii_whitespace()))?;
    let value = &tag[at + pattern.len()..];
    value.find('"').map(|end| &value[..end])
}

pub(crate) fn title_executable(config: &str) -> Option<&str> {
    let mut rest = config;
    while let Some(at) = rest.find("<Executable") {
        let tag = &rest[at..];
        let end = tag.find('>')?;
        if tag["<Executable".len()..].starts_with(|c: char| c.is_ascii_whitespace())
            && let Some(name) = attribute(&tag[..end], "Name").filter(|n| !n.is_empty())
        {
            return Some(name);
        }
        rest = &tag[end..];
    }
    None
}

pub(crate) fn refusal<B: PartialEq + Default + fmt::Display>(
    console: &str,
    made_on: &str,
    made_for: &B,
    installed: Result<B, String>,
) -> Option<String> {
    if made_on != console {
        return Some(format!("it lists the pipelines of {made_on}, not {console}"));
    }
    if *made_for == B::default() {
        return Some("the title build it was made from is not known".to_owned());
    }
    match installed {
        Err(why) => Some(format!("the installed title's build is not known: {why}")),
        Ok(installed) if installed != *made_for => {
            Some(format!("made from the title build {made_for}, the installed one is {installed}"))
        }
        Ok(_) => None,
    }
}
