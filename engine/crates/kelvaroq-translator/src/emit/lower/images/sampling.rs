// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::Why;
use super::{ADDRESS, Fetched, Image, RESULT, Reading, TEXTURE_LOAD, address_register};
use crate::emit::StaticSampler;
use crate::emit::bitcode::{Attr, Bin, Cast, V, pred};
use crate::emit::sampler;
use crate::gfx10::Operand;
use crate::ir::Reg;
use crate::resource::Source;

const SAMPLE: u32 = 60;
const SAMPLE_BIAS: u32 = 61;
const SAMPLE_LEVEL: u32 = 62;
const SAMPLE_GRAD: u32 = 63;
const SAMPLE_CMP: u32 = 64;
const SAMPLE_CMP_LEVEL_ZERO: u32 = 65;
const TEXTURE_GATHER: u32 = 73;
const CALCULATE_LOD: u32 = 81;
const EXP: u32 = 21;
const LOG: u32 = 23;
const SQRT: u32 = 24;
const ROUND_NE: u32 = 26;
const ROUND_NI: u32 = 27;
const FMAX: u32 = 35;
const FMIN: u32 = 36;
const UMAX: u32 = 39;
const UMIN: u32 = 40;

const SAMPLER_KIND: u32 = 14;
const COMPARISON_BIT: u32 = 0x8000;

const HALF: u32 = 0x3F00_0000;
const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
const THREE: u32 = 0x4040_0000;
const MINUS_ONE: u32 = 0xBF80_0000;
const MINUS_ZERO: u32 = 0x8000_0000;

enum Samplers {
    One(V),
    Chosen(Vec<V>, V),
}

impl Samplers {
    fn handles(&self) -> &[V] {
        match self {
            Samplers::One(h) => std::slice::from_ref(h),
            Samplers::Chosen(handles, _) => handles,
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    offset_word: bool,
    after_words: usize,
    gradients: usize,
    coords_at: usize,
    coord_words: usize,
}

#[derive(Clone, Copy)]
struct Settled<'r> {
    h: V,
    raw: &'r [V],
    offsets: [V; 3],
    clamp: V,
    level: Option<V>,
    layout: Layout,
}

struct Args {
    values: [V; 16],
    len: usize,
}

impl Args {
    fn new(first: [V; 6]) -> Args {
        let mut values = [first[0]; 16];
        values[..6].copy_from_slice(&first);
        Args { values, len: 6 }
    }

    fn push(&mut self, more: &[V]) {
        self.values[self.len..self.len + more.len()].copy_from_slice(more);
        self.len += more.len();
    }

    fn used(&self) -> &[V] {
        &self.values[..self.len]
    }
}

impl Image<'_, '_> {
    pub(super) fn sample(&mut self, reading: Reading, h: V, clamped: bool) -> Result<Fetched, Why> {
        let sampler_source = *self
            .l
            .descriptors
            .get(&(self.site, true))
            .ok_or("an untracked sampler")?;
        let comparison = matches!(reading, Reading::SampleCmp | Reading::SampleCmpLevelZero);
        if comparison && (self.a16 || self.dmask.count_ones() != 1) {
            return Err("a comparison sample of 16-bit coordinates or several channels");
        }
        let props = (
            SAMPLER_KIND | if comparison { COMPARISON_BIT } else { 0 },
            0,
        );
        let samplers = match self.l.chosen_samplers(self.site, sampler_source, props)? {
            Some((handles, index)) => Samplers::Chosen(handles, index),
            None => Samplers::One(self.l.handle(self.site, sampler_source, true, props)?),
        };
        let layout = self.layout(reading, comparison);
        if self.shape.cube() && (self.unorm || reading == Reading::Level) {
            return Err("a cube sample with texel coordinates or a level query");
        }
        let mut raw = [h; 3];
        for (j, word) in raw.iter_mut().enumerate().take(layout.coord_words) {
            *word = self.word(layout.coords_at + j)?;
        }
        let raw = &raw[..layout.coord_words];
        let mut coords = self.host_coordinates(raw, h);
        let first_sampler = samplers.handles()[0];
        if reading == Reading::Level {
            if samplers.handles().len() > 1 {
                return Err("a level query with a sampler chosen by control flow");
            }
            self.level_query(h, first_sampler, coords)?;
            return Ok(Fetched::Written);
        }
        let offsets = self.texel_offsets(layout)?;
        let level =
            self.round_points(reading, &samplers, sampler_source, h, &mut coords, layout)?;
        let clamp = if clamped {
            let x = self.component(layout.coords_at, self.shape.coords)?;
            self.coordinate_float(x)
        } else {
            let f32t = self.l.s.t.f32;
            self.l.s.m.undef(f32t)
        };
        let settled = Settled {
            h,
            raw,
            offsets,
            clamp,
            level,
            layout,
        };
        let [c0, c1, c2, c3] = coords;
        let mut args = Args::new([h, first_sampler, c0, c1, c2, c3]);
        let Some((name, opcode)) = self.finish_args(reading, &mut args, settled)? else {
            let texels = self.gather_by_loads(coords, settled)?;
            return Ok(Fetched::Texels(texels));
        };
        let ret = self.l.s.t.res_ret;
        let mut call = |image: &mut Self, s: V| {
            args.values[1] = s;
            image.call(name, Attr::ReadOnly, ret, opcode, args.used())
        };
        Ok(match samplers {
            Samplers::One(s) => Fetched::One(call(self, s)),
            Samplers::Chosen(handles, index) => {
                let results = handles.iter().map(|&s| call(self, s)).collect();
                Fetched::Chosen(results, index)
            }
        })
    }

