// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[unsafe(no_mangle)]
#[used]
pub static D3D12SDKVersion: u32 = 620;

#[repr(transparent)]
pub struct LoaderPath(*const u8);
unsafe impl Sync for LoaderPath {}

#[unsafe(no_mangle)]
#[used]
pub static D3D12SDKPath: LoaderPath = LoaderPath(c".\\D3D12\\".as_ptr().cast());
