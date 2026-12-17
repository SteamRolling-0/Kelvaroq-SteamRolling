// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::bitcode::{Md, Module, Ty, V, lds_cas, opt};
use super::super::container::{self, Binding, Psv, SigElement};
use super::super::{exact_check, fired, sites};
use super::{ROOT_CBV_SPACE, SAMPLER_SPACE, Shader, UNPINNED, USER_DATA_SPACE, ZERO_WORD_SPACE};
use super::{flags, resource};

const PSV_SAMPLER: u32 = 1;
const PSV_CBV: u32 = 2;
const PSV_SRV_RAW: u32 = 4;
const PSV_UAV_RAW: u32 = 7;

const TAG_SHADER_FLAGS: u32 = 0;
const TAG_GS_STATE: u32 = 1;
const TAG_NUM_THREADS: u32 = 4;
const TAG_MS_STATE: u32 = 9;
const TAG_WAVE_SIZE: u32 = 11;
const TAG_USAGE_MASK: u32 = 3;
const TAG_ELEMENT_TYPE: u32 = 0;
const COMPONENT_I32: u32 = 4;

const GS_INPUT_TRIANGLE: u32 = 3;
const GS_STREAM_MASK: u32 = 1;
const GS_OUTPUT_TRIANGLE_STRIP: u32 = 5;
const GS_INSTANCES: u32 = 1;

const ROOT_CBV_DWORDS: u32 = 16384;
const ZERO_WORD_BYTES: u32 = 4;

const FEATURES: [(u64, u64); 12] = [
    (flags::DOUBLES, 0x1),
    (flags::STENCIL_REF, 0x200),
    (flags::TYPED_UAV_LOADS, 0x800),
    (flags::ROVS, 0x1000),
    (flags::WAVE_OPS, 0x4000),
    (flags::INT64, 0x8000),
    (flags::BARYCENTRICS, 0x2_0000),
    (flags::RAYTRACING_TIER_1_1, 0x10_0000),
    (flags::ATOMIC_TYPED64, 0x40_0000),
    (flags::RESOURCE_HEAP, 0x200_0000),
    (flags::SAMPLER_HEAP, 0x400_0000),
    (flags::ATOMIC_HEAP64, 0x1000_0000),
];

fn int_md(m: &mut Module, x: u32) -> Md {
    let c = m.i32(x);
    m.md_value(c)
}

fn byte_md(m: &mut Module, x: u8) -> Md {
    let c = m.i8(x);
    m.md_value(c)
}

fn symbol(m: &mut Module, name: &str, field: Ty) -> V {
    let st = m.named_struct(name, vec![field]);
    let ptr = m.ptr(st);
    m.undef(ptr)
}

fn resource_fields(
    m: &mut Module,
    id: u32,
    symbol: V,
    name: Md,
    space: u32,
    register: u32,
) -> Vec<Option<Md>> {
    let id = int_md(m, id);
    let symbol = m.md_value(symbol);
    let space = int_md(m, space);
    let register = int_md(m, register);
    let count = int_md(m, 1);
    vec![Some(id), Some(symbol), Some(name), Some(space), Some(register), Some(count)]
}

fn scalars_spanned(elements: &[SigElement]) -> u32 {
    let end = |e: &SigElement| Some(e.row? * 4 + u32::from(e.col.wrapping_add(e.cols)));
    elements.iter().filter_map(end).max().unwrap_or(0)
}

fn signature_md(m: &mut Module, elements: &[SigElement]) -> Option<Md> {
    if elements.is_empty() {
        return None;
    }
    let mut list = Vec::with_capacity(elements.len());
    for (id, e) in (0u32..).zip(elements) {
        let index = int_md(m, e.index);
        let indices = m.md_node(vec![Some(index)]);
        let usage = (e.usage != 0).then(|| {
            let tag = int_md(m, TAG_USAGE_MASK);
            let mask = int_md(m, u32::from(e.usage));
            m.md_node(vec![Some(tag), Some(mask)])
        });
        let fields = [
            int_md(m, id),
            m.md_str(&e.name),
            byte_md(m, e.comp),
            byte_md(m, e.kind),
            indices,
            byte_md(m, e.interp),
            int_md(m, 1),
            byte_md(m, e.cols),
            int_md(m, e.row.unwrap_or(u32::MAX)),
            byte_md(m, if e.row.is_some() { e.col } else { u8::MAX }),
        ];
        let mut node: Vec<Option<Md>> = fields.into_iter().map(Some).collect();
        node.push(usage);
        list.push(Some(m.md_node(node)));
    }
    Some(m.md_node(list))
}