    fn layout(&self, reading: Reading, comparison: bool) -> Layout {
        let offset_word = self.name.ends_with("_o");
        let after_words = usize::from(offset_word)
            + usize::from(self.name.starts_with("image_sample_b"))
            + usize::from(comparison);
        let gradients = match reading {
            Reading::SampleGrad if self.a16 => self.shape.slopes.div_ceil(2),
            Reading::SampleGrad => self.shape.slopes,
            _ => 0,
        };
        let coord_words = if self.a16 {
            self.shape.coords.div_ceil(2)
        } else {
            self.shape.coords
        };
        Layout {
            offset_word,
            after_words,
            gradients,
            coords_at: after_words + 2 * gradients,
            coord_words,
        }
    }

    fn host_coordinates(&mut self, raw: &[V], h: V) -> [V; 4] {
        let f32t = self.l.s.t.f32;
        let undef = self.l.s.m.undef(f32t);
        let mut coords = [undef; 4];
        for (k, coord) in coords.iter_mut().enumerate().take(self.shape.coords) {
            let x = if self.a16 {
                self.half(raw[k / 2], k)
            } else {
                raw[k]
            };
            *coord = self.coordinate_float(x);
        }
        if self.shape.cube() {
            let direction = self.face_direction(coords[0], coords[1], coords[2]);
            coords[..3].copy_from_slice(&direction);
        }
        if self.unorm {
            let dims = self.dimensions(h, None);
            for (k, coord) in (0u32..).zip(coords.iter_mut().take(self.shape.space)) {
                let size = self.extract(dims, k);
                let size = self.cast(Cast::UiToFp, size, f32t);
                *coord = self.bin(Bin::SDiv, *coord, size);
            }
        }
        coords
    }

    fn face_direction(&mut self, s: V, t: V, face: V) -> [V; 3] {
        let two = self.float(TWO);
        let three = self.float(THREE);
        let scaled = self.bin(Bin::Mul, s, two);
        let u = self.bin(Bin::Sub, scaled, three);
        let scaled = self.bin(Bin::Mul, t, two);
        let v = self.bin(Bin::Sub, scaled, three);
        let minus_zero = self.float(MINUS_ZERO);
        let minus_u = self.bin(Bin::Sub, minus_zero, u);
        let minus_v = self.bin(Bin::Sub, minus_zero, v);
        let one = self.float(ONE);
        let minus_one = self.float(MINUS_ONE);
        let i32t = self.l.s.t.i32;
        let face = self.cast(Cast::FpToUi, face, i32t);
        let faces = [
            [one, minus_one, u, u, u, minus_u],
            [minus_v, minus_v, one, minus_one, minus_v, minus_v],
            [minus_u, u, v, minus_v, one, minus_one],
        ];
        faces.map(|on_face| {
            let mut x = on_face[0];
            for (n, &value) in (0u32..).zip(&on_face).skip(1) {
                let k = self.int(n);
                let c = self.l.cur;
                let this = self.l.s.m.cmp(c, pred::EQ, face, k);
                x = self.l.s.m.select(c, this, value, x);
            }
            x
        })
    }

