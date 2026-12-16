// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SigElement {
    pub name: String,
    pub index: u32,
    pub kind: u8,
    pub comp: u8,
    pub interp: u8,
    pub row: Option<u32>,
    pub col: u8,
    pub cols: u8,
    pub usage: u8,
    pub half: bool,
}

impl SigElement {
    fn system_value(&self) -> u32 {
        match self.kind {
            1 => 6,
            2 => 8,
            3 => 1,
            4 => 4,
            5 => 5,
            6 => 2,
            7 => 3,
            10 => 7,
            12 => 10,
            13 => 9,
            14 => 66,
            15 => 70,
            16 => 64,
            17 => 65,
            18 => 68,
            19 => 67,
            20 => 69,
            28 => 23,
            30 => 25,
            _ => 0,
        }
    }

    fn register_type(&self) -> u32 {
        match self.comp {
            1 | 5 => 1,
            4 => 2,
            9 => 3,
            _ => 0,
        }
    }

    fn columns(&self) -> u8 {
        let span = 1u32.checked_shl(u32::from(self.cols)).map_or(u32::MAX, |b| b - 1);
        (span << self.col) as u8
    }

    fn register(&self) -> u32 {
        self.row.unwrap_or(u32::MAX)
    }
}

pub(crate) fn signature(elements: &[SigElement], input: bool) -> Vec<u8> {
    let names_at = 8 + 32 * elements.len() as u32;
    let mut names = Vec::new();
    let mut name_offsets: Vec<u32> = Vec::with_capacity(elements.len());
    for (i, e) in elements.iter().enumerate() {
        let shared = elements[..i].iter().position(|earlier| e.kind != 0 && earlier.kind == e.kind);
        let offset = match shared {
            Some(first) => name_offsets[first],
            None => {
                let offset = names_at + names.len() as u32;
                names.extend_from_slice(e.name.as_bytes());
                names.push(0);
                offset
            }
        };
        name_offsets.push(offset);
    }
    let rows = ordered(elements.len(), |i| (elements[i].register(), name_offsets[i]));
    if rows != ordered(elements.len(), |i| (elements[i].register(), u32::from(elements[i].col))) {
        super::fired("ALU-7");
    }
    let mut out = Vec::with_capacity(names_at as usize + names.len());
    put_u32s(&mut out, &[elements.len() as u32, 8]);
    for i in rows {
        let e = &elements[i];
        let used = (u32::from(e.usage) << e.col) as u8;
        let second = if input { used } else { !used & 0xF };
        put_u32s(&mut out, &[0, name_offsets[i], e.index, e.system_value(), e.register_type(), e.register()]);
        out.extend_from_slice(&[e.columns(), second, 0, 0]);
        put_u32s(&mut out, &[0]);
    }
    out.extend_from_slice(&names);
    out
}

fn ordered<K: Ord>(n: usize, key: impl Fn(usize) -> K) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| key(i));
    order
}

fn put_u32s(out: &mut Vec<u8>, words: &[u32]) {
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
}

pub(crate) const MESH_OUTPUT_LIMIT: u64 = 32 * 1024;

pub(crate) fn mesh_output_bytes(
    vertex: &[SigElement],
    primitive: &[SigElement],
    max_vertices: u32,
    max_primitives: u32,
) -> u64 {
    let scalars = |els: &[SigElement]| els.iter().map(|e| u64::from(e.cols)).sum::<u64>();
    let align = |n: u32| u64::from(n).next_multiple_of(32);
    4 * (scalars(vertex) * align(max_vertices) + scalars(primitive) * align(max_primitives))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Binding {
    pub register: u32,
    pub space: u32,
    pub kind: u32,
    pub dxil_kind: u32,
}

type Elements<'s> = &'s [SigElement];
type MeshLimits = (super::shader::Mesh, u32);
type Lanes = u32;

pub(crate) struct Psv<'s> {
    pub stage: u8,
    pub flag: bool,
    pub threads: [u32; 3],
    pub wave_size: Option<Lanes>,
    pub inputs: Elements<'s>,
    pub prims: Elements<'s>,
    pub outputs: Elements<'s>,
    pub bindings: &'s [Binding],
    pub mesh: Option<MeshLimits>,
    pub geometry: Option<u32>,
}

mod info {
    pub const BYTES: usize = 48;
    pub const SAMPLE_FREQUENCY: usize = 1;
    pub const GS_INPUT_PRIMITIVE: usize = 0;
    pub const GS_OUTPUT_TOPOLOGY: usize = 4;
    pub const GS_STREAM_MASK: usize = 8;
    pub const GS_POSITION_OUTPUT: usize = 12;
    pub const MS_GROUP_SHARED_BYTES: usize = 0;
    pub const MS_MAX_VERTICES: usize = 12;
    pub const MS_MAX_PRIMITIVES: usize = 14;
    pub const WAVE_LANES_MIN: usize = 16;
    pub const WAVE_LANES_MAX: usize = 20;
    pub const SHADER_STAGE: usize = 24;
    pub const GS_MAX_VERTICES: usize = 26;
    pub const MS_PRIMITIVE_VECTORS: usize = 26;
    pub const MS_TOPOLOGY: usize = 27;
    pub const INPUT_ELEMENTS: usize = 28;
    pub const OUTPUT_ELEMENTS: usize = 29;
    pub const PRIMITIVE_ELEMENTS: usize = 30;
    pub const INPUT_VECTORS: usize = 31;
    pub const OUTPUT_VECTORS: usize = 32;
    pub const THREADS: usize = 36;
}

