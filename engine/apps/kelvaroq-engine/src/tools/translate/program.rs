// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use kelvaroq_shader::emit::exact_check::{self, MeshNote, Verdict};
use kelvaroq_shader::emit::{self, HostShader};
use kelvaroq_shader::io::{self, Io};
use kelvaroq_shader::resource::{self, Resources};
use kelvaroq_shader::structure::{self, Structured};
use kelvaroq_shader::{Container, HwStage, NativeProgram, ShaderError, ir, spill};

use super::Tally;
use super::checks::{Checks, check};
use super::counts::{Accumulate, Step};
use super::{execz, psv};
use kelvaroq_hle::modules::graphics::d3d12x::shader_replace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Comparison {
    ExactLot,
    Flow,
    MeshOutputs,
    Execz,
    WideTiles,
}

type Compare =
    fn(&Container<'_>, &NativeProgram, &ir::Program, &Structured, &Io, &Resources, u32) -> Verdict;

pub(super) fn comparison() -> Comparison {
    static PICKED: OnceLock<Comparison> = OnceLock::new();
    *PICKED.get_or_init(|| {
        let value = std::env::var("KELVAROQ_EXACT_OF").unwrap_or_default();
        match value.trim() {
            "flow" => Comparison::Flow,
            "mesh" => Comparison::MeshOutputs,
            "execz" => Comparison::Execz,
            "wide_tiles" => Comparison::WideTiles,
            _ => Comparison::ExactLot,
        }
    })
}

fn check_wide_tiles(
    c: &Container<'_>,
    native: &NativeProgram,
    _: &ir::Program,
    _: &Structured,
    _: &Io,
    _: &Resources,
    _: u32,
) -> Verdict {
    exact_check::check_wide_tiles(c.raw, native)
}

struct Subject<'a> {
    container: &'a Container<'a>,
    hash: &'a str,
    native: &'a NativeProgram,
    site: &'a dyn Fn() -> String,
}

impl Subject<'_> {
    fn label(&self) -> String {
        format!("{} {:?}", (self.site)(), self.native.stage)
    }
}

struct Analysed<'p> {
    program: &'p ir::Program,
    structured: Structured,
    resources: Resources,
    io: Io,
}

pub(super) fn translate_all(
    container: &Container<'_>,
    hash: &str,
    programs: &[NativeProgram],
    site: &dyn Fn() -> String,
    t: &mut Tally,
    checks: &mut Checks,
) {
    for native in programs {
        let subject = Subject {
            container,
            hash,
            native,
            site,
        };
        let mut first = t.fresh();
        if translate_one(&subject, &mut first, checks) || !has_live_quads(native) {
            t.merge(first);
            continue;
        }
        let mut again = t.fresh();
        if structure::without_live_quads(|| translate_one(&subject, &mut again, checks)) {
            again.live_quads_before += 1;
            if again.list {
                again.lines.push(format!(
                    "{}  killed lanes leave at the kill, as before (going on with their quad: {})",
                    subject.label(),
                    first_refusal(&first)
                ));
            }
        }
        t.merge(again);
    }
}

fn has_live_quads(native: &NativeProgram) -> bool {
    spill::build(native).is_ok_and(|program| !structure::live_quad_sources(&program).is_empty())
}

fn first_refusal(first: &Tally) -> String {
    let Some((reason, (_, example))) = first.failed.first_key_value() else {
        return String::new();
    };
    let offset = example.rfind(" at 0x").map_or("", |at| &example[at..]);
    format!("{reason}{offset}")
}

fn translate_one(s: &Subject<'_>, t: &mut Tally, checks: &mut Checks) -> bool {
    let _zone = kelvaroq_tracy::zone!("translate program", "{:?}", s.native.stage);
    t.programs += 1;
    if t.list
        && let Some(name) = psv::entry_point(s.container)
    {
        t.lines.push(format!("{}  entry {name}", s.label()));
    }
    execz::count_regions(s.native, t, &|| s.label());
    let emitted = match spill::build(s.native) {
        Ok(program) => translate_built(s, program, t, checks),
        Err(ShaderError::Unsupported { what, .. }) => {
            t.fail(format!("unsupported: {what}"), || s.label());
            false
        }
        Err(error) => {
            t.fail(error.to_string(), || s.label());
            false
        }
    };
    if !emitted {
        replace_untranslated(s, t, checks);
    }
    emitted
}

