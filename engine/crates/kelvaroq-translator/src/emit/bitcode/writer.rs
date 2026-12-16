// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::bitstream::Bitstream;
use super::{Attr, Bin, BlockId, Cast, Const, InstId, MdDef, Module, Op, Rmw, Term, Ty, TypeDef};
use super::{V, successors};

const MODULE_BLOCK_ID: u32 = 8;
const PARAMATTR_BLOCK_ID: u32 = 9;
const PARAMATTR_GROUP_BLOCK_ID: u32 = 10;
const CONSTANTS_BLOCK_ID: u32 = 11;
const FUNCTION_BLOCK_ID: u32 = 12;
const VALUE_SYMTAB_BLOCK_ID: u32 = 14;
const METADATA_BLOCK_ID: u32 = 15;
const TYPE_BLOCK_ID_NEW: u32 = 17;

const MODULE_CODE_VERSION: u32 = 1;
const MODULE_CODE_TRIPLE: u32 = 2;
const MODULE_CODE_DATALAYOUT: u32 = 3;
const MODULE_CODE_GLOBALVAR: u32 = 7;
const MODULE_CODE_FUNCTION: u32 = 8;

const PARAMATTR_CODE_ENTRY: u32 = 2;
const PARAMATTR_GRP_CODE_ENTRY: u32 = 3;

const TYPE_CODE_NUMENTRY: u32 = 1;
const TYPE_CODE_VOID: u32 = 2;
const TYPE_CODE_FLOAT: u32 = 3;
const TYPE_CODE_DOUBLE: u32 = 4;
const TYPE_CODE_INTEGER: u32 = 7;
const TYPE_CODE_POINTER: u32 = 8;
const TYPE_CODE_ARRAY: u32 = 11;
const TYPE_CODE_STRUCT_ANON: u32 = 18;
const TYPE_CODE_STRUCT_NAME: u32 = 19;
const TYPE_CODE_STRUCT_NAMED: u32 = 20;
const TYPE_CODE_FUNCTION: u32 = 21;

const CST_CODE_SETTYPE: u32 = 1;
const CST_CODE_UNDEF: u32 = 3;
const CST_CODE_INTEGER: u32 = 4;
const CST_CODE_FLOAT: u32 = 6;
const CST_CODE_AGGREGATE: u32 = 7;

const METADATA_STRING: u32 = 1;
const METADATA_VALUE: u32 = 2;
const METADATA_NODE: u32 = 3;
const METADATA_NAME: u32 = 4;
const METADATA_KIND: u32 = 6;
const METADATA_NAMED_NODE: u32 = 10;

const VST_CODE_ENTRY: u32 = 1;

const FUNC_CODE_DECLAREBLOCKS: u32 = 1;
const FUNC_CODE_INST_BINOP: u32 = 2;
const FUNC_CODE_INST_CAST: u32 = 3;
const FUNC_CODE_INST_RET: u32 = 10;
const FUNC_CODE_INST_BR: u32 = 11;
const FUNC_CODE_INST_PHI: u32 = 16;
const FUNC_CODE_INST_LOAD: u32 = 20;
const FUNC_CODE_INST_EXTRACTVAL: u32 = 26;
const FUNC_CODE_INST_CMP2: u32 = 28;
const FUNC_CODE_INST_VSELECT: u32 = 29;
const FUNC_CODE_INST_CALL: u32 = 34;
const FUNC_CODE_INST_ATOMICRMW: u32 = 38;
const FUNC_CODE_INST_GEP: u32 = 43;
const FUNC_CODE_INST_STORE: u32 = 44;
const FUNC_CODE_INST_CMPXCHG: u32 = 46;

const ATTR_KIND_NO_DUPLICATE: u64 = 12;
const ATTR_KIND_NO_UNWIND: u64 = 18;
const ATTR_KIND_READ_NONE: u64 = 20;
const ATTR_KIND_READ_ONLY: u64 = 21;
const ENUM_ATTRIBUTE: u64 = 0;
const STRING_ATTRIBUTE_WITH_VALUE: u64 = 4;
const FUNCTION_INDEX: u64 = 0xFFFF_FFFF;

