// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::{self, Display, Write as _};
use std::path::Path;

use super::Tally;
use super::program::{self, Comparison};
use kelvaroq_hle::modules::graphics::d3d12x::shader_replace;

const LABEL_WIDTH: usize = 13;
const RECIPROCALS_GAP: &str = "          ";

pub(super) fn print_validator(dll: &Path) {
    let mut out = Summary::default();
    out.row("validator", format_args!("{}", dll.display()));
    print!("{}", out.text);
}

pub(super) fn print(mut total: Tally, seeds: Option<u32>) {
    let replacements = shader_replace::counts();
    let compared = program::comparison();
    print!("{}", summary(&total, seeds, compared, replacements));
    total.lines.sort_unstable();
    for line in &total.lines {
        println!("{line}");
    }
    let mut reasons: Vec<_> = total.failed.iter().collect();
    reasons.sort_by_key(|(_, (count, _))| Reverse(*count));
    for (reason, (count, example)) in reasons {
        println!("  {count:>7}  {reason}  (e.g. {example})");
    }
}

#[derive(Default)]
struct Summary {
    text: String,
}

impl Summary {
    fn row(&mut self, label: &str, body: fmt::Arguments<'_>) {
        let _ = writeln!(self.text, "{label:<LABEL_WIDTH$}{body}");
    }

    fn line(&mut self, body: fmt::Arguments<'_>) {
        let _ = writeln!(self.text, "{body}");
    }
}

fn summary(t: &Tally, seeds: Option<u32>, compared: Comparison, replacements: [u64; 3]) -> String {
    let mut out = Summary::default();
    write_passes(&mut out, t);
    write_emission(&mut out, t);
    write_corrections(&mut out, t);
    if compared == Comparison::Execz {
        let [same, changed, unexplained, same_taken] = t.wave_skip_changed;
        out.row(
            "execz exact",
            format_args!(
                "{same} containers translated the same with and without the pass, {changed} \
                 changed ({unexplained} of them without a region taken), {same_taken} with a \
                 region taken and the same translation"
            ),
        );
    }
    if let Some(seeds) = seeds {
        write_exact(&mut out, t, seeds, compared);
    }
    let [_, refused, untranslated] = replacements;
    out.row(
        "replaced",
        format_args!(
            "{} programs by our own code; {refused} replacements refused, {untranslated} for \
             programs that do not translate",
            t.replaced
        ),
    );
    out.text
}

fn write_passes(out: &mut Summary, t: &Tally) {
    out.row(
        "containers",
        format_args!("{} ({} duplicates skipped)", t.containers, t.duplicates),
    );
    out.row(
        "programs",
        format_args!(
            "{} translated of {} ({} IR instructions)",
            t.translated, t.programs, t.instructions
        ),
    );
    out.row(
        "structured",
        format_args!(
            "{} of {} ({} vector instructions, {} guarded, {} on opaque masks; branches {} per \
             lane, {} uniform)",
            t.structured,
            t.translated,
            t.vector,
            t.guarded,
            t.opaque,
            t.lane_branches,
            t.uniform_branches
        ),
    );
    out.row(
        "resources",
        format_args!(
            "{} of {} tracked (descriptors {} loaded, {} built, {} constant; {} scalar accesses; \
             {} with a computed term)",
            t.tracked, t.translated, t.loaded, t.built, t.constant, t.scalar, t.dynamic
        ),
    );
    let untraced: usize = t.untraced_used.values().sum();
    out.line(format_args!(
        "  used-resource entries {}: {untraced} not traced {:?}; {} traced parameters not listed",
        t.used, t.untraced_used, t.unlisted
    ));
    out.row(
        "I/O",
        format_args!(
            "{} of {} vertex and pixel programs raised ({} interpolations, {} vertex values; \
             exports {:?}, {} still f16 pairs)",
            t.io_raised, t.io_programs, t.interpolated, t.vertex_values, t.exports, t.compressed
        ),
    );
}

