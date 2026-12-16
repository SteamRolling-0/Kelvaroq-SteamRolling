// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use crate::preload::visual::{t, tf};
use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    os::windows::io::AsRawHandle,
    process::{Command, ExitCode},
};
use windows::{
    Win32::System::Console::{AllocConsole, FreeConsole, SetConsoleTitleW},
    Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow,
    core::w,
};

pub(crate) fn journal() -> bool {
    std::env::var_os("KELVAROQ_LAUNCHER_UI").is_some_and(|v| v == "1")
        && std::env::var_os("KELVAROQ_LAUNCHER_JOURNAL").is_some_and(|v| v == "1")
}

pub(crate) fn journal_state(words: &str) {
    if journal() {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "kelvaroq-state {words}");
        let _ = out.flush();
    }
}

struct Journal;
impl Write for Journal {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut out = std::io::stdout().lock();
        out.write_all(buf)?;
        out.flush()?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().flush()
    }
}

fn copy_session(mut input: impl Read, mut console: impl Write, path: &Path, limit: usize) {
    let open = || {
        let _ = std::fs::remove_file(path);
        File::options().write(true).create_new(true).open(path).ok()
    };
    let previous = path.with_file_name("session-previous.log");
    let rotate = || {
        let _ = std::fs::remove_file(&previous);
        let _ = std::fs::rename(path, &previous);
        open()
    };
    let mut file = if path.exists() { rotate() } else { open() };
    let mut size = 0;
    let mut buf = [0; 16384];
    while let Ok(n) = input.read(&mut buf) {
        if n == 0 {
            break;
        }
        let _ = console.write_all(&buf[..n]).and_then(|()| console.flush());
        let mut data = &buf[..n];
        while file.is_some() && !data.is_empty() {
            if size == limit {
                drop(file.take());
                file = rotate();
                size = 0;
            }
            let count = data.len().min(limit - size);
            if let Some(f) = &mut file
                && f.write_all(&data[..count]).is_err()
            {
                file = None;
            }
            data = &data[count..];
            size += count;
        }
    }
}

const TITLE_ARGS: &[&str] = &["-skipToIIS"];

fn check_folder(folder: &Path) -> Result<()> {
    let shaders = folder.join("shader-replace");
    let any = std::fs::read_dir(&shaders).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("dxil"))
        })
    });
    if !any {
        bail!("{}", tf("engineShadersMissing", &[&shaders.display()]));
    }
    let agility = folder.join("D3D12");
    if !agility.join("D3D12Core.dll").is_file() {
        bail!("{}", tf("engineAgilityMissing", &[&agility.display()]));
    }
    Ok(())
}

fn dll_folders(
    folder: &Path,
    set: impl Fn(&str) -> bool,
) -> Vec<(&'static str, std::path::PathBuf)> {
    [("KELVAROQ_DLSS_PATH", "streamline"), ("KELVAROQ_FSR_PATH", "fsr")]
        .into_iter()
        .map(|(var, name)| (var, folder.join(name)))
        .filter(|(var, dir)| dir.is_dir() && !set(var))
        .collect()
}

fn engine_args(image: &Path, console: &str, budgets: &[(&str, u64)]) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec!["run".into(), image.into()];
    args.extend(["--console", console].map(Into::into));
    for (flag, mb) in budgets {
        args.push((*flag).into());
        args.push(mb.to_string().into());
    }
    args.extend(["--execute", "--"].map(Into::into));
    args.extend(TITLE_ARGS.iter().map(|a| std::ffi::OsString::from(*a)));
    args
}

const ENGINE_RESTART_CODE: i32 = 3011;

fn passes_through(code: Option<i32>) -> bool {
    code == Some(ENGINE_RESTART_CODE)
}

pub(crate) fn find_engine(folder: &Path) -> Option<std::path::PathBuf> {
    ["kelvaroq-engine.exe"]
        .iter()
        .map(|name| folder.join(name))
        .find(|path| path.is_file())
}