fn translate_built(
    s: &Subject<'_>,
    program: ir::Program,
    t: &mut Tally,
    checks: &mut Checks,
) -> bool {
    let program = emit::sites::substituted(s.container, s.native, &program).unwrap_or(program);
    let stage = s.native.stage;
    t.translated += 1;
    t.instructions += program
        .blocks
        .iter()
        .map(|block| block.insts.len())
        .sum::<usize>();
    count_reciprocals(s, &program, t);
    if stage == HwStage::Ps {
        t.count_halves(&program, &|| s.label());
    }
    let structured = structure::structure(&program);
    let tracked = resource::track(&program, &s.native.layout, stage, structured.as_ref().ok());
    let resources = match tracked {
        Ok(resources) => {
            t.count_resources(s.native, &resources);
            Some(resources)
        }
        Err(error) => {
            refuse(s, t, "resources", error);
            None
        }
    };
    let io = raise_io(s, &program, t);
    let structured = match structured {
        Ok(structured) => {
            t.count_structure(&program, &structured);
            Some(structured)
        }
        Err(error) => {
            t.fail(structure_refusal(error), || s.label());
            None
        }
    };
    let (Some(resources), Some(io), Some(structured)) = (resources, io, structured) else {
        return false;
    };
    let analysed = Analysed {
        program: &program,
        structured,
        resources,
        io,
    };
    emit_program(s, &analysed, t, checks)
}

fn count_reciprocals(s: &Subject<'_>, program: &ir::Program, t: &mut Tally) {
    let [reciprocals, rounded] = emit::reciprocal_census(program);
    t.reciprocals[0] += reciprocals as usize;
    t.reciprocals[1] += rounded as usize;
    t.reciprocals[2] += usize::from(rounded > 0);
    if t.list && rounded > 0 {
        let label = s.label();
        let line = format!("{label}  reciprocals: {reciprocals}, {rounded} rounded to nearest");
        t.lines.push(line);
    }
}

fn raise_io(s: &Subject<'_>, program: &ir::Program, t: &mut Tally) -> Option<Io> {
    let graphics = matches!(s.native.stage, HwStage::Vs | HwStage::Ps);
    if !graphics && !matches!(s.native.stage, HwStage::Cs | HwStage::Ms) {
        return None;
    }
    t.io_programs += usize::from(graphics);
    match io::raise(program, s.native) {
        Ok(io) => {
            if graphics {
                t.count_io(&io);
            }
            Some(io)
        }
        Err(error) => {
            refuse(s, t, "I/O", error);
            None
        }
    }
}

fn refuse(s: &Subject<'_>, t: &mut Tally, pass: &str, error: ShaderError) {
    match error {
        ShaderError::Unsupported { offset, what } => {
            let at = move || format!("{} at {offset:#x}", s.label());
            t.fail(format!("{pass}: {what}"), at);
        }
        error => t.fail(error.to_string(), || s.label()),
    }
}

fn structure_refusal(error: ShaderError) -> String {
    match error {
        ShaderError::Unsupported { what, .. } => format!("structure: {what}"),
        ShaderError::Isa { reason, .. } => format!("structure: {reason}"),
        error => error.to_string(),
    }
}

fn emit_program(s: &Subject<'_>, a: &Analysed<'_>, t: &mut Tally, checks: &mut Checks) -> bool {
    t.bump(s.native.stage, Step::Program);
    emit::take_fired();
    let emitted = emit::emit(
        s.container,
        s.native,
        a.program,
        &a.structured,
        &a.io,
        &a.resources,
    );
    let emitted = match emitted {
        Ok(shader)
            if shader_replace::stage_name(shader.stage)
                .is_some_and(|stage| shader_replace::needs_lists_form(s.hash, stage, &shader)) =>
        {
            emit::take_fired();
            emit::with_lists_only(|| {
                emit::emit(
                    s.container,
                    s.native,
                    a.program,
                    &a.structured,
                    &a.io,
                    &a.resources,
                )
            })
        }
        other => other,
    };
    count_fired(s, t);
    let translated = match emitted {
        Ok(shader) => {
            finish_emitted(s, shader, t, checks);
            true
        }
        Err(ShaderError::Unsupported { offset, what }) => {
            let at = || format!("{} at {offset:#x}", s.label());
            t.fail(format!("emit: {what}"), at);
            false
        }
        Err(error) => {
            t.fail(format!("emit: {error}"), || s.label());
            false
        }
    };
    if let Some(seeds) = t.exact {
        compare_exact(s, a, seeds, translated, t);
    }
    translated
}

