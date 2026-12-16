use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

type Query = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

pub(super) fn growth_mb() -> u64 {
    static QUERY: OnceLock<Option<Query>> = OnceLock::new();
    let Some(query) = *QUERY.get_or_init(|| unsafe {
        crate::platform::proc_address("ntdll.dll", c"NtQuerySystemInformation")
            .map(|f| std::mem::transmute::<*const c_void, Query>(f))
    }) else {
        return 0;
    };
    #[repr(align(8))]
    struct Buffer([u8; 4096]);
    let mut buffer = Buffer([0; 4096]);
    let mut used = 0;
    let status = unsafe {
        query(
            144,
            buffer.0.as_mut_ptr().cast(),
            buffer.0.len() as u32,
            &mut used,
        )
    };
    if status < 0 || size_of::<usize>() != 8 {
        return 0;
    }
    buffer
        .0
        .get(..used as usize)
        .and_then(|records| growth(records, free_mb))
        .unwrap_or(0)
}

fn free_mb(letter: u8) -> u64 {
    let path = [u16::from(letter), 58, 92, 0];
    let mut bytes = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        0
    } else {
        (bytes >> 20).saturating_sub(1024)
    }
}

fn growth(records: &[u8], free: impl Fn(u8) -> u64) -> Option<u64> {
    let mut entry = records;
    let mut drives = [0u64; 26];
    loop {
        let header = entry.get(..40)?;
        let word =
            |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
        let next = word(0) as usize;
        let pages = word(36).saturating_sub(word(4));
        if pages > 0 && word(16) as u16 >= 14 {
            let ptr = u64::from_le_bytes(header[24..32].try_into().ok()?) as usize;
            let at = ptr.checked_sub(records.as_ptr() as usize)?;
            let path = records.get(at..at.checked_add(14)?)?;
            let letter = path[8].to_ascii_uppercase();
            if path[..8] == *b"\\\0?\0?\0\\\0"
                && path[9..] == *b"\0:\0\\\0"
                && letter.is_ascii_uppercase()
            {
                drives[(letter - b'A') as usize] += u64::from(pages);
            }
        }
        if next == 0 {
            break;
        }
        if next < 40 {
            return None;
        }
        entry = entry.get(next..)?;
    }
    Some(
        drives
            .into_iter()
            .zip(b'A'..=b'Z')
            .filter(|(pages, _)| *pages != 0)
            .map(|(pages, letter)| (pages / 256).min(free(letter)))
            .sum(),
    )
}