    fn level_query(&mut self, h: V, s: V, mut coords: [V; 4]) -> Result<(), Why> {
        let Operand::Vector { reg, .. } = self.data else {
            return Err(RESULT);
        };
        let f32t = self.l.s.t.f32;
        let undef = self.l.s.m.undef(f32t);
        for coord in coords.iter_mut().skip(self.shape.space) {
            *coord = undef;
        }
        let (inst, guard, dmask) = (self.inst, self.guard, self.dmask);
        let mut next = reg;
        for channel in (0..2u32).filter(|&ch| (dmask >> ch) & 1 != 0) {
            let clamped = self.l.s.m.bool(channel == 0);
            let lod = self.call(
                "calculateLOD.f32",
                Attr::ReadOnly,
                f32t,
                CALCULATE_LOD,
                &[h, s, coords[0], coords[1], coords[2], clamped],
            );
            let x = self.l.as_int(lod);
            self.l.write(inst, Reg::V(next), x, guard);
            next = next.wrapping_add(1);
        }
        Ok(())
    }

    fn texel_offsets(&mut self, layout: Layout) -> Result<[V; 3], Why> {
        let zero = self.int(0);
        let i32t = self.l.s.t.i32;
        let undef = self.l.s.m.undef(i32t);
        let count = self.shape.offsets;
        let mut offsets = [undef; 3];
        offsets[..count].fill(zero);
        if !layout.offset_word || count == 0 {
            return Ok(offsets);
        }
        let word = self.word(0)?;
        let fields = self.l.s.m.int_value(word).and_then(|w| {
            let w = w as u32;
            let mut fields = [0i32; 3];
            for (k, field) in (0u32..).zip(fields.iter_mut().take(count)) {
                *field = ((w >> (8 * k)) << 26) as i32 >> 26;
            }
            fields[..count]
                .iter()
                .all(|f| (-8..=7).contains(f))
                .then_some(fields)
        });
        match fields {
            Some(fields) => {
                for (offset, &field) in offsets.iter_mut().zip(&fields).take(count) {
                    *offset = self.int(field as u32);
                }
            }
            None => {
                for (k, offset) in (0u32..).zip(offsets.iter_mut().take(count)) {
                    let up = self.int(26 - 8 * k);
                    let raised = self.bin(Bin::Shl, word, up);
                    let down = self.int(26);
                    *offset = self.bin(Bin::AShr, raised, down);
                }
            }
        }
        Ok(offsets)
    }

    fn round_points(
        &mut self,
        reading: Reading,
        samplers: &Samplers,
        sampler_source: &Source,
        h: V,
        coords: &mut [V; 4],
        layout: Layout,
    ) -> Result<Option<V>, Why> {
        let rounds = matches!(reading, Reading::SampleLevel | Reading::SampleCmpLevelZero)
            && matches!(samplers, Samplers::One(_))
            && !self.shape.cube()
            && !self.unorm
            && sampler::point_round();
        if !rounds {
            return Ok(None);
        }
        let words = match sampler_source {
            Source::Constant(w) if w.len() >= 4 => [w[0], w[1], w[2], w[3]],
            _ => return Ok(None),
        };
        if !sampler::rounds_point(words) {
            return Ok(None);
        }
        let lod = if self.name == "image_sample_l" {
            let x = self.component(layout.coords_at, self.shape.coords)?;
            Some(self.coordinate_float(x))
        } else {
            None
        };
        crate::emit::fired(if lod.is_some() {
            "POINT-ROUND-L"
        } else {
            "POINT-ROUND-LZ"
        });
        self.move_points(h, words, lod, coords);
        Ok(lod)
    }

