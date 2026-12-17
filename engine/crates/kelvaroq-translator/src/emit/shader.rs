// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bitcode::{Attr, Module, Ty, V};
use super::container::SigElement;

mod finish;

pub fn lds_negated_add_cas() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_NEGATED_ADD_CAS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LDS_NEGATED_ADD_CAS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

pub fn join_edges() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_JOIN_EDGES.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_JOIN_EDGES").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_JOIN_EDGES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_LDS_NEGATED_ADD_CAS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(crate) static LDS_CAS_LAST: std::cell::Cell<(u32, usize)> = const { std::cell::Cell::new((0, 0)) };
    pub(crate) static FLAGS_LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub const USER_DATA_SPACE: u32 = 0;
pub const SAMPLER_SPACE: u32 = 0;
pub const ROOT_CBV_SPACE: u32 = 1;

pub const SLOT_STRIDES: u8 = 255;
pub const SLOT_STRIDES_COUNT: u32 = 1 << 21;

pub const SLOT_SHIFTS: u8 = 253;

pub const SLOT_TABLES: u8 = 252;

pub const SLOT_VIEW_ADDRESSES: u8 = 246;

pub fn slot_addresses() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SLOT_ADDRESSES.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_SLOT_ADDRESSES").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_SLOT_ADDRESSES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub const CONSTANTS_IN_HEAP: u32 = 1 << 31;

pub const BYTES_IN_HEAP: u32 = CONSTANTS_IN_HEAP;

pub const CONSTANTS_REACH: u64 = 0x7fff_0000;

pub fn heap_view_slot() -> u32 {
    view_title_limit() + 1
}

pub const LOOP_REPORT_ENTRIES: u32 = 1 << 16;

pub const LOOP_REPORT_DWORDS: u32 = 8;

pub const LOOP_REPORT_PLACE: u32 = 4;

pub const LOOP_REPORT_COUNT: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopStage {
    Compute = 0,
    Pixel = 1,
    Mesh = 2,
    Vertex = 3,
}

impl LoopStage {
    pub fn from_dword(d: u32) -> Option<LoopStage> {
        [LoopStage::Compute, LoopStage::Pixel, LoopStage::Mesh, LoopStage::Vertex].get(d as usize).copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            LoopStage::Compute => "compute",
            LoopStage::Pixel => "pixel",
            LoopStage::Mesh => "mesh",
            LoopStage::Vertex => "vertex",
        }
    }
}

pub fn loop_report_slot() -> u32 {
    heap_view_slot() + 1
}

pub fn loop_report_entry(hash: u64, offset: u32) -> (u32, [u32; 4]) {
    let (hi, lo) = ((hash >> 32) as u32, hash as u32);
    let entry = (lo ^ offset.wrapping_mul(0x9e37_79b1)) & (LOOP_REPORT_ENTRIES - 1);
    (entry, [hi, lo, offset, hi ^ lo ^ offset ^ LOOP_REPORT_MARK])
}

const LOOP_REPORT_MARK: u32 = 0x4c4f_4f50;

pub(crate) const HOST_GROUP_DWORDS: u32 = 8192;

pub fn loop_report_read(d: [u32; 4]) -> Option<(u64, u32)> {
    (d[3] == d[0] ^ d[1] ^ d[2] ^ LOOP_REPORT_MARK).then(|| (u64::from(d[0]) << 32 | u64::from(d[1]), d[2]))
}

pub const SLOT_MEMORY: u8 = 254;
pub const SLOT_FAULTS: u8 = 253;
pub const MEMORY_PAGES: u32 = 1 << 21;
pub const MEMORY_FAULTS: u32 = 4096;
pub const USER_MEMORY_BASE: u32 = 0x100;
pub const USER_VIEW_ADDRESS: u32 = 0x101;
pub const USER_VIEW_BIAS: u32 = 0x103;
pub const USER_GROUP_BASE: u32 = 0x104;
pub const USER_QUAD_MASK: u32 = 0x109;

pub const ZERO_WORD_SPACE: u32 = 2;

pub const USER_DIRECT_ROWS: u32 = 0x10a;
pub const DIRECT_ROWS_MAX: u32 = 15;
pub const DIRECT_CBV_SPACE: u32 = 3;
pub const DIRECT_CBVS: usize = 4;