pub(crate) fn run(
    engine: &Path,
    image: &Path,
    console: &str,
) -> Result<ExitCode> {
    let image = dunce::canonicalize(image).context(t("cliOpenGameExe"))?;
    let desktop = std::env::var_os("KELVAROQ_LAUNCHER_UI").is_some_and(|v| v == "1");
    let folder = engine.parent().context(t("cliEngineFolder"))?;
    check_folder(folder)?;
    let configure = || -> Result<Command> {
        let mut game = Command::new(engine);
        let game_dir = if desktop {
            std::env::var_os("KELVAROQ_GAME_DIR")
        } else {
            None
        }
        .unwrap_or_else(|| image.parent().unwrap_or(&image).as_os_str().to_owned());
        game.current_dir(folder)
            .env("KELVAROQ_GAME_DIR", &game_dir)
            .envs(dll_folders(folder, |var| std::env::var_os(var).is_some()));
        Ok(game)
    };
    let manifest = folder.join("manifest").join(format!("pipelines-{console}.kvm"));
    let manifest = manifest.is_file().then(|| manifest.to_string_lossy().into_owned());
    let mut extra = vec!["--console", console];
    if let Some(path) = &manifest {
        extra.extend(["--manifest", path.as_str()]);
    }
    if std::env::var_os("KELVAROQ_DESKTOP_LOG").is_some()
        && let Err(error) = crate::preload_process::before_play(&configure, &extra)
    {
        eprintln!("{}", tf("cliPreloadStopped", &[&format!("{error:#}")]));
    }
    let mut game = configure()?;
    let budget = |var: &str| {
        std::env::var(var)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&mb| mb > 0)
    };
    let budgets: Vec<(&str, u64)> = [
        ("--stream-budget", "KELVAROQ_STREAM_BUDGET_MB"),
        ("--card-budget", "KELVAROQ_CARD_BUDGET_MB"),
    ]
    .into_iter()
    .filter_map(|(flag, var)| budget(var).map(|mb| (flag, mb)))
    .collect();
    game.args(engine_args(&image, console, &budgets));
    let mut copy = None;
    let mut redirect: Option<Box<dyn AsRawHandle>> = None;
    if std::env::var_os("KELVAROQ_DESKTOP_LOG").is_some() {
        let journal = journal();
        let log: Box<dyn Write + Send> = if journal {
            Box::new(Journal)
        } else {
            unsafe {
                let _ = FreeConsole();
                AllocConsole().context(t("cliOpenLog"))?;
                if desktop {
                    let caption = format!("Kelvaroq | {}", crate::preload::visual::t("journal"));
                    SetConsoleTitleW(&windows::core::HSTRING::from(caption))?;
                } else {
                    SetConsoleTitleW(w!("Kelvaroq | Journal du jeu"))?;
                }
            }
            Box::new(File::options().write(true).open("CONOUT$")?)
        };
        if desktop
            && [
                "KELVAROQ_LAUNCHER_DIAGNOSTICS",
                "KELVAROQ_LAUNCHER_SESSION_LOG",
            ]
            .iter()
            .all(|key| std::env::var_os(key).is_none_or(|v| v != "0"))
            && let Some(folder) = std::env::var_os("APPDATA")
            && let Ok((reader, writer)) = std::io::pipe()
        {
            let path = Path::new(&folder).join("Kelvaroq/session.log");
            redirect = Some(Box::new(writer));
            copy = Some(std::thread::spawn(move || {
                copy_session(reader, log, &path, 4 << 20)
            }));
        } else if journal {
            redirect = Some(Box::new(std::io::stdout()));
        } else {
            let console = File::options().write(true).open("CONOUT$")?;
            redirect = Some(Box::new(console));
        }
    }
    journal_state("starting");
    let mut child = crate::engine_process::spawn(
        &mut game,
        [
            &std::io::stdin(),
            redirect.as_deref().unwrap_or(&std::io::stdout()),
            redirect.as_deref().unwrap_or(&std::io::stderr()),
        ],
        0,
    )
        .with_context(|| tf("cliStartEngine", &[&engine.display()]))?;
    drop(redirect);
    drop(game);
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    let status = child.wait();
    if let Some(thread) = copy {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let status = status?;
    journal_state(&format!("stopped {}", status.code().unwrap_or(-1)));
    if passes_through(status.code()) {
        std::process::exit(ENGINE_RESTART_CODE);
    }
    if !status.success() {
        bail!("{}", tf("cliEngineStopped", &[&status]));
    }
    Ok(ExitCode::SUCCESS)
}
