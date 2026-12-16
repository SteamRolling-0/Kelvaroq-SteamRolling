//! Compile the in-place ray tracing copy for hosts whose runtime compiler lacks UAV loads.
//! The pass is internal to the device and never enters the translated pipeline cache.

use std::path::PathBuf;
use std::process::Command;

const SOURCE: &str = "src/raytracing/structures/position_copy.hlsl";

/// The host shader compiler: `DXC` when set, else the newest Windows Kits copy, else the cross
/// toolchain's private copy, else `dxc` from `PATH`. Also used by `shadow_tiles`.
pub(super) fn compiler() -> Command {
    if let Some(path) = std::env::var_os("DXC").filter(|p| !p.is_empty()) {
        return Command::new(path);
    }
    #[cfg(windows)]
    {
        let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
        if let Some(path) = std::fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|dir| dir.path().join("x64/dxc.exe"))
            .filter(|file| file.is_file())
            .max()
        {
            return Command::new(path);
        }
    }
    // The cross toolchain keeps DXC private to avoid rebuilding replacement shaders.
    #[cfg(target_os = "linux")]
    if let Some(home) = std::env::var_os("HOME") {
        let tools = PathBuf::from(home).join("tools/dxc-1.8.2502");
        let path = tools.join("bin/dxc");
        if path.is_file() {
            let mut command = Command::new(path);
            command.env("LD_LIBRARY_PATH", tools);
            return command;
        }
    }
    Command::new("dxc")
}

pub(super) fn compile() {
    println!("cargo:rerun-if-env-changed=DXC");
    println!("cargo:rerun-if-changed={SOURCE}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("position_copy.dxil");
    let result = compiler()
        .args(["-T", "cs_6_0", "-E", "main", "-O3", "-Qstrip_debug", "-Fo"])
        .arg(&out)
        .arg(SOURCE)
        .output();
    match result {
        Ok(run) => assert!(
            run.status.success(),
            "DXC failed for {SOURCE}: {}",
            String::from_utf8_lossy(&run.stderr)
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("cargo:warning=no DXC for {SOURCE}, compatibility mode will use scalar loads");
            std::fs::write(out, []).expect("clear stale position copy bytecode");
        }
        Err(e) => panic!("cannot start DXC for {SOURCE}: {e}"),
    }
}
