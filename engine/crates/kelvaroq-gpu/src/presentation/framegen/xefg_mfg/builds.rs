// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Debug)]
pub(super) struct Site {
    pub(super) role: &'static str,
    pub(super) rva: u32,
    pub(super) original: &'static [u8],
    pub(super) patched: &'static [u8],
}

impl Site {
    pub(super) fn span(&self) -> std::ops::Range<usize> {
        let differs = |i: &usize| self.original[*i] != self.patched[*i];
        let first = (0..self.original.len()).find(differs).unwrap_or(0);
        let last = (0..self.original.len())
            .rev()
            .find(differs)
            .map_or(first, |i| i + 1);
        first..last
    }

    #[cfg(test)]
    pub(super) fn end(&self) -> u32 {
        self.rva + self.original.len() as u32
    }
}

#[derive(Debug)]
pub(super) struct Build {
    pub(super) version: [u16; 4],
    pub(super) file_size: u64,
    pub(super) sha256: &'static str,
    pub(super) timestamp: u32,
    pub(super) size_of_image: u32,
    pub(super) text: (u32, u32),
    pub(super) sites: &'static [Site],
    pub(super) ring: Site,
}

const SDK_3_0_2: Build = Build {
    version: [1, 3, 1, 78],
    file_size: 22_957_432,
    sha256: "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27",
    timestamp: 0x69CB_0F4D,
    size_of_image: 0x015E_D000,
    text: (0x1000, 0x0025_5CB0),
    sites: &[
        Site {
            role: "forced ceiling",
            rva: 0x001A_45BE,
            original: &[
                0x84, 0xC0, 0x75, 0x11, 0xC7, 0x87, 0x6C, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
                0xC6, 0x87, 0x68, 0x01, 0x00, 0x00, 0x01,
            ],
            patched: &[
                0x84, 0xC0, 0x75, 0x11, 0xC7, 0x87, 0x6C, 0x01, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
                0xC6, 0x87, 0x68, 0x01, 0x00, 0x00, 0x01,
            ],
        },
        Site {
            role: "reported maximum",
            rva: 0x0020_9739,
            original: &[0xEB, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x89, 0x47, 0x20],
            patched: &[0xEB, 0x05, 0xB8, 0x03, 0x00, 0x00, 0x00, 0x89, 0x47, 0x20],
        },
        Site {
            role: "model choice",
            rva: 0x001A_5DE0,
            original: &[
                0x80, 0x79, 0x4D, 0x00, 0x74, 0x09, 0x80, 0x79, 0x64, 0x00, 0x74, 0x03, 0xB0, 0x01,
                0xC3, 0x32, 0xC0, 0xC3,
            ],
            patched: &[
                0x80, 0x79, 0x4D, 0x00, 0xEB, 0x06, 0x80, 0x79, 0x64, 0x00, 0x74, 0x03, 0xB0, 0x01,
                0xC3, 0x32, 0xC0, 0xC3,
            ],
        },
        Site {
            role: "live count change",
            rva: 0x0021_B867,
            original: &[
                0x3B, 0xC2, 0x74, 0x0D, 0x83, 0xF8, 0x01, 0x74, 0x0F, 0x83, 0xFA, 0x01, 0x74, 0x0A,
                0x89, 0x51, 0x14,
            ],
            patched: &[
                0x3B, 0xC2, 0x74, 0x0D, 0x83, 0xF8, 0x00, 0x74, 0x0F, 0x83, 0xFA, 0x00, 0x74, 0x0A,
                0x89, 0x51, 0x14,
            ],
        },
    ],
    ring: Site {
        role: "ring depth",
        rva: 0x0020_7928,
        original: &[
            0x49, 0x8D, 0x9F, 0x08, 0x01, 0x00, 0x00, 0x48, 0xC7, 0x43, 0x08, 0x01, 0x00, 0x00,
            0x00,
        ],
        patched: &[
            0x49, 0x8D, 0x9F, 0x08, 0x01, 0x00, 0x00, 0x48, 0xC7, 0x43, 0x08, 0x02, 0x00, 0x00,
            0x00,
        ],
    },
};

pub(super) static BUILDS: [Build; 1] = [SDK_3_0_2];

pub(super) fn known(version: [u16; 4]) -> Option<&'static Build> {
    BUILDS.iter().find(|b| b.version == version)
}

pub(super) fn listed() -> String {
    BUILDS
        .iter()
        .map(|b| version_text(b.version))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn version_text(v: [u16; 4]) -> String {
    format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
}
