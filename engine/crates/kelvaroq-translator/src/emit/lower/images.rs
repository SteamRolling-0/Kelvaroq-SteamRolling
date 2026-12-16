// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod sampling;

use super::{Lower, Why};
use crate::emit::bitcode::{Attr, Bin, Cast, Ty, V};
use crate::emit::shader::flags;
use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Reg};
use crate::native::ResourceType;
use crate::resource::{Site, Source};

const ADDRESS: Why = "an image address";
const RESULT: Why = "an image result";

const TEXTURE_LOAD: u32 = 66;
const TEXTURE_STORE: u32 = 67;
const GET_DIMENSIONS: u32 = 72;
const ATOMIC_BIN_OP: u32 = 78;
const ATOMIC_COMPARE_EXCHANGE: u32 = 79;
const LEGACY_F16_TO_F32: u32 = 131;

const UAV_BIT: u32 = 0x1000;
const FOUR_FLOATS: u32 = 0x409;
const ONE_U32: u32 = 0x105;
const ONE_U64: u32 = 0x107;

#[derive(Clone, Copy)]
struct Shape {
    kind: u32,
    coords: usize,
    space: usize,
    slopes: usize,
    offsets: usize,
}

impl Shape {
    fn of(dim: u8, name: &str) -> Option<Shape> {
        let cube_read = name.starts_with("image_sample")
            || name.starts_with("image_gather")
            || name == "image_get_resinfo";
        let (kind, coords, space, slopes) = match dim {
            0 => (1, 1, 1, 1),
            1 => (2, 2, 2, 2),
            2 => (4, 3, 3, 3),
            3 if cube_read => (5, 3, 3, 2),
            4 => (6, 2, 1, 1),
            5 => (7, 3, 2, 2),
            _ => return None,
        };
        let offsets = if kind == 5 { 0 } else { space };
        Some(Shape {
            kind,
            coords,
            space,
            slopes,
            offsets,
        })
    }

    fn cube(self) -> bool {
        self.kind == 5
    }
}

struct Image<'l, 'a> {
    l: &'l mut Lower<'a>,
    inst: &'l Inst,
    name: &'static str,
    site: Site,
    guard: Option<V>,
    shape: Shape,
    addr: &'l [Operand],
    data: Operand,
    dmask: u8,
    a16: bool,
    d16: bool,
    unorm: bool,
    glc: bool,
    uav: bool,
    resource: &'l Source,
}

enum Fetched {
    One(V),
    Chosen(Vec<V>, V),
    Texels([V; 4]),
    Written,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Sample,
    SampleBias,
    SampleLevel,
    SampleGrad,
    SampleCmp,
    SampleCmpLevelZero,
    Load,
    Size,
    Gather,
    Level,
}

impl Reading {
    fn of(name: &str, pixel: bool) -> Option<Reading> {
        Some(match name {
            "image_sample" | "image_sample_o" | "image_sample_cl" => Reading::Sample,
            "image_sample_lz" | "image_sample_l" | "image_sample_lz_o" => Reading::SampleLevel,
            "image_sample_b" | "image_sample_b_cl" => Reading::SampleBias,
            "image_sample_c_lz" => Reading::SampleCmpLevelZero,
            "image_sample_d" | "image_sample_d_cl" => Reading::SampleGrad,
            "image_get_lod" if pixel => Reading::Level,
            "image_sample_c" | "image_sample_c_cl" if pixel => Reading::SampleCmp,
            "image_gather4" | "image_gather4_lz" | "image_gather4_lz_o" | "image_gather4_l"
            | "image_gather4_l_o" => Reading::Gather,
            "image_load" | "image_load_mip" => Reading::Load,
            "image_get_resinfo" => Reading::Size,
            _ => return None,
        })
    }

    fn sampled(self) -> bool {
        !matches!(self, Reading::Load | Reading::Size)
    }
}

impl Lower<'_> {
    pub(super) fn lower_image(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Image {
            data,
            addr,
            dmask,
            dim,
            unorm,
            a16,
            d16,
            tfe,
            lwe,
            cache,
            ..
        } = &inst.fields
        else {
            panic!("an image instruction without MIMG fields")
        };
        if *tfe || *lwe {
            return Err("an image access with tfe or lwe");
        }
        let name = inst.name();
        let dmask = if *dmask == 0 { 1 } else { *dmask };
        let site = (b, i);
        let guard = self.guard(b, i)?;
        let shape = Shape::of(*dim, name).ok_or("an image dimension (cube loads or MSAA)")?;
        let resource = *self
            .descriptors
            .get(&(site, false))
            .ok_or("an untracked image")?;
        let store = name.starts_with("image_store");
        let uav = store
            || self
                .used_kind(resource)
                .is_some_and(|used| matches!(used.kind, ResourceType::Uav));
        let mut image = Image {
            l: self,
            inst,
            name,
            site,
            guard,
            shape,
            addr,
            data: *data,
            dmask,
            a16: *a16,
            d16: *d16,
            unorm: *unorm,
            glc: cache.glc,
            uav,
            resource,
        };
        if let Some(operation) = name.strip_prefix("image_atomic_") {
            image.atomic(operation)
        } else if store {
            image.store()
        } else {
            image.read()
        }
    }
}

