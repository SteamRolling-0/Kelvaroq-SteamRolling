// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Result;
use kelvaroq_game::sgd5;
use kelvaroq_shader::emit::code_key;
use kelvaroq_shader::gfx10::{self, Instruction};
use kelvaroq_shader::{
    Container, DxilProgram, FourCC, HwStage, NativeProgram, ShaderError, native_programs,
};
use walkdir::WalkDir;

pub(crate) const MAX_FILE: u64 = 2 << 30;
const LABEL_WIDTH: usize = 22;
const UNNAMED_SHOWN: usize = 10;
const WORDS_WIDTH: usize = 44;

pub(crate) enum Source<'a> {
    Raw { offset: usize, data: &'a [u8] },
    Packed(sgd5::ShaderRecord<'a>),
}

impl Source<'_> {
    pub(crate) fn bytes(&self) -> Option<Cow<'_, [u8]>> {
        match self {
            Source::Raw { data, .. } => Some(Cow::Borrowed(data)),
            Source::Packed(r) => r.inflate_container().map(Cow::Owned),
        }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Source::Raw { offset, .. } => format!("@{offset:#x}"),
            Source::Packed(r) => format!("@{:#x} {}", r.offset, r.name.unwrap_or("?")),
        }
    }
}

pub(crate) fn sources(data: &[u8]) -> Vec<Source<'_>> {
    let mut out: Vec<Source<'_>> = Vec::new();
    if sgd5::has_sgd5_signature(data) {
        out.extend(sgd5::find_records(data).map(Source::Packed));
    }
    let raw = memchr::memmem::find_iter(data, b"DXBC").filter_map(|offset| {
        let size = Container::parse(&data[offset..]).ok()?.size;
        Some(Source::Raw {
            offset,
            data: &data[offset..offset + size],
        })
    });
    out.extend(raw);
    out
}

pub fn run(paths: Vec<PathBuf>, verbose: bool, disasm: bool) -> Result<()> {
    let paths = crate::default_paths(paths)?;
    let mut survey = Survey::default();
    for root in &paths {
        for entry in WalkDir::new(root).into_iter().flatten() {
            if entry.file_type().is_file() {
                let size = entry.metadata().map_or(0, |meta| meta.len());
                survey.scan_file(entry.path(), size, verbose, disasm);
            }
        }
    }
    print!("{}", survey.report());
    Ok(())
}

#[derive(Default)]
struct Survey {
    containers: usize,
    files: usize,
    with_dxil: usize,
    bitcode: usize,
    standard_layout: usize,
    xdat: usize,
    xbop: usize,
    kinds: BTreeMap<String, usize>,
    with_native: usize,
    stages: BTreeMap<HwStage, usize>,
    native_unreadable: BTreeMap<String, usize>,
    decoded: usize,
    instructions: usize,
    decode_failures: BTreeMap<&'static str, usize>,
    unnamed: BTreeMap<String, usize>,
}

impl Survey {
    fn scan_file(&mut self, path: &Path, size: u64, verbose: bool, disasm: bool) {
        if size > MAX_FILE {
            eprintln!("skipping large file {}", path.display());
            return;
        }
        let Ok(data) = std::fs::read(path) else {
            return;
        };
        let mut holds_shaders = false;
        for source in sources(&data) {
            let Some(bytes) = source.bytes() else {
                eprintln!("corrupt record {}{}", path.display(), source.label());
                continue;
            };
            let Ok(container) = Container::parse(&bytes) else {
                continue;
            };
            holds_shaders = true;
            let mut listing = Vec::new();
            let line = self.container(&container, disasm.then_some(&mut listing));
            if verbose {
                println!("{}{}: {line}", path.display(), source.label());
                for listed in &listing {
                    println!("{listed}");
                }
            }
        }
        self.files += usize::from(holds_shaders);
    }

    fn container(
        &mut self,
        container: &Container<'_>,
        listing: Option<&mut Vec<String>>,
    ) -> String {
        self.containers += 1;
        let Some(part) = container.part(FourCC::DXIL) else {
            return "no parsable DXIL program".to_owned();
        };
        self.with_dxil += 1;
        let native = self.native_code(part.data, listing);
        let mut line = match DxilProgram::parse(part.data) {
            Ok(program) => self.program(&program),
            Err(_) => "no parsable DXIL program".to_owned(),
        };
        line.push_str(&native);
        line
    }

    fn program(&mut self, program: &DxilProgram) -> String {
        let extras = program.xbox_extras();
        self.bitcode += 1;
        self.standard_layout += usize::from(program.is_standard_layout());
        self.xdat += usize::from(extras.xdat);
        self.xbop += usize::from(extras.xbop);
        let kind = format!("{:?}", program.kind);
        let (major, minor) = program.shader_model;
        let (bitcode, xdat, xbop) = (program.bitcode.len(), extras.xdat, extras.xbop);
        let line =
            format!("{kind} sm{major}.{minor} bitcode {bitcode} B, xdat {xdat}, xbop {xbop}");
        *self.kinds.entry(kind).or_default() += 1;
        line
    }

