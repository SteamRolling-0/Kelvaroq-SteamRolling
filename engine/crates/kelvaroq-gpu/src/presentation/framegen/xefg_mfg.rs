// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod builds;
mod image;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use builds::{Build, Site};
use image::Module;

pub const MOST_GENERATED: u32 = 3;

const SHIPPED_MOST: u32 = 1;

static SETTING: AtomicU8 = AtomicU8::new(0);

pub fn set_setting(on: Option<bool>) {
    SETTING.store(
        match on {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Relaxed,
    );
}

pub fn setting() -> bool {
    SETTING.load(Relaxed) != 2
}

pub fn setting_given() -> Option<bool> {
    match SETTING.load(Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub unlocked: bool,
    pub reason_id: &'static str,
    pub reason: String,
    pub family: &'static str,
    pub runtime: Option<String>,
    pub ring: bool,
}

impl Outcome {
    pub fn state(&self) -> &'static str {
        match self.reason_id {
            "unlocked" => "unlocked",
            "not_offered" | "off_by_player" | "off_by_env" => "off",
            "intel_native" => "native",
            _ => "refused",
        }
    }

    pub fn most(&self) -> Option<u32> {
        bound(Some(self.family), self.unlocked)
    }
}

static DECIDED: OnceLock<Decision> = OnceLock::new();

pub fn outcome() -> Option<&'static Outcome> {
    DECIDED.get().map(|d| &d.outcome)
}

pub fn unlocked() -> bool {
    outcome().is_some_and(|o| o.unlocked)
}

pub(crate) fn ceiling() -> Option<u32> {
    bound(outcome().map(|o| o.family), unlocked())
}

fn bound(family: Option<&str>, unlocked: bool) -> Option<u32> {
    match family {
        Some("intel") => None,
        _ if unlocked => Some(MOST_GENERATED),
        _ => Some(SHIPPED_MOST),
    }
}

fn env_choice() -> Option<bool> {
    let word = std::env::var("KELVAROQ_XEFG_MFG").ok()?;
    let choice = word_choice(&word);
    if choice.is_none() {
        tracing::warn!(
            "XeSS frame generation unlock: KELVAROQ_XEFG_MFG={word} is not 0 or 1: ignored"
        );
    }
    choice
}

fn word_choice(word: &str) -> Option<bool> {
    match word.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

fn ring_asked() -> bool {
    std::env::var("KELVAROQ_XEFG_MFG_RING").is_ok_and(|v| word_choice(&v) == Some(true))
}

pub fn offered_to_players() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| offered_by(std::env::var("KELVAROQ_XEFG_MFG_PLAYER").ok().as_deref()))
}

fn offered_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

const NOT_OFFERED: &str = "not offered to players: on cards other than Intel's the runtime has only its two-frame \
                           model, with which the extra pictures bring no smoother motion (the counter rises, the \
                           motion stays the same); KELVAROQ_XEFG_MFG=1 forces it for the card tests";

#[derive(Clone, Copy, Debug)]
struct Asked {
    player: bool,
    env: Option<bool>,
    offered: bool,
}

#[derive(Debug)]
struct Decision {
    outcome: Outcome,
    damaged: bool,
}

pub(crate) fn prepare(module: usize) -> Result<(), String> {
    if let Some(d) = DECIDED.get() {
        return if d.damaged {
            Err(d.outcome.reason.clone())
        } else {
            Ok(())
        };
    }
    let asked = Asked {
        player: setting(),
        env: env_choice(),
        offered: offered_to_players(),
    };
    let family = super::offer::tier().word();
    let mut loaded = image::Loaded::new(module);
    let decided = decide(asked, family, &mut loaded, ring_asked);
    let o = &decided.outcome;
    let runtime = o.runtime.as_deref().unwrap_or("?");
    if o.unlocked {
        tracing::info!(
            runtime,
            family,
            ring = o.ring,
            "XeSS frame generation unlock (unofficial, experimental): unlocked in memory, up to {}x",
            MOST_GENERATED + 1
        );
    } else if decided.damaged {
        tracing::error!(
            runtime,
            family,
            "XeSS frame generation unlock: {}",
            o.reason
        );
    } else {
        tracing::info!(
            runtime,
            family,
            reason_id = o.reason_id,
            "XeSS frame generation unlock: not applied, the runtime stays as shipped: {}",
            o.reason
        );
    }
    let damaged = decided.damaged.then(|| o.reason.clone());
    let _ = DECIDED.set(decided);
    damaged.map_or(Ok(()), Err)
}

