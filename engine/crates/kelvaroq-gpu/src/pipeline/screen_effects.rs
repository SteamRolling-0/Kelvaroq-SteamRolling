// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use kelvaroq_shader::{Container, FourCC, NativeProgram};

use repack::Rewrite;

pub mod live;
mod repack;
mod table;

pub use live::{allow_live, follow, live};
pub(crate) use live::{in_force, left_out_by, presented};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    Vignette,
    DepthOfField,
    HeatHaze,
    DarkEdges,
}

impl Effect {
    pub const ALL: [Effect; 4] = [
        Effect::Vignette,
        Effect::DepthOfField,
        Effect::HeatHaze,
        Effect::DarkEdges,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Effect::Vignette => "vignette",
            Effect::DepthOfField => "depth_of_field",
            Effect::HeatHaze => "heat_haze",
            Effect::DarkEdges => "dark_edges",
        }
    }

    pub fn switch_name(self) -> &'static str {
        match self {
            Effect::Vignette => "KELVAROQ_VIGNETTE",
            Effect::DepthOfField => "KELVAROQ_DEPTH_OF_FIELD",
            Effect::HeatHaze => "KELVAROQ_HEAT_HAZE",
            Effect::DarkEdges => "KELVAROQ_DARK_EDGES",
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

static ASKED: AtomicU8 = AtomicU8::new(0);

static DECIDED: OnceLock<u8> = OnceLock::new();

pub fn set_setting(effect: Effect, kept: Option<bool>) {
    if kept == Some(false) {
        ASKED.fetch_or(effect.bit(), Relaxed);
    } else {
        ASKED.fetch_and(!effect.bit(), Relaxed);
    }
    if let Some(&decided) = DECIDED.get()
        && switch(effect).is_none()
        && (decided & effect.bit() == 0) != (kept != Some(false))
    {
        tracing::info!(
            effect = effect.key(),
            "screen effects: changed after the first translation, it takes effect at the next start"
        );
    }
}

fn switch(effect: Effect) -> Option<bool> {
    match std::env::var(effect.switch_name())
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

fn decide(asked: u8, switch: impl Fn(Effect) -> Option<bool>) -> u8 {
    Effect::ALL.iter().fold(0, |out, &e| {
        let kept = switch(e).unwrap_or(asked & e.bit() == 0);
        if kept { out } else { out | e.bit() }
    })
}

fn names(bits: u8) -> String {
    let keys: Vec<&str> = Effect::ALL
        .iter()
        .filter(|e| bits & e.bit() != 0)
        .map(|e| e.key())
        .collect();
    keys.join(" ")
}

#[cfg(test)]
thread_local! {
    static TEST_LEFT_OUT: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_start_choice<R>(bits: u8, f: impl FnOnce() -> R) -> R {
    let was = TEST_LEFT_OUT.replace(Some(bits));
    let r = f();
    TEST_LEFT_OUT.set(was);
    r
}

#[cfg(test)]
fn test_entry(effect: Effect, code: &[u8], at: usize) -> &'static [table::Edits] {
    let console = u32::from_le_bytes(code[at..at + 4].try_into().expect("a word"));
    let sites: &'static [table::Site] = Box::leak(Box::new([table::guard(at, console)]));
    Box::leak(Box::new([table::Edits {
        effect,
        len: code.len(),
        fnv: kelvaroq_shader::emit::code_key(code),
        sites,
    }]))
}

#[cfg(test)]
pub(crate) fn with_listed_guard<R>(
    effect: Effect,
    code: &[u8],
    at: usize,
    f: impl FnOnce() -> R,
) -> R {
    let was = table::TEST_EDITS.replace(Some(test_entry(effect, code, at)));
    let r = f();
    table::TEST_EDITS.set(was);
    r
}

#[cfg(test)]
pub(crate) fn list_guard_everywhere(effect: Effect, code: &[u8], at: usize) {
    assert!(
        table::TEST_EDITS_EVERYWHERE
            .set(test_entry(effect, code, at))
            .is_ok()
    );
}

fn left_out() -> u8 {
    #[cfg(test)]
    if let Some(bits) = TEST_LEFT_OUT.get() {
        return bits;
    }
    *DECIDED.get_or_init(|| {
        let out = decide(ASKED.load(Relaxed), switch);
        if out != 0 {
            tracing::info!(effects = %names(out), "screen effects left out: the programs that draw them are translated from edited copies");
        }
        out
    })
}

type Copies = HashMap<([u8; 32], u8), Option<Arc<[u8]>>>;

static MADE: Mutex<Option<Copies>> = Mutex::new(None);

static MADE_LIVE: Mutex<Option<Copies>> = Mutex::new(None);

pub(crate) fn edited(container: &[u8]) -> Option<Arc<[u8]>> {
    let out = left_out();
    if out == 0 {
        return None;
    }
    copy_of(&MADE, container, out, false)
}

pub(crate) fn edited_for(container: &[u8], out: u8) -> Option<Arc<[u8]>> {
    if out == 0 {
        return None;
    }
    copy_of(&MADE_LIVE, container, out, true)
}

fn copy_of(
    made: &Mutex<Option<Copies>>,
    container: &[u8],
    out: u8,
    live: bool,
) -> Option<Arc<[u8]>> {
    let hash = blake3::hash(container);
    let key = (*hash.as_bytes(), out);
    if let Some(copy) = made
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(&key)
    {
        return copy.clone();
    }
    let hex = hash.to_hex();
    let name = &hex[..16];
    let copy = match edit(container, out) {
        Ok(Some((copy, bits))) => {
            if live {
                tracing::info!(hash = name, effects = %names(bits), "screen effects: a form of the program translated from an edited copy, for a choice changed while the title runs");
            } else {
                tracing::info!(hash = name, effects = %names(bits), "screen effects: program translated from an edited copy");
            }
            Some(Arc::from(copy))
        }
        Ok(None) => None,
        Err(why) => {
            if live {
                tracing::warn!(hash = name, why = %why, "screen effects: edit refused, the program's form keeps its effects");
            } else {
                tracing::warn!(hash = name, why = %why, "screen effects: edit refused, the program keeps its effects");
            }
            None
        }
    };
    made.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, copy.clone());
    copy
}

pub(crate) fn carried(container: &[u8]) -> u8 {
    let Ok(c) = Container::parse(container) else {
        return 0;
    };
    let Some(part) = c.part(FourCC::DXIL) else {
        return 0;
    };
    let Ok(programs) = kelvaroq_shader::native_programs(part.data) else {
        return 0;
    };
    programs
        .iter()
        .flat_map(|p| table::for_code(&p.code))
        .fold(0, |bits, e| bits | e.effect.bit())
}

pub(crate) fn start_choice() -> u8 {
    left_out()
}

fn edit(container: &[u8], out: u8) -> Result<Option<(Vec<u8>, u8)>, String> {
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let Some(part) = c.part(FourCC::DXIL) else {
        return Ok(None);
    };
    let programs = kelvaroq_shader::native_programs(part.data).map_err(|e| e.to_string())?;
    let (rewrites, bits) = rewrites(&programs, out)?;
    if rewrites.is_empty() {
        return Ok(None);
    }
    let copy = repack::with_code(container, &rewrites)?;
    check(container, &copy, &programs, &rewrites)?;
    Ok(Some((copy, bits)))
}

fn rewrites(programs: &[NativeProgram], out: u8) -> Result<(Vec<Rewrite>, u8), String> {
    let mut rewrites = Vec::new();
    let mut bits = 0;
    for p in programs {
        let mut code = p.code.clone();
        let mut any = false;
        for e in table::for_code(&p.code).filter(|e| out & e.effect.bit() != 0) {
            for &table::Site {
                at,
                console,
                edited,
            } in e.sites
            {
                let word = p
                    .code
                    .get(at..at + 4)
                    .map(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")));
                if word != Some(console) {
                    return Err(format!(
                        "{}: the word at {at:#x} is not the one listed",
                        e.effect.key()
                    ));
                }
                code[at..at + 4].copy_from_slice(&edited.to_le_bytes());
            }
            bits |= e.effect.bit();
            any = true;
        }
        if any {
            rewrites.push(Rewrite {
                console: p.code.clone(),
                edited: code,
            });
        }
    }
    Ok((rewrites, bits))
}

fn check(
    original: &[u8],
    copy: &[u8],
    programs: &[NativeProgram],
    rewrites: &[Rewrite],
) -> Result<(), String> {
    let c = Container::parse(copy).map_err(|e| format!("the copy does not parse: {e}"))?;
    let part = c.part(FourCC::DXIL).ok_or("the copy has no DXIL part")?;
    let made = kelvaroq_shader::native_programs(part.data)
        .map_err(|e| format!("the copy's programs do not read: {e}"))?;
    if made.len() != programs.len() {
        return Err("the copy has another number of programs".into());
    }
    for (was, now) in programs.iter().zip(&made) {
        let code = rewrites
            .iter()
            .find(|r| r.console == was.code)
            .map_or(&was.code, |r| &r.edited);
        if *now
            != (NativeProgram {
                code: code.clone(),
                ..was.clone()
            })
        {
            return Err(
                "a program of the copy differs from the title's beyond the edited words".into(),
            );
        }
    }
    let translator = super::translator::chosen();
    if translator.rules_for(copy) != translator.rules_for(original) {
        return Err("a rule by hash applies to the title's program".into());
    }
    Ok(())
}