    fn move_points(&mut self, h: V, words: [u32; 4], lod: Option<V>, coords: &mut [V; 4]) {
        let decoded = StaticSampler::from_words(words);
        let point_mip = (words[2] >> 26) & 3 == 1;
        let dims = self.dimensions(h, None);
        let i32t = self.l.s.t.i32;
        let level = match lod {
            _ if decoded.max_lod <= 0.0 => None,
            None => {
                let x = decoded
                    .mip_lod_bias
                    .max(decoded.min_lod)
                    .min(decoded.max_lod);
                let rounded = if point_mip {
                    (x + 0.5).floor()
                } else {
                    x.floor()
                };
                let k = rounded as u32;
                if k > 0 {
                    let k = self.int(k);
                    Some(self.highest_level(dims, k))
                } else {
                    None
                }
            }
            Some(lod) => {
                let bias = self.float(decoded.mip_lod_bias.to_bits());
                let x = self.bin(Bin::Add, lod, bias);
                let lowest = self.float(decoded.min_lod.to_bits());
                let highest = self.float(decoded.max_lod.to_bits());
                let x = self.l.binary(FMAX, x, lowest);
                let mut x = self.l.binary(FMIN, x, highest);
                if point_mip {
                    let half = self.float(HALF);
                    x = self.bin(Bin::Add, x, half);
                }
                let x = self.l.unary(ROUND_NI, x);
                let x = self.cast(Cast::FpToUi, x, i32t);
                Some(self.highest_level(dims, x))
            }
        };
        let step = self.float(sampler::HALF_STEP.to_bits());
        let one = self.int(1);
        let f32t = self.l.s.t.f32;
        for (k, coord) in (0u32..).zip(coords.iter_mut().take(self.shape.space)) {
            let mut size = self.extract(dims, k);
            if let Some(level) = level {
                size = self.bin(Bin::LShr, size, level);
            }
            let size = self.integer_binary(UMAX, size, one);
            let size = self.cast(Cast::UiToFp, size, f32t);
            let shift = self.bin(Bin::SDiv, step, size);
            *coord = self.bin(Bin::Add, *coord, shift);
        }
    }

    fn highest_level(&mut self, dims: V, level: V) -> V {
        let levels = self.extract(dims, 3);
        let one = self.int(1);
        let last = self.bin(Bin::Sub, levels, one);
        self.integer_binary(UMIN, level, last)
    }

    fn integer_binary(&mut self, op: u32, a: V, b: V) -> V {
        let i32t = self.l.s.t.i32;
        self.call("binary.i32", Attr::ReadNone, i32t, op, &[a, b])
    }

    fn bias(&mut self, layout: Layout) -> Result<V, Why> {
        let word = self.word(usize::from(layout.offset_word))?;
        if self.a16 {
            let low = self.int(0xFFFF);
            let x = self.bin(Bin::And, word, low);
            Ok(self.coordinate_float(x))
        } else {
            Ok(self.l.as_float(word))
        }
    }