    fn native_code(&mut self, part: &[u8], mut listing: Option<&mut Vec<String>>) -> String {
        let programs = match native_programs(part) {
            Ok(programs) => programs,
            Err(error) => {
                let reason = error.to_string();
                let tail = format!(", native: {reason}");
                *self.native_unreadable.entry(reason).or_default() += 1;
                return tail;
            }
        };
        if programs.is_empty() {
            return String::new();
        }
        self.with_native += 1;
        let mut pieces = Vec::with_capacity(programs.len());
        for program in &programs {
            pieces.push(self.native_program(program, listing.as_deref_mut()));
        }
        format!(", native {}", pieces.join(" "))
    }

    fn native_program(
        &mut self,
        native: &NativeProgram,
        listing: Option<&mut Vec<String>>,
    ) -> String {
        *self.stages.entry(native.stage).or_default() += 1;
        let piece = format!("{:?} {} B", native.stage, native.code.len());
        let code = match gfx10::decode(&native.code) {
            Ok(code) => code,
            Err(error) => {
                let reason = match &error {
                    ShaderError::Isa { reason, .. } => *reason,
                    _ => "other",
                };
                *self.decode_failures.entry(reason).or_default() += 1;
                return format!("{piece} ({error})");
            }
        };
        self.decoded += 1;
        self.instructions += code.len();
        for unnamed in code.iter().filter(|i| !has_name(i)) {
            *self.unnamed.entry(opcode_key(unnamed)).or_default() += 1;
        }
        if let Some(listing) = listing {
            let key = code_key(&native.code);
            listing.push(format!(
                "    code {} B, FNV-1a {key:#018x}",
                native.code.len()
            ));
            for param in &native.layout {
                listing.push(format!("    {param:?}"));
            }
            for used in &native.used {
                listing.push(format!("    {used:?}"));
            }
            for instruction in &code {
                listing.push(render_instruction(instruction, native.wave64));
            }
        }
        piece
    }

    fn report(&self) -> String {
        let mut out = String::new();
        let found = format!("{} (in {} files)", self.containers, self.files);
        summary_row(&mut out, 0, "containers found", found);
        let parts = [
            ("with DXIL part", self.with_dxil),
            ("with LLVM bitcode", self.bitcode),
            ("PC-standard layout", self.standard_layout),
            ("XDAT prefix", self.xdat),
            ("xbop trailer", self.xbop),
        ];
        for (label, count) in parts {
            summary_row(&mut out, 1, label, count);
        }
        for (kind, count) in &self.kinds {
            summary_row(&mut out, 1, kind, count);
        }
        summary_row(&mut out, 1, "with native code", self.with_native);
        for (stage, count) in &self.stages {
            summary_row(&mut out, 2, &format!("{stage:?}"), count);
        }
        for (reason, count) in &self.native_unreadable {
            summary_row(
                &mut out,
                1,
                "native unreadable",
                format_args!("{count}: {reason}"),
            );
        }
        if self.with_native > 0 {
            let (decoded, instructions) = (self.decoded, self.instructions);
            let decoded = format!("{decoded} ({instructions} instructions)");
            summary_row(&mut out, 1, "decoded programs", decoded);
            for (reason, count) in &self.decode_failures {
                summary_row(
                    &mut out,
                    1,
                    "decode failed",
                    format_args!("{count}: {reason}"),
                );
            }
            let mut unnamed: Vec<_> = self.unnamed.iter().collect();
            unnamed.sort_by_key(|(_, count)| Reverse(**count));
            for (key, count) in unnamed.into_iter().take(UNNAMED_SHOWN) {
                summary_row(
                    &mut out,
                    1,
                    "opcode not in table",
                    format_args!("{key} x{count}"),
                );
            }
        }
        if self.containers == 0 {
            out.push_str("(none found: shaders may sit in compressed or encrypted archives)\n");
        }
        out
    }
}

fn summary_row(out: &mut String, depth: usize, label: &str, value: impl Display) {
    let indent = 2 * depth;
    let width = LABEL_WIDTH - indent;
    let _ = writeln!(out, "{:indent$}{label:<width$} {value}", "");
}

fn has_name(i: &Instruction) -> bool {
    i.name().is_some_and(|name| !name.is_empty())
}

fn opcode_key(i: &Instruction) -> String {
    format!("{:?} {:#x}", i.encoding, i.opcode)
}

fn render_instruction(i: &Instruction, wave64: bool) -> String {
    let words: Vec<String> = i.words.iter().map(|word| format!("{word:08X}")).collect();
    let text = if has_name(i) {
        i.text(wave64)
    } else {
        format!("<{}>", opcode_key(i))
    };
    format!(
        "    {:06x}: {:<WORDS_WIDTH$} {text}",
        i.offset,
        words.join(" ")
    )
}