fn write_emission(out: &mut Summary, t: &Tally) {
    let stages = [
        (
            "DXIL",
            "vertex and pixel",
            [t.emitted, t.emit_programs, t.validated, t.pipelines],
        ),
        (
            "",
            "compute",
            [t.cs_emitted, t.cs_programs, t.cs_validated, t.cs_pipelines],
        ),
        (
            "",
            "mesh",
            [t.ms_emitted, t.ms_programs, t.ms_validated, t.ms_pipelines],
        ),
    ];
    for (label, kind, [emitted, programs, validated, pipelines]) in stages {
        out.row(
            label,
            format_args!(
                "{emitted} emitted of {programs} {kind} programs; {validated} validated, \
                 {pipelines} pipelines"
            ),
        );
    }
    let [per_quad, past] = t.live_quad_kills;
    out.row(
        "live quads",
        format_args!(
            "{} pixel programs whose killed lanes go on with their quad ({per_quad} kills a quad \
             without a live lane leaves at, {past} every lane goes on past; listed with --list); \
             {} translated with them leaving at the kill, as before",
            t.live_quads, t.live_quads_before
        ),
    );
    let [made, left_out] = t.lds_meetings;
    out.row(
        "LDS meetings",
        format_args!(
            "{} compute programs whose console waves are two host waves meeting around their LDS \
             accesses: {made} meetings made, {left_out} left out where no LDS write lies since \
             they met (listed with --list)",
            t.lds_split
        ),
    );
}

fn write_corrections(out: &mut Summary, t: &Tally) {
    out.row(
        "fixes",
        format_args!(
            "{} (programs each correction of the recompilation group acted in; listed with \
             --list)",
            joined(&t.fired, "none acted")
        ),
    );
    let [
        forms,
        f16,
        op_sel,
        omod,
        clamp,
        abs_neg,
        high,
        firsts,
        read,
        read_in,
        kept,
        kept_in,
    ] = t.halves;
    out.row(
        "halves",
        format_args!(
            "{forms} interpolation instructions in pixel programs: {f16} 16-bit ({op_sel} with \
             op_sel, {omod} omod, {clamp} clamp, {abs_neg} abs or neg; {high} of a high half); \
             {firsts} first halves, {read} read as data, in {read_in} programs; {kept} 16-bit \
             second halves into their sum's register, in {kept_in} programs (listed with --list)"
        ),
    );
    let [reciprocals, rounded, rounded_in] = t.reciprocals;
    out.row(
        "reciprocals",
        format_args!(
            "{reciprocals} v_rcp_f32 in the programs; {rounded} rounded to nearest where a \
             rounding to a whole number{RECIPROCALS_GAP}reads them soon after, in {rounded_in} \
             programs (listed with --list)"
        ),
    );
    let [programs, regions, loads] = t.wave_skip;
    out.row(
        "execz skips",
        format_args!(
            "{regions} EXECZ regions whose {loads} scalar loads go in front of the branch, in \
             {programs} programs; refused {} (listed with --list)",
            joined(&t.wave_skip_refused, "none")
        ),
    );
}

fn write_exact(out: &mut Summary, t: &Tally, seeds: u32, compared: Comparison) {
    let lot = match compared {
        Comparison::Flow => "the passes over the branches (KELVAROQ_SHADER_FLOW)",
        Comparison::MeshOutputs => {
            "the mesh outputs stored where made (KELVAROQ_MESH_EARLY_OUTPUTS)"
        }
        Comparison::ExactLot | Comparison::Execz => "the exact lot",
        Comparison::WideTiles => "the widened tile word (KELVAROQ_WIDE_TILES)",
    };
    let changed_into = if compared == Comparison::WideTiles {
        "programs proven over every input".to_owned()
    } else {
        format!("equal ones over {seeds} seeds")
    };
    let [same, neither, equal, different, unchecked] = t.exact_counts;
    out.row(
        "exact",
        format_args!(
            "{same} programs {lot} leaves byte for byte ({neither} of them translate neither \
             way), {equal} it changes into {changed_into}, {different} into different ones, \
             {unchecked} not checked (listed with --list)"
        ),
    );
    let [
        [blocks_a, branches_a, insts_a],
        [blocks_b, branches_b, insts_b],
    ] = t.exact_shapes;
    out.row(
        "",
        format_args!(
            "written without: {blocks_a} blocks, {branches_a} branches, {insts_a} instructions; \
             with: {blocks_b} blocks, {branches_b} branches, {insts_b} instructions"
        ),
    );
    if compared == Comparison::MeshOutputs {
        let [programs, stored, exported, alive_a, alive_b, more_cells] = t.exact_mesh;
        out.row(
            "",
            format_args!(
                "mesh: {stored} of {exported} output channels stored where made, in {programs} \
                 programs; most dwords alive at once, summed: {alive_a} without, {alive_b} with; \
                 {more_cells} cells written with that are not without"
            ),
        );
    }
    if let Some(example) = &t.exact_example {
        out.line(format_args!("  e.g. {example}"));
    }
}

fn joined<K: Display>(counts: &BTreeMap<K, usize>, empty: &str) -> String {
    if counts.is_empty() {
        return empty.to_owned();
    }
    let entries: Vec<String> = counts.iter().map(|(key, n)| format!("{key} {n}")).collect();
    entries.join(", ")
}