fn compare_exact(s: &Subject<'_>, a: &Analysed<'_>, seeds: u32, translated: bool, t: &mut Tally) {
    emit::take_fired();
    exact_check::take_shapes();
    let compare: Compare = match comparison() {
        Comparison::Flow => exact_check::check_flow,
        Comparison::MeshOutputs => exact_check::check_mesh_outputs,
        Comparison::ExactLot | Comparison::Execz => exact_check::check,
        Comparison::WideTiles => check_wide_tiles,
    };
    let (structured, io, resources) = (&a.structured, &a.io, &a.resources);
    let verdict = compare(
        s.container,
        s.native,
        a.program,
        structured,
        io,
        resources,
        seeds,
    );
    if let Some(note) = exact_check::take_mesh_note() {
        count_mesh_note(s, note, t);
    }
    emit::take_fired();
    t.exact_shapes.accumulate(exact_check::take_shapes());
    count_exact(s, verdict, translated, t);
}

fn count_mesh_note(s: &Subject<'_>, note: MeshNote, t: &mut Tally) {
    let MeshNote {
        channels: [stored, exported],
        peak: [without, with],
        more_cells,
    } = note;
    let found = [
        1,
        u64::from(stored),
        u64::from(exported),
        u64::from(without),
        u64::from(with),
        more_cells,
    ];
    t.exact_mesh.accumulate(found);
    if t.list {
        t.lines.push(format!(
            "{}  mesh outputs: {stored}/{exported} channels where made, most dwords alive \
             {without} -> {with}, {more_cells} cells only with",
            s.label()
        ));
    }
}

fn count_fired(s: &Subject<'_>, t: &mut Tally) {
    let fired = emit::take_fired();
    for &tag in &fired {
        *t.fired.entry(tag).or_default() += 1;
    }
    if t.list && !fired.is_empty() {
        t.lines
            .push(format!("{}  fixes acted: {}", s.label(), fired.join(" ")));
    }
}

fn finish_emitted(s: &Subject<'_>, mut shader: HostShader, t: &mut Tally, checks: &mut Checks) {
    t.bump(s.native.stage, Step::Emitted);
    let [per_quad, past] = emit::live_quads_lowered();
    if per_quad + past > 0 {
        t.live_quads += 1;
        t.live_quad_kills[0] += per_quad as usize;
        t.live_quad_kills[1] += past as usize;
        if t.list {
            t.lines.push(format!(
                "{}  killed lanes go on with their quad: {per_quad} kills a quad without a live \
                 lane leaves at, {past} every lane goes on past",
                s.label()
            ));
        }
    }
    let [made, left_out] = shader.lds_meetings;
    if made + left_out > 0 {
        t.lds_split += 1;
        t.lds_meetings[0] += made as usize;
        t.lds_meetings[1] += left_out as usize;
        if t.list {
            let label = s.label();
            t.lines.push(format!(
                "{label}  LDS meetings: {made} made, {left_out} left out"
            ));
        }
    }
    if let Some(stage) = shader_replace::stage_name(shader.stage)
        && let Some(file) = shader_replace::apply(s.hash, stage, &mut shader)
    {
        t.replaced += 1;
        if t.list {
            t.lines
                .push(format!("{}  replaced by {}", s.label(), file.display()));
        }
    }
    check(shader, t, checks, &|| s.label());
}

fn replace_untranslated(s: &Subject<'_>, t: &mut Tally, checks: &mut Checks) {
    let Some(stage) = shader_replace::stage_name(s.native.stage) else {
        return;
    };
    let replacement =
        shader_replace::without_translation(s.hash, stage, s.native).and_then(|mut shader| {
            let file = shader_replace::apply(s.hash, stage, &mut shader)?;
            Some((shader, file))
        });
    let Some((shader, file)) = replacement else {
        shader_replace::untranslated(s.hash, stage);
        return;
    };
    t.replaced += 1;
    if t.list {
        let label = s.label();
        t.lines.push(format!(
            "{label}  replaced without a translation by {}",
            file.display()
        ));
    }
    check(shader, t, checks, &|| s.label());
}

fn count_exact(s: &Subject<'_>, verdict: Verdict, translated: bool, t: &mut Tally) {
    let notable = matches!(verdict, Verdict::Differs { .. } | Verdict::Failed(_));
    let (slot, text) = match verdict {
        Verdict::Same => {
            t.exact_counts[1] += usize::from(!translated);
            (0, "same".to_owned())
        }
        Verdict::Equal { seeds } => (2, format!("equal over {seeds} seeds")),
        Verdict::Differs { seed, first } => (3, format!("DIFFERS seed {seed}: {first}")),
        Verdict::Failed(why) => (4, format!("FAILED: {why}")),
        Verdict::Proven(how) => (2, format!("proven: {how}")),
    };
    t.exact_counts[slot] += 1;
    let example = notable && t.exact_example.is_none();
    if !example && !t.list {
        return;
    }
    let line = format!("{}  exact: {text}", s.label());
    if example {
        t.exact_example = Some(line.clone());
    }
    if t.list {
        t.lines.push(line);
    }
}