const LINKAGE_EXTERNAL: u64 = 0;
const LINKAGE_INTERNAL: u64 = 3;
const ALIGN_4: u64 = 3;
const SEQ_CST: u64 = 6;
const CROSS_THREAD: u64 = 1;
const CALL_EXPLICIT_TYPE: u64 = 1 << 15;

const TRIPLE: &str = "dxil-ms-dx";
const DATA_LAYOUT: &str =
    "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64";

const FIXED_KINDS: [&str; 14] = [
    "dbg",
    "tbaa",
    "prof",
    "fpmath",
    "range",
    "tbaa.struct",
    "invariant.load",
    "alias.scope",
    "noalias",
    "nontemporal",
    "llvm.mem.parallel_loop_access",
    "nonnull",
    "dereferenceable",
    "dereferenceable_or_null",
];

const GROUPS: [Attr; 5] =
    [Attr::ReadNone, Attr::NoUnwind, Attr::ReadOnly, Attr::NoDuplicate, Attr::Ftz];

const NO_VALUE: u64 = u64::MAX;
const NOWHERE: u64 = u32::MAX as u64;

impl Bin {
    fn code(self) -> u64 {
        match self {
            Bin::Add => 0,
            Bin::Sub => 1,
            Bin::Mul => 2,
            Bin::UDiv => 3,
            Bin::SDiv => 4,
            Bin::URem => 5,
            Bin::Shl => 7,
            Bin::LShr => 8,
            Bin::AShr => 9,
            Bin::And => 10,
            Bin::Or => 11,
            Bin::Xor => 12,
        }
    }
}

impl Cast {
    fn code(self) -> u64 {
        match self {
            Cast::Trunc => 0,
            Cast::ZExt => 1,
            Cast::SExt => 2,
            Cast::FpToUi => 3,
            Cast::FpToSi => 4,
            Cast::UiToFp => 5,
            Cast::SiToFp => 6,
            Cast::Bitcast => 11,
        }
    }
}

impl Rmw {
    fn code(self) -> u64 {
        match self {
            Rmw::Xchg => 0,
            Rmw::Add => 1,
            Rmw::Sub => 2,
            Rmw::And => 3,
            Rmw::Or => 5,
            Rmw::Xor => 6,
            Rmw::Max => 7,
            Rmw::Min => 8,
            Rmw::UMax => 9,
            Rmw::UMin => 10,
        }
    }
}

impl Attr {
    fn group(self) -> u64 {
        match self {
            Attr::ReadNone => 1,
            Attr::NoUnwind => 2,
            Attr::ReadOnly => 3,
            Attr::NoDuplicate => 4,
            Attr::Ftz => 5,
        }
    }

    fn encode(self, ops: &mut Vec<u64>) {
        let kinds: &[u64] = match self {
            Attr::ReadNone => &[ATTR_KIND_NO_UNWIND, ATTR_KIND_READ_NONE],
            Attr::NoUnwind => &[ATTR_KIND_NO_UNWIND],
            Attr::ReadOnly => &[ATTR_KIND_NO_UNWIND, ATTR_KIND_READ_ONLY],
            Attr::NoDuplicate => &[ATTR_KIND_NO_DUPLICATE, ATTR_KIND_NO_UNWIND],
            Attr::Ftz => {
                ops.push(STRING_ATTRIBUTE_WITH_VALUE);
                for text in ["fp32-denorm-mode", "ftz"] {
                    ops.extend(text.bytes().map(u64::from));
                    ops.push(0);
                }
                return;
            }
        };
        for &kind in kinds {
            ops.extend([ENUM_ATTRIBUTE, kind]);
        }
    }
}

fn signed(v: i64) -> u64 {
    let doubled = v.unsigned_abs() << 1;
    if v < 0 { doubled | 1 } else { doubled }
}