pub(crate) mod flags {
    pub const RAW_BUFFERS: u64 = 1 << 4;
    pub const DOUBLES: u64 = 1 << 2;
    pub const EARLY_DEPTH: u64 = 1 << 3;
    pub const STENCIL_REF: u64 = 1 << 11;
    pub const TYPED_UAV_LOADS: u64 = 1 << 13;
    pub const WAVE_OPS: u64 = 1 << 19;
    pub const BARYCENTRICS: u64 = 1 << 22;
    pub const INT64: u64 = 1 << 20;
    pub const ATOMIC_TYPED64: u64 = 1 << 27;
    pub const ATOMIC_HEAP64: u64 = 1 << 32;
    pub const RAYTRACING_TIER_1_1: u64 = 1 << 25;
    pub const ROVS: u64 = 1 << 18;
    pub const RESOURCE_HEAP: u64 = 1 << 30;
    pub const SAMPLER_HEAP: u64 = 1 << 31;
}

mod resource {
    pub type Class = u8;
    pub const SRV: Class = 0;
    pub const UAV: Class = 1;
    pub const CBV: Class = 2;
    pub const SAMPLER: Class = 3;

    pub const RAW_BUFFER: u32 = 11;
    pub const CONSTANT_BUFFER: u32 = 13;
    pub const SAMPLER_STATE: u32 = 14;
    pub const ACCELERATION_STRUCTURE: u32 = 16;

    pub const WRITABLE: u32 = 1 << 12;
    pub const ORDERED: u32 = 1 << 13;
    pub const COMPARISON: u32 = 1 << 15;

    pub const SIZE_UNSET: u32 = u32::MAX;
    pub const ROOT_CBV_BYTES: u32 = 65536;
}

const SAMPLER_HEAP_LAST: u32 = 2047;

pub(crate) struct Types {
    pub void: Ty,
    pub i1: Ty,
    pub i32: Ty,
    pub f32: Ty,
    pub handle: Ty,
    pub props: Ty,
    pub bind: Ty,
    pub cbuf_ret: Ty,
    pub res_ret: Ty,
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_FP32_FTZ: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn fp32_ftz() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FP32_FTZ.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_FP32_DENORM").is_none_or(|v| v != "any"))
}

