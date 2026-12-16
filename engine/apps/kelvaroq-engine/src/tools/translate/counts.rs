// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};

use kelvaroq_shader::emit::StaticSampler;
use kelvaroq_shader::io::{self, Interp, Io, Target};
use kelvaroq_shader::ir::{self, Reg};
use kelvaroq_shader::resource::{CODE, Resources, Role, Source};
use kelvaroq_shader::structure::{Atom, LaneExit, Structured};
use kelvaroq_shader::{HwStage, NativeProgram, RootType};

use super::Tally;

#[derive(Clone, Copy)]
pub(super) enum Step {
    Program,
    Emitted,
    Validated,
    Pipeline,
}

impl Tally {
    pub(super) fn fresh(&self) -> Tally {
        Tally {
            list: self.list,
            exact: self.exact,
            ..Tally::default()
        }
    }

    pub(super) fn bump(&mut self, stage: HwStage, step: Step) {
        let [program, emitted, validated, pipeline] = match stage {
            HwStage::Cs => [
                &mut self.cs_programs,
                &mut self.cs_emitted,
                &mut self.cs_validated,
                &mut self.cs_pipelines,
            ],
            HwStage::Ms => [
                &mut self.ms_programs,
                &mut self.ms_emitted,
                &mut self.ms_validated,
                &mut self.ms_pipelines,
            ],
            _ => [
                &mut self.emit_programs,
                &mut self.emitted,
                &mut self.validated,
                &mut self.pipelines,
            ],
        };
        let counter = match step {
            Step::Program => program,
            Step::Emitted => emitted,
            Step::Validated => validated,
            Step::Pipeline => pipeline,
        };
        *counter += 1;
    }

    pub(super) fn count_structure(&mut self, program: &ir::Program, structured: &Structured) {
        let bools = &structured.bools;
        self.structured += 1;
        for (block, guards) in program.blocks.iter().zip(&structured.guards) {
            let vector = block
                .insts
                .iter()
                .filter(|inst| inst.read(Reg::S(ir::EXEC)).is_some());
            self.vector += vector.count();
            for &guard in guards.iter().flatten() {
                let atoms = bools.support(guard);
                let opaque = atoms.iter().any(|atom| matches!(atom, Atom::Opaque(..)));
                self.guarded += 1;
                self.opaque += usize::from(opaque);
            }
        }
        for exit in &structured.exits {
            let LaneExit::Branch { when, .. } = *exit else {
                continue;
            };
            let atoms = bools.support(when);
            if atoms.iter().all(|atom| matches!(atom, Atom::Uniform(_))) {
                self.uniform_branches += 1;
            } else {
                self.lane_branches += 1;
            }
        }
    }

    pub(super) fn count_io(&mut self, io: &Io) {
        self.io_raised += 1;
        for (_, interp) in &io.interps {
            match interp {
                Interp::Vertex { .. } => self.vertex_values += 1,
                Interp::Interpolated { .. } | Interp::Weighted { .. } => self.interpolated += 1,
            }
        }
        for export in &io.exports {
            *self.exports.entry(export_kind(export.target)).or_default() += 1;
            self.compressed += usize::from(export.compressed);
        }
    }