    fn finish_args(
        &mut self,
        reading: Reading,
        args: &mut Args,
        settled: Settled<'_>,
    ) -> Result<Option<(&'static str, u32)>, Why> {
        let Settled {
            offsets,
            clamp,
            layout,
            ..
        } = settled;
        let compute = self.l.s.threads.is_some() && self.l.s.mesh.is_none();
        let pixel = self.l.s.pixel;
        Ok(Some(match reading {
            Reading::Sample | Reading::SampleBias if compute => {
                let (ddx, ddy) = self.quad_derivatives(reading, settled)?;
                args.push(&offsets);
                args.push(&ddx);
                args.push(&ddy);
                args.push(&[clamp]);
                ("sampleGrad.f32", SAMPLE_GRAD)
            }
            Reading::Sample if !pixel => {
                let zero = self.float(0);
                args.push(&offsets);
                args.push(&[zero]);
                ("sampleLevel.f32", SAMPLE_LEVEL)
            }
            Reading::Sample => {
                args.push(&offsets);
                args.push(&[clamp]);
                ("sample.f32", SAMPLE)
            }
            Reading::SampleBias => {
                let bias = self.bias(layout)?;
                args.push(&offsets);
                if pixel {
                    args.push(&[bias, clamp]);
                    ("sampleBias.f32", SAMPLE_BIAS)
                } else {
                    args.push(&[bias]);
                    ("sampleLevel.f32", SAMPLE_LEVEL)
                }
            }
            Reading::SampleGrad if self.shape.cube() => {
                let level = self.cube_level(settled.h, layout)?;
                args.push(&offsets);
                args.push(&[level]);
                ("sampleLevel.f32", SAMPLE_LEVEL)
            }
            Reading::SampleGrad => {
                let (ddx, ddy) = self.given_gradients(layout)?;
                args.push(&offsets);
                args.push(&ddx);
                args.push(&ddy);
                args.push(&[clamp]);
                ("sampleGrad.f32", SAMPLE_GRAD)
            }
            Reading::SampleCmp | Reading::SampleCmpLevelZero => {
                let reference = self.word(layout.after_words - 1)?;
                let reference = self.l.as_float(reference);
                args.push(&offsets);
                args.push(&[reference]);
                if reading == Reading::SampleCmp {
                    args.push(&[clamp]);
                    ("sampleCmp.f32", SAMPLE_CMP)
                } else {
                    ("sampleCmpLevelZero.f32", SAMPLE_CMP_LEVEL_ZERO)
                }
            }
            Reading::SampleLevel => {
                let level = match settled.level {
                    Some(lod) => lod,
                    None if self.name == "image_sample_l" => {
                        let x = self.component(layout.coords_at, self.shape.coords)?;
                        self.coordinate_float(x)
                    }
                    None => self.float(0),
                };
                args.push(&offsets);
                args.push(&[level]);
                ("sampleLevel.f32", SAMPLE_LEVEL)
            }
            Reading::Gather => {
                if self.name == "image_gather4" {
                    return Err("a gather with implicit level");
                }
                if self.dmask.count_ones() != 1 {
                    return Err("a gather of several channels");
                }
                let explicit = matches!(self.name, "image_gather4_l" | "image_gather4_l_o");
                if explicit && self.shape.kind == 2 {
                    return Ok(None);
                }
                let channel = self.int(self.dmask.trailing_zeros());
                args.push(&[offsets[0], offsets[1], channel]);
                ("textureGather.f32", TEXTURE_GATHER)
            }
            Reading::Load | Reading::Size | Reading::Level => {
                unreachable!("a read without a sampler, or a level query, in the sample forms")
            }
        }))
    }

    fn given_gradients(&mut self, layout: Layout) -> Result<([V; 3], [V; 3]), Why> {
        let f32t = self.l.s.t.f32;
        let undef = self.l.s.m.undef(f32t);
        let (mut ddx, mut ddy) = ([undef; 3], [undef; 3]);
        let pairs = ddx.iter_mut().zip(ddy.iter_mut());
        for (k, (dx, dy)) in pairs.enumerate().take(self.shape.space) {
            let x = self.component(layout.after_words, k)?;
            *dx = self.coordinate_float(x);
            let y = self.component(layout.after_words + layout.gradients, k)?;
            *dy = self.coordinate_float(y);
        }
        Ok((ddx, ddy))
    }

    fn quad_derivatives(
        &mut self,
        reading: Reading,
        settled: Settled<'_>,
    ) -> Result<([V; 3], [V; 3]), Why> {
        let Settled { h, raw, layout, .. } = settled;
        self.l.allow_cross_lane(false)?;
        let bias = if reading == Reading::SampleBias {
            Some(self.bias(layout)?)
        } else {
            None
        };
        let mut lanes = [[h; 3]; 3];
        for (j, &word) in raw.iter().enumerate() {
            let reg = address_register(self.addr, layout.coords_at + j).ok_or(ADDRESS)?;
            let value = self.inst.read(Reg::V(reg)).ok_or(ADDRESS)?;
            let read = self.l.quad_lanes(value, word);
            for (lane, &x) in lanes.iter_mut().zip(&read) {
                lane[j] = x;
            }
        }
        let n = raw.len();
        let [here, right, below] = lanes.map(|words| self.host_coordinates(&words[..n], h));
        let scale = bias.map(|bias| self.l.unary(EXP, bias));
        let f32t = self.l.s.t.f32;
        let undef = self.l.s.m.undef(f32t);
        let (mut ddx, mut ddy) = ([undef; 3], [undef; 3]);
        let pairs = ddx.iter_mut().zip(ddy.iter_mut());
        for (k, (dx, dy)) in pairs.enumerate().take(self.shape.space) {
            *dx = self.bin(Bin::Sub, right[k], here[k]);
            *dy = self.bin(Bin::Sub, below[k], here[k]);
            if let Some(scale) = scale {
                *dx = self.bin(Bin::Mul, *dx, scale);
                *dy = self.bin(Bin::Mul, *dy, scale);
            }
        }
        Ok((ddx, ddy))
    }

