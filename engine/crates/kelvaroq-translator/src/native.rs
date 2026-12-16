// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ShaderError;
use crate::dxbc::{u32_at, u64_at};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HwStage {
    Ls,
    Hs,
    Es,
    Gs,
    Vs,
    Ps,
    Ms,
    Cs,
}

const MERGED_SYSTEM_SGPRS: u8 = 8;

impl HwStage {
    fn is_merged(self) -> bool {
        !matches!(self, HwStage::Vs | HwStage::Ps | HwStage::Cs)
    }

    pub fn user_sgpr(self, index: u8) -> u8 {
        let ahead = if self.is_merged() { MERGED_SYSTEM_SGPRS } else { 0 };
        index + ahead
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeProgram {
    pub code: Vec<u8>,
    pub stage: HwStage,
    pub wave64: bool,
    pub vgprs: u16,
    pub io: StageIo,
    pub used: Vec<UsedResource>,
    pub layout: Vec<RootParam>,
}

impl NativeProgram {
    pub fn patched_code(&self) -> Vec<u8> {
        let mut code = self.code.clone();
        crate::emit::by_hash::replace_code(&mut code);
        if let StageIo::Ps { patches, .. } = &self.io {
            for patch in patches {
                let start = 4 * patch.offset as usize;
                let end = start + 4 * patch.code.len();
                let bytes = patch.code.iter().flat_map(|w| w.to_le_bytes());
                code[start..end].iter_mut().zip(bytes).for_each(|(at, b)| *at = b);
            }
        }
        code
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StageIo {
    Ps {
        inputs: Vec<PsInput>,
        patches: Vec<ExportPatch>,
        db_shader_control: u32,
        input_addr: u32,
    },
    Vs {
        outputs: Vec<VsOutput>,
        inputs: Vec<VsInput>,
    },
    Ms(MeshIo),
    Cs(ComputeIo),
    #[default]
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Usage {
    Generic,
    ClipDistance,
    Other(u8),
}

impl Usage {
    fn from_code(code: u8) -> Self {
        match code {
            6 => Usage::Generic,
            7 => Usage::ClipDistance,
            other => Usage::Other(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PsInput {
    pub usage: Usage,
    pub row: u8,
    pub mask: u8,
    pub attr: u8,
    pub flat: bool,
    pub fp16: bool,
    pub pack2: bool,
    pub row2: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPatch {
    pub offset: u32,
    pub code: Vec<u32>,
    pub mrt: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsInput {
    pub usage: Usage,
    pub row: u8,
    pub mask: u8,
    pub vgpr: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsOutput {
    pub usage: Usage,
    pub row: u8,
    pub param: u8,
    pub fp16: bool,
    pub pack2: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshIo {
    pub max_vertices: u32,
    pub max_primitives: u32,
    pub topology: u8,
    pub threads: u32,
    pub lds_bytes: u32,
    pub clip_cntl: u32,
    pub outputs: Vec<VsOutput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComputeIo {
    pub threads: [u32; 3],
    pub rsrc2: u32,
}

#[derive(Clone, Copy)]
struct BitField {
    shift: u32,
    width: u32,
}

impl BitField {
    fn read(self, word: u32) -> u32 {
        (word >> self.shift) & ((1 << self.width) - 1)
    }
}

const SCRATCH_EN: BitField = BitField { shift: 0, width: 1 };
const USER_SGPR: BitField = BitField { shift: 1, width: 5 };
const TGID_X_EN: BitField = BitField { shift: 7, width: 1 };
const TGID_Y_EN: BitField = BitField { shift: 8, width: 1 };
const TGID_Z_EN: BitField = BitField { shift: 9, width: 1 };
const TG_SIZE_EN: BitField = BitField { shift: 10, width: 1 };
const TIDIG_COMP_CNT: BitField = BitField { shift: 11, width: 2 };
const LDS_SIZE: BitField = BitField { shift: 15, width: 9 };
const LDS_GRANULE: u32 = 512;
const SYSTEM_SGPRS: [BitField; 4] = [TGID_X_EN, TGID_Y_EN, TGID_Z_EN, TG_SIZE_EN];

impl ComputeIo {
    pub fn user_sgprs(&self) -> u8 {
        USER_SGPR.read(self.rsrc2) as u8
    }

    pub fn system_sgprs(&self) -> ([Option<u8>; 3], Option<u8>) {
        let mut landed = [None; 4];
        let mut next = self.user_sgprs();
        for (sgpr, field) in landed.iter_mut().zip(SYSTEM_SGPRS) {
            if field.read(self.rsrc2) != 0 {
                *sgpr = Some(next);
                next += 1;
            }
        }
        let [x, y, z, info] = landed;
        ([x, y, z], info)
    }

    pub fn initialized_sgprs(&self) -> u8 {
        let system = SYSTEM_SGPRS.iter().map(|field| field.read(self.rsrc2)).sum::<u32>();
        self.user_sgprs() + (system + SCRATCH_EN.read(self.rsrc2)) as u8
    }

    pub fn thread_id_vgprs(&self) -> u8 {
        TIDIG_COMP_CNT.read(self.rsrc2) as u8 + 1
    }

    pub fn lds_bytes(&self) -> u32 {
        LDS_SIZE.read(self.rsrc2) * LDS_GRANULE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootType {
    Constants,
    Descriptor,
    Table,
    ImmediateSampler,
    ResourceHeap,
    SamplerHeap,
    Other(u32),
}

impl RootType {
    fn from_code(code: u32) -> Self {
        match code {
            0 => RootType::Constants,
            1 => RootType::Descriptor,
            3 => RootType::Table,
            4 => RootType::ImmediateSampler,
            5 => RootType::ResourceHeap,
            6 => RootType::SamplerHeap,
            other => RootType::Other(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootParam {
    pub root: RootType,
    pub table_offset_dwords: u32,
    pub sgprs: u32,
    pub base_register: u32,
    pub user_data: u8,
    pub slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceType {
    Srv,
    Sampler,
    Cbv,
    Uav,
    Other(u8),
}

impl ResourceType {
    fn from_code(code: u8) -> Self {
        match code {
            0 => ResourceType::Srv,
            1 => ResourceType::Sampler,
            2 => ResourceType::Cbv,
            3 => ResourceType::Uav,
            other => ResourceType::Other(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedResource {
    pub kind: ResourceType,
    pub root: RootType,
    pub table_offset_dwords: u32,
    pub lower_bound: u32,
    pub stride: u32,
    pub dwords: u8,
    pub user_data: u8,
    pub slot: u8,
}

const INDEX_TAG: usize = 0x18;
const INDEX_ENTRIES: usize = 0x24;
const INDEX_ENTRY: usize = 12;
const MAX_INDEX_ENTRIES: u32 = 64;
const NATIVE_BLOB: u32 = 0x0D;

const PACKED_VERSION: u32 = 3;
const PACKED_HEADER: u64 = 0x18;
const MAX_UNPACKED: u64 = 16 << 20;

const BLOB_VERSION: u32 = 0x101;
const BLOB_HEADER: usize = 16;
const GRAPHICS_SLOTS: u64 = 6;
const SLOTS: [(HwStage, usize); 8] = [
    (HwStage::Ls, 0x08),
    (HwStage::Hs, 0x10),
    (HwStage::Es, 0x18),
    (HwStage::Gs, 0x20),
    (HwStage::Vs, 0x28),
    (HwStage::Ps, 0x30),
    (HwStage::Ms, 0x48),
    (HwStage::Cs, 0x60),
];
const ABSENT: u64 = 0xDEAD_BEEF_DEAD_BEEF;

const RECORD: usize = 0x54;
const ROOT_ENTRY: usize = 20;
const MAX_SEMANTICS: u32 = 32;

const PATCH_SIZE: usize = 0x148;
const PATCH_SLOTS: usize = 0x14C;
const PATCH_SLOT: usize = 4 + 10 * 40;
const PATCH_VARIANT: usize = 4 + 9 * 40;
const MAX_PATCH_DWORDS: u32 = 10;
const RENDER_TARGETS: u8 = 8;

fn span(data: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    let start = usize::try_from(at).ok()?;
    let end = start.checked_add(usize::try_from(len).ok()?)?;
    data.get(start..end)
}

fn malformed(what: &'static str) -> ShaderError {
    ShaderError::Malformed(what)
}

pub fn native_programs(part: &[u8]) -> Result<Vec<NativeProgram>, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: decode");
    let mut programs = Vec::new();
    if part.get(INDEX_TAG..INDEX_TAG + 4) != Some(b"XDAT".as_slice()) {
        return Ok(programs);
    }
    let entries = u32_at(part, INDEX_TAG + 4)?;
    if entries > MAX_INDEX_ENTRIES {
        return Err(malformed("implausible XDAT entry count"));
    }
    for n in 0..entries as usize {
        let at = INDEX_ENTRIES + INDEX_ENTRY * n;
        if u32_at(part, at)? != NATIVE_BLOB {
            continue;
        }
        let offset = u32_at(part, at + 4)?;
        let size = u32_at(part, at + 8)?;
        let packed = span(part, offset.into(), size.into())
            .ok_or(malformed("XDAT entry out of bounds"))?;
        let blob = unpack(packed)?;
        decode_blob(&blob, &mut programs)?;
    }
    Ok(programs)
}

fn unpack(packed: &[u8]) -> Result<Vec<u8>, ShaderError> {
    if packed.get(..4) != Some(b"XBCH".as_slice()) {
        return Err(malformed("native blob lacks XBCH magic"));
    }
    if u32_at(packed, 4)? != PACKED_VERSION {
        return Err(malformed("unknown XBCH version"));
    }
    let stream_len = u64_at(packed, 8)?;
    let size = u64_at(packed, 16)?;
    if size > MAX_UNPACKED {
        return Err(malformed("implausible XBCH unpacked size"));
    }
    let stream =
        span(packed, PACKED_HEADER, stream_len).ok_or(malformed("XBCH stream out of bounds"))?;
    inflate_exactly(stream, size as usize)
        .ok_or(malformed("XBCH stream does not inflate to its stated size"))
}

fn inflate_exactly(stream: &[u8], size: usize) -> Option<Vec<u8>> {
    use zlib_rs::{Inflate, InflateFlush, Status};
    const FIRST_ROOM: usize = 4096;
    let room = size + 1;
    let mut inflate = Inflate::new(true, 15);
    let mut out = Vec::new();
    let (mut read, mut written) = (0, 0);
    loop {
        if written == out.len() {
            out.resize((2 * out.len()).max(FIRST_ROOM).min(room), 0);
        }
        let (took_before, gave_before) = (inflate.total_in(), inflate.total_out());
        let status =
            inflate.decompress(&stream[read..], &mut out[written..], InflateFlush::NoFlush).ok()?;
        let took = (inflate.total_in() - took_before) as usize;
        let gave = (inflate.total_out() - gave_before) as usize;
        read += took;
        written += gave;
        if status == Status::StreamEnd {
            out.truncate(written);
            return (written == size).then_some(out);
        }
        if written > size || (took == 0 && gave == 0) {
            return None;
        }
    }
}

fn decode_blob(blob: &[u8], programs: &mut Vec<NativeProgram>) -> Result<(), ShaderError> {
    if blob.get(..4) != Some(b"FSSM".as_slice()) {
        return Err(malformed("native blob lacks FSSM magic"));
    }
    if u32_at(blob, 4)? != BLOB_VERSION {
        return Err(malformed("unknown FSSM version"));
    }
    let stated = u64_at(blob, 8)?;
    let payload = &blob[BLOB_HEADER..];
    if stated != payload.len() as u64 {
        return Err(malformed("FSSM payload size disagrees"));
    }
    if u64_at(payload, 0)? != GRAPHICS_SLOTS {
        return Err(malformed("unexpected FSSM slot count"));
    }
    for (stage, slot) in SLOTS {
        let record = u64_at(payload, slot)?;
        if record != ABSENT {
            programs.push(decode_record(payload, stage, record)?);
        }
    }
    Ok(())
}

fn decode_record(payload: &[u8], stage: HwStage, at: u64) -> Result<NativeProgram, ShaderError> {
    let record = span(payload, at, RECORD as u64).ok_or(malformed("FSSM record out of bounds"))?;
    let code = span(payload, u64_at(record, 0x00)?, u64_at(record, 0x08)?)
        .ok_or(malformed("native code out of bounds"))?
        .to_vec();
    let vgprs = (u32_at(record, 0x50)? & 0x3FF) as u16;
    if vgprs > 256 {
        return Err(malformed("implausible VGPR count"));
    }
    let layout = root_table(payload, record, 0x38, 0x28)?.map(root_param).collect();
    let used = root_table(payload, record, 0x3C, 0x30)?.map(used_resource).collect();
    let data = &payload[at as usize + RECORD..];
    let io = match stage {
        HwStage::Ps => pixel_io(data, code.len())?,
        HwStage::Vs => {
            let (inputs, outputs) = vertex_io(data)?;
            StageIo::Vs { outputs, inputs }
        }
        HwStage::Ms => mesh_io(data, record)?,
        HwStage::Cs => StageIo::Cs(ComputeIo {
            threads: [u32_at(data, 0x28)?, u32_at(data, 0x2C)?, u32_at(data, 0x30)?],
            rsrc2: u32_at(data, 0x24)?,
        }),
        HwStage::Ls | HwStage::Hs | HwStage::Es | HwStage::Gs => StageIo::None,
    };
    let wave32 = u32_at(record, 0x14)? & 1 << 5 != 0;
    Ok(NativeProgram { code, stage, wave64: !wave32, vgprs, io, used, layout })
}

fn root_table<'a>(
    payload: &'a [u8],
    record: &[u8],
    count_at: usize,
    offset_at: usize,
) -> Result<std::slice::ChunksExact<'a, u8>, ShaderError> {
    let len = ROOT_ENTRY as u64 * u64::from(u32_at(record, count_at)?);
    let bytes = match len {
        0 => &[][..],
        _ => span(payload, u64_at(record, offset_at)?, len)
            .ok_or(malformed("FSSM root table out of bounds"))?,
    };
    Ok(bytes.chunks_exact(ROOT_ENTRY))
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn root_param(e: &[u8]) -> RootParam {
    RootParam {
        root: RootType::from_code(word(e, 0)),
        table_offset_dwords: word(e, 4),
        sgprs: word(e, 8),
        base_register: word(e, 12),
        user_data: e[16],
        slot: e[17],
    }
}

fn used_resource(e: &[u8]) -> UsedResource {
    UsedResource {
        kind: ResourceType::from_code(e[0]),
        root: RootType::from_code(e[1].into()),
        table_offset_dwords: word(e, 4),
        lower_bound: word(e, 8),
        stride: word(e, 12),
        dwords: e[16],
        user_data: e[17],
        slot: e[18],
    }
}

fn semantics(
    data: &[u8],
    array_at: usize,
    size: usize,
    count_at: usize,
) -> Result<std::slice::ChunksExact<'_, u8>, ShaderError> {
    let count = u32_at(data, count_at)?;
    if count > MAX_SEMANTICS {
        return Err(malformed("implausible semantic count"));
    }
    let bytes = span(data, array_at as u64, u64::from(count) * size as u64)
        .ok_or(malformed("stage data out of bounds"))?;
    Ok(bytes.chunks_exact(size))
}

fn pixel_io(data: &[u8], code_len: usize) -> Result<StageIo, ShaderError> {
    let inputs = semantics(data, 0x24, 8, 0x124)?
        .map(|e| PsInput {
            usage: Usage::from_code(e[0]),
            row: e[1],
            mask: e[2] & 0xF,
            attr: e[3],
            flat: e[7] & 1 != 0,
            fp16: e[7] & 1 << 3 != 0,
            pack2: e[7] & 1 << 4 != 0,
            row2: e[5],
        })
        .collect();
    let dwords = u32_at(data, PATCH_SIZE)?;
    if dwords > MAX_PATCH_DWORDS {
        return Err(malformed("implausible export patch size"));
    }
    let mut patches = Vec::new();
    for mrt in 0..RENDER_TARGETS {
        let slot = PATCH_SLOTS + PATCH_SLOT * usize::from(mrt);
        let offset = u32_at(data, slot)?;
        if offset == u32::MAX {
            continue;
        }
        if 4 * (u64::from(offset) + u64::from(dwords)) > code_len as u64 {
            return Err(malformed("export patch outside the code"));
        }
        let words = slot + PATCH_VARIANT;
        let code =
            (0..dwords as usize).map(|w| u32_at(data, words + 4 * w)).collect::<Result<_, _>>()?;
        patches.push(ExportPatch { offset, code, mrt });
    }
    Ok(StageIo::Ps {
        inputs,
        patches,
        db_shader_control: u32_at(data, 0x138)?,
        input_addr: u32_at(data, 0x134)?,
    })
}

fn vertex_io(data: &[u8]) -> Result<(Vec<VsInput>, Vec<VsOutput>), ShaderError> {
    let inputs = semantics(data, 0x24, 5, 0xC4)?
        .map(|e| VsInput {
            usage: Usage::from_code(e[0]),
            row: e[1],
            mask: e[2] & 0xF,
            vgpr: e[3],
        })
        .collect();
    let outputs = semantics(data, 0xC8, 6, 0x188)?
        .map(|e| VsOutput {
            usage: Usage::from_code(e[0]),
            row: e[1],
            param: e[2],
            fp16: e[5] & 1 != 0,
            pack2: e[5] & 2 != 0,
        })
        .collect();
    Ok((inputs, outputs))
}

fn mesh_io(data: &[u8], record: &[u8]) -> Result<StageIo, ShaderError> {
    let (_, outputs) = vertex_io(data)?;
    let launch = data.get(0x448..0x450).ok_or(malformed("stage data out of bounds"))?;
    let half = |at: usize| u32::from(u16::from_le_bytes([launch[at], launch[at + 1]]));
    Ok(StageIo::Ms(MeshIo {
        max_vertices: half(2),
        max_primitives: half(4),
        topology: launch[7],
        threads: half(0),
        lds_bytes: u32_at(record, 0x4C)?,
        clip_cntl: u32_at(data, 0x194)?,
        outputs,
    }))
}
