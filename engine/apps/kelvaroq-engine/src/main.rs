// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod agility;
mod aslr;
mod crash_test;
mod engine_process;
mod hooks;
mod tools;
mod host_dlls;
mod mfg_unlocker;
mod mods;
mod precompile;
mod preflight;
mod prepare;
mod run;
mod shared_store;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use kelvaroq_hle::diag::exit_origin;
use kelvaroq_hle::platform::processors::power::{self, Phase};

#[derive(Parser)]
#[command(
    name = "kelvaroq-engine",
    version,
    about = "Kelvaroq's engine: an Xbox Series title running natively on Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Describe one PE image: its headers, sections, imports, TLS and build id.
    Inspect {
        file: PathBuf,
        /// Show each imported function.
        #[arg(long)]
        imports: bool,
        /// Show each exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Gather the imports of all PE images under the paths given and tell
    /// which of them Kelvaroq's runtime answers. Without paths: the game
    /// folder (`KELVAROQ_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Count imports left to Windows as not covered.
        #[arg(long)]
        strict: bool,
        /// Show each `dll!function` still missing, the most used first.
        #[arg(long)]
        missing: bool,
    },
    /// Show the `dll!export` pairs an import library holds.
    LibExports {
        lib: PathBuf,
        /// Show each export, not only the count per DLL.
        #[arg(long)]
        list: bool,
    },
    /// Look for shader containers in files or folders (inside the title's
    /// archives too, when stored uncompressed) and describe how they are laid out.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// One line for each container found.
        #[arg(long)]
        verbose: bool,
        /// Show the decoded native instructions as well (turns on --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Pass each shader found (containers, SGD5 files) to the translator
    /// and tell what it does not handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Run dxil.dll's validator over each module made (the DLL that
        /// `KELVAROQ_DXIL` names, or else the latest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also make a D3D12 pipeline on this PC from each translated shader.
        #[arg(long)]
        pipelines: bool,
        /// One line for each program, with what came of it.
        #[arg(long)]
        list: bool,
        /// Each program translated again with the exact lot off (`KELVAROQ_EXACT`), and both
        /// translations run on the CPU and compared, bit for bit, over `KELVAROQ_EXACT_SEEDS`
        /// seeds (16 by default). With `KELVAROQ_EXACT_OF=flow`, again without the passes over
        /// the branches (`KELVAROQ_SHADER_FLOW`) instead; with `KELVAROQ_EXACT_OF=mesh`, again
        /// with every mesh output stored at its export (`KELVAROQ_MESH_EARLY_OUTPUTS`); with
        /// `KELVAROQ_EXACT_OF=wide_tiles`, translated whole without the widened tile word
        /// (`KELVAROQ_WIDE_TILES`), and a change proven on the program's patched ranges.
        #[arg(long)]
        exact: bool,
        /// How many threads work (by default, one per logical core).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Load a title's executable and bind its imports; run it with --execute.
    Run {
        #[command(flatten)]
        launch: Launch,
        /// Start the title for real; without it, the command ends once imports are bound.
        #[arg(long)]
        execute: bool,
        /// What follows `--` goes to the title as its arguments.
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Start a title; the desktop launcher calls it as `play -- <image>`.
    Play {
        #[command(flatten)]
        launch: Launch,
        /// Taken and ignored, for launch scripts written for the run command too.
        #[arg(long, hide = true)]
        execute: bool,
        #[arg(long)]
        experimental_render: bool,
        /// The title's own arguments.
        title_args: Vec<String>,
    },
    /// The launcher's prepare pass, before a first game: the title runs hidden
    /// through its first-launch screens and its load, with scripted keys and a
    /// throwaway profile, so that it creates its pipelines and the cache keeps
    /// their records and shader containers for the precompile. Exit codes: as
    /// a run's, and 7 when the cap came before the world batch, 8 when the
    /// records could not be saved.
    Prepare {
        #[command(flatten)]
        launch: Launch,
        /// The route: the keys that take the title to its world, and what each
        /// waits for (a step a line: `<key> [<hold s> [<after s>]]`, `wait <s>`,
        /// `until <signal> [max <s>]`).
        #[arg(long, value_name = "FILE")]
        route: Option<PathBuf>,
        /// A pipeline key manifest of the console: the pass ends once 99.9 % of
        /// its records are created.
        #[arg(long, value_name = "FILE")]
        manifest: Option<PathBuf>,
        /// `record-only`: the pipelines recorded, none made but compute ones at
        /// their first dispatch; `normal`: made as a normal start makes them.
        #[arg(long, value_enum, default_value_t = prepare::Mode::RecordOnly)]
        mode: prepare::Mode,
        /// `world`: the pass ends once the world batch's creations go quiet;
        /// `menu`: once the title's first batch is created (no new pipeline for
        /// 10 s, 1,000 or more), with no key pressed (no route).
        #[arg(long, value_enum, default_value_t = prepare::Stop::World)]
        stop: prepare::Stop,
        /// The pass ends when its standard input does (the launcher closes it,
        /// or ends): the run of the title saves what it has and ends.
        #[arg(long)]
        follow_stdin: bool,
        /// What follows `--` goes to the title as its arguments.
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Print and check the folders set by the environment (`KELVAROQ_GAME_DIR`,
    /// `KELVAROQ_CACHE_DIR`, `KELVAROQ_DATA_DIR`).
    Config,
    /// Build ahead of play the pipelines the cache has recorded for one
    /// console, and those of the pipeline key manifest shipped for it.
    Precompile {
        /// The cache folder (by default, the one a run would use).
        #[arg(long)]
        cache: Option<PathBuf>,
        /// Print how many pipelines have no compiled blob in the cache yet.
        #[arg(long)]
        check: bool,
        /// Which console's pipelines to build (each console keeps its own folder).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// The console's pipeline key manifest (`pipelines-<console>.kvm`; by
        /// default `KELVAROQ_PIPELINE_MANIFEST`, else the packaged one). With
        /// --check, a second line: `precompile-manifest <records> <buildable> <waiting>`.
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// The most threads that make pipelines (by default
        /// `KELVAROQ_PRECOMPILE_THREADS`, else every worker the PC allows):
        /// the driver compiles on the calling thread, so this caps its load.
        #[arg(long)]
        threads: Option<usize>,
        /// Run in the background (below-normal priority and Windows'
        /// background mode: low I/O and memory priority), so the PC stays
        /// usable while it works (also `KELVAROQ_PRECOMPILE_BACKGROUND=1`).
        #[arg(long)]
        background: bool,
    },
    /// Make the pipeline key manifest of one console from pipeline caches:
    /// the union of their records, each kept once, with the title's build
    /// (a development tool; it reads the caches only).
    PipelinesManifest {
        /// Which console's pipelines.
        #[arg(long, value_enum)]
        console: Console,
        /// The manifest to write (`pipelines-<console>.kvm`), outside the repository.
        #[arg(long)]
        out: PathBuf,
        /// The title's executable: the build is its package's version
        /// (`MicrosoftGame.config` beside it) and its CodeView GUID and age.
        #[arg(long)]
        title: Option<PathBuf>,
        /// The manifest this one follows (the version shipped before): what
        /// is new against it and what it lost are said, nothing more.
        #[arg(long)]
        against: Option<PathBuf>,
        /// The players' sent deltas (the service's export): manifests (`.kvm`)
        /// or folders of them, taken as sources too. Their records, held by
        /// none of the cache folders, are the `shared` count of
        /// `pipelines-<console>.json`, written beside `--out`.
        #[arg(long)]
        shared: Vec<PathBuf>,
        /// Pipelines folders, folders holding caches (`<dir>/pipelines/<console>`,
        /// `<dir>/*/pipelines/<console>`, `<dir>/*/<console>/pipelines/<console>`),
        /// or manifests (`.kvm`: an earlier one, the PCs' deltas), in the order
        /// their records are taken. The other console's folders found there
        /// give their drawn, quad mask and slow keys too.
        #[arg(required = true)]
        sources: Vec<PathBuf>,
    },
    /// The collection's delta of this PC, for the launcher (with the
    /// player's consent): the pipelines this cache's runs met that the
    /// shipped manifest and the deltas sent before do not say, as a manifest
    /// (shader hashes and D3D12 values only, audited). Prints
    /// `pipelines-delta <records> <marks>`; writes `--out` only when there is
    /// something (and `pipelines-delta 0 0 <why>` when there is nothing).
    PipelinesDelta {
        /// Which console's pipelines.
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// The cache folder (by default, the one a run would use).
        #[arg(long)]
        cache: Option<PathBuf>,
        /// The shipped manifest (by default `KELVAROQ_PIPELINE_MANIFEST`, else the packaged one).
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// A folder of the deltas sent before (`*.kvm`): what they say is not sent again.
        #[arg(long)]
        sent: Option<PathBuf>,
        /// The card's family: nvidia, amd or intel (by default, the host adapter's).
        #[arg(long)]
        family: Option<String>,
        /// The delta to write, outside the repository.
        #[arg(long)]
        out: PathBuf,
    },
    /// For the measurement harness: the library line of a run, from its
    /// words as given (each switch counts in the pipeline cache's identity).
    LibraryLine {
        /// The run's switches as the harness exports them, one `NAME=value` word each.
        line: Vec<String>,
    },
}

#[derive(clap::Args)]
struct Launch {
    exe: PathBuf,
    /// What happens when the title calls an import Kelvaroq does not implement.
    #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
    unimplemented: Unimplemented,
    /// Leave nothing to Windows: every import must have Kelvaroq's own implementation.
    #[arg(long)]
    strict: bool,
    /// Which console the title believes it runs on (device type, memory). By
    /// default, the one picked in the menu for the next launch, or Series X.
    #[arg(long, value_enum)]
    console: Option<Console>,
    /// Replaces, in MB, the memory budget the title sets itself for streamed
    /// data (texture levels, geometry) on the console it sees, for a card
    /// with less memory than that console. It can only lower the budget;
    /// the title then drops levels to stay within it.
    #[arg(long, value_name = "MB")]
    stream_budget: Option<u64>,
    /// The share of the card's memory Kelvaroq allows itself, in MB, used
    /// instead of what the system reports when it is lower: for a card
    /// shared with other programs, or to behave like a smaller card.
    #[arg(long, value_name = "MB")]
    card_budget: Option<u64>,
}

impl Launch {
    fn start(self, execute: bool, title_args: &[String]) -> Result<()> {
        run::run(&self.exe, self.unimplemented, self.strict, execute, self.console,
                 self.stream_budget, self.card_budget, title_args)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

impl Console {
    fn pipeline_subdir(self) -> &'static str {
        match self {
            Self::SeriesX => "pipelines/series-x",
            Self::SeriesS => "pipelines/series-s",
        }
    }
}

impl From<Console> for kelvaroq_hle::modules::graphics::d3d12x::manifest::Console {
    fn from(console: Console) -> Self {
        match console { Console::SeriesX => Self::SeriesX, Console::SeriesS => Self::SeriesS }
    }
}

impl From<Console> for kelvaroq_hle::device::console::Console {
    fn from(console: Console) -> Self {
        match console { Console::SeriesX => Self::SeriesX, Console::SeriesS => Self::SeriesS }
    }
}

impl Command {
    fn runs_title(&self) -> bool {
        matches!(self, Command::Play { .. } | Command::Run { execute: true, .. })
            || (matches!(self, Command::Prepare { .. }) && prepare::is_child())
    }
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some_and(|s| s == "--watch-shutdown") {
        return match kelvaroq_hle::modules::system::lifecycle::shutdown::watch_parent() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Error: {e:?}");
                ExitCode::from(1)
            }
        };
    }
    if std::env::args_os().nth(1).is_some_and(|s| s == "--signal-quit") {
        let pid = std::env::args_os().nth(2).and_then(|s| s.to_str()?.trim().parse::<u32>().ok());
        let Some(pid) = pid else {
            eprintln!("Error: --signal-quit takes the engine's process number");
            return ExitCode::from(1);
        };
        return match kelvaroq_hle::modules::system::lifecycle::shutdown::signal(pid) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(2),
            Err(e) => {
                eprintln!("Error: {e}");
                ExitCode::from(1)
            }
        };
    }
    if std::env::args_os().nth(1).is_some_and(|s| s == "--signal-skip-shaders") {
        let pid = std::env::args_os().nth(2).and_then(|s| s.to_str()?.trim().parse::<u32>().ok());
        let Some(pid) = pid else {
            eprintln!("Error: --signal-skip-shaders takes the engine's process number");
            return ExitCode::from(1);
        };
        return match kelvaroq_hle::skip_shaders::signal(pid) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(2),
            Err(e) => {
                eprintln!("Error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() { ExitCode::from(1) } else { ExitCode::SUCCESS };
        }
    };
    let session = cli.command.runs_title();
    let preparing = matches!(cli.command, Command::Prepare { .. });
    if session {
        start_session(preparing);
    } else if preparing {
        prepare::start_log();
    } else if matches!(cli.command, Command::Precompile { check: false, .. }) {
        precompile::start_log();
    } else {
        kelvaroq_core::logging::init();
    }
    if !session && matches!(cli.command, Command::Prepare { .. } | Command::Precompile { .. }) {
        aslr::report();
    }
    kelvaroq_tracy::thread_name("kelvaroq-main");
    kelvaroq_tracy::wait_for_profiler();
    match command(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:?}");
            if session {
                let cause = kelvaroq_loader::report::Cause::StartUp;
                exit_origin::record(exit_origin::Event::CommandError(cause.exit_code()));
                tracing::error!("start-up: {e:#}");
                kelvaroq_loader::report::stop(
                    cause,
                    0,
                    &format!("The engine could not start: {e:#}"),
                    &format!("start-up error: {e:?}"),
                );
            }
            ExitCode::from(1)
        }
    }
}