fn binding(kind: u32, space: u32, register: u32, dxil_kind: u32) -> Binding {
    Binding { kind, space, register, dxil_kind }
}

fn class_order(b: &Binding) -> u32 {
    match b.kind {
        PSV_CBV => 0,
        PSV_SAMPLER => 1,
        3..=5 => 2,
        _ => 3,
    }
}

impl Shader {
    pub fn finish(mut self) -> Vec<u8> {
        let user_bytes = (self.user_data * 4).next_multiple_of(16);
        self.size_user_data(user_bytes);
        self.clean_up();
        let (resources, mut bindings) = self.declare_resources(user_bytes);
        bindings.sort_by_key(class_order);
        let raw_srv = self.root_srvs.iter().any(|&(slot, _)| !sites::is_rtas_slot(slot));
        if raw_srv || !self.root_uavs.is_empty() {
            self.flags |= flags::RAW_BUFFERS;
        } else {
            self.flags &= !flags::RAW_BUFFERS;
        }
        let graphics = self.threads.is_none() || self.mesh.is_some();
        let signatures = if graphics {
            self.declare_view_dependencies();
            let inputs = signature_md(&mut self.m, &self.inputs);
            let outputs = signature_md(&mut self.m, &self.outputs);
            let prims = signature_md(&mut self.m, &self.prims);
            Some(self.m.md_node(vec![inputs, outputs, prims]))
        } else {
            None
        };
        if self.pixel && self.outputs.iter().any(|e| e.kind == 20) {
            self.flags |= flags::STENCIL_REF;
        }
        #[cfg(test)]
        super::FLAGS_LAST.set(self.flags);
        let properties = self.entry_properties();
        let (kind, model) = self.stage();
        self.declare_entry_point(signatures, resources, properties, model);
        let bitcode = self.write_module();
        self.container(kind, &bitcode, &bindings)
    }

    fn size_user_data(&mut self, bytes: u32) {
        let unset = self.properties(resource::CONSTANT_BUFFER, resource::SIZE_UNSET);
        let sized = self.properties(resource::CONSTANT_BUFFER, bytes);
        self.m.replace_const(unset, sized);
    }

    fn clean_up(&mut self) {
        let module = super::super::shader_opt() & opt::MODULE;
        let passes = if module == 0 { 0 } else { module | super::super::shader_flow() };
        if passes != 0 {
            self.m.optimise(passes);
            let used = self.m.usage();
            let kept = [
                (used.wave_ops, flags::WAVE_OPS),
                (used.int64, flags::INT64),
                (used.typed_uav_loads, flags::TYPED_UAV_LOADS),
                (used.heap_views, flags::RESOURCE_HEAP),
                (used.heap_samplers, flags::SAMPLER_HEAP),
                (used.atomic64, flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64),
            ];
            for (is_used, flag) in kept {
                if !is_used {
                    self.flags &= !flag;
                }
            }
        }
        let rewritten = if super::lds_negated_add_cas() { lds_cas::run(&mut self.m) } else { 0 };
        if rewritten > 0 {
            fired("BUF-2");
        }
        #[cfg(test)]
        super::LDS_CAS_LAST.set((rewritten, lds_cas::refused(&self.m)));
    }

