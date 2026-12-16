// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Threading::Sleep;

use super::module_of;

const PATH_UNITS: usize = 260;
const WORDS_BYTES: usize = 384;
const DRIVER_STORE: &[u8] = br"\driverstore\";
const WATCHER_GRACE_MS: u32 = 600;
const WHY: &str = ", a graphics driver's library: its shader compiler raises one when it runs \
                   out of memory, then ends the process at once";
const PLAIN: &str = "last words: a breakpoint in a driver's library\n";

static HELD: AtomicBool = AtomicBool::new(false);

pub(super) fn leave(at: usize) {
    let Some(module) = module_of(at) else {
        return;
    };
    let mut path = [0u16; PATH_UNITS];
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), PATH_UNITS as u32) };
    let path = &path[..(len as usize).min(PATH_UNITS)];
    if !in_driver_store(path) {
        return;
    }
    let file = path
        .rsplit(|&unit| unit == u16::from(b'\\'))
        .next()
        .unwrap_or(path);
    let mut words = Words::new();
    let _ = words.write_str("last words: a breakpoint in ");
    for &unit in file {
        let _ = words.write_char(ascii_or_mark(unit));
    }
    let _ = write!(words, "+{:#x}{WHY}", at - module as usize);
    kelvaroq_core::last_state::append(&["\n", words.text().unwrap_or(PLAIN)]);
    if !HELD.swap(true, Ordering::AcqRel) {
        unsafe { Sleep(WATCHER_GRACE_MS) };
    }
}

fn in_driver_store(path: &[u16]) -> bool {
    path.windows(DRIVER_STORE.len()).any(|window| {
        let same = |(&unit, &want): (&u16, &u8)| {
            u8::try_from(unit).is_ok_and(|byte| byte.to_ascii_lowercase() == want)
        };
        window.iter().zip(DRIVER_STORE).all(same)
    })
}

fn ascii_or_mark(unit: u16) -> char {
    u8::try_from(unit)
        .ok()
        .filter(u8::is_ascii)
        .map_or('?', char::from)
}

struct Words {
    bytes: [u8; WORDS_BYTES],
    len: usize,
}

impl Words {
    fn new() -> Words {
        Words {
            bytes: [0; WORDS_BYTES],
            len: 0,
        }
    }

    fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes[..self.len]).ok()
    }
}

impl fmt::Write for Words {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let free = &mut self.bytes[self.len..];
        let n = s.len().min(free.len());
        free[..n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}