    fn cube_level(&mut self, h: V, layout: Layout) -> Result<V, Why> {
        let mut lengths = [h; 2];
        for (axis, length) in lengths.iter_mut().enumerate() {
            let mut sum = self.float(0);
            for k in 0..2 {
                let x = self.component(layout.after_words + axis * layout.gradients, k)?;
                let x = self.coordinate_float(x);
                let square = self.bin(Bin::Mul, x, x);
                sum = self.bin(Bin::Add, sum, square);
            }
            *length = self.l.unary(SQRT, sum);
        }
        let longer = self.l.binary(FMAX, lengths[0], lengths[1]);
        let dims = self.dimensions(h, None);
        let width = self.extract(dims, 0);
        let f32t = self.l.s.t.f32;
        let width = self.cast(Cast::UiToFp, width, f32t);
        let scaled = self.bin(Bin::Mul, longer, width);
        Ok(self.l.unary(LOG, scaled))
    }

    fn gather_by_loads(&mut self, coords: [V; 4], settled: Settled<'_>) -> Result<[V; 4], Why> {
        let Settled {
            h, offsets, layout, ..
        } = settled;
        let lod = self.component(layout.coords_at, self.shape.coords)?;
        let lod = self.coordinate_float(lod);
        let zero = self.float(0);
        let x = self.l.binary(FMAX, lod, zero);
        let x = self.l.unary(ROUND_NE, x);
        let (f32t, i32t) = (self.l.s.t.f32, self.l.s.t.i32);
        let level = self.cast(Cast::FpToUi, x, i32t);
        let dims = self.dimensions(h, Some(level));
        let half = self.float(HALF);
        let one = self.float(ONE);
        let undef = self.l.s.m.undef(i32t);
        let (mut low, mut high) = ([undef; 2], [undef; 2]);
        let axes = coords
            .iter()
            .zip(&offsets)
            .zip(low.iter_mut().zip(high.iter_mut()));
        for (axis, ((&coord, &offset), (low, high))) in (0u32..).zip(axes) {
            let size = self.extract(dims, axis);
            let size = self.cast(Cast::UiToFp, size, f32t);
            let last = self.bin(Bin::Sub, size, one);
            let x = self.bin(Bin::Mul, coord, size);
            let x = self.bin(Bin::Sub, x, half);
            let x = self.l.unary(ROUND_NI, x);
            let shift = self.cast(Cast::SiToFp, offset, f32t);
            let first = self.bin(Bin::Add, x, shift);
            let next = self.bin(Bin::Add, first, one);
            for (texel, slot) in [(first, low), (next, high)] {
                let t = self.l.binary(FMAX, texel, zero);
                let t = self.l.binary(FMIN, t, last);
                *slot = self.cast(Cast::FpToSi, t, i32t);
            }
        }
        let ret = self.l.s.t.res_ret;
        let channel = self.dmask.trailing_zeros();
        let corners = [
            (low[0], high[1]),
            (high[0], high[1]),
            (high[0], low[1]),
            (low[0], low[1]),
        ];
        Ok(corners.map(|(x, y)| {
            let loaded = self.call(
                "textureLoad.f32",
                Attr::ReadOnly,
                ret,
                TEXTURE_LOAD,
                &[h, level, x, y, undef, undef, undef, undef],
            );
            self.extract(loaded, channel)
        }))
    }
}
