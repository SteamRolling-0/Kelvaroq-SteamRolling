use super::{HostShader, ShaderError, Translator, current};
use current::native::StageIo;
use kelvaroq_translator_bridge::native;
use std::sync::OnceLock;

const COLUMN_BITS: u32 = 4;
const LAST_PASS: u32 = 128;
const POSITION: u32 = 260 + 12 * (1 << (2 * COLUMN_BITS));
const LDS_BYTES: u32 = 4608;
const RULE: &[u8] = b"reflection resolve 16x12 v1";

pub(super) struct Resolve {
    container: u64,
    fnv: u64,
    bytes: usize,
    fill: usize,
    exit: usize,
    shifts: &'static [(usize, u32)],
    positions: &'static [usize],
}

const OPAQUE: Resolve = Resolve {
    container: 0x7188_3e40_620a_567a,
    fnv: 0x425f_4f8e_ab8c_7578,
    bytes: 8512,
    fill: 0x2a8,
    exit: 0x480,
    shifts: &[(0x3ac, 9), (0x66c, 9), (0x7ec, 18)],
    positions: &[0x478, 0x868, 0x938, 0xa08, 0xad8, 0xba4],
};

const ALPHA: Resolve = Resolve {
    container: 0x3499_2f2b_65a7_89a5,
    fnv: 0x4a91_3b36_d8c4_f41d,
    bytes: 9728,
    fill: 0x2d0,
    exit: 0x478,
    shifts: &[
        (0x3a0, 9),
        (0x8cc, 9),
        (0xa4c, 18),
        (0xb70, 9),
        (0xc9c, 18),
        (0xdd8, 0),
        (0xddc, 0),
        (0x1008, 0),
        (0x12b8, 0),
    ],
    positions: &[0x470, 0xab0, 0xbd0, 0xd00, 0x1020, 0x12d0],
};

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_GI_RESOLVE_LDS").is_ok_and(|s| s.trim() == "0"))
}

fn lookup(hash: u64) -> Option<&'static Resolve> {
    [&OPAQUE, &ALPHA].into_iter().find(|r| r.container == hash)
}

pub(super) fn selected(container: &[u8]) -> Option<&'static Resolve> {
    if !matches!(container.len(), 8384 | 7888) || !enabled() {
        return None;
    }
    let digest = blake3::hash(container);
    lookup(u64::from_be_bytes(
        digest.as_bytes()[..8].try_into().unwrap(),
    ))
}

pub(super) fn rules(resolve: Option<&Resolve>, mut base: [u8; 32]) -> [u8; 32] {
    if let Some(resolve) = resolve {
        let mut h = blake3::Hasher::new();
        h.update(&base);
        h.update(RULE);
        h.update(&resolve.fnv.to_le_bytes());
        base = *h.finalize().as_bytes();
    }
    base
}

pub(in crate::pipeline) fn feed_context(h: &mut blake3::Hasher) {
    if enabled() {
        h.update(RULE);
    }
}

impl Resolve {
    fn program(&self, container: &[u8]) -> Result<current::NativeProgram, ShaderError> {
        let c = current::Container::parse(container)?;
        let part = c
            .part(current::FourCC::DXIL)
            .ok_or(ShaderError::Malformed("missing resolve code"))?;
        let mut program = current::native_programs(part.data)?
            .into_iter()
            .find(|p| {
                p.stage == current::HwStage::Cs
                    && p.wave64
                    && p.code.len() == self.bytes
                    && current::emit::code_key(&p.code) == self.fnv
            })
            .ok_or(ShaderError::Malformed("unexpected resolve program"))?;
        let StageIo::Cs(cs) = &mut program.io else {
            return Err(ShaderError::Malformed("missing resolve dispatch"));
        };
        if cs.threads != [8, 8, 1] || cs.lds_bytes() != 1536 {
            return Err(ShaderError::Malformed("unexpected resolve group"));
        }
        self.expand(&mut program.code, &mut cs.rsrc2);
        Ok(program)
    }

    fn expand(&self, code: &mut [u8], rsrc2: &mut u32) {
        let mut field = |at: usize, mask: u32, value: u32| {
            let bytes = &mut code[at..at + 4];
            let old = u32::from_le_bytes(bytes[..].try_into().unwrap());
            bytes.copy_from_slice(&((old & !mask) | value).to_le_bytes());
        };
        field(self.fill, 511, 128 + (1 << COLUMN_BITS) - 1);
        field(self.fill + 4, 511, 128 + COLUMN_BITS);
        for &(at, shift) in self.shifts {
            field(at, 511 << shift, (128 + COLUMN_BITS) << shift);
        }
        field(self.exit, 0x01fe_0000, 0xd3 << 17);
        field(self.exit + 4, u32::MAX, LAST_PASS);
        for &at in self.positions {
            field(at, 0xffff, POSITION);
        }
        *rsrc2 = (*rsrc2 & !(511 << 15)) | (LDS_BYTES / 512) << 15;
    }
}

pub(super) fn translate(
    translator: Translator,
    container: &[u8],
    resolve: &Resolve,
) -> Result<HostShader, ShaderError> {
    let program = resolve.program(container)?;
    match translator {
        Translator::Current => native::current_translation(container, &program),
        Translator::Next => native::next_translation(container, &program),
    }
}