    fn declare_resources(&mut self, user_bytes: u32) -> (Option<Md>, Vec<Binding>) {
        let mut bindings = Vec::new();
        let roots = [&self.root_cbvs, &self.root_srvs, &self.root_uavs];
        let rooted = roots.iter().any(|list| !list.is_empty());
        if self.user_data == 0 && !self.zero_word && self.samplers == 0 && !rooted {
            return (None, bindings);
        }
        let i32t = self.t.i32;
        let m = &mut self.m;
        let name = m.md_str("");
        let cbv = |space: u32, register: u32| {
            binding(PSV_CBV, space, register, resource::CONSTANT_BUFFER)
        };

        let mut cbvs = Vec::new();
        if self.user_data > 0 {
            let dwords = m.array(self.user_data.next_multiple_of(4), i32t);
            let user = symbol(m, "UserData", dwords);
            let mut fields = resource_fields(m, 0, user, name, USER_DATA_SPACE, 0);
            fields.extend([Some(int_md(m, user_bytes)), None]);
            cbvs.push(Some(m.md_node(fields)));
            bindings.push(cbv(USER_DATA_SPACE, 0));
        }
        if self.zero_word {
            let zero = symbol(m, "ZeroWord", i32t);
            let mut fields = resource_fields(m, cbvs.len() as u32, zero, name, ZERO_WORD_SPACE, 0);
            fields.extend([Some(int_md(m, ZERO_WORD_BYTES)), None]);
            cbvs.push(Some(m.md_node(fields)));
            bindings.push(cbv(ZERO_WORD_SPACE, 0));
        }
        let dwords = m.array(ROOT_CBV_DWORDS, i32t);
        let root = symbol(m, "RootCbv", dwords);
        for &(slot, _) in &self.root_cbvs {
            let id = cbvs.len() as u32;
            let mut fields = resource_fields(m, id, root, name, ROOT_CBV_SPACE, u32::from(slot));
            fields.extend([Some(int_md(m, resource::ROOT_CBV_BYTES)), None]);
            cbvs.push(Some(m.md_node(fields)));
            bindings.push(cbv(ROOT_CBV_SPACE, u32::from(slot)));
        }
        let mut direct_cbvs = self.direct_cbvs.clone();
        direct_cbvs.sort_unstable_by_key(|(register, _)| *register);
        for (register, _) in direct_cbvs {
            let id = cbvs.len() as u32;
            let mut fields = resource_fields(m, id, root, name, DIRECT_CBV_SPACE, register);
            fields.extend([Some(int_md(m, resource::ROOT_CBV_BYTES)), None]);
            cbvs.push(Some(m.md_node(fields)));
            bindings.push(cbv(DIRECT_CBV_SPACE, register));
        }
        let cbvs = (!cbvs.is_empty()).then(|| m.md_node(cbvs));

        let srvs = (!self.root_srvs.is_empty()).then(|| {
            let raw = symbol(m, "struct.ByteAddressBuffer", i32t);
            let mut list = Vec::with_capacity(self.root_srvs.len());
            for (id, &(slot, _)) in (0u32..).zip(&self.root_srvs) {
                let (shape, value, element) = if sites::is_rtas_slot(slot) {
                    let st = m.named_struct("struct.RaytracingAccelerationStructure", vec![i32t]);
                    let ptr = m.ptr(st);
                    let element = [int_md(m, TAG_ELEMENT_TYPE), int_md(m, COMPONENT_I32)];
                    let structure = m.undef(ptr);
                    let element = m.md_node(element.map(Some).to_vec());
                    (resource::ACCELERATION_STRUCTURE, structure, Some(element))
                } else {
                    (resource::RAW_BUFFER, raw, None)
                };
                let register = u32::from(slot);
                let mut fields = resource_fields(m, id, value, name, ROOT_CBV_SPACE, register);
                fields.extend([Some(int_md(m, shape)), Some(int_md(m, 0)), element]);
                list.push(Some(m.md_node(fields)));
                bindings.push(binding(PSV_SRV_RAW, ROOT_CBV_SPACE, register, shape));
            }
            m.md_node(list)
        });

        let uavs = (!self.root_uavs.is_empty()).then(|| {
            let raw = symbol(m, "struct.RWByteAddressBuffer", i32t);
            let no = m.bool(false);
            let no = Some(m.md_value(no));
            let mut list = Vec::with_capacity(self.root_uavs.len());
            for (id, &(slot, _)) in (0u32..).zip(&self.root_uavs) {
                let register = u32::from(slot);
                let mut fields = resource_fields(m, id, raw, name, ROOT_CBV_SPACE, register);
                fields.extend([Some(int_md(m, resource::RAW_BUFFER)), no, no, no, None]);
                list.push(Some(m.md_node(fields)));
                bindings.push(binding(PSV_UAV_RAW, ROOT_CBV_SPACE, register, resource::RAW_BUFFER));
            }
            m.md_node(list)
        });

        let samplers = (self.samplers > 0).then(|| {
            let state = symbol(m, "struct.SamplerState", i32t);
            let mut list = Vec::with_capacity(self.samplers as usize);
            for n in 0..self.samplers {
                let comparison = (self.cmp_samplers >> n) & 1;
                let mut fields = resource_fields(m, n, state, name, SAMPLER_SPACE, n);
                fields.extend([Some(int_md(m, comparison as u32)), None]);
                list.push(Some(m.md_node(fields)));
                bindings.push(binding(PSV_SAMPLER, SAMPLER_SPACE, n, resource::SAMPLER_STATE));
            }
            m.md_node(list)
        });

        let all = m.md_node(vec![srvs, uavs, cbvs, samplers]);
        m.named_md("dx.resources", vec![all]);
        (Some(all), bindings)
    }