fn type_number(t: Ty) -> u64 {
    u64::from(t.0)
}

struct Sink {
    out: Bitstream,
    ops: Vec<u64>,
}

impl Sink {
    fn start(&mut self) -> &mut Vec<u64> {
        self.ops.clear();
        &mut self.ops
    }

    fn flush(&mut self, code: u32) {
        self.out.record(code, &self.ops);
    }

    fn text(&mut self, code: u32, head: &[u64], text: &str) {
        let ops = self.start();
        ops.extend_from_slice(head);
        ops.extend(text.bytes().map(u64::from));
        self.flush(code);
    }
}

struct Layout {
    written: Vec<BlockId>,
    branch_to: Vec<u64>,
    phi_from: Vec<u64>,
}

fn reverse_postorder(m: &Module) -> Vec<BlockId> {
    let mut done = Vec::with_capacity(m.blocks.len());
    if m.blocks.is_empty() {
        return done;
    }
    let mut entered = vec![false; m.blocks.len()];
    entered[0] = true;
    let mut path: Vec<(BlockId, usize)> = vec![(0, 0)];
    while let Some(last) = path.last_mut() {
        let (b, tried) = *last;
        let Some(&next) = successors(m.blocks[b].term).get(tried) else {
            done.push(b);
            path.pop();
            continue;
        };
        last.1 = tried + 1;
        if !entered[next] {
            entered[next] = true;
            path.push((next, 0));
        }
    }
    done.reverse();
    done
}

impl Layout {
    fn of(m: &Module) -> Layout {
        let count = m.blocks.len();
        let order = reverse_postorder(m);
        let mut rank = vec![usize::MAX; count];
        for (k, &b) in order.iter().enumerate() {
            rank[b] = k;
        }
        let mut ways_in = vec![0usize; count];
        let mut came_from = vec![0; count];
        for &b in &order {
            for &s in successors(m.blocks[b].term).iter() {
                ways_in[s] += 1;
                came_from[s] = b;
            }
        }
        let fold = |b: BlockId| -> Option<(BlockId, BlockId)> {
            let block = &m.blocks[b];
            let Some(Term::Br(header)) = block.term else { return None };
            let empty = block.phis.is_empty() && block.body.is_empty();
            if !empty || ways_in[b] != 1 || rank[header] >= rank[b] {
                return None;
            }
            let from = came_from[b];
            let back = successors(m.blocks[from].term)
                .iter()
                .any(|&s| s == header || (s != b && rank[s] <= rank[from]));
            (!back).then_some((header, from))
        };
        let folds: Vec<Option<(BlockId, BlockId)>> = order.iter().map(|&b| fold(b)).collect();
        let mut written = Vec::with_capacity(order.len());
        let mut branch_to = vec![NOWHERE; count];
        for (&b, folded) in order.iter().zip(&folds) {
            if folded.is_none() {
                branch_to[b] = written.len() as u64;
                written.push(b);
            }
        }
        let mut phi_from = branch_to.clone();
        for (&b, folded) in order.iter().zip(&folds) {
            if let Some((header, from)) = *folded {
                branch_to[b] = branch_to[header];
                phi_from[b] = phi_from[from];
            }
        }
        Layout { written, branch_to, phi_from }
    }
}

struct Numbers {
    first_func: u64,
    first_const: u64,
    first_inst: u64,
    insts: Vec<u64>,
}

impl Numbers {
    fn of(m: &Module, layout: &Layout, live: &[bool]) -> Numbers {
        let first_func = m.globals.len() as u64;
        let first_const = first_func + m.funcs.len() as u64;
        let first_inst = first_const + m.consts.len() as u64;
        let mut insts = vec![NO_VALUE; m.insts.len()];
        let mut next = first_inst;
        for &b in &layout.written {
            let block = &m.blocks[b];
            let phis = block.phis.iter().filter(|&&i| live[i as usize]);
            for &i in phis.chain(&block.body) {
                if !m.is_void(m.insts[i as usize].ty) {
                    insts[i as usize] = next;
                    next += 1;
                }
            }
        }
        Numbers { first_func, first_const, first_inst, insts }
    }

