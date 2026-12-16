use super::bitcode::{Attr, Bin, Cast, Term, opt, pred};
use super::shader::Shader;

#[derive(Debug, Clone, Copy)]
pub enum Variant {
    Original,
    Guarded,
    Sign,
    Base,
    Combined,
}

pub fn kernel(variant: Variant) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([64, 1, 1]);
    let b = s.entry;
    let (word, float, void) = (s.t.i32, s.t.f32, s.t.void);
    let zero = s.m.i32(0);
    let id = s.op(b, "threadId.i32", Attr::ReadNone, word, 93, &[zero]);
    let out = s.root_uav_handle(0);

    let one = s.m.i32(1);
    let low = s.m.bin(b, Bin::And, id, one);
    let active = s.m.cmp(b, pred::NE, low, zero);
    let x = s.m.cast(b, Cast::UiToFp, id, float);
    let half = s.m.f32(0.5f32.to_bits());
    let saved = s.m.select(b, active, x, half);
    let product = s.m.bin(b, Bin::Mul, saved, saved);
    let value = s.m.select(b, active, product, half);
    let bits = s.m.cast(b, Cast::Bitcast, value, word);

    let scale = s.m.i32(0x9e37_79b9);
    let bias = s.m.i32(32);
    let mixed = s.m.bin(b, Bin::Mul, id, scale);
    let base = s.m.bin(b, Bin::Sub, mixed, bias);
    let last = s.m.i32(31);
    let high = s.m.bin(b, Bin::LShr, base, last);
    let heap = s.m.cmp(b, pred::NE, high, zero);
    let slot = s.m.select(b, heap, one, base);
    let (five, two) = (s.m.i32(5), s.m.i32(2));
    let [a, z] = [32, 800].map(|offset| {
        let k = s.m.i32(offset);
        let sum = s.m.bin(b, Bin::Add, base, k);
        let index = s.m.bin(b, Bin::LShr, sum, five);
        s.m.bin(b, Bin::Shl, index, two)
    });
    let four = s.m.i32(4);
    let byte = s.m.bin(b, Bin::Shl, id, four);
    let (undef, mask) = (s.m.undef(word), s.m.i8(15));
    s.op(
        b,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        void,
        140,
        &[out, byte, undef, bits, slot, a, z, mask, four],
    );
    s.m.terminate(b, Term::Ret);
    s.finish_with(match variant {
        Variant::Original => 0,
        Variant::Guarded => opt::GUARDED_VALUES,
        Variant::Sign => opt::HEAP_SIGN,
        Variant::Base => opt::TABLE_BASE,
        Variant::Combined => opt::GUARDED_VALUES | opt::HEAP_SIGN | opt::TABLE_BASE,
    })
}