    fn declare_view_dependencies(&mut self) {
        let inputs = scalars_spanned(&self.inputs);
        let outputs = scalars_spanned(&self.outputs);
        let mut table = vec![inputs, outputs];
        if self.mesh.is_some() {
            table.push(scalars_spanned(&self.prims));
        }
        let words = outputs.div_ceil(32);
        for _ in 0..inputs {
            table.extend((0..words).map(|k| u32::MAX >> (32 - (outputs - 32 * k).min(32))));
        }
        if self.geometry.is_some() {
            table.extend([0, 0, 0]);
        }
        let ty = self.m.array(table.len() as u32, self.t.i32);
        let values: Vec<V> = table.iter().map(|&w| self.m.i32(w)).collect();
        let table = self.m.aggregate(ty, &values);
        let table = self.m.md_value(table);
        let node = self.m.md_node(vec![Some(table)]);
        self.m.named_md("dx.viewIdState", vec![node]);
    }

    fn entry_properties(&mut self) -> Option<Md> {
        let threads = self.host_threads();
        let pinned = if UNPINNED.get() { None } else { self.wave_size };
        let m = &mut self.m;
        let mut props = Vec::new();
        if self.flags != 0 {
            props.push(Some(int_md(m, TAG_SHADER_FLAGS)));
            let i64t = m.int(64);
            let flags = m.int_const(i64t, self.flags as i64);
            props.push(Some(m.md_value(flags)));
        }
        if let Some(gs) = self.geometry {
            props.push(Some(int_md(m, TAG_GS_STATE)));
            let (vertices, strips) = (gs.max_vertices, GS_OUTPUT_TRIANGLE_STRIP);
            let state = [GS_INPUT_TRIANGLE, vertices, GS_STREAM_MASK, strips, GS_INSTANCES];
            let state: Vec<Option<Md>> = state.into_iter().map(|x| Some(int_md(m, x))).collect();
            props.push(Some(m.md_node(state)));
        }
        if let Some(group) = threads {
            let group: Vec<Option<Md>> = group.into_iter().map(|n| Some(int_md(m, n))).collect();
            let group = m.md_node(group);
            match self.mesh {
                Some(ms) => {
                    props.push(Some(int_md(m, TAG_MS_STATE)));
                    let counts = [ms.max_vertices, ms.max_primitives, u32::from(ms.topology), 0];
                    let mut state = vec![Some(group)];
                    state.extend(counts.into_iter().map(|x| Some(int_md(m, x))));
                    props.push(Some(m.md_node(state)));
                }
                None => {
                    props.push(Some(int_md(m, TAG_NUM_THREADS)));
                    props.push(Some(group));
                }
            }
        }
        if let Some(size) = pinned {
            props.push(Some(int_md(m, TAG_WAVE_SIZE)));
            let size = int_md(m, size);
            props.push(Some(m.md_node(vec![Some(size)])));
        }
        (!props.is_empty()).then(|| m.md_node(props))
    }

