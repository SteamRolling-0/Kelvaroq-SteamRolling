use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12DeviceRemovedExtendedData};
use windows::core::Interface;

const MAX_LISTS: usize = 4096;
const MAX_STOPS: usize = 4;
const HISTORY_LIMIT: u32 = 65_536;

#[derive(Default)]
struct Progress {
    lists: usize,
    partial: usize,
    stops: Vec<(u32, u32, Option<i32>)>,
}

impl Progress {
    fn observe(&mut self, done: u32, count: u32, next: impl FnOnce() -> Option<i32>) {
        self.lists += 1;
        if done == 0 || done >= count {
            return;
        }
        self.partial += 1;
        if self.stops.len() < MAX_STOPS {
            let op = if count <= HISTORY_LIMIT { next() } else { None };
            self.stops.push((done, count, op));
        }
    }
}

pub(super) fn read(device: &ID3D12Device) -> Option<String> {
    let setting = std::env::var("KELVAROQ_DRED_FALLBACK").ok();
    if setting.as_deref().map(str::trim) == Some("0") {
        return None;
    }
    Some(summary(device))
}

fn summary(device: &ID3D12Device) -> String {
    let Ok(dred) = device.cast::<ID3D12DeviceRemovedExtendedData>() else {
        return "DRED: fallback unavailable".to_owned();
    };
    let mut progress = Progress::default();
    unsafe {
        let fault = dred
            .GetPageFaultAllocationOutput()
            .ok()
            .map(|f| f.PageFaultVA != 0);
        let Ok(output) = dred.GetAutoBreadcrumbsOutput() else {
            return format!("DRED: fallback without breadcrumbs, page_fault={fault:?}");
        };
        let mut node = output.pHeadAutoBreadcrumbNode;
        while progress.lists < MAX_LISTS && !node.is_null() {
            let list = &*node;
            let done = list.pLastBreadcrumbValue.as_ref().copied().unwrap_or(0);
            progress.observe(done, list.BreadcrumbCount, || {
                let history = list.pCommandHistory;
                (!history.is_null()).then(|| (*history.add(done as usize)).0)
            });
            node = list.pNext;
        }
        format!(
            "DRED: fallback lists={} partial={} truncated={} page_fault={fault:?} \
             (done, count, next op)={:?}",
            progress.lists,
            progress.partial,
            !node.is_null(),
            progress.stops
        )
    }
}
