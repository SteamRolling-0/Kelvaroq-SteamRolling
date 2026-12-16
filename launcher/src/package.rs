// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

fn executable(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

pub(crate) fn say(key: &'static str, english: &'static str) -> &'static str {
    #[cfg(windows)]
    {
        let _ = english;
        crate::preload::visual::t(key)
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        english
    }
}

pub fn image_path(selection: &Path) -> Result<PathBuf> {
    if !selection.is_dir() {
        return Ok(selection.to_owned());
    }
    let root = selection
        .canonicalize()
        .context(say("cliOpenGameFolder", "opening the game folder"))?;
    let entries = fs::read_dir(&root)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    let manifest = entries.iter().find(|p| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("MicrosoftGame.config"))
    });
    let mut choices = if let Some(manifest) = manifest {
        let xml = fs::read_to_string(manifest)
            .context(say("cliReadManifest", "reading MicrosoftGame.config"))?;
        manifest_executables(xml.trim_start_matches('\u{feff}'))?
            .into_iter()
            .map(|name| root.join(name))
            .collect()
    } else {
        entries
            .into_iter()
            .filter(|p| p.is_file() && executable(p))
            .collect::<Vec<_>>()
    };
    choices.sort();
    choices.dedup();
    let candidate = match choices.as_slice() {
        [one] => one,
        [] => bail!(
            "{}",
            say(
                "cliNoSeriesExe",
                "No Xbox Series executable in this folder. Choose the .exe file itself."
            )
        ),
        _ => bail!(
            "{}",
            say(
                "cliManyExe",
                "Several executables are possible. Choose the .exe file you want."
            )
        ),
    };
    let resolved = candidate
        .canonicalize()
        .context(say("cliExeMissing", "folder executable not found"))?;
    ensure!(
        resolved.starts_with(&root) && resolved.is_file() && executable(&resolved),
        "{}",
        say(
            "cliExeOutside",
            "The executable must be inside the game folder."
        )
    );
    Ok(resolved)
}

fn manifest_executables(xml: &str) -> Result<Vec<String>> {
    let doc = roxmltree::Document::parse(xml)
        .context(say("cliBadManifest", "invalid MicrosoftGame.config"))?;
    let mut names = Vec::new();
    for list in doc
        .root_element()
        .children()
        .filter(|n| n.tag_name().name() == "ExecutableList")
    {
        for entry in list
            .children()
            .filter(|n| n.tag_name().name() == "Executable")
        {
            if entry
                .attribute("TargetDeviceFamily")
                .is_some_and(|family| !family.eq_ignore_ascii_case("Scarlett"))
            {
                continue;
            }
            let name = entry.attribute("Name").context(say(
                "cliNoExeName",
                "executable name missing from the manifest",
            ))?;
            let path = Path::new(name);
            ensure!(
                executable(path)
                    && path
                        .components()
                        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
                "{}",
                say("cliBadExePath", "Invalid executable path in the manifest.")
            );
            names.push(name.to_owned());
        }
    }
    Ok(names)
}
