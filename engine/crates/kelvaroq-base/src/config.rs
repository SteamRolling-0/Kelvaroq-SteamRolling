// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::Context as _;

use crate::policy::ensure_outside_repo;

const GAME_VAR: &str = "KELVAROQ_GAME_DIR";
const CACHE_VAR: &str = "KELVAROQ_CACHE_DIR";
const DATA_VAR: &str = "KELVAROQ_DATA_DIR";

#[derive(Debug, Default, Clone)]
pub struct Config {
    pub game_dir: Option<PathBuf>,
    pub cache_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl Config {
    pub fn load() -> anyhow::Result<Config> {
        let cache_dir = named_or_default(CACHE_VAR, "cache")?;
        let data_dir = named_or_default(DATA_VAR, "data")?;
        Ok(Config { game_dir: named(GAME_VAR), cache_dir, data_dir })
    }

    pub fn shared_dir(&self) -> Option<PathBuf> {
        crate::store::shared_dir(&self.cache_dir)
    }

    pub fn cache_subdir(&self, sub: &str) -> anyhow::Result<PathBuf> {
        self.subfolder(Root::Cache, sub)
    }

    pub fn store_subdir(&self, sub: &str) -> anyhow::Result<PathBuf> {
        self.subfolder(Root::Store, sub)
    }

    pub fn data_subdir(&self, sub: &str) -> anyhow::Result<PathBuf> {
        self.subfolder(Root::Data, sub)
    }

    fn subfolder(&self, root: Root, sub: &str) -> anyhow::Result<PathBuf> {
        let folder = match root {
            Root::Cache => self.cache_dir.join(sub),
            Root::Store => self.shared_dir().as_deref().unwrap_or(&self.cache_dir).join(sub),
            Root::Data => self.data_dir.join(sub),
        };
        ensure_outside_repo(&folder)?;
        std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
        Ok(folder)
    }
}

#[derive(Clone, Copy)]
enum Root {
    Cache,
    Store,
    Data,
}

fn named(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn named_or_default(var: &str, leaf: &str) -> anyhow::Result<PathBuf> {
    if let Some(folder) = named(var) {
        return Ok(folder);
    }
    let base = user_base().ok_or_else(|| {
        anyhow::anyhow!("cannot determine a user directory; set {CACHE_VAR} and {DATA_VAR}")
    })?;
    Ok(base.join("kelvaroq").join(leaf))
}

fn user_base() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    var("LOCALAPPDATA")
        .or_else(|| var("XDG_CACHE_HOME"))
        .or_else(|| var("HOME").map(|home| home.join(".cache")))
}