fn decide(
    asked: Asked,
    family: &'static str,
    module: &mut impl Module,
    ring: impl FnOnce() -> bool,
) -> Decision {
    let mut runtime = None;
    let refuse = |reason_id: &'static str, reason: String, runtime: &Option<String>| Decision {
        outcome: Outcome {
            unlocked: false,
            reason_id,
            reason,
            family,
            runtime: runtime.clone(),
            ring: false,
        },
        damaged: false,
    };
    match asked.env {
        Some(false) => return refuse("off_by_env", "KELVAROQ_XEFG_MFG=0".into(), &runtime),
        None if !asked.offered && family != "intel" => {
            return refuse("not_offered", NOT_OFFERED.into(), &runtime);
        }
        None if !asked.player => {
            return refuse(
                "off_by_player",
                "turned off by the player (graphics.json xefg_mfg false)".into(),
                &runtime,
            );
        }
        _ => {}
    }
    if family == "intel" {
        return refuse(
            "intel_native",
            "an Intel card runs XeSS multi-frame generation natively: nothing to unlock".into(),
            &runtime,
        );
    }
    let Some(version) = module.version() else {
        return refuse(
            "runtime_version",
            "the runtime has no readable file version".into(),
            &runtime,
        );
    };
    runtime = Some(builds::version_text(version));
    let Some(build) = builds::known(version) else {
        return refuse(
            "runtime_version",
            format!(
                "runtime {} is not a build the unlock knows ({})",
                builds::version_text(version),
                builds::listed()
            ),
            &runtime,
        );
    };
    if let Err(why) = check_file(&*module, build) {
        return refuse("runtime_digest", why, &runtime);
    }
    if let Err(why) = check_image(&*module, build) {
        return refuse("runtime_image", why, &runtime);
    }
    let mut sites: Vec<&'static Site> = build.sites.iter().collect();
    let ring = ring();
    if ring {
        sites.push(&build.ring);
    }
    if let Err((reason_id, why)) = check_sites(&*module, &sites) {
        return refuse(reason_id, why, &runtime);
    }
    match write_all(module, &sites) {
        Ok(()) => Decision {
            outcome: Outcome {
                unlocked: true,
                reason_id: "unlocked",
                reason: format!(
                    "{} sites of runtime {} rewritten in memory; the file is unchanged",
                    sites.len(),
                    builds::version_text(build.version)
                ),
                family,
                runtime,
                ring,
            },
            damaged: false,
        },
        Err((why, undone)) => {
            let reason = if undone {
                format!("{why}; every site was put back as shipped")
            } else {
                format!("{why}; the runtime could not be put back and is not used in this run")
            };
            Decision {
                damaged: !undone,
                ..refuse("write_failed", reason, &runtime)
            }
        }
    }
}

fn check_file(module: &impl Module, build: &Build) -> Result<(), String> {
    let (size, digest) = module.file()?;
    if size != build.file_size || digest != build.sha256 {
        return Err(format!(
            "the runtime's file ({size} bytes, sha256 {}...) is not the pinned build's ({} bytes, \
             sha256 {}...)",
            digest.get(..12).unwrap_or(&digest),
            build.file_size,
            &build.sha256[..12]
        ));
    }
    Ok(())
}

