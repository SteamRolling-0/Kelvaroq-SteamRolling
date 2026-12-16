// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

#[derive(Clone, Debug, Default)]
pub(crate) struct Caps {
    pub(crate) card: String,
    pub(crate) vendor: u32,
    pub(crate) device: u32,
    pub(crate) driver: String,
    pub(crate) memory_mb: u64,
    pub(crate) budget_mb: Option<u64>,
    pub(crate) emulated_mb: u64,
    pub(crate) share_under_mb: u64,
    pub(crate) share_asked: Option<bool>,
    pub(crate) share_setting: Option<bool>,
    pub(crate) shader_model: u32,
    pub(crate) wave: Option<(u32, u32)>,
    pub(crate) native_16: bool,
    pub(crate) min_precision: u32,
    pub(crate) typed_loads_additional: bool,
    pub(crate) typed: Vec<(&'static str, bool, bool)>,
    pub(crate) stand_ins: Vec<(&'static str, bool, &'static str)>,
    pub(crate) views: u32,
    pub(crate) title_end: u32,
    pub(crate) relaxed_casting: bool,
    pub(crate) device10: bool,
    pub(crate) ray_tracing_tier: u32,
    pub(crate) mesh_shader_tier: u32,
    pub(crate) depth_bounds: bool,
    pub(crate) gpu_upload: bool,
    pub(crate) tiled_tier: u32,
    pub(crate) binding_tier: u32,
    pub(crate) heap_tier: u32,
    pub(crate) unaligned_block: bool,
    pub(crate) features: Vec<(&'static str, bool)>,
}

fn yn(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn dotted(n: u32, base: u32) -> String {
    format!("{}.{}", n / base, n % base)
}

pub(crate) fn shares(c: &Caps, budget_mb: u64) -> bool {
    c.share_asked.or(c.share_setting).unwrap_or(budget_mb < c.share_under_mb)
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

pub(crate) fn line(c: &Caps) -> String {
    let mut s = String::new();
    let _ = write!(s, "card {} [{:04x}:{:04x}], driver {}", c.card, c.vendor, c.device, c.driver);
    let _ = write!(s, "; video memory {} MB", c.memory_mb);
    match c.budget_mb {
        Some(budget) => {
            let budget = if c.emulated_mb > 0 { budget.min(c.emulated_mb) } else { budget };
            let _ = write!(s, ", budget {budget} MB at start");
            if c.emulated_mb > 0 {
                let _ = write!(s, " (an emulated card of {} MB)", c.emulated_mb);
            }
            let why = match (c.share_asked, c.share_setting) {
                (Some(_), None) => "KELVAROQ_ALIAS_SHARE".to_owned(),
                (Some(_), Some(set)) => format!("KELVAROQ_ALIAS_SHARE, over the setting alias_share {}", on_off(set)),
                (None, Some(set)) => format!("the setting alias_share {}", on_off(set)),
                (None, None) => format!("alias_share auto by budget: shared under {} MB", c.share_under_mb),
            };
            let _ = write!(
                s,
                " -> alias pool host copies {} ({why})",
                if shares(c, budget) { "SHARED" } else { "one each" }
            );
        }
        None => s.push_str(", budget not answered"),
    }
    let _ = write!(s, "; shader model {}", if c.shader_model == 0 { "?".to_owned() } else { dotted(c.shader_model, 16) });
    match c.wave {
        Some((min, max)) => {
            let forms = if max == 32 { "wave32 forms" } else { "wave64 forms (no host-specific narrowing)" };
            let _ = write!(s, "; wave lanes {min}-{max} -> {forms}");
        }
        None => s.push_str("; wave lanes not answered -> wave64 forms (no host-specific narrowing)"),
    }
    let precision = match c.min_precision & 3 {
        0 => "none",
        1 => "10-bit",
        2 => "16-bit",
        _ => "10/16-bit",
    };
    let _ = write!(
        s,
        "; native 16-bit ops {}, min precision {precision} -> not used (16-bit math emulated in 32-bit)",
        yn(c.native_16)
    );
    let missing: Vec<&str> = c.features.iter().filter(|f| !f.1).map(|f| f.0).collect();
    s.push_str("; shader features");
    for (i, (name, there)) in c.features.iter().enumerate() {
        let _ = write!(s, "{}{name} {}", if i == 0 { " " } else { ", " }, yn(*there));
    }
    if missing.is_empty() {
        s.push_str(" -> no pipeline refused for one");
    } else {
        let _ = write!(s, " -> pipelines that use {} REFUSED (draws dropped)", missing.join(", "));
    }
    let _ = write!(s, "; typed UAV loads of additional formats {}", yn(c.typed_loads_additional));
    if !c.typed.is_empty() {
        s.push_str(" (load/store:");
        for (i, (name, load, store)) in c.typed.iter().enumerate() {
            let _ = write!(s, "{}{name} {}/{}", if i == 0 { " " } else { ", " }, yn(*load), yn(*store));
        }
        s.push(')');
    }
    let stores: Vec<&str> = c.typed.iter().filter(|t| !t.2).map(|t| t.0).collect();
    if !stores.is_empty() {
        let _ = write!(s, " -> NULL unordered views for {}", stores.join(", "));
    }
    if !c.stand_ins.is_empty() {
        s.push_str("; target formats:");
        for (i, (name, refused, stand_in)) in c.stand_ins.iter().enumerate() {
            let sep = if i == 0 { " " } else { ", " };
            if *refused {
                let _ = write!(s, "{sep}{name} -> {stand_in} stands in");
            } else {
                let _ = write!(s, "{sep}{name} as itself");
            }
        }
    }
    let _ = write!(
        s,
        "; relaxed format casting {}, device10 {} -> {}",
        yn(c.relaxed_casting),
        yn(c.device10),
        if c.relaxed_casting && c.device10 {
            "R32_UINT-written textures read as R9G9B9E5 through views of them"
        } else {
            "R32_UINT-written textures read as R9G9B9E5 through COPIES"
        }
    );
    if c.views == 0 {
        s.push_str("; view heap not probed");
    } else {
        let _ = write!(
            s,
            "; view heap {} views -> title slots end at {}, past it a null slot (zeros)",
            c.views, c.title_end
        );
    }
    let _ = write!(
        s,
        "; ray tracing tier {} -> {}",
        dotted(c.ray_tracing_tier, 10),
        if c.ray_tracing_tier >= 11 {
            "host ray queries (unless the settings turn ray tracing off)"
        } else {
            "NO host ray queries: the title's walks miss"
        }
    );
    let _ = write!(
        s,
        "; mesh shaders tier {} -> {}",
        dotted(c.mesh_shader_tier, 10),
        if c.mesh_shader_tier > 0 && c.shader_model >= 0x66 { "translated" } else { "their pipelines REFUSED" }
    );
    let _ = write!(
        s,
        "; depth bounds {} -> {}",
        yn(c.depth_bounds),
        if c.depth_bounds { "tested" } else { "IGNORED (draws pass at every depth)" }
    );
    let _ = write!(s, "; GPU upload heaps {} -> upload memory and copies", yn(c.gpu_upload));
    let _ = write!(
        s,
        "; tiled resources tier {}; resource binding tier {}; resource heap tier {}; unaligned block textures {}",
        c.tiled_tier,
        c.binding_tier,
        c.heap_tier,
        yn(c.unaligned_block)
    );
    s
}