    pub(super) fn count_resources(&mut self, native: &NativeProgram, resources: &Resources) {
        self.tracked += 1;
        self.scalar += resources.scalar.len();
        let computed = resources
            .scalar
            .iter()
            .filter(|(_, address)| address.dynamic.is_some());
        self.dynamic += computed.count();
        let mut traced = BTreeSet::new();
        let mut samplers: Vec<StaticSampler> = Vec::new();
        for descriptor in &resources.descriptors {
            for leaf in descriptor.source.leaves() {
                let address = match leaf {
                    Source::Loaded { load, .. } | Source::Fetched { load, .. } => {
                        self.loaded += 1;
                        let access = resources.scalar.iter().find(|(site, _)| site == load);
                        access.map(|(_, address)| address)
                    }
                    Source::Built { address, .. } => {
                        self.built += 1;
                        self.dynamic += usize::from(address.dynamic.is_some());
                        Some(address)
                    }
                    Source::Constant(words) => {
                        self.constant += 1;
                        if descriptor.role == Role::Sampler
                            && let Some(&first) = words.first_chunk::<4>()
                        {
                            let sampler = StaticSampler::from_words(first);
                            if !samplers.contains(&sampler) {
                                samplers.push(sampler);
                            }
                        }
                        None
                    }
                    Source::Phi { .. }
                    | Source::Select { .. }
                    | Source::Lanes { .. }
                    | Source::LanePhi { .. } => {
                        unreachable!("descriptor leaves hold no choice")
                    }
                };
                let param = address.filter(|address| address.param != CODE);
                if let Some(entry) = param.and_then(|address| native.layout.get(address.param))
                    && !matches!(entry.root, RootType::ResourceHeap | RootType::SamplerHeap)
                {
                    traced.insert(entry.user_data);
                }
            }
        }
        for &(_, param, _) in &resources.params {
            if let Some(entry) = native.layout.get(param)
                && entry.root == RootType::Constants
            {
                traced.insert(entry.user_data);
            }
        }
        self.used += native.used.len();
        let immediate = native
            .used
            .iter()
            .filter(|used| used.root == RootType::ImmediateSampler);
        let samplers_match = !samplers.is_empty() && samplers.len() <= immediate.count();
        for used in &native.used {
            let accounted = if used.root == RootType::ImmediateSampler {
                samplers_match
            } else {
                traced.contains(&used.user_data)
            };
            if !accounted {
                let key = format!("{:?} via {:?}", used.kind, used.root);
                *self.untraced_used.entry(key).or_default() += 1;
            }
        }
        let named = |dword: &&u8| native.used.iter().any(|used| used.user_data == **dword);
        self.unlisted += traced.iter().filter(|dword| !named(dword)).count();
    }

    pub(super) fn count_halves(&mut self, program: &ir::Program, label: &dyn Fn() -> String) {
        let census = io::halves_census(program);
        let reads = census.read.len();
        let found = [
            census.forms,
            census.f16,
            census.f16_opsel,
            census.f16_omod,
            census.f16_clamp,
            census.f16_abs_neg,
            census.f16_high,
            census.firsts,
            reads,
            usize::from(reads > 0),
            census.kept,
            usize::from(census.kept > 0),
        ];
        self.halves.accumulate(found);
        let modifiers = census.f16_opsel + census.f16_omod + census.f16_clamp + census.f16_abs_neg;
        if !self.list || reads + modifiers + census.kept == 0 {
            return;
        }
        let mut read = Vec::with_capacity(reads);
        for ((block, index), names) in &census.read {
            let offset = program.blocks[*block].insts[*index].machine.offset;
            read.push(format!("{offset:#x} by {}", names.join(" ")));
        }
        self.lines.push(format!(
            "{}  halves: {} forms, {} 16-bit (op_sel {}, omod {}, clamp {}, abs/neg {}, \
             high {}), {} first, read as data: [{}]; {} second halves into their sum's \
             register, read by [{}]",
            label(),
            census.forms,
            census.f16,
            census.f16_opsel,
            census.f16_omod,
            census.f16_clamp,
            census.f16_abs_neg,
            census.f16_high,
            census.firsts,
            read.join("; "),
            census.kept,
            census.kept_readers.join(" "),
        ));
    }

