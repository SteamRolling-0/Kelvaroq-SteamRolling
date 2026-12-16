// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::hooks::GuestFunction;
use kelvaroq_game::prompts::Pictures;
use kelvaroq_game::prompts::hook::{self, AssignText, Builder, MOST_COPIES, Report, Wiring};
use kelvaroq_game::prompts::keys::{Glyphs, Keycaps};

const OWN: &str = "the title's own Xbox pictures for every pad and the keyboard";

fn same(base: usize, f: &GuestFunction) -> bool {
    unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry }
}

fn trace(text: &str) {
    tracing::info!("prompts: {text}");
}

fn report(report: Report) {
    match report {
        Report::Layered { tag, icons, bytes } => tracing::info!("prompts: {icons} live icons in {tag} ({bytes} bytes)"),
        Report::Drawn { pictures, tag, bytes, icons, keys } => tracing::info!(
            "prompts: the icon movie copied with {pictures} pictures under {tag} ({icons} icons drawn, {bytes} bytes), kept for the run{}",
            keys.map(|keys| format!("; keys lettered in {keys}")).unwrap_or_default()
        ),
        Report::NotDrawn(pictures, why) => {
            tracing::warn!("prompts: the icon movie gets no {pictures} pictures, the title's stay: {why}")
        }
        Report::NotLive(why) => tracing::warn!(
            "prompts: no live icons ({why}): a prompt on screen keeps its pictures until its screen loads the icon movie again"
        ),
        Report::LiveByAnswers { bytes, room } => tracing::info!(
            "prompts: the live icon movie ({bytes} bytes) goes out through the answers alone: it does not fit as it is where DirectStorage decoded the title's ({room} bytes)"
        ),
        Report::Answering(pictures) => tracing::info!("prompts: the icon movie handed out with {pictures} pictures"),
        Report::Full => tracing::warn!(
            "prompts: {MOST_COPIES} copies of the icon movie kept: keys bound otherwise keep the title's pictures until the next start"
        ),
        Report::InPlace { pictures, bytes, compressed, room } if bytes <= room => tracing::info!(
            "prompts: the icon movie redrawn in place with {pictures} pictures as DirectStorage decoded it ({bytes} of its {room} bytes{})",
            if compressed { ", compressed" } else { "" }
        ),
        Report::InPlace { pictures, bytes, room, .. } => tracing::warn!(
            "prompts: the icon movie's {pictures} copy does not fit where DirectStorage decoded it ({bytes} bytes, more than its {room} even compressed): the answers alone carry it"
        ),
        Report::Decoded { bytes, head } => {
            tracing::info!("prompts: the icon movie decoded by DirectStorage ({bytes} bytes; {head}), kept for the answers")
        }
        Report::FromDecoded { head } => tracing::info!(
            "prompts: the store's bytes the icon movie's answer names are not a movie ({head}): the movie DirectStorage decoded is read instead"
        ),
    }
}

fn frameless() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| frameless_from(std::env::var_os("KELVAROQ_PROMPTS_FRAMELESS").as_deref()));
    *ON
}

fn frameless_from(value: Option<&std::ffi::OsStr>) -> bool {
    !value.is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

pub fn install(
    blake3_hex: &str,
    base: usize,
    pictures: fn() -> Pictures,
    keycaps: fn() -> Keycaps,
    glyphs: fn() -> Option<Box<dyn Glyphs>>,
) {
    if std::env::var_os("KELVAROQ_PS_PROMPTS").is_some_and(|v| v == "0") {
        tracing::info!("prompts: no hook (KELVAROQ_PS_PROMPTS=0): {OWN}");
        return;
    }
    let Some(table) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.prompts) else {
        tracing::info!("prompts: no hook for this build: {OWN}");
        return;
    };
    let slot = base + table.builder_slot;
    let builder = base + table.builder.rva;
    let held = unsafe { (slot as *const usize).read_volatile() };
    if held != builder || !same(base, &table.builder) || !same(base, &table.assign_text) {
        tracing::warn!(
            "prompts: the movie address slot at title+{:#x} holds {held:#x}, or the functions are not the build's: no hook, {OWN}",
            table.builder_slot
        );
        return;
    }
    let wiring = unsafe {
        Wiring {
            builder: std::mem::transmute::<usize, Builder>(builder),
            assign_text: std::mem::transmute::<usize, AssignText>(base + table.assign_text.rva),
            pictures,
            keycaps,
            glyphs,
            frameless,
            trace: std::env::var_os("KELVAROQ_PROMPTS_LOG").is_some_and(|v| v == "1").then_some(trace as fn(&str)),
            report,
        }
    };
    let Some(hook) = hook::arm(wiring) else {
        tracing::warn!("prompts: the hook was armed before: not placed again");
        return;
    };
    let hook = hook as usize;
    match unsafe { kelvaroq_loader::patch(slot, &builder.to_le_bytes(), &hook.to_le_bytes()) } {
        Ok(()) => {
            tracing::info!("prompts: movie import hook installed, initial pictures: {}", pictures());
            if !std::env::var_os("KELVAROQ_PROMPTS_LIVE").is_some_and(|v| v == "0") {
                install_definition(base, &table.definition);
            }
        }
        Err(e) => tracing::warn!("prompts: the hook in title+{:#x} not placed: {e}; {OWN}", table.builder_slot),
    }
}

fn install_definition(base: usize, entry: &GuestFunction) {
    use hook::lookup::{ORIGINAL, definition};
    if !same(base, entry) {
        tracing::warn!("prompts: class lookup differs, keeping per-import pictures");
        return;
    }
    match unsafe { kelvaroq_loader::detour(base + entry.rva, entry.entry, entry.rip_relative, definition as *const () as usize, &ORIGINAL) } {
        Ok(()) => tracing::info!(
            frameless = frameless(),
            "prompts: live class probe installed (frameless: icon clips without a frame count as one still frame, KELVAROQ_PROMPTS_FRAMELESS)"
        ),
        Err(e) => {
            ORIGINAL.store(0, std::sync::atomic::Ordering::Release);
            tracing::warn!("prompts: class probe unavailable ({e}), keeping per-import pictures");
        }
    }
}
