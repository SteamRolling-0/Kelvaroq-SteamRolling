use std::sync::LazyLock;

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var("KELVAROQ_TABLE_BYTE_MASK").as_deref() != Ok("0"));
    *ON
}

pub(super) enum ByteSlots<'a> {
    List(&'a [u32]),
    Mask([u64; 16]),
}

impl<'a> ByteSlots<'a> {
    pub(super) fn new(slots: &'a [u32], enabled: bool) -> Self {
        if !enabled || slots.len() < 8 {
            return Self::List(slots);
        }
        let mut words = [0; 16];
        for &slot in slots {
            let Some(word) = words.get_mut((slot / 64) as usize) else {
                return Self::List(slots);
            };
            *word |= 1 << (slot % 64);
        }
        Self::Mask(words)
    }

    pub(super) fn contains(&self, slot: u32) -> bool {
        match self {
            Self::List(slots) => slots.contains(&slot),
            Self::Mask(words) => words
                .get((slot / 64) as usize)
                .is_some_and(|word| word & (1 << (slot % 64)) != 0),
        }
    }
}
