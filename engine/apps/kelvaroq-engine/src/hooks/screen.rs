// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const SHAPES_SERIES_S: &str = "KELVAROQ_SHAPES_SERIES_S";

fn shapes_on_series_s(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub fn screen_output(blake3_hex: &str, base: usize) -> bool {
    use kelvaroq_hle::device::console::{self, Console};
    let kelvaroq_hle::display::Output::Wide { stage: full, scene: output } =
        kelvaroq_hle::display::screen_output()
    else {
        return false;
    };
    let centred = kelvaroq_hle::display::wide_ui() == kelvaroq_hle::display::WideUi::Centred;
    let layout = if centred {
        kelvaroq_game::output::plan_centred_pool(full, output)
    } else {
        kelvaroq_game::output::plan_wide_pool(full, output)
    };
    let [width, height] = layout.output;
    let shape = kelvaroq_hle::display::shape().word();
    let series_s = console::current() == Console::SeriesS;
    if series_s && !shapes_on_series_s(std::env::var(SHAPES_SERIES_S).ok().as_deref()) {
        tracing::info!(
            "display: \"{shape}\" not applied on Series S ({SHAPES_SERIES_S}=0): the title keeps its own 16:9 sizes, \
             centred with black bars"
        );
        return false;
    }
    let Some(s) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.screen_modes.as_ref()) else {
        tracing::warn!("hook: none for this build (screen modes): the title keeps its own 16:9 sizes");
        return false;
    };
    let mode = |[w, h, numerator, denominator]: [u32; 4]| -> [u8; 16] {
        let mut bytes = [0u8; 16];
        for (i, v) in [w, h, numerator, denominator].into_iter().enumerate() {
            bytes[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        bytes
    };
    let stock = mode(s.spare_mode_stock);
    let [_, _, numerator, denominator] = s.spare_mode_stock;
    let ours = mode([width, height, numerator, denominator]);
    if let Err(e) = unsafe { kelvaroq_loader::patch(base + s.spare_mode, &stock, &ours) } {
        tracing::warn!("hook: the title's display mode at title+{:#x} not replaced: {e}", s.spare_mode);
        return false;
    }
    let site = s.ui_pool_site(series_s);
    let pool = layout.pool;
    if let Err(e) = unsafe { kelvaroq_loader::patch(base + site.rva, &site.code(site.stock), &site.code(pool)) } {
        tracing::warn!("hook: the UI targets' pool size at title+{:#x} not patched: {e}", site.rva);
        if let Err(e) = unsafe { kelvaroq_loader::patch(base + s.spare_mode, &ours, &stock) } {
            tracing::warn!("hook: the title's display mode at title+{:#x} not put back: {e}", s.spare_mode);
        }
        return false;
    }
    kelvaroq_hle::display::set_title_output([width, height]);
    if let Some(stage) = layout.stage {
        kelvaroq_hle::display::set_title_stage(stage);
    }
    if centred {
        kelvaroq_hle::display::set_interface_centred();
    }
    tracing::info!(
        ui_pool_mib = pool >> 20,
        console = console::current().name(),
        site = format_args!("title+{:#x}", site.rva),
        stage = ?layout.stage,
        interface = if centred { "the console's, centred at 16:9" } else { "the title's own, at the output's shape" },
        "display: \"{shape}\": the title's output is {width}x{height}, listed in its modes in place of 1664x936, its \
         UI targets' pool sized for it (KELVAROQ_WIDE_UI=edges|centered)"
    );
    println!("resolution     the title's output size this run: {width}x{height}, the display shape \"{shape}\"");
    true
}

pub fn native_output(blake3_hex: &str, base: usize) {
    use kelvaroq_hle::device::console::{self, Console};
    let screen_modes = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.screen_modes.as_ref());
    kelvaroq_hle::settings::pool_sizable(screen_modes.is_some());
    let Some([width, height]) = kelvaroq_hle::settings::chosen_output() else {
        return;
    };
    let Some(s) = screen_modes else {
        return;
    };
    let series_s = console::current() == Console::SeriesS;
    let Some(layout) = kelvaroq_game::output::plan_ui_pool(series_s, [width, height]) else {
        return;
    };
    let site = s.ui_pool_site(series_s);
    if layout.pool != site.stock
        && let Err(e) = unsafe { kelvaroq_loader::patch(base + site.rva, &site.code(site.stock), &site.code(layout.pool)) }
    {
        tracing::warn!("hook: the UI targets' pool size at title+{:#x} not patched: {e}", site.rva);
        kelvaroq_hle::settings::pool_sizable(false);
        println!(
            "resolution     {width}x{height} not given: the title's UI targets' pool could not be sized for it; the \
             console's own output, the window scales the picture to the screen"
        );
        return;
    }
    kelvaroq_hle::display::set_title_output([width, height]);
    let left = layout.count_spare().unwrap_or_default();
    tracing::info!(
        ui_pool_mib = layout.pool >> 20,
        used = layout.count_used(),
        left,
        legacy_ui = layout.legacy_ui,
        "display: the title's output is {width}x{height} (the resolution option), its UI targets' pool sized for it"
    );
    println!(
        "resolution     the title's UI targets' pool sized for {width}x{height} on {}: {} MiB, {:.3} MiB of its surfaces \
         ({}), {} KiB left (the title's check allows 2 MiB)",
        console::current().name(),
        layout.pool >> 20,
        layout.count_used() as f64 / f64::from(1u32 << 20),
        if layout.legacy_ui { "two 3840x2160 legacy UI surfaces and two targets of the output" } else { "two targets of the output" },
        left >> 10,
    );
}
