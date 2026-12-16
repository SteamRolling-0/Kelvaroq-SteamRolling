use std::ffi::c_void;
use windows_sys::Win32::System::ProcessStatus::{
    ENUM_PAGE_FILE_INFORMATION, K32EnumPageFilesW, K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
};

#[derive(Default)]
struct Paging {
    total: usize,
    free: usize,
}

unsafe extern "system" fn count(
    context: *mut c_void,
    info: *mut ENUM_PAGE_FILE_INFORMATION,
    _: *const u16,
) -> i32 {
    let (sum, file) = unsafe { (&mut *context.cast::<Paging>(), &*info) };
    sum.total = sum.total.saturating_add(file.TotalSize);
    sum.free = sum
        .free
        .saturating_add(file.TotalSize.saturating_sub(file.TotalInUse));
    1
}

fn format_sizes(p: &PERFORMANCE_INFORMATION, paging: Option<Paging>) -> String {
    let gib = |pages: usize| pages.saturating_mul(p.PageSize).saturating_add(1 << 29) >> 30;
    let files = match paging {
        Some(files) => format!("{} GiB ({} free)", gib(files.total), gib(files.free)),
        None => "unknown".to_owned(),
    };
    format!(
        ", RAM {} GiB ({} available), commit limit {} GiB ({} available), pagefile {files}",
        gib(p.PhysicalTotal),
        gib(p.PhysicalAvailable),
        gib(p.CommitLimit),
        gib(p.CommitLimit.saturating_sub(p.CommitTotal)),
    )
}

pub(super) fn details() -> String {
    let mut p = PERFORMANCE_INFORMATION::default();
    if unsafe { K32GetPerformanceInfo(&mut p, size_of::<PERFORMANCE_INFORMATION>() as u32) } == 0
        || p.PageSize == 0
    {
        return ", host memory unknown".to_owned();
    }
    let mut paging = Paging::default();
    let ok = unsafe { K32EnumPageFilesW(Some(count), (&raw mut paging).cast()) };
    format_sizes(&p, (ok != 0).then_some(paging))
}