    fn absolute(&self, v: V) -> u64 {
        match v {
            V::Global(g) => u64::from(g),
            V::Func(f) => self.first_func + u64::from(f),
            V::Const(c) => self.first_const + u64::from(c),
            V::Inst(i) => match self.insts[i as usize] {
                NO_VALUE => panic!("instruction {i} has no value to use (void, or not written)"),
                n => n,
            },
        }
    }

    fn relative(&self, at: u64, v: V) -> u64 {
        let n = self.absolute(v);
        assert!(n < at, "a forward reference outside a phi: {v:?} ({n}) at {at}");
        at - n
    }
}

impl Module {
    pub fn write(&self) -> Vec<u8> {
        let layout = Layout::of(self);
        let live = self.live();
        let numbers = Numbers::of(self, &layout, &live);
        let mut sink = Sink { out: Bitstream::new(*b"BC\xC0\xDE"), ops: Vec::new() };
        sink.out.enter(MODULE_BLOCK_ID, 3);
        sink.out.record(MODULE_CODE_VERSION, &[1]);
        self.write_attributes(&mut sink);
        self.write_types(&mut sink);
        sink.text(MODULE_CODE_TRIPLE, &[], TRIPLE);
        sink.text(MODULE_CODE_DATALAYOUT, &[], DATA_LAYOUT);
        self.write_declarations(&numbers, &mut sink);
        self.write_constants(&numbers, &mut sink);
        self.write_metadata(&numbers, &mut sink);
        self.write_symbols(&mut sink);
        self.write_main(&layout, &live, &numbers, &mut sink);
        sink.out.exit();
        sink.out.finish()
    }

    fn write_attributes(&self, sink: &mut Sink) {
        let ftz = self.funcs.iter().any(|f| f.attr == Some(Attr::Ftz));
        let groups = if ftz { &GROUPS[..] } else { &GROUPS[..4] };
        sink.out.enter(PARAMATTR_GROUP_BLOCK_ID, 3);
        for &attr in groups {
            let ops = sink.start();
            ops.extend([attr.group(), FUNCTION_INDEX]);
            attr.encode(ops);
            sink.flush(PARAMATTR_GRP_CODE_ENTRY);
        }
        sink.out.exit();
        sink.out.enter(PARAMATTR_BLOCK_ID, 3);
        for &attr in groups {
            sink.out.record(PARAMATTR_CODE_ENTRY, &[attr.group()]);
        }
        sink.out.exit();
    }

    fn write_types(&self, sink: &mut Sink) {
        sink.out.enter(TYPE_BLOCK_ID_NEW, 4);
        sink.out.record(TYPE_CODE_NUMENTRY, &[self.types.len() as u64]);
        for def in &self.types {
            if let TypeDef::Struct(Some(name), _) = def {
                sink.text(TYPE_CODE_STRUCT_NAME, &[], name);
            }
            let ops = sink.start();
            let code = match def {
                TypeDef::Void => TYPE_CODE_VOID,
                TypeDef::Float => TYPE_CODE_FLOAT,
                TypeDef::Double => TYPE_CODE_DOUBLE,
                TypeDef::Int(width) => {
                    ops.push(u64::from(*width));
                    TYPE_CODE_INTEGER
                }
                TypeDef::Ptr(to, space) => {
                    ops.extend([type_number(*to), u64::from(*space)]);
                    TYPE_CODE_POINTER
                }
                TypeDef::Array(length, of) => {
                    ops.extend([u64::from(*length), type_number(*of)]);
                    TYPE_CODE_ARRAY
                }
                TypeDef::Struct(name, fields) => {
                    ops.push(0);
                    ops.extend(fields.iter().map(|&f| type_number(f)));
                    if name.is_some() { TYPE_CODE_STRUCT_NAMED } else { TYPE_CODE_STRUCT_ANON }
                }
                TypeDef::Func(ret, params) => {
                    ops.extend([0, type_number(*ret)]);
                    ops.extend(params.iter().map(|&p| type_number(p)));
                    TYPE_CODE_FUNCTION
                }
            };
            sink.flush(code);
        }
        sink.out.exit();
    }

