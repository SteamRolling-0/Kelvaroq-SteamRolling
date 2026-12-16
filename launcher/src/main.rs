// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
#[cfg(windows)]
mod adapters;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine_process;
#[cfg(windows)]
mod gpu;
mod image;
mod mcp;
#[cfg(windows)]
mod monitor;
#[cfg(windows)]
mod native;
mod package;
#[cfg(windows)]
mod preload;
#[cfg(windows)]
mod preload_process;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Describe an x64 PE and its startup requirements.
    Inspect {
        image: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Execute TLS and startup instructions in the isolated reference CPU.
    Boot(BootOptions),
    /// Run the game with the native backend, or open the reference debugger.
    Play {
        #[command(flatten)]
        options: BootOptions,
        /// Use the instrumented reference CPU even when the native backend is installed.
        #[arg(long)]
        reference: bool,
    },
    /// Verify offscreen D3D12 rendering and readback on hardware adapters.
    Gpu {
        /// DXGI adapter index. By default all hardware adapters are tested.
        #[arg(long)]
        adapter: Option<u32>,
    },
    /// The library's games, for scripts and agents (`kelvaroq-cli list --help`; help in English and French).
    #[command(disable_help_flag = true)]
    List {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Prepare a game's shaders: essential or complete (`kelvaroq-cli prepare --help`).
    #[command(disable_help_flag = true)]
    Prepare {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Start a game from the library and wait for its end (`kelvaroq-cli launch --help`).
    #[command(disable_help_flag = true)]
    Launch {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The complete preparation of a game's shaders, as the launcher's (`kelvaroq-cli warmup --help`).
    #[command(disable_help_flag = true)]
    Warmup {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The built-in benchmark, or a sweep of one setting's values (`kelvaroq-cli bench --help`).
    #[command(disable_help_flag = true)]
    Bench {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The settings and their values, the launcher's and the in-game menu's (`kelvaroq-cli settings --help`).
    #[command(disable_help_flag = true)]
    Settings {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// This PC as the engine needs it: cards, processor, memory, Windows, displays, power (`kelvaroq-cli config --help`).
    #[command(disable_help_flag = true)]
    Config {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// What runs now and the shaders' state; `--wait-prep` waits for a preparation (`kelvaroq-cli status --help`).
    #[command(disable_help_flag = true)]
    Status {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The keys of every JSON line, the exit codes and the reasons (`kelvaroq-cli schema --json`).
    #[command(disable_help_flag = true)]
    Schema {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The agents' profiles of settings: list, show, save, delete (`kelvaroq-cli profile --help`).
    #[command(disable_help_flag = true)]
    Profile {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The benchmarks' results: list, show, compare, frames (`kelvaroq-cli results --help`).
    #[command(disable_help_flag = true)]
    Results {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The measured sessions: list, show (`kelvaroq-cli sessions --help`).
    #[command(disable_help_flag = true)]
    Sessions {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// A run's captures: list, get, pair (`kelvaroq-cli shots --help`).
    #[command(disable_help_flag = true)]
    Shots {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Stops the AI agent's job under way (`kelvaroq-cli stop --help`).
    #[command(disable_help_flag = true)]
    Stop {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Removed in test.46: results stay on this PC.
    #[command(disable_help_flag = true)]
    Send {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The local MCP server for AI agents, on the standard input and output only (docs/mcp.md).
    Mcp {
        /// Print the configuration to copy into a client instead: claude-desktop, claude-code or generic.
        #[arg(long, value_name = "CLIENT")]
        print_config: Option<String>,
    },
}

const LAUNCHER_COMMANDS: &[&str] = &[
    "list", "prepare", "warmup", "launch", "bench", "settings", "config", "status", "schema", "profile", "results", "sessions",
    "shots", "stop", "send", "changelog",
];

fn command_line(changelog: bool) -> clap::Command {
    let cli = Args::command();
    if !changelog {
        return cli;
    }
    cli.subcommand(
        clap::Command::new("changelog")
            .about("Read cached release notes for the installed or specified version.")
            .disable_help_flag(true)
            .arg(clap::Arg::new("args").num_args(0..).trailing_var_arg(true).allow_hyphen_values(true)),
    )
}

fn launcher(command: &str, args: &[String]) -> Result<ExitCode> {
    debug_assert!(LAUNCHER_COMMANDS.contains(&command));
    let launcher = std::env::current_exe()?.with_file_name("Kelvaroq.exe");
    if !launcher.is_file() {
        bail!("{} not found beside this program", launcher.display());
    }
    let reads_input = args.iter().any(|a| a == "-");
    let status = Command::new(&launcher)
        .arg("--cli")
        .arg(command)
        .args(args)
        .stdin(if reads_input { Stdio::inherit() } else { Stdio::null() })
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| format!("starting {}", launcher.display()))?;
    Ok(ExitCode::from(status.code().map_or(1, |c| u8::try_from(c).unwrap_or(1))))
}

#[derive(clap::Args)]
struct BootOptions {
    image: PathBuf,
    /// Override the interpreter included in the portable package.
    #[arg(long)]
    python: Option<PathBuf>,
    /// Virtual console profile exposed to the guest.
    #[arg(long, value_parser = ["series-x", "series-s"], default_value = "series-x")]
    console: String,
    /// Replay a raw x64 GetLogicalProcessorInformation capture.
    #[arg(long, conflicts_with = "host_topology")]
    processor_info: Option<PathBuf>,
    /// Use the Windows host topology for a diagnostic comparison.
    #[arg(long)]
    host_topology: bool,
}

impl BootOptions {
    fn run(self, windowed: bool) -> Result<ExitCode> {
        let image = package::image_path(&self.image)?;
        let plan = image::inspect(&image)?;
        let program = std::env::current_exe()?;
        let bundled_python = program.with_file_name("runtime").join("python.exe");
        let python = self.python.unwrap_or_else(|| {
            if bundled_python.is_file() {
                bundled_python
            } else {
                PathBuf::from("python")
            }
        });
        let mut command = Command::new(&python);
        command
            .env(
                "KELVAROQ_SIMD_LIB",
                program.with_file_name(format!(
                    "{}kelvaroq_simd{}",
                    std::env::consts::DLL_PREFIX,
                    std::env::consts::DLL_SUFFIX
                )),
            )
            .args(["-I", "-X", "utf8", "-m", "kelvaroq_reference"])
            .arg(&image)
            .arg(self.console)
            .stdin(Stdio::piped());
        if self.image.is_dir() {
            command.arg("--package-root").arg(&self.image);
        }
        if let Some(path) = self.processor_info {
            command.arg("--processor-info").arg(path);
        }
        if self.host_topology {
            command.arg("--host-topology");
        }
        if windowed {
            #[cfg(windows)]
            {
                command.env("KELVAROQ_LIVE_LOG", "1");
                return desktop::run(command, &plan);
            }
            #[cfg(not(windows))]
            bail!("the display and log windows require Windows");
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("starting {}", python.display()))?;
        let write = (|| -> Result<()> {
            let mut input = child.stdin.take().context("reference CPU stdin")?;
            serde_json::to_writer(&mut input, &plan)?;
            input.flush()?;
            Ok(())
        })();
        let status = child.wait()?;
        write?;
        match status.code() {
            Some(0) => Ok(ExitCode::SUCCESS),
            Some(2) => Ok(ExitCode::from(2)),
            _ => bail!("reference CPU exited with {status}"),
        }
    }
}

fn run(mut matches: clap::ArgMatches) -> Result<ExitCode> {
    if let Some(("changelog", notes)) = matches.subcommand() {
        let args: Vec<_> = notes.get_many::<String>("args").into_iter().flatten().cloned().collect();
        return launcher("changelog", &args);
    }
    match Args::from_arg_matches_mut(&mut matches)?.command {
        Action::Inspect { image, json } => {
            let plan = image::inspect(&image)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                println!(
                    "PE32+ x64 | entry RVA {:#x} | {} sections | {} imports | {} TLS callbacks\nSHA-256 {}",
                    plan.entry,
                    plan.sections.len(),
                    plan.imports.len(),
                    plan.callbacks.len(),
                    plan.sha256
                );
            }
        }
        Action::Boot(options) => return options.run(false),
        Action::Play { options, reference } => {
            #[cfg(windows)]
            if !reference
                && options.python.is_none()
                && options.processor_info.is_none()
                && !options.host_topology
            {
                let folder = std::env::current_exe()?.with_file_name("native");
                if let Some(engine) = native::find_engine(&folder) {
                    let image = package::image_path(&options.image)?;
                    return native::run(&engine, &image, &options.console);
                }
            }
            #[cfg(not(windows))]
            let _ = reference;
            return options.run(true);
        }
        Action::List { args } => return launcher("list", &args),
        Action::Prepare { args } => return launcher("prepare", &args),
        Action::Launch { args } => return launcher("launch", &args),
        Action::Warmup { args } => return launcher("warmup", &args),
        Action::Bench { args } => return launcher("bench", &args),
        Action::Settings { args } => return launcher("settings", &args),
        Action::Config { args } => return launcher("config", &args),
        Action::Status { args } => return launcher("status", &args),
        Action::Schema { args } => return launcher("schema", &args),
        Action::Profile { args } => return launcher("profile", &args),
        Action::Results { args } => return launcher("results", &args),
        Action::Sessions { args } => return launcher("sessions", &args),
        Action::Shots { args } => return launcher("shots", &args),
        Action::Stop { args } => return launcher("stop", &args),
        Action::Send { args } => return launcher("send", &args),
        Action::Mcp { print_config } => {
            if std::env::var("KELVAROQ_MCP").as_deref() == Ok("0") {
                eprintln!("kelvaroq: MCP disabled (KELVAROQ_MCP=0)");
                return Ok(ExitCode::from(6));
            }
            if let Some(kind) = print_config {
                match mcp::print_config(&kind) {
                    Ok(text) => println!("{text}"),
                    Err(e) => {
                        eprintln!("kelvaroq: {e}");
                        return Ok(ExitCode::from(2));
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            mcp::serve()?;
        }
        Action::Gpu { adapter } => {
            #[cfg(windows)]
            gpu::probe(adapter)?;
            #[cfg(not(windows))]
            {
                let _ = adapter;
                bail!("D3D12 requires Windows");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if let Some(result) = monitor::command() {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        };
    }
    let changelog = std::env::var("KELVAROQ_CLI_CHANGELOG").as_deref() != Ok("0");
    match run(command_line(changelog).get_matches()) {
        Ok(status) => status,
        Err(e) => {
            eprintln!("kelvaroq: {e:#}");
            ExitCode::FAILURE
        }
    }
}