    fn stage(&self) -> (u32, &'static str) {
        if self.mesh.is_some() {
            (13, "ms")
        } else if self.geometry.is_some() {
            (2, "gs")
        } else if self.threads.is_some() {
            (5, "cs")
        } else if self.pixel {
            (0, "ps")
        } else {
            (1, "vs")
        }
    }

    fn declare_entry_point(
        &mut self,
        signatures: Option<Md>,
        resources: Option<Md>,
        properties: Option<Md>,
        model: &str,
    ) {
        let m = &mut self.m;
        let main = m.md_value(self.main);
        let name = m.md_str("main");
        let entry = m.md_node(vec![Some(main), Some(name), signatures, resources, properties]);
        let ident = m.md_str("kelvaroq");
        let ident = m.md_node(vec![Some(ident)]);
        m.named_md("llvm.ident", vec![ident]);
        let one = int_md(m, 1);
        let six = int_md(m, 6);
        let version = m.md_node(vec![Some(one), Some(six)]);
        m.named_md("dx.version", vec![version]);
        m.named_md("dx.valver", vec![version]);
        let model = m.md_str(model);
        let model = m.md_node(vec![Some(model), Some(six), Some(six)]);
        m.named_md("dx.shaderModel", vec![model]);
        m.named_md("dx.entryPoints", vec![entry]);
    }

    fn write_module(&mut self) -> Vec<u8> {
        if super::join_edges() && self.m.join_edges() > 0 {
            fired("MV-JOIN-EDGES");
        }
        self.m.single_latches();
        let bitcode = self.m.write();
        exact_check::keep(&self.m, &bitcode);
        #[cfg(test)]
        super::super::bitcode::simt::keep(&mut self.m, &bitcode);
        bitcode
    }

    fn container(&self, kind: u32, bitcode: &[u8], bindings: &[Binding]) -> Vec<u8> {
        let size = bitcode.len() as u32;
        let mut program = Vec::with_capacity(24 + bitcode.len());
        let version = (kind << 16) | 0x66;
        let header = [version, (24 + size) / 4, u32::from_le_bytes(*b"DXIL"), 0x106, 16, size];
        for word in header {
            program.extend_from_slice(&word.to_le_bytes());
        }
        program.extend_from_slice(bitcode);
        let declared = FEATURES.iter().filter(|&&(flag, _)| self.flags & flag != 0);
        let features = declared.fold(0u64, |all, &(_, bit)| all | bit).to_le_bytes();
        let inputs = container::signature(&self.inputs, true);
        let outputs = container::signature(&self.outputs, false);
        let prims = container::signature(&self.prims, false);
        let writes = |wanted: &[u8]| self.outputs.iter().any(|e| wanted.contains(&e.kind));
        let written = if self.pixel { writes(&[17, 18, 19]) } else { writes(&[3]) };
        let flag = self.threads.is_none() && written;
        let psv = container::psv(&Psv {
            stage: kind as u8,
            flag,
            inputs: &self.inputs,
            outputs: &self.outputs,
            prims: &self.prims,
            mesh: self.mesh.map(|ms| (ms, self.lds_dwords * 4)),
            geometry: self.geometry.map(|gs| gs.max_vertices),
            bindings,
            threads: self.host_threads().unwrap_or([0; 3]),
            wave_size: if UNPINNED.get() { None } else { self.wave_size },
        });
        let hash = [0u8; 20];
        let mut parts: Vec<(&[u8; 4], &[u8])> =
            vec![(b"SFI0", &features[..]), (b"ISG1", &inputs[..]), (b"OSG1", &outputs[..])];
        if self.mesh.is_some() {
            parts.push((b"PSG1", &prims[..]));
        }
        parts.extend([(b"PSV0", &psv[..]), (b"HASH", &hash[..]), (b"DXIL", &program[..])]);
        container::build(&parts)
    }
}