const BINDING_BYTES: u32 = 24;
const ELEMENT_BYTES: u32 = 16;

pub(crate) fn psv(p: &Psv) -> Vec<u8> {
    let record = runtime_info(p);
    let mut out = Vec::new();
    put_u32s(&mut out, &[info::BYTES as u32]);
    out.extend_from_slice(&record);
    put_u32s(&mut out, &[p.bindings.len() as u32]);
    if !p.bindings.is_empty() {
        put_u32s(&mut out, &[BINDING_BYTES]);
        for b in p.bindings {
            put_u32s(&mut out, &[b.kind, b.space, b.register, b.register, b.dxil_kind, 0]);
        }
    }
    let elements = || p.inputs.iter().chain(p.outputs).chain(p.prims);
    let mut strings = vec![0u8];
    let name_offsets: Vec<u32> =
        elements().map(|e| if e.kind == 0 { find_or_append(&mut strings, e.name.as_bytes()) } else { 0 }).collect();
    strings.resize(strings.len().next_multiple_of(4), 0);
    put_u32s(&mut out, &[strings.len() as u32]);
    out.extend_from_slice(&strings);
    let mut indices: Vec<u32> = Vec::new();
    let index_offsets: Vec<u32> = elements()
        .map(|e| {
            let at = indices.iter().position(|&x| x == e.index).unwrap_or_else(|| {
                indices.push(e.index);
                indices.len() - 1
            });
            at as u32
        })
        .collect();
    put_u32s(&mut out, &[indices.len() as u32]);
    put_u32s(&mut out, &indices);
    if !name_offsets.is_empty() {
        put_u32s(&mut out, &[ELEMENT_BYTES]);
        for ((e, &name), &index) in elements().zip(&name_offsets).zip(&index_offsets) {
            put_u32s(&mut out, &[name, index]);
            let (start_row, packing) = match e.row {
                Some(row) => (row as u8, e.cols | 0x40 | e.col << 4),
                None => (0, e.cols),
            };
            out.extend_from_slice(&[1, start_row, packing, e.kind, e.register_type() as u8, e.interp, 0, 0]);
        }
    }
    let (inputs, outputs) = (record[info::INPUT_VECTORS], record[info::OUTPUT_VECTORS]);
    if inputs > 0 && outputs > 0 {
        put_dependencies(&mut out, inputs, scalar_end(p.inputs), outputs, scalar_end(p.outputs));
    }
    out
}

fn runtime_info(p: &Psv) -> [u8; info::BYTES] {
    let mut r = [0u8; info::BYTES];
    let mut put = |at: usize, bytes: &[u8]| r[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &[u8::from(p.flag)]);
    if p.stage == 0 {
        let per_sample = p.inputs.iter().any(|e| matches!(e.interp, 6 | 7) || e.kind == 12);
        put(info::SAMPLE_FREQUENCY, &[u8::from(per_sample)]);
    }
    let (fewest, most) = p.wave_size.map_or((0, u32::MAX), |n| (n, n));
    put(info::WAVE_LANES_MIN, &fewest.to_le_bytes());
    put(info::WAVE_LANES_MAX, &most.to_le_bytes());
    put(info::SHADER_STAGE, &[p.stage]);
    for (k, t) in p.threads.iter().enumerate() {
        put(info::THREADS + 4 * k, &t.to_le_bytes());
    }
    put(info::INPUT_ELEMENTS, &[p.inputs.len() as u8]);
    put(info::OUTPUT_ELEMENTS, &[p.outputs.len() as u8]);
    put(info::INPUT_VECTORS, &[vectors(p.inputs)]);
    put(info::OUTPUT_VECTORS, &[vectors(p.outputs)]);
    if let Some((mesh, shared)) = p.mesh {
        put(info::MS_GROUP_SHARED_BYTES, &shared.to_le_bytes());
        put(info::MS_MAX_VERTICES, &(mesh.max_vertices as u16).to_le_bytes());
        put(info::MS_MAX_PRIMITIVES, &(mesh.max_primitives as u16).to_le_bytes());
        put(info::MS_PRIMITIVE_VECTORS, &[vectors(p.prims)]);
        put(info::MS_TOPOLOGY, &[mesh.topology]);
        put(info::PRIMITIVE_ELEMENTS, &[p.prims.len() as u8]);
    }
    if let Some(max_vertices) = p.geometry {
        put(info::GS_INPUT_PRIMITIVE, &3u32.to_le_bytes());
        put(info::GS_OUTPUT_TOPOLOGY, &5u32.to_le_bytes());
        put(info::GS_STREAM_MASK, &1u32.to_le_bytes());
        put(info::GS_POSITION_OUTPUT, &[u8::from(p.flag)]);
        put(info::GS_MAX_VERTICES, &(max_vertices as u16).to_le_bytes());
    }
    r
}