    fn write_declarations(&self, numbers: &Numbers, sink: &mut Sink) {
        for g in &self.globals {
            let (constant, init, linkage) = match g.init {
                Some(c) => (1, numbers.first_const + u64::from(c) + 1, LINKAGE_INTERNAL),
                None => (0, 0, LINKAGE_EXTERNAL),
            };
            let flags = (u64::from(g.space) << 2) | 2 | constant;
            let record = [type_number(g.ty), flags, init, linkage, ALIGN_4, 0];
            sink.out.record(MODULE_CODE_GLOBALVAR, &record);
        }
        for f in &self.funcs {
            let declaration = u64::from(!f.body);
            let group = f.attr.map_or(0, Attr::group);
            let mut ops = [0; 14];
            ops[..5].copy_from_slice(&[type_number(f.ty), 0, declaration, 0, group]);
            sink.out.record(MODULE_CODE_FUNCTION, &ops);
        }
    }

    fn write_constants(&self, numbers: &Numbers, sink: &mut Sink) {
        sink.out.enter(CONSTANTS_BLOCK_ID, 4);
        let mut current = None;
        for (ty, c) in &self.consts {
            if current != Some(*ty) {
                sink.out.record(CST_CODE_SETTYPE, &[type_number(*ty)]);
                current = Some(*ty);
            }
            match c {
                Const::Undef => sink.out.record(CST_CODE_UNDEF, &[]),
                Const::Int(v) => sink.out.record(CST_CODE_INTEGER, &[signed(*v)]),
                Const::Float(bits) => sink.out.record(CST_CODE_FLOAT, &[u64::from(*bits)]),
                Const::Aggregate(fields) => {
                    let ops = sink.start();
                    ops.extend(fields.iter().map(|&f| numbers.first_const + u64::from(f)));
                    sink.flush(CST_CODE_AGGREGATE);
                }
            }
        }
        sink.out.exit();
    }

    fn write_metadata(&self, numbers: &Numbers, sink: &mut Sink) {
        sink.out.enter(METADATA_BLOCK_ID, 3);
        for def in &self.mds {
            match def {
                MdDef::Str(s) => sink.text(METADATA_STRING, &[], s),
                MdDef::Value(ty, v) => {
                    sink.out.record(METADATA_VALUE, &[type_number(*ty), numbers.absolute(*v)]);
                }
                MdDef::Node(operands) => {
                    let ops = sink.start();
                    ops.extend(operands.iter().map(|o| o.map_or(0, |md| u64::from(md.0) + 1)));
                    sink.flush(METADATA_NODE);
                }
            }
        }
        for (name, nodes) in &self.named {
            sink.text(METADATA_NAME, &[], name);
            let ops = sink.start();
            ops.extend(nodes.iter().map(|md| u64::from(md.0)));
            sink.flush(METADATA_NAMED_NODE);
        }
        sink.out.exit();
        sink.out.enter(METADATA_BLOCK_ID, 3);
        for (kind, name) in (0u64..).zip(FIXED_KINDS) {
            sink.text(METADATA_KIND, &[kind], name);
        }
        sink.out.exit();
    }

    fn write_symbols(&self, sink: &mut Sink) {
        sink.out.enter(VALUE_SYMTAB_BLOCK_ID, 4);
        let names = self.globals.iter().map(|g| &g.name).chain(self.funcs.iter().map(|f| &f.name));
        for (number, name) in (0u64..).zip(names) {
            sink.text(VST_CODE_ENTRY, &[number], name);
        }
        sink.out.exit();
    }