fn start_session(prepare: bool) {
    let log = if prepare { kelvaroq_core::logging::init_prepare(false) } else { kelvaroq_core::logging::init_session() };
    kelvaroq_hle::modules::system::xmem::hold_low_memory_before_device();
    aslr::report();
    if !prepare {
        exit_origin::start();
    }
    kelvaroq_hle::diag::start_memory::start();
    kelvaroq_hle::memory::census::begin();
    kelvaroq_hle::settings::watch_driver_cache(if prepare { prepare::player_capabilities() } else { None }, false);
    let engine = format!("kelvaroq {} {}", env!("CARGO_PKG_VERSION"), env!("KELVAROQ_COMMIT"));
    match &log {
        Ok(path) => tracing::info!("session: {engine}, log {}", path.display()),
        Err(e) => tracing::warn!("session: {engine}; no session log ({e}): the run logs to stderr alone and writes no crash report"),
    }
    kelvaroq_loader::report::set_engine(engine);
    kelvaroq_loader::report::install();
}

fn command(command: Command) -> Result<()> {
    match command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => tools::inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => tools::census::run(paths, strict, missing),
        Command::LibExports { lib, list } => tools::inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => tools::shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            exact,
            jobs,
        } => {
            if let Some(n) = std::env::var("KELVAROQ_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                kelvaroq_hle::translate_as_host(n);
            }
            tools::translate::run(paths, validate, pipelines, list, exact, jobs)
        }
        Command::Run { launch, execute, title_args } => launch.start(execute, &title_args),
        Command::Play { launch, experimental_render, title_args, .. } => {
            if experimental_render {
                tracing::info!("launcher: --experimental-render has no separate renderer preset in this engine");
            }
            launch.start(true, &title_args)
        }
        Command::Prepare { launch, route, manifest, mode, stop, follow_stdin, title_args } => {
            let background_requested = precompile::lower(None, false);
            let args = prepare::Args { route, manifest, mode, stop, follow_stdin };
            if prepare::is_child() {
                power::record(Phase::Prepare {
                    background_requested,
                });
                prepare::child(args, || launch.start(true, &title_args))
            } else {
                prepare::run(&args)
            }
        }
        Command::Config => show_config(),
        Command::Precompile { cache, check, console, manifest, threads, background } => {
            let background_requested = precompile::lower(threads, background);
            if !check {
                let quiet = precompile::quiet::start(background_requested);
                power::record(Phase::Precompile {
                    background_requested: background_requested || quiet,
                });
            }
            precompile::run(cache, check, console, manifest)
        }
        Command::PipelinesManifest { console, out, title, against, shared, sources } => {
            tools::manifest::run(console.into(), &out, title.as_deref(), against.as_deref(), &shared, &sources)
        }
        Command::PipelinesDelta { console, cache, manifest, sent, family, out } => tools::manifest::delta(
            console,
            cache,
            manifest.as_deref(),
            sent.as_deref(),
            family.as_deref(),
            &out,
        ),
        Command::LibraryLine { line } => {
            println!("{}", line.join(" "));
            Ok(())
        }
    }
}

fn show_config() -> Result<()> {
    let cfg = kelvaroq_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = kelvaroq_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = kelvaroq_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and KELVAROQ_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}
