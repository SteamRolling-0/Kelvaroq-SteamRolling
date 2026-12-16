// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod host;
pub mod modules;
pub mod population;
mod registry;
pub mod rainrange;
pub mod runtime;
pub mod settings;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use kelvaroq_gpu::raytracing::{absent, bvh, reflections};
pub use kelvaroq_gpu::{device, diag, memory, platform, textures};
pub use kelvaroq_gpu::presentation::upscale::dlss;
pub use kelvaroq_gpu::presentation::framegen::dlssfg;
pub use kelvaroq_gpu::presentation::framewarp;
pub use kelvaroq_gpu::pipeline::skip as skip_shaders;
pub use kelvaroq_gpu::presentation::framegen::unlocker as mfg_unlocker;
pub use kelvaroq_gpu::presentation::upscale::ffx;
pub use kelvaroq_gpu::presentation::upscale::fsr;
pub use kelvaroq_gpu::presentation::upscale::sharpen;
pub use kelvaroq_gpu::presentation::upscale::xess;
pub use kelvaroq_gpu::submission::descriptor::translate_as_host;
pub use kelvaroq_gpu::presentation::antilag;
pub use kelvaroq_gpu::submission::record_lean;
pub use kelvaroq_gpu::presentation::reflex;
pub use kelvaroq_gpu::presentation::lead as frame_lead;
pub use kelvaroq_gpu::presentation::display;
pub use modules::system::xmem::alias_pool_pages;
pub use kelvaroq_gpu::title_wc_heap;
pub use kelvaroq_gpu::submission::descriptor::view_slot_freed;
pub use kelvaroq_gpu::submission::descriptor::view_slot_freeing;
pub use kelvaroq_gpu::submission::slotfree;
pub use kelvaroq_gpu::submission::table_binds;
pub use kelvaroq_gpu::submission::tablefill;

use kelvaroq_loader::{ImportResolver, Provenance, Resolution};
use kelvaroq_image::ImportRef as ImportSymbol;

#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        if let Some(address) = registry::find_export(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