fn vectors(elements: &[SigElement]) -> u8 {
    elements.iter().filter_map(|e| e.row).map(|row| row + 1).max().unwrap_or(0) as u8
}

fn scalar_end(elements: &[SigElement]) -> u32 {
    elements
        .iter()
        .filter_map(|e| e.row.map(|row| row * 4 + u32::from(e.col) + u32::from(e.cols)))
        .max()
        .unwrap_or(0)
}

fn put_dependencies(out: &mut Vec<u8>, input_vectors: u8, inputs_end: u32, output_vectors: u8, outputs_end: u32) {
    let dwords = (u32::from(output_vectors) * 4).div_ceil(32);
    for scalar in 0..u32::from(input_vectors) * 4 {
        for k in 0..dwords {
            let bits = if scalar < inputs_end { outputs_end.saturating_sub(32 * k).min(32) } else { 0 };
            let mask = if bits == 32 { u32::MAX } else { (1 << bits) - 1 };
            put_u32s(out, &[mask]);
        }
    }
}

fn find_or_append(table: &mut Vec<u8>, name: &[u8]) -> u32 {
    let len = name.len();
    let found = (0..table.len().saturating_sub(len)).find(|&at| table[at..at + len] == *name && table[at + len] == 0);
    let at = found.unwrap_or_else(|| {
        let at = table.len();
        table.extend_from_slice(name);
        table.push(0);
        at
    });
    at as u32
}

pub(crate) fn build(parts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = crate::dxbc::assemble(parts.iter().copied());
    let digest = hash(&out[20..]);
    out[4..20].copy_from_slice(&digest);
    out
}

pub(crate) fn hash(data: &[u8]) -> [u8; 16] {
    let mut state = md5::START;
    let (blocks, rest) = data.as_chunks::<64>();
    for block in blocks {
        md5::compress(&mut state, block);
    }
    let n = data.len() as u32;
    let (bits, tail) = ((n << 3).to_le_bytes(), ((n << 1) | 1).to_le_bytes());
    let mut last = [0u8; 64];
    if rest.len() < 56 {
        last[..4].copy_from_slice(&bits);
        last[4..4 + rest.len()].copy_from_slice(rest);
        last[4 + rest.len()] = 0x80;
    } else {
        last[..rest.len()].copy_from_slice(rest);
        last[rest.len()] = 0x80;
        md5::compress(&mut state, &last);
        last = [0; 64];
        last[..4].copy_from_slice(&bits);
    }
    last[60..].copy_from_slice(&tail);
    md5::compress(&mut state, &last);
    let mut digest = [0u8; 16];
    for (out, word) in digest.chunks_exact_mut(4).zip(state) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    digest
}

mod md5 {
    pub const START: [u32; 4] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476];

    const SINE: [u32; 64] = [
        0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee, 0xf57c_0faf, 0x4787_c62a, 0xa830_4613, 0xfd46_9501,
        0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be, 0x6b90_1122, 0xfd98_7193, 0xa679_438e, 0x49b4_0821,
        0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa, 0xd62f_105d, 0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8,
        0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed, 0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a,
        0xfffa_3942, 0x8771_f681, 0x6d9d_6122, 0xfde5_380c, 0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70,
        0x289b_7ec6, 0xeaa1_27fa, 0xd4ef_3085, 0x0488_1d05, 0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665,
        0xf429_2244, 0x432a_ff97, 0xab94_23a7, 0xfc93_a039, 0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
        0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1, 0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb, 0xeb86_d391,
    ];

    const ROTATIONS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];

    pub fn compress(state: &mut [u32; 4], block: &[u8; 64]) {
        let (words, _) = block.as_chunks::<4>();
        let word = |k: usize| u32::from_le_bytes(words[k]);
        let [mut a, mut b, mut c, mut d] = *state;
        for step in 0..64 {
            let round = step / 16;
            let (mixed, k) = match round {
                0 => ((b & c) | (!b & d), step),
                1 => ((b & d) | (c & !d), (5 * step + 1) % 16),
                2 => (b ^ c ^ d, (3 * step + 5) % 16),
                _ => (c ^ (b | !d), (7 * step) % 16),
            };
            let sum = a.wrapping_add(mixed).wrapping_add(SINE[step]).wrapping_add(word(k));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(ROTATIONS[round][step % 4]));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
}

#[cfg(test)]
mod contract_tests;
