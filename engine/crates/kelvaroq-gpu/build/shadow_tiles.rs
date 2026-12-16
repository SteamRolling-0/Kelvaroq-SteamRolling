//! Builds the whole-tile forms of the two local shadow traces and their WARP probes.
//! They are embedded, not installed: only the selected DXIL enters a pipeline's key, and
//! only with `KELVAROQ_WAVE64_EXACT=1`.

use crate::position_copy::compiler;
use std::path::{Path, PathBuf};

/// The flags of the replacement containers (`apps/kelvaroq-engine/build.rs`, `compile_to_dxil`).
const FLAGS: [&str; 9] = [
    "-nologo",
    "-T",
    "cs_6_6",
    "-E",
    "main",
    "-HV",
    "2021",
    "-O3",
    "-Qstrip_reflect",
];

/// Compiles `from` with `defines` into `to` through a `.part` file renamed over it, so that a
/// failed compile never leaves a partial container.
fn compile_to_dxil(from: &Path, to: &Path, defines: &[&str]) -> Result<(), String> {
    let part = to.with_extension("dxil.part");
    let run = compiler()
        .args(FLAGS)
        .args(defines.iter().flat_map(|d| ["-D", *d]))
        .arg(from)
        .arg("-Fo")
        .arg(&part)
        .output()
        .map_err(|e| {
            format!(
                "dxc did not start for {}: {e}; name the compiler in DXC",
                from.display()
            )
        })?;
    if !run.status.success() {
        return Err(format!(
            "{}:\n{}",
            from.display(),
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display()))
}

pub fn build() {
    let dir = Path::new("src/pipeline/shader_replace/wave64");
    let sources = Path::new("../../shaders/replace");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    println!("cargo:rerun-if-env-changed=DXC");
    println!("cargo:rerun-if-changed=build/shadow_tiles.rs");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed={}", sources.display());

    let available = compiler()
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !available {
        // KELVAROQ_WAVE64_EXACT then keeps the installed traces.
        println!("cargo:warning=no dxc: the whole-tile shadow kernels are left out");
    }
    let compile = |source: &Path, name: &str, defines: &[&str]| {
        let path = out.join(name);
        if available {
            compile_to_dxil(source, &path, defines).unwrap_or_else(|why| panic!("{why}"));
        } else {
            // Do not pick up a previous build's kernels if the compiler went away.
            std::fs::write(path, b"").expect("empty shader");
        }
    };
    let exact = "KELVAROQ_WAVE64_EXACT";
    let full = sources.join("07c93bfb77fecebb.compute.hlsl");
    compile(&full, "full.dxil", &[exact]);
    compile(
        &full,
        "full_legacy.dxil",
        &[exact, "KELVAROQ_CUT_SHADOW_ATLAS_ORDER"],
    );
    compile(
        &sources.join("4e816e1ef600ddcf.compute.hlsl"),
        "fullres.dxil",
        &[exact],
    );
    compile(&dir.join("probe.hlsl"), "tile_probe.dxil", &[]);
    compile(
        &dir.join("probe.hlsl"),
        "lighting_probe.dxil",
        &["LIGHTING"],
    );
}