fn check_image(module: &impl Module, build: &Build) -> Result<(), String> {
    let header = module
        .read(0, image::HEADER_BYTES)
        .as_deref()
        .and_then(image::header)
        .ok_or("the mapped image has no readable x64 PE header")?;
    if header.timestamp != build.timestamp || header.size_of_image != build.size_of_image {
        return Err(format!(
            "the mapped image (timestamp {:#x}, size {:#x}) is not the pinned build's ({:#x}, {:#x})",
            header.timestamp, header.size_of_image, build.timestamp, build.size_of_image
        ));
    }
    if header.text != Some(build.text) {
        return Err(format!(
            "the mapped image's .text ({:x?}) is not the pinned build's ({:x?})",
            header.text, build.text
        ));
    }
    Ok(())
}

fn check_sites(module: &impl Module, sites: &[&Site]) -> Result<(), (&'static str, String)> {
    for site in sites {
        let len = site.original.len();
        let Some(now) = module.read(site.rva, len) else {
            return Err((
                "page_refused",
                format!("the {} site is not readable", site.role),
            ));
        };
        if now != site.original {
            return Err((
                "site_changed",
                format!(
                    "the {} site at {:#x} does not hold the shipped bytes (another tool may have \
                     changed the runtime)",
                    site.role, site.rva
                ),
            ));
        }
        match module.page(site.rva, len) {
            Some(page) if page.as_shipped() => {}
            page => {
                return Err((
                    "page_refused",
                    format!("the {} site's page is not as shipped ({page:?})", site.role),
                ));
            }
        }
    }
    Ok(())
}

fn write_all(module: &mut impl Module, sites: &[&Site]) -> Result<(), (String, bool)> {
    for (done, site) in sites.iter().enumerate() {
        let span = site.span();
        let at = site.rva + span.start as u32;
        let failed = match module.write(at, &site.patched[span.clone()]) {
            Err(why) => Some(format!("the {} site was not written: {why}", site.role)),
            Ok(())
                if module.read(at, span.len()).as_deref() != Some(&site.patched[span.clone()]) =>
            {
                Some(format!(
                    "the {} site did not read back as written",
                    site.role
                ))
            }
            Ok(()) => match module.page(site.rva, site.original.len()) {
                Some(page) if page.as_shipped() => None,
                page => Some(format!(
                    "the {} site's page did not get its protection back ({page:?})",
                    site.role
                )),
            },
        };
        if let Some(why) = failed {
            return Err((why, put_back(module, &sites[..=done])));
        }
    }
    Ok(())
}

fn put_back(module: &mut impl Module, sites: &[&Site]) -> bool {
    let mut whole = true;
    for site in sites.iter().rev() {
        let span = site.span();
        let at = site.rva + span.start as u32;
        let original = &site.original[span.clone()];
        if module.read(at, span.len()).as_deref() == Some(original) {
            continue;
        }
        let back = module.write(at, original).is_ok()
            && module.read(at, span.len()).as_deref() == Some(original);
        whole &= back;
    }
    whole
}

pub fn report_line() -> String {
    match DECIDED.get() {
        Some(d) if d.damaged => format!(
            "runtime left part-written and not used ({}): {}",
            d.outcome.reason_id, d.outcome.reason
        ),
        Some(d) if d.outcome.unlocked => format!(
            "unlocked in memory (unofficial, experimental): runtime {} on this {}, up to {}x{}",
            d.outcome.runtime.as_deref().unwrap_or("?"),
            d.outcome.family,
            MOST_GENERATED + 1,
            if d.outcome.ring {
                ", ring two deep"
            } else {
                ""
            }
        ),
        Some(d) => format!(
            "runtime as shipped ({}): {}",
            d.outcome.reason_id, d.outcome.reason
        ),
        None => "not decided (XeSS frame generation was not loaded in this run)".to_owned(),
    }
}
