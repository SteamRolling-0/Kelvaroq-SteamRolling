//! Root layout contributes to the preparation receipt. Hash the entire host
//! and RDNA layout for that path. The shared path has no additional access
//! flags and no permutation. Unknown hooks force a new shared identity.

use std::path::Path;

const HOOKS: &[(&str, &str)] = &[
    ("mod amd_roots;", ""),
    (
        "let access = if super::amd::roots() {
            amd_roots::prepare(&mut params, &mut bound, compute.is_some(), mesh.is_some(), g)
        } else {
            D3D12_ROOT_SIGNATURE_FLAG_NONE
        };",
        "",
    ),
    (
        "root_signature(&host.device, &params, &samplers, compute.is_some(), access)",
        "root_signature(&host.device, &params, &samplers, compute.is_some())",
    ),
    ("access: D3D12_ROOT_SIGNATURE_FLAGS,", ""),
    ("let input = input | access;", ""),
];

pub fn host(root: &Path, path: &Path) -> [u8; 32] {
    let roots = root.join("src/pipeline/host/amd_roots.rs");
    println!("cargo:rerun-if-changed={}", roots.display());
    let mut source = std::fs::read_to_string(path).expect("host pipeline source");
    let mut full = blake3::Hasher::new();
    full.update(&super::digest_source(&source));
    full.update(&super::digest(&roots));
    let full = *full.finalize().as_bytes();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("build output"));
    std::fs::write(out.join("amd_host.rs"), format!("{full:?}\n"))
        .expect("AMD root layout identity");
    for &(hook, ordinary) in HOOKS {
        if source.matches(hook).count() != 1 {
            return full;
        }
        source = source.replacen(hook, ordinary, 1);
    }
    super::digest_source(&source)
}
