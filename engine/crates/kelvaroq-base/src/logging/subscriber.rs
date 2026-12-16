// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::io;
use std::sync::Arc;

use tracing_subscriber::filter::{EnvFilter, LevelFilter, filter_fn};
use tracing_subscriber::fmt;
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;

use super::PRECOMPILE;
use super::precompile::Stream;
use super::session::SessionFile;

pub(super) enum Output {
    Stderr,
    Session,
    Precompile(File),
}

const CEILING: LevelFilter = if cfg!(feature = "diagnostics") { LevelFilter::TRACE } else { LevelFilter::INFO };

const DEFAULT_FILTER: &str = if cfg!(feature = "diagnostics") { "info,kelvaroq=debug" } else { "info" };

fn chosen_filter() -> Option<EnvFilter> {
    let directives = std::env::var("KELVAROQ_LOG").or_else(|_| std::env::var("RUST_LOG")).ok()?;
    EnvFilter::try_new(directives).ok()
}

pub(super) fn install(output: Output) {
    let chosen = chosen_filter();
    let session_level = if chosen.is_some() { LevelFilter::TRACE } else { LevelFilter::INFO };
    let filter = chosen.unwrap_or_else(|| EnvFilter::new(DEFAULT_FILTER));
    let (session, precompile) = match output {
        Output::Stderr => (false, None),
        Output::Session => (true, None),
        Output::Precompile(file) => (false, Some(Arc::new(file))),
    };
    let session = session.then(|| fmt::layer().with_ansi(false).with_writer(SessionFile).with_filter(session_level));
    let report = precompile.clone().map(|file| {
        let wanted = filter_fn(|meta| meta.target() == PRECOMPILE && *meta.level() <= LevelFilter::INFO);
        fmt::layer()
            .with_ansi(false)
            .with_writer(Stream::report(file))
            .with_filter(wanted.with_max_level_hint(LevelFilter::INFO))
    });
    let warnings = precompile.map(|file| {
        let wanted = filter_fn(|meta| meta.target() != PRECOMPILE && *meta.level() <= LevelFilter::WARN);
        fmt::layer()
            .with_ansi(false)
            .with_writer(Stream::warnings(file))
            .with_filter(wanted.with_max_level_hint(LevelFilter::WARN))
    });
    let _ = tracing_subscriber::registry()
        .with(CEILING)
        .with(filter)
        .with(fmt::layer().with_writer(io::stderr))
        .with(session)
        .with(report)
        .with(warnings)
        .try_init();
}
