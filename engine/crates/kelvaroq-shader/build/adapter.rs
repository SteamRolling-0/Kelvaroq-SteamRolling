//! Separate the optional RDNA dialect and the optional Intel forms from the shared translator
//! identity. Match complete, inert-on-other-adapters hooks exactly once. An unfamiliar spelling
//! falls back to the full digest, including every adapter module.
//!
//! Three identities come out of one tree: the common one ([`common`]: neither the dialect nor the
//! Intel forms), the AMD one ([`without_intel`]: the dialect kept) and the Intel one
//! ([`without_amd`]: the Intel forms kept). A change to one adapter's code changes its identity
//! alone.

use std::collections::BTreeMap;

const HOOKS: &[(&str, &str)] = &[
    ("emit/bitcode.rs", "mod amd;"),
    ("emit/mod.rs", "mod amd;"),
    (
        "emit/mod.rs",
        "pub use amd::{AmdProfile, amd_profile, amd_sources, set_amd_profile};",
    ),
    (
        "emit/mod.rs",
        "(KillExits::Auto, Vendor::Amd) if amd_profile().leave() => KillForm::Leave,",
    ),
    (
        "emit/shader.rs",
        "let index = if super::amd_profile().scalar() {
            super::amd::heap_index(self, block, index, sampler, nonuniform)
        } else {
            index
        };",
    ),
    (
        "emit/shader.rs",
        "let coherent = super::amd_profile().coherent() && super::amd::cohere(&mut self);",
    ),
    (
        "emit/shader.rs",
        "let ops = if coherent { super::amd::root_flags(&mut self, ops) } else { ops };",
    ),
];

/// The Intel forms' calls (`emit/intel.rs`, a child module of `emit/lower.rs`): inert unless the
/// GPU layer turns a form on.
const INTEL_HOOKS: &[(&str, &str)] = &[
    (
        "emit/mod.rs",
        "pub use lower::intel::{
    IntelProfile, VIEW_INT32, VIEW_SIGNED, intel_profile, intel_sources, set_intel_profile,
};",
    ),
    (
        "emit/lower.rs",
        "#[path = \"intel.rs\"]
pub(super) mod intel;",
    ),
    (
        "emit/lower.rs",
        "if let Some(r) = intel::atomic(self, (site, src), guard, op, (h, off), (&vals, old))? {
                if returns {
                    self.write(inst, Reg::V(reg), r, None);
                }
                return Ok(());
            }",
    ),
];

/// Takes `hooks` out of `files`, then the adapter's own `modules`; `false` when one is not found
/// exactly once (the caller then keeps the full digest).
fn strip(files: &mut BTreeMap<String, String>, hooks: &[(&str, &str)], modules: &[&str]) -> bool {
    for &(path, hook) in hooks {
        let Some(source) = files.get_mut(path) else {
            return false;
        };
        if source.matches(hook).count() != 1 {
            return false;
        }
        *source = source.replacen(hook, "", 1);
    }
    modules.iter().all(|m| files.remove(*m).is_some())
}

/// The shared identity's tree: without the RDNA dialect and without the Intel forms.
pub fn common(files: &mut BTreeMap<String, String>) -> bool {
    without_amd(files) && without_intel(files)
}

/// The tree without the RDNA dialect: the Intel identity's.
pub fn without_amd(files: &mut BTreeMap<String, String>) -> bool {
    strip(files, HOOKS, &["emit/amd.rs", "emit/bitcode/amd.rs"])
}

/// The tree without the Intel forms: the AMD identity's.
pub fn without_intel(files: &mut BTreeMap<String, String>) -> bool {
    strip(files, INTEL_HOOKS, &["emit/intel.rs"])
}
