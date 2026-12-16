use std::ffi::CStr;
use std::mem::size_of_val;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_A as Item,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterA, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayA, PdhOpenQueryA,
};

pub(super) struct Query {
    handle: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    buffer: Vec<u64>,
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.handle) };
    }
}

impl Query {
    pub(super) fn open(path: &CStr) -> Option<Self> {
        let mut handle = null_mut();
        if unsafe { PdhOpenQueryA(null(), 0, &mut handle) } != 0 {
            return None;
        }
        let mut query = Self {
            handle,
            counter: null_mut(),
            buffer: Vec::new(),
        };
        let status =
            unsafe { PdhAddEnglishCounterA(handle, path.as_ptr().cast(), 0, &mut query.counter) };
        (status == 0).then_some(query)
    }

    pub(super) fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.handle) == 0 }
    }

    pub(super) fn readings(&mut self) -> Option<impl Iterator<Item = (&str, f64)>> {
        let mut bytes = 0;
        let mut count = 0;
        let status = unsafe {
            PdhGetFormattedCounterArrayA(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                null_mut(),
            )
        };
        if status != PDH_MORE_DATA || bytes == 0 || bytes > 16 * 1024 * 1024 {
            return None;
        }
        let capacity = bytes as usize;
        self.buffer.resize(capacity.div_ceil(size_of::<u64>()), 0);
        let items = self.buffer.as_mut_ptr().cast::<Item>();
        let status = unsafe {
            PdhGetFormattedCounterArrayA(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                items,
            )
        };
        let used = bytes as usize;
        let count = count as usize;
        if status != 0 || used > capacity || count > used / size_of::<Item>() {
            return None;
        }
        let rows = unsafe { std::slice::from_raw_parts(items, count) };
        let names = items.addr() + size_of_val(rows)..items.addr() + used;
        Some(rows.iter().filter_map(move |row| {
            if !matches!(
                row.FmtValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) || !names.contains(&row.szName.addr())
            {
                return None;
            }
            let tail =
                unsafe { std::slice::from_raw_parts(row.szName, names.end - row.szName.addr()) };
            let name = CStr::from_bytes_until_nul(tail).ok()?.to_str().ok()?;
            Some((name, unsafe { row.FmtValue.Anonymous.doubleValue }))
        }))
    }
}