    fn write_main(&self, layout: &Layout, live: &[bool], numbers: &Numbers, sink: &mut Sink) {
        sink.out.enter(FUNCTION_BLOCK_ID, 4);
        sink.out.record(FUNC_CODE_DECLAREBLOCKS, &[layout.written.len() as u64]);
        let mut next = numbers.first_inst;
        for &b in &layout.written {
            let block = &self.blocks[b];
            let phis = block.phis.iter().filter(|&&i| live[i as usize]);
            for &i in phis.chain(&block.body) {
                self.write_instruction(i, next, layout, numbers, sink);
                if numbers.insts[i as usize] != NO_VALUE {
                    next += 1;
                }
            }
            let ops = sink.start();
            match block.term {
                Some(Term::Ret) => {}
                Some(Term::Br(to)) => ops.push(layout.branch_to[to]),
                Some(Term::CondBr(c, t, f)) => {
                    let condition = numbers.relative(next, c);
                    ops.extend([layout.branch_to[t], layout.branch_to[f], condition]);
                }
                None => panic!("block {b} is written without an end"),
            }
            let ret = matches!(block.term, Some(Term::Ret));
            let code = if ret { FUNC_CODE_INST_RET } else { FUNC_CODE_INST_BR };
            sink.flush(code);
        }
        sink.out.exit();
    }

    fn write_instruction(
        &self,
        i: InstId,
        at: u64,
        layout: &Layout,
        numbers: &Numbers,
        sink: &mut Sink,
    ) {
        let inst = &self.insts[i as usize];
        let back = |v: V| numbers.relative(at, v);
        let ops = sink.start();
        let code = match &inst.op {
            Op::Bin(op, a, b) => {
                ops.extend([back(*a), back(*b), op.code()]);
                FUNC_CODE_INST_BINOP
            }
            Op::Cast(op, v) => {
                ops.extend([back(*v), type_number(inst.ty), op.code()]);
                FUNC_CODE_INST_CAST
            }
            Op::Cmp(p, a, b) => {
                ops.extend([back(*a), back(*b), u64::from(*p)]);
                FUNC_CODE_INST_CMP2
            }
            Op::Select(c, t, f) => {
                ops.extend([back(*t), back(*f), back(*c)]);
                FUNC_CODE_INST_VSELECT
            }
            Op::Extract(agg, k) => {
                ops.extend([back(*agg), u64::from(*k)]);
                FUNC_CODE_INST_EXTRACTVAL
            }
            Op::Call(f, args) => {
                let callee = &self.funcs[*f as usize];
                ops.extend([0, CALL_EXPLICIT_TYPE, type_number(callee.ty), back(V::Func(*f))]);
                ops.extend(args.iter().map(|&a| back(a)));
                FUNC_CODE_INST_CALL
            }
            Op::Phi(incoming) => {
                ops.push(type_number(inst.ty));
                for &(v, from) in incoming {
                    let distance = at as i64 - numbers.absolute(v) as i64;
                    ops.extend([signed(distance), layout.phi_from[from]]);
                }
                FUNC_CODE_INST_PHI
            }
            Op::Gep(pointee, base, indices) => {
                ops.extend([0, type_number(*pointee), back(*base)]);
                ops.extend(indices.iter().map(|&x| back(x)));
                FUNC_CODE_INST_GEP
            }
            Op::Load(p) => {
                ops.extend([back(*p), type_number(inst.ty), ALIGN_4, 0]);
                FUNC_CODE_INST_LOAD
            }
            Op::Store(p, v) => {
                ops.extend([back(*p), back(*v), ALIGN_4, 0]);
                FUNC_CODE_INST_STORE
            }
            Op::AtomicRmw(op, p, v) => {
                ops.extend([back(*p), back(*v), op.code(), 0, SEQ_CST, CROSS_THREAD]);
                FUNC_CODE_INST_ATOMICRMW
            }
            Op::CmpXchg(p, expected, new) => {
                ops.extend([back(*p), back(*expected), back(*new)]);
                ops.extend([0, SEQ_CST, CROSS_THREAD, SEQ_CST, 0]);
                FUNC_CODE_INST_CMPXCHG
            }
        };
        sink.flush(code);
    }
}
