// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};
use std::path::Path;

use anyhow::{Context, Result};
use kelvaroq_image::import_lib::ImportLib;
use kelvaroq_image::offsets::dll_flags::{
    APPCONTAINER, DYNAMIC_BASE, FORCE_INTEGRITY, GUARD_CF, HIGH_ENTROPY_VA, NX_COMPAT,
};
use kelvaroq_image::{Export, Image, ImportRef, ImportedDll};

const LABEL_WIDTH: usize = 15;
const NAMED_FLAGS: [u16; 6] = [
    HIGH_ENTROPY_VA,
    DYNAMIC_BASE,
    FORCE_INTEGRITY,
    NX_COMPAT,
    APPCONTAINER,
    GUARD_CF,
];
const FLAG_NAMES: [&str; 6] = [
    "high-entropy-va",
    "dynamic-base",
    "force-integrity",
    "nx",
    "appcontainer",
    "cfg",
];

pub fn run(file: &Path, list_imports: bool, list_exports: bool) -> Result<()> {
    let bytes = read(file)?;
    let image = Image::parse(&bytes).with_context(|| format!("parsing {}", file.display()))?;
    let mut text = Description::default();
    text.field("file", file.display());
    text.field("blake3", blake3::hash(&bytes).to_hex());
    if let Some(pdb) = &image.codeview {
        let key = pdb.symbol_key();
        text.field("pdb", format_args!("{}  (key {key})", pdb.pdb_path));
    }
    text.field("kind", if image.is_dll() { "dll" } else { "exe" });
    let subsystem = image.subsystem_name();
    text.field(
        "subsystem",
        format_args!("{} ({subsystem})", image.subsystem),
    );
    let (base, size) = (image.image_base, image.size_of_image);
    text.field("image base", format_args!("{base:#x}  size {size:#x}"));
    text.field("entry rva", format_args!("{:#x}", image.entry_rva));
    let (reserve, commit) = (image.stack_reserve, image.stack_commit);
    text.field(
        "stack",
        format_args!("reserve {reserve:#x} commit {commit:#x}"),
    );
    let dll_flags = image.dll_characteristics;
    text.field(
        "dll flags",
        format_args!("{dll_flags:#06x}{}", flag_names(dll_flags)),
    );
    let relocations = yes_or_no(image.has_relocations);
    let exceptions = yes_or_no(image.has_exception_table);
    let load_config = yes_or_no(image.has_load_config);
    text.field(
        "relocations",
        format_args!("{relocations}   exception table {exceptions}   load config {load_config}"),
    );
    if let Some(tls) = &image.tls {
        text.field(
            "tls",
            format_args!("{} callback(s)", tls.callback_rvas.len()),
        );
    }
    text.blank();
    text.line("sections");
    for section in &image.sections {
        let (rva, vsize) = (section.rva, section.virtual_size);
        let (raw, flags) = (section.file_size, section.characteristics);
        text.line(format_args!(
            "  {:<8} rva {rva:#010x} vsize {vsize:#010x} raw {raw:#010x} flags {flags:#010x}",
            section.name
        ));
    }
    text.blank();
    let (functions, dlls) = (image.import_count(), image.imports.len());
    text.field(
        "imports",
        format_args!("{functions} functions from {dlls} DLLs"),
    );
    text.import_table(&image.imports, list_imports);
    if !image.delay_imports.is_empty() {
        text.blank();
        text.line("delay-load imports");
        text.import_table(&image.delay_imports, list_imports);
    }
    text.blank();
    text.field("exports", image.exports.len());
    if list_exports {
        for export in &image.exports {
            text.export(export);
        }
    }
    print!("{}", text.0);
    Ok(())
}

pub fn lib_exports(lib: &Path, list: bool) -> Result<()> {
    let bytes = read(lib)?;
    let library = ImportLib::parse(&bytes).with_context(|| format!("parsing {}", lib.display()))?;
    let mut by_dll: BTreeMap<String, Vec<&ImportRef>> = BTreeMap::new();
    for declared in &library.imports {
        let dll = declared.dll.to_ascii_lowercase();
        by_dll.entry(dll).or_default().push(&declared.export);
    }
    let mut text = Description::default();
    let (declared, others) = (library.imports.len(), library.other_members);
    text.line(format_args!(
        "{declared} exports from {} DLLs ({others} other members)",
        by_dll.len()
    ));
    for (dll, exports) in &by_dll {
        text.line(format_args!("{dll:<60} {:>5}", exports.len()));
        if list {
            for export in exports {
                text.line(format_args!("    {export}"));
            }
        }
    }
    print!("{}", text.0);
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("reading {}", path.display()))
}

fn flag_names(flags: u16) -> String {
    let set: Vec<&str> = NAMED_FLAGS
        .iter()
        .zip(FLAG_NAMES)
        .filter(|&(&bit, _)| flags & bit != 0)
        .map(|(_, name)| name)
        .collect();
    if set.is_empty() {
        String::new()
    } else {
        format!("  ({})", set.join(", "))
    }
}

fn yes_or_no(present: bool) -> &'static str {
    if present { "yes" } else { "no" }
}

#[derive(Default)]
struct Description(String);

impl Description {
    fn field(&mut self, label: &str, value: impl Display) {
        let _ = writeln!(self.0, "{label:<LABEL_WIDTH$}{value}");
    }

    fn line(&mut self, text: impl Display) {
        let _ = writeln!(self.0, "{text}");
    }

    fn blank(&mut self) {
        self.0.push('\n');
    }

    fn import_table(&mut self, dlls: &[ImportedDll], list: bool) {
        for dll in dlls {
            self.line(format_args!("  {:<48} {:>5}", dll.dll, dll.entries.len()));
            if list {
                for slot in &dll.entries {
                    self.line(format_args!("      {}", slot.symbol));
                }
            }
        }
    }

    fn export(&mut self, export: &Export) {
        let name = export.name.as_deref().unwrap_or("(by ordinal)");
        let ordinal = export.ordinal;
        match (&export.forward, export.rva) {
            (Some(target), _) => self.line(format_args!("  {ordinal:>5}  {name} -> {target}")),
            (None, Some(rva)) => self.line(format_args!("  {ordinal:>5}  {name}  {rva:#x}")),
            (None, None) => self.line(format_args!("  {ordinal:>5}  {name}")),
        }
    }
}