    pub(super) fn merge(&mut self, other: Tally) {
        let Tally {
            containers,
            duplicates,
            programs,
            translated,
            instructions,
            structured,
            vector,
            guarded,
            opaque,
            lane_branches,
            uniform_branches,
            tracked,
            loaded,
            built,
            constant,
            dynamic,
            scalar,
            used,
            untraced_used,
            unlisted,
            io_programs,
            io_raised,
            interpolated,
            vertex_values,
            exports,
            compressed,
            emit_programs,
            emitted,
            validated,
            pipelines,
            cs_programs,
            cs_emitted,
            cs_validated,
            cs_pipelines,
            ms_programs,
            ms_emitted,
            ms_validated,
            ms_pipelines,
            replaced,
            live_quads,
            live_quad_kills,
            live_quads_before,
            lds_split,
            lds_meetings,
            halves,
            failed,
            fired,
            list: _,
            lines,
            exact: _,
            exact_counts,
            exact_example,
            reciprocals,
            exact_shapes,
            exact_mesh,
            wave_skip,
            wave_skip_refused,
            wave_skip_changed,
        } = other;
        self.containers.accumulate(containers);
        self.duplicates.accumulate(duplicates);
        self.programs.accumulate(programs);
        self.translated.accumulate(translated);
        self.instructions.accumulate(instructions);
        self.structured.accumulate(structured);
        self.vector.accumulate(vector);
        self.guarded.accumulate(guarded);
        self.opaque.accumulate(opaque);
        self.lane_branches.accumulate(lane_branches);
        self.uniform_branches.accumulate(uniform_branches);
        self.tracked.accumulate(tracked);
        self.loaded.accumulate(loaded);
        self.built.accumulate(built);
        self.constant.accumulate(constant);
        self.dynamic.accumulate(dynamic);
        self.scalar.accumulate(scalar);
        self.used.accumulate(used);
        self.untraced_used.accumulate(untraced_used);
        self.unlisted.accumulate(unlisted);
        self.io_programs.accumulate(io_programs);
        self.io_raised.accumulate(io_raised);
        self.interpolated.accumulate(interpolated);
        self.vertex_values.accumulate(vertex_values);
        self.exports.accumulate(exports);
        self.compressed.accumulate(compressed);
        self.emit_programs.accumulate(emit_programs);
        self.emitted.accumulate(emitted);
        self.validated.accumulate(validated);
        self.pipelines.accumulate(pipelines);
        self.cs_programs.accumulate(cs_programs);
        self.cs_emitted.accumulate(cs_emitted);
        self.cs_validated.accumulate(cs_validated);
        self.cs_pipelines.accumulate(cs_pipelines);
        self.ms_programs.accumulate(ms_programs);
        self.ms_emitted.accumulate(ms_emitted);
        self.ms_validated.accumulate(ms_validated);
        self.ms_pipelines.accumulate(ms_pipelines);
        self.replaced.accumulate(replaced);
        self.live_quads.accumulate(live_quads);
        self.live_quad_kills.accumulate(live_quad_kills);
        self.live_quads_before.accumulate(live_quads_before);
        self.lds_split.accumulate(lds_split);
        self.lds_meetings.accumulate(lds_meetings);
        self.halves.accumulate(halves);
        self.fired.accumulate(fired);
        self.exact_counts.accumulate(exact_counts);
        self.exact_shapes.accumulate(exact_shapes);
        self.exact_mesh.accumulate(exact_mesh);
        self.reciprocals.accumulate(reciprocals);
        self.wave_skip.accumulate(wave_skip);
        self.wave_skip_refused.accumulate(wave_skip_refused);
        self.wave_skip_changed.accumulate(wave_skip_changed);
        for (reason, (count, example)) in failed {
            self.failed.entry(reason).or_insert((0, example)).0 += count;
        }
        self.lines.extend(lines);
        if self.exact_example.is_none() {
            self.exact_example = exact_example;
        }
    }
}

pub(super) trait Accumulate {
    fn accumulate(&mut self, other: Self);
}

impl Accumulate for usize {
    fn accumulate(&mut self, other: usize) {
        *self += other;
    }
}

impl Accumulate for u64 {
    fn accumulate(&mut self, other: u64) {
        *self += other;
    }
}

impl<T: Accumulate, const N: usize> Accumulate for [T; N] {
    fn accumulate(&mut self, other: Self) {
        for (total, count) in self.iter_mut().zip(other) {
            total.accumulate(count);
        }
    }
}

impl<K: Ord> Accumulate for BTreeMap<K, usize> {
    fn accumulate(&mut self, other: Self) {
        for (key, count) in other {
            *self.entry(key).or_default() += count;
        }
    }
}

fn export_kind(target: Target) -> &'static str {
    match target {
        Target::Color(_) => "color",
        Target::Depth => "depth",
        Target::Null => "null",
        Target::Position(_) => "position",
        Target::Param { .. } => "param",
        Target::Unread => "unread param",
        Target::Primitive => "primitive",
        Target::PrimitiveParam { .. } => "primitive param",
    }
}