thread_local! {
    static UNPINNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn with_wave_unpinned<R>(f: impl FnOnce() -> R) -> R {
    let was = UNPINNED.replace(true);
    let r = f();
    UNPINNED.set(was);
    r
}

pub fn pinned_wave(dxil: &[u8]) -> Option<u32> {
    let c = crate::dxbc::Container::parse(dxil).ok()?;
    let psv = c.part(crate::dxbc::FourCC::PSV0)?.data;
    let word = |at: usize| Some(u32::from_le_bytes(psv.get(at..at + 4)?.try_into().ok()?));
    if word(0)? < 24 {
        return None;
    }
    let (min, max) = (word(4 + 16)?, word(4 + 20)?);
    (min == max && min != 0).then_some(min)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Mesh {
    pub max_vertices: u32,
    pub max_primitives: u32,
    pub topology: u8,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Geometry {
    pub max_vertices: u32,
}

static VIEW_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_view_heap_limit(null_slot: u32) {
    VIEW_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

pub fn view_heap_limit() -> u32 {
    VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

static TITLE_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_view_title_limit(null_slot: u32) {
    TITLE_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

pub fn view_title_limit() -> u32 {
    TITLE_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) struct Shader {
    pub m: Module,
    pub t: Types,
    pub pixel: bool,
    pub inputs: Vec<SigElement>,
    pub outputs: Vec<SigElement>,
    pub prims: Vec<SigElement>,
    pub mesh: Option<Mesh>,
    pub geometry: Option<Geometry>,
    pub user_data: u32,
    pub zero_word: bool,
    pub samplers: u32,
    pub cmp_samplers: u64,
    pub root_cbvs: Vec<(u8, V)>,
    pub direct_cbvs: Vec<(u32, V)>,
    pub root_srvs: Vec<(u8, V)>,
    pub root_uavs: Vec<(u8, V)>,
    pub flags: u64,
    pub ordered_views: bool,
    pub threads: Option<[u32; 3]>,
    pub wave_size: Option<u32>,
    pub lds_dwords: u32,
    lds: Option<V>,
    pair_counter: bool,
    main: V,
    pub entry: usize,
}

impl Shader {
    pub fn flat_group(&self) -> bool {
        match (self.threads, self.wave_size, self.mesh) {
            (Some(t), Some(wave), None) => {
                wave != 0 && t[0] % wave != 0 && t.iter().product::<u32>() % wave == 0
            }
            _ => false,
        }
    }

    pub fn host_threads(&self) -> Option<[u32; 3]> {
        let t = self.threads?;
        Some(if self.flat_group() { [t.iter().product(), 1, 1] } else { t })
    }

    pub fn new(pixel: bool) -> Self {
        let mut m = Module::default();
        let void = m.void();
        let i1 = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bytes = m.ptr(i8t);
        let t = Types {
            void,
            i1,
            i32: i32t,
            f32: f32t,
            handle: m.named_struct("dx.types.Handle", vec![bytes]),
            props: m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]),
            bind: m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]),
            cbuf_ret: m.named_struct("dx.types.CBufRet.i32", vec![i32t; 4]),
            res_ret: m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]),
        };
        let entry_ty = m.func_ty(void, Vec::new());
        m.ptr(entry_ty);
        let main = m.function("main", entry_ty, None, true);
        let entry = m.new_block();
        Shader {
            m,
            t,
            main,
            entry,
            pixel,
            threads: None,
            wave_size: None,
            mesh: None,
            geometry: None,
            lds_dwords: 0,
            lds: None,
            pair_counter: false,
            user_data: 0,
            zero_word: false,
            samplers: 0,
            cmp_samplers: 0,
            root_cbvs: Vec::new(),
            direct_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            flags: 0,
            ordered_views: false,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
        }
    }

    pub fn pair_lanes(&mut self, mode: u32) -> Result<(), &'static str> {
        let threads = self.threads.map(|t| t.iter().product::<u32>());
        let group = match (threads, self.wave_size, self.mesh) {
            (Some(g), Some(64), None) if g % 64 == 0 => g,
            _ => return Err("lane pairs: not a compute program of whole 64-lane waves"),
        };
        let own = self.lds_dwords > 0 || self.lds.is_some();
        if group != 64 && own && self.lds_dwords >= HOST_GROUP_DWORDS {
            return Err("lane pairs: no dword of group memory left for the console waves' counter");
        }
        let counter = match group {
            64 => None,
            _ if own => {
                let arr = self.m.array(1, self.t.i32);
                self.pair_counter = true;
                Some((self.m.global("lane_pairs", arr, 3), 0, mode))
            }
            _ => {
                self.lds_dwords = 1;
                Some((self.lds(), 0, mode))
            }
        };
        self.m.pair_lanes(counter)?;
        self.threads = Some([group / 2, 1, 1]);
        self.wave_size = Some(32);
        self.flags |= flags::WAVE_OPS;
        Ok(())
    }

    pub(crate) fn group_dwords(&self) -> u32 {
        self.lds.map_or(0, |_| self.lds_dwords) + u32::from(self.pair_counter)
    }

    pub fn lds(&mut self) -> V {
        if let Some(g) = self.lds {
            return g;
        }
        let arr = self.m.array(self.lds_dwords, self.t.i32);
        let g = self.m.global("lds", arr, 3);
        self.lds = Some(g);
        g
    }

    pub fn op(
        &mut self,
        block: usize,
        name: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        let bounded: Vec<V>;
        let args = match opcode {
            139 | 140 | 68 | 69 | 79 | 78 => {
                let at = if opcode == 78 { 2 } else { 1 };
                let most = if matches!(opcode, 68 | 69) { 0x07ff_ffff } else { 0x7fff_ffc0 };
                let i32t = self.t.i32;
                if args.len() > at && self.m.type_of(args[at]) == i32t {
                    let last = self.m.i32(most);
                    let v = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[args[at], last]);
                    let mut all = args.to_vec();
                    all[at] = v;
                    bounded = all;
                    &bounded[..]
                } else {
                    args
                }
            }
            _ => args,
        };
        let mut params = vec![self.t.i32];
        params.extend(args.iter().map(|&a| self.m.type_of(a)));
        let fty = self.m.func_ty(ret, params);
        self.m.ptr(fty);
        let f = self
            .m
            .function(&format!("dx.op.{name}"), fty, Some(attr), false);
        let mut all = vec![self.m.i32(opcode)];
        all.extend(args);
        self.m.call(block, f, all)
    }

    fn properties(&mut self, first: u32, second: u32) -> V {
        let words = [self.m.i32(first), self.m.i32(second)];
        self.m.aggregate(self.t.props, &words)
    }

    fn handle_op(&mut self, block: usize, name: &str, opcode: u32, args: &[V]) -> V {
        let handle = self.t.handle;
        self.op(block, name, Attr::ReadNone, handle, opcode, args)
    }

    fn bound_handle(
        &mut self,
        block: usize,
        register: V,
        space: u32,
        class: resource::Class,
        props: (u32, u32),
    ) -> V {
        let range = [register, register, self.m.i32(space), self.m.i8(class)];
        let range = self.m.aggregate(self.t.bind, &range);
        let nonuniform = self.m.bool(false);
        let made = self.handle_op(block, "createHandleFromBinding", 217, &[range, register, nonuniform]);
        self.annotate(block, made, props.0, props.1)
    }

    fn root_view(&mut self, slot: u8, class: resource::Class, props: (u32, u32)) -> V {
        let register = self.m.i32(u32::from(slot));
        self.bound_handle(self.entry, register, ROOT_CBV_SPACE, class, props)
    }

    pub fn user_data_handle(&mut self) -> V {
        let register = self.m.i32(0);
        let props = (resource::CONSTANT_BUFFER, resource::SIZE_UNSET);
        self.bound_handle(self.entry, register, USER_DATA_SPACE, resource::CBV, props)
    }

    pub fn zero_word_handle(&mut self) -> V {
        let bind = [
            self.m.i32(0),
            self.m.i32(0),
            self.m.i32(ZERO_WORD_SPACE),
            self.m.i8(2),
        ];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let block = self.entry;
        let (i, f) = (self.m.i32(0), self.m.bool(false));
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, i, f],
        );
        self.zero_word = true;
        self.annotate(block, h, 13, 4)
    }

    pub fn root_cbv_handle(&mut self, slot: u8) -> V {
        if let Some(made) = handle_of(&self.root_cbvs, slot) {
            return made;
        }
        let made = self.root_view(slot, resource::CBV, (resource::CONSTANT_BUFFER, resource::ROOT_CBV_BYTES));
        self.root_cbvs.push((slot, made));
        made
    }

    pub fn direct_cbv_handle(&mut self, register: u32) -> V {
        if let Some((_, made)) = self.direct_cbvs.iter().find(|(held, _)| *held == register) {
            return *made;
        }
        let register_value = self.m.i32(register);
        let made = self.bound_handle(
            self.entry,
            register_value,
            DIRECT_CBV_SPACE,
            resource::CBV,
            (resource::CONSTANT_BUFFER, resource::ROOT_CBV_BYTES),
        );
        self.direct_cbvs.push((register, made));
        made
    }

    pub fn root_srv_handle(&mut self, slot: u8) -> V {
        if let Some(made) = handle_of(&self.root_srvs, slot) {
            return made;
        }
        let made = self.root_view(slot, resource::SRV, (resource::RAW_BUFFER, 0));
        self.root_srvs.push((slot, made));
        made
    }

    pub fn rtas_handle(&mut self, slot: u8) -> V {
        if let Some(made) = handle_of(&self.root_srvs, slot) {
            return made;
        }
        let made = self.root_view(slot, resource::SRV, (resource::ACCELERATION_STRUCTURE, 0));
        self.flags |= flags::RAYTRACING_TIER_1_1;
        self.root_srvs.push((slot, made));
        made
    }

    pub fn root_uav_handle(&mut self, slot: u8) -> V {
        if let Some(made) = handle_of(&self.root_uavs, slot) {
            return made;
        }
        let made = self.root_view(slot, resource::UAV, (resource::RAW_BUFFER | resource::WRITABLE, 0));
        self.root_uavs.push((slot, made));
        made
    }

    pub fn sampler_handle(&mut self, block: usize, n: u32) -> V {
        let comparison = if (self.cmp_samplers >> n) & 1 != 0 { resource::COMPARISON } else { 0 };
        let register = self.m.i32(n);
        let props = (resource::SAMPLER_STATE | comparison, 0);
        self.bound_handle(block, register, SAMPLER_SPACE, resource::SAMPLER, props)
    }

    pub fn annotate(&mut self, block: usize, h: V, props0: u32, props1: u32) -> V {
        let props = self.properties(props0, props1);
        self.handle_op(block, "annotateHandle", 216, &[h, props])
    }

    pub fn heap_handle(
        &mut self,
        block: usize,
        index: V,
        sampler: bool,
        nonuniform: bool,
        props: (u32, u32),
    ) -> V {
        let last = if sampler { SAMPLER_HEAP_LAST } else { view_heap_limit() };
        let index = if last == 0 {
            index
        } else {
            let last = self.m.i32(last);
            self.op(block, "binary.i32", Attr::ReadNone, self.t.i32, 40, &[index, last])
        };
        self.flags |= if sampler { flags::SAMPLER_HEAP } else { flags::RESOURCE_HEAP };
        let from_samplers = self.m.bool(sampler);
        let nonuniform = self.m.bool(nonuniform);
        let made = self.handle_op(block, "createHandleFromHeap", 218, &[index, from_samplers, nonuniform]);
        let (mut first, second) = props;
        if self.ordered_views && first & resource::WRITABLE != 0 {
            self.flags |= flags::ROVS;
            first |= resource::ORDERED;
        }
        self.annotate(block, made, first, second)
    }

    pub fn report_loop(&mut self, block: usize, hash: u64, offset: u32, cap: u32, stage: LoopStage) {
        let (entry, d) = loop_report_entry(hash, offset);
        let slot = self.m.i32(loop_report_slot());
        let (s, n) = (self.m.bool(false), self.m.bool(false));
        let h = self.op(block, "createHandleFromHeap", Attr::ReadNone, self.t.handle, 218, &[slot, s, n]);
        let h = self.annotate(block, h, 11 | 0x1000, 0);
        self.flags |= flags::RESOURCE_HEAP;
        let base = entry * LOOP_REPORT_DWORDS * 4;
        let at = self.m.i32(base);
        let undef = self.m.undef(self.t.i32);
        let [d0, d1, d2, d3] = d.map(|x| self.m.i32(x));
        let (all, align) = (self.m.i8(15), self.m.i32(4));
        let void = self.t.void;
        self.op(block, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[h, at, undef, d0, d1, d2, d3, all, align]);
        let at = self.m.i32(base + LOOP_REPORT_PLACE * 4);
        let (cap, stage) = (self.m.i32(cap), self.m.i32(stage as u32));
        let two = self.m.i8(3);
        self.op(block, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[h, at, undef, cap, stage, undef, undef, two, align]);
        if super::loop_caps() {
            let i32t = self.t.i32;
            let (add, one) = (self.m.i32(0), self.m.i32(1));
            let at = self.m.i32(base + LOOP_REPORT_COUNT * 4);
            self.op(block, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, add, at, undef, undef, one]);
        }
    }

    pub fn kill_by_quad_mask(&mut self, block: usize, position: usize, mask: V) {
        use super::bitcode::{Bin, Cast, pred};
        self.inputs[position].usage |= 0b11;
        let one = self.m.i32(1);
        let parity = |s: &mut Self, col: u8| {
            let args = [s.m.i32(position as u32), s.m.i32(0), s.m.i8(col), s.m.undef(s.t.i32)];
            let f = s.op(block, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args);
            let i = s.m.cast(block, Cast::FpToUi, f, s.t.i32);
            s.m.bin(block, Bin::And, i, one)
        };
        let x = parity(self, 0);
        let y = parity(self, 1);
        let y = self.m.bin(block, Bin::Shl, y, one);
        let bit = self.m.bin(block, Bin::Or, x, y);
        let shifted = self.m.bin(block, Bin::LShr, mask, bit);
        let keep = self.m.bin(block, Bin::And, shifted, one);
        let zero = self.m.i32(0);
        let kill = self.m.cmp(block, pred::EQ, keep, zero);
        self.op(block, "discard", Attr::NoUnwind, self.t.void, 82, &[kill]);
    }

    pub fn flush_denormals(&mut self) {
        if fp32_ftz() {
            super::fired("ALU-8");
            self.m.set_attr(self.main, Some(Attr::Ftz));
        }
    }

    pub fn one_mode_per_row(&mut self) {
        let rows: std::collections::BTreeSet<u32> =
            self.inputs.iter().filter(|e| super::out_rows::packs(e.kind)).filter_map(|e| e.row).collect();
        for r in rows {
            let of_row = |e: &SigElement| super::out_rows::packs(e.kind) && e.row == Some(r);
            let read: Vec<u8> = self.inputs.iter().filter(|e| of_row(e) && e.usage != 0).map(|e| e.interp).collect();
            let mode = match read.split_first() {
                Some((&m, rest)) if rest.iter().all(|&x| x == m) => m,
                Some(_) => continue,
                None => {
                    let mut all = self.inputs.iter().filter(|e| of_row(e)).map(|e| e.interp);
                    let first = all.next();
                    if all.all(|x| Some(x) == first) {
                        continue;
                    }
                    1
                }
            };
            for e in self.inputs.iter_mut().filter(|e| of_row(e) && e.usage == 0) {
                if (mode == 1 || e.comp == 9) && e.interp != mode {
                    super::fired("OUT-2-IN");
                    e.interp = mode;
                }
            }
        }
    }

}

fn handle_of(list: &[(u8, V)], slot: u8) -> Option<V> {
    list.iter().find(|&&(s, _)| s == slot).map(|&(_, h)| h)
}

