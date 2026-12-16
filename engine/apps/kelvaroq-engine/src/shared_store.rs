// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use kelvaroq_core::logging::PRECOMPILE;

pub(crate) fn migrate(cache: &Path, pipelines: &Path, shared: &Path, precompile: bool) {
    let console = pipelines.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match kelvaroq_core::store::migrate(cache, pipelines, shared) {
        Ok(None) => {}
        Ok(Some(moved)) => {
            let line = format!("cache: {console}'s cache moved into the store the consoles share, {}: {moved}", shared.display());
            if precompile {
                tracing::info!(target: PRECOMPILE, "{line}");
            } else {
                tracing::info!("{line}");
            }
        }
        Err(e) => {
            let line = format!(
                "cache: {console}'s cache not wholly moved into the store the consoles share, {} ({e}): the next start goes on with it",
                shared.display()
            );
            if precompile {
                tracing::warn!(target: PRECOMPILE, "{line}");
            } else {
                tracing::warn!("{line}");
            }
        }
    }
}
