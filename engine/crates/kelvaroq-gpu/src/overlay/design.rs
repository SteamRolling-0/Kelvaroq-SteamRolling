// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tone {
    pub rgb: u32,
    pub alpha: f32,
}

#[allow(dead_code, clippy::all, clippy::pedantic, clippy::nursery)]
#[rustfmt::skip]
pub(crate) mod tokens {
    include!(concat!(env!("OUT_DIR"), "/design_tokens.rs"));
}

pub(crate) use tokens::color::dark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Corner(pub u32);

impl Corner {
    pub const NONE: Corner = Corner(0);
    pub const TOP_LEFT: Corner = Corner(1);
    pub const TOP_RIGHT: Corner = Corner(2);
    pub const BOTTOM_LEFT: Corner = Corner(4);
    pub const BOTTOM_RIGHT: Corner = Corner(8);

    pub const fn named(name: &str) -> Corner {
        const fn same(a: &[u8], b: &[u8]) -> bool {
            if a.len() != b.len() {
                return false;
            }
            let mut i = 0;
            while i < a.len() {
                if a[i] != b[i] {
                    return false;
                }
                i += 1;
            }
            true
        }
        let n = name.as_bytes();
        if same(n, b"topLeft") {
            Corner::TOP_LEFT
        } else if same(n, b"topRight") {
            Corner::TOP_RIGHT
        } else if same(n, b"bottomLeft") {
            Corner::BOTTOM_LEFT
        } else if same(n, b"bottomRight") {
            Corner::BOTTOM_RIGHT
        } else {
            Corner::NONE
        }
    }

    pub const fn with(self, other: Corner) -> Corner {
        Corner(self.0 | other.0)
    }
}

pub(crate) mod cut {
    use super::{Corner, tokens::shape};

    pub const CARD: Corner = Corner::named(shape::cut_corner::CARD);
    pub const DIALOG: Corner = Corner::named(shape::cut_corner::DIALOG);
    pub const TOAST: Corner = Corner::named(shape::cut_corner::TOAST);
}

pub(crate) mod fonts {
    use windows::Win32::Graphics::DirectWrite::*;
    use windows::core::{IUnknown, Interface};

    const FILES: [&[u8]; 6] = [
        include_bytes!("../../../../assets/fonts/PlusJakartaSans-Regular.ttf"),
        include_bytes!("../../../../assets/fonts/PlusJakartaSans-Medium.ttf"),
        include_bytes!("../../../../assets/fonts/PlusJakartaSans-SemiBold.ttf"),
        include_bytes!("../../../../assets/fonts/PlusJakartaSans-Bold.ttf"),
        include_bytes!("../../../../assets/fonts/JetBrainsMono-Medium.ttf"),
        include_bytes!("../../../../assets/fonts/Silkscreen-Regular.ttf"),
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum File {
        Regular = 0,
        Medium = 1,
        SemiBold = 2,
        Bold = 3,
        Mono = 4,
        Pixel = 5,
    }

    impl File {
        pub fn text(weight: i32) -> File {
            match weight {
                ..=449 => File::Regular,
                450..=549 => File::Medium,
                550..=649 => File::SemiBold,
                _ => File::Bold,
            }
        }
    }

    pub(crate) const TEXT: &str = super::tokens::font::text::FAMILY;
    pub(crate) const MONO: &str = super::tokens::font::mono::FAMILY;

    pub(crate) struct Embedded {
        factory: IDWriteFactory,
        loader: IDWriteInMemoryFontFileLoader,
        files: Vec<IDWriteFontFile>,
    }

    impl Embedded {
        pub fn new(factory: &IDWriteFactory) -> windows::core::Result<Embedded> {
            let f5: IDWriteFactory5 = factory.cast()?;
            unsafe {
                let loader = f5.CreateInMemoryFontFileLoader()?;
                factory.RegisterFontFileLoader(&loader)?;
                let mut files = Vec::with_capacity(FILES.len());
                for bytes in FILES {
                    match loader.CreateInMemoryFontFileReference(factory, bytes.as_ptr().cast(), bytes.len() as u32, None::<&IUnknown>) {
                        Ok(file) => files.push(file),
                        Err(e) => {
                            let _ = factory.UnregisterFontFileLoader(&loader);
                            return Err(e);
                        }
                    }
                }
                Ok(Embedded { factory: factory.clone(), loader, files })
            }
        }

        pub fn face(&self, file: File) -> windows::core::Result<IDWriteFontFace> {
            let font = &self.files[file as usize];
            unsafe {
                let (mut supported, mut file_type, mut face_type, mut faces) =
                    (windows::core::BOOL(0), DWRITE_FONT_FILE_TYPE_UNKNOWN, DWRITE_FONT_FACE_TYPE_TRUETYPE, 0u32);
                font.Analyze(&mut supported, &mut file_type, Some(&mut face_type), &mut faces)?;
                if !supported.as_bool() {
                    return Err(windows::core::Error::empty());
                }
                self.factory.CreateFontFace(face_type, &[Some(font.clone())], 0, DWRITE_FONT_SIMULATIONS_NONE)
            }
        }

        pub fn collection(&self) -> windows::core::Result<IDWriteFontCollection1> {
            let f5: IDWriteFactory5 = self.factory.cast()?;
            unsafe {
                let builder = f5.CreateFontSetBuilder()?;
                for file in &self.files {
                    builder.AddFontFile(file)?;
                }
                let set = builder.CreateFontSet()?;
                f5.CreateFontCollectionFromFontSet(&set)
            }
        }
    }

    impl Drop for Embedded {
        fn drop(&mut self) {
            unsafe {
                let _ = self.factory.UnregisterFontFileLoader(&self.loader);
            }
        }
    }
}