fn address_register(addr: &[Operand], j: usize) -> Option<u8> {
    addr.iter()
        .filter_map(|op| match *op {
            Operand::Vector { reg, dwords } => Some((reg, dwords)),
            _ => None,
        })
        .flat_map(|(reg, dwords)| (0..dwords).filter_map(move |k| reg.checked_add(k)))
        .nth(j)
}

fn atomic_code(operation: &str) -> Option<Option<u32>> {
    Some(Some(match operation {
        "add" | "sub" => 0,
        "and" => 1,
        "or" => 2,
        "xor" => 3,
        "smin" => 4,
        "smax" => 5,
        "umin" => 6,
        "umax" => 7,
        "swap" => 8,
        "cmpswap" => return Some(None),
        _ => return None,
    }))
}

impl Image<'_, '_> {
    fn int(&mut self, x: u32) -> V {
        self.l.s.m.i32(x)
    }

    fn float(&mut self, bits: u32) -> V {
        self.l.s.m.f32(bits)
    }

    fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        self.l.s.m.bin(self.l.cur, op, a, b)
    }

    fn cast(&mut self, op: Cast, x: V, to: Ty) -> V {
        self.l.s.m.cast(self.l.cur, op, x, to)
    }

    fn extract(&mut self, of: V, index: u32) -> V {
        self.l.s.m.extract(self.l.cur, of, index)
    }

    fn call(&mut self, name: &str, attr: Attr, ret: Ty, opcode: u32, args: &[V]) -> V {
        self.l.s.op(self.l.cur, name, attr, ret, opcode, args)
    }

    fn coordinate_float(&mut self, x: V) -> V {
        if self.a16 {
            self.f16_to_f32(x)
        } else {
            self.l.as_float(x)
        }
    }

    fn f16_to_f32(&mut self, x: V) -> V {
        let f32t = self.l.s.t.f32;
        self.call(
            "legacyF16ToF32",
            Attr::ReadNone,
            f32t,
            LEGACY_F16_TO_F32,
            &[x],
        )
    }

    fn word(&mut self, j: usize) -> Result<V, Why> {
        let reg = address_register(self.addr, j).ok_or(ADDRESS)?;
        let value = self.inst.read(Reg::V(reg)).ok_or(ADDRESS)?;
        self.l.i32_of(value)
    }

    fn component(&mut self, base: usize, k: usize) -> Result<V, Why> {
        if !self.a16 {
            return self.word(base + k);
        }
        let word = self.word(base + k / 2)?;
        Ok(self.half(word, k))
    }

    fn half(&mut self, word: V, k: usize) -> V {
        let shift = self.int(16 * (k % 2) as u32);
        let low = self.int(0xFFFF);
        let moved = self.bin(Bin::LShr, word, shift);
        self.bin(Bin::And, moved, low)
    }

    fn texel_coordinates(&mut self) -> Result<[V; 3], Why> {
        let i32t = self.l.s.t.i32;
        let undef = self.l.s.m.undef(i32t);
        let mut at = [undef; 3];
        for (k, slot) in at.iter_mut().enumerate().take(self.shape.coords) {
            *slot = self.component(0, k)?;
        }
        Ok(at)
    }

    fn view_properties(&self) -> (u32, u32) {
        let uav = if self.uav { UAV_BIT } else { 0 };
        (self.shape.kind | uav, FOUR_FLOATS)
    }

    fn dimensions(&mut self, h: V, level: Option<V>) -> V {
        let i32t = self.l.s.t.i32;
        let dims = self
            .l
            .s
            .m
            .named_struct("dx.types.Dimensions", vec![i32t; 4]);
        let level = match level {
            Some(level) => level,
            None => self.int(0),
        };
        self.call(
            "getDimensions",
            Attr::ReadOnly,
            dims,
            GET_DIMENSIONS,
            &[h, level],
        )
    }

    fn atomic(&mut self, operation: &str) -> Result<(), Why> {
        let code = atomic_code(operation).ok_or(self.name)?;
        if self.d16 || self.a16 {
            return Err("a 16-bit image atomic");
        }
        let exchange = code.is_none();
        let wide = match (exchange, self.dmask) {
            (false, 1) | (true, 3) => false,
            (false, 3) | (true, 15) => true,
            _ => return Err("an image atomic data mask"),
        };
        let [c0, c1, c2] = self.texel_coordinates()?;
        let Operand::Vector { reg, .. } = self.data else {
            return Err("image atomic data");
        };
        let dwords = (1 + u8::from(wide)) * (1 + u8::from(exchange));
        let words = self.l.vgprs(self.inst, &self.data, dwords)?;
        let (ty, element) = if wide {
            self.l.s.flags |= flags::INT64 | flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64;
            (self.l.s.m.int(64), ONE_U64)
        } else {
            (self.l.s.t.i32, ONE_U32)
        };
        let origin = if wide {
            self.l.join64(words[0], words[1])
        } else {
            words[0]
        };
        let value = if operation == "sub" {
            let zero = self.l.s.m.int_const(ty, 0);
            self.bin(Bin::Sub, zero, origin)
        } else {
            origin
        };
        let props = (self.shape.kind | UAV_BIT, element);
        let h = self.l.handle(self.site, self.resource, false, props)?;
        let (name, opcode, args) = match code {
            None => {
                let expected = if wide {
                    self.l.join64(words[2], words[3])
                } else {
                    words[1]
                };
                let name = if wide {
                    "atomicCompareExchange.i64"
                } else {
                    "atomicCompareExchange.i32"
                };
                let args = [h, c0, c1, c2, expected, value];
                (name, ATOMIC_COMPARE_EXCHANGE, args)
            }
            Some(code) => {
                let code = self.int(code);
                let name = if wide {
                    "atomicBinOp.i64"
                } else {
                    "atomicBinOp.i32"
                };
                (name, ATOMIC_BIN_OP, [h, code, c0, c1, c2, value])
            }
        };
        let at = self.l.begin_guarded(self.guard);
        let before = self.call(name, Attr::NoUnwind, ty, opcode, &args);
        if !self.glc {
            self.l.end_guarded(at, &[]);
            return Ok(());
        }
        let joined = self.l.end_guarded(at, &[(before, origin)])[0];
        let inst = self.inst;
        if wide {
            let (lo, hi) = self.l.split64(joined);
            self.l.write(inst, Reg::V(reg), lo, None);
            self.l.write(inst, Reg::V(reg.wrapping_add(1)), hi, None);
        } else {
            self.l.write(inst, Reg::V(reg), joined, None);
        }
        Ok(())
    }

    fn store(&mut self) -> Result<(), Why> {
        if self.name != "image_store" {
            return Err("an image store to a mip level");
        }
        if self.dmask != 0xF {
            return Err("an image store of some channels");
        }
        let [c0, c1, c2] = self.texel_coordinates()?;
        let Operand::Vector { reg, .. } = self.data else {
            return Err("image store data");
        };
        let mut texel = [c0; 4];
        for (k, channel) in (0u8..).zip(texel.iter_mut()) {
            let at = if self.d16 {
                reg.checked_add(k / 2)
            } else {
                reg.checked_add(k)
            };
            let value = at
                .and_then(|r| self.inst.read(Reg::V(r)))
                .ok_or("image store data")?;
            *channel = if self.d16 {
                let mut x = self.l.i32_of(value)?;
                if k % 2 == 1 {
                    let sixteen = self.int(16);
                    x = self.bin(Bin::LShr, x, sixteen);
                }
                self.f16_to_f32(x)
            } else {
                self.l.float_of(value)?
            };
        }
        let props = (self.shape.kind | UAV_BIT, FOUR_FLOATS);
        let h = self.l.handle(self.site, self.resource, false, props)?;
        let at = self.l.begin_guarded(self.guard);
        let every_channel = self.l.s.m.i8(0xF);
        let void = self.l.s.t.void;
        let [v0, v1, v2, v3] = texel;
        self.call(
            "textureStore.f32",
            Attr::NoUnwind,
            void,
            TEXTURE_STORE,
            &[h, c0, c1, c2, v0, v1, v2, v3, every_channel],
        );
        self.l.end_guarded(at, &[]);
        Ok(())
    }

    fn read(&mut self) -> Result<(), Why> {
        let clamped = self.name.ends_with("_cl");
        let reading = Reading::of(self.name, self.l.s.pixel).ok_or(self.name)?;
        if reading == Reading::Size {
            return self.size();
        }
        if self.uav && reading != Reading::Load {
            return Err("sampling a UAV");
        }
        let props = self.view_properties();
        let h = self.l.handle(self.site, self.resource, false, props)?;
        let (f32t, i32t) = (self.l.s.t.f32, self.l.s.t.i32);
        self.l.s.m.undef(f32t);
        self.l.s.m.undef(i32t);
        let fetched = if reading.sampled() {
            self.sample(reading, h, clamped)?
        } else {
            Fetched::One(self.load(h)?)
        };
        self.write_results(fetched, reading == Reading::Gather)
    }

    fn load(&mut self, h: V) -> Result<V, Why> {
        let [c0, c1, c2] = self.texel_coordinates()?;
        let i32t = self.l.s.t.i32;
        let undef = self.l.s.m.undef(i32t);
        let level = if self.name == "image_load_mip" {
            self.component(0, self.shape.coords)?
        } else if self.uav {
            self.l.s.flags |= flags::TYPED_UAV_LOADS;
            undef
        } else {
            self.int(0)
        };
        let ret = self.l.s.t.res_ret;
        Ok(self.call(
            "textureLoad.f32",
            Attr::ReadOnly,
            ret,
            TEXTURE_LOAD,
            &[h, level, c0, c1, c2, undef, undef, undef],
        ))
    }

    fn size(&mut self) -> Result<(), Why> {
        let props = self.view_properties();
        let h = self.l.handle(self.site, self.resource, false, props)?;
        let level = if self.uav {
            let i32t = self.l.s.t.i32;
            self.l.s.m.undef(i32t)
        } else {
            self.component(0, 0)?
        };
        let dims = self.dimensions(h, Some(level));
        let one = self.int(1);
        let Operand::Vector { reg, .. } = self.data else {
            return Err(RESULT);
        };
        let filled: &[u32] = match self.shape.kind {
            1 => &[0, 3],
            2 | 5 | 6 => &[0, 1, 3],
            _ => &[0, 1, 2, 3],
        };
        let (inst, guard, dmask) = (self.inst, self.guard, self.dmask);
        let mut next = reg;
        for channel in (0..4u32).filter(|&ch| (dmask >> ch) & 1 != 0) {
            let value = if (channel == 3 && self.uav) || !filled.contains(&channel) {
                one
            } else {
                self.extract(dims, channel)
            };
            self.l.write(inst, Reg::V(next), value, guard);
            next = next.wrapping_add(1);
        }
        Ok(())
    }

    fn write_results(&mut self, fetched: Fetched, gather: bool) -> Result<(), Why> {
        if let Fetched::Written = fetched {
            return Ok(());
        }
        let Operand::Vector { reg, .. } = self.data else {
            return Err(RESULT);
        };
        let channels = if gather { 0xF } else { self.dmask };
        let mut words: [Option<V>; 4] = [None; 4];
        for (slot, channel) in words
            .iter_mut()
            .zip((0..4u32).filter(|&ch| (channels >> ch) & 1 != 0))
        {
            let x = match &fetched {
                Fetched::Texels(texels) => texels[channel as usize],
                Fetched::One(result) => self.picked(std::slice::from_ref(result), None, channel)?,
                Fetched::Chosen(results, index) => self.picked(results, Some(*index), channel)?,
                Fetched::Written => unreachable!("a level query writes its own registers"),
            };
            *slot = Some(if self.d16 {
                self.l.f16_bits(x, false)
            } else {
                self.l.as_int(x)
            });
        }
        if self.d16 {
            let sixteen = self.int(16);
            let mut packed: [Option<V>; 4] = [None; 4];
            for (slot, pair) in packed.iter_mut().zip(words.chunks(2)) {
                *slot = match *pair {
                    [Some(low), Some(high)] => {
                        let raised = self.bin(Bin::Shl, high, sixteen);
                        Some(self.bin(Bin::Or, low, raised))
                    }
                    [low, _] => low,
                    _ => None,
                };
            }
            words = packed;
        }
        let (inst, guard) = (self.inst, self.guard);
        for (k, word) in (0u8..).zip(words.into_iter().map_while(|word| word)) {
            self.l.write(inst, Reg::V(reg.wrapping_add(k)), word, guard);
        }
        Ok(())
    }

    fn picked(&mut self, results: &[V], index: Option<V>, channel: u32) -> Result<V, Why> {
        let (&last, earlier) = results
            .split_last()
            .ok_or("an image access without a result")?;
        let mut x = self.extract(last, channel);
        if let Some(index) = index {
            for (n, &result) in earlier.iter().enumerate().rev() {
                let y = self.extract(result, channel);
                let k = self.int(n as u32);
                let c = self.l.cur;
                let this = self.l.s.m.cmp(c, crate::emit::bitcode::pred::EQ, index, k);
                x = self.l.s.m.select(c, this, y, x);
            }
        }
        Ok(x)
    }
}
