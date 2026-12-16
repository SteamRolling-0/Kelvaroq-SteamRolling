use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE};

use super::Sample;
use pdh::Query;

mod pdh;

static ENABLED: LazyLock<bool> =
    LazyLock::new(|| requested(std::env::var("KELVAROQ_GPU_LOAD_WINDOWS").ok().as_deref()));

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Default)]
pub(super) struct Meter {
    adapter: Option<LUID>,
    query: Option<Query>,
    retry: Option<Instant>,
    primed: bool,
}

impl Meter {
    pub(super) fn new(desc: &DXGI_ADAPTER_DESC1) -> Self {
        let hardware = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0;
        Self {
            adapter: (hardware && *ENABLED).then_some(desc.AdapterLuid),
            ..Self::default()
        }
    }

    pub(super) fn pause(&mut self) {
        self.primed = false;
    }

    pub(super) fn sample(&mut self, s: &mut Sample) {
        let primed = std::mem::take(&mut self.primed);
        fill(s, self.adapter, |adapter| self.windows(adapter, primed));
    }

    fn windows(&mut self, adapter: LUID, primed: bool) -> Option<u32> {
        if self.retry.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        if self.query.is_none() {
            self.query = Query::open(c"\\GPU Engine(*)\\Utilization Percentage");
        }
        let Some(query) = self.query.as_mut().filter(|q| q.collect()) else {
            self.query = None;
            self.retry = (!primed).then(|| Instant::now() + Duration::from_secs(5));
            return None;
        };
        self.retry = None;
        self.primed = true;
        if !primed {
            return None;
        }
        busiest(adapter, query.readings()?)
    }
}

fn fill(s: &mut Sample, adapter: Option<LUID>, windows: impl FnOnce(LUID) -> Option<u32>) {
    s.gpu_busy = s.gpu_busy.or_else(|| adapter.and_then(windows));
}

fn busiest<'a>(adapter: LUID, readings: impl Iterator<Item = (&'a str, f64)>) -> Option<u32> {
    let mut totals = HashMap::new();
    for (name, percent) in readings {
        if percent.is_finite()
            && percent >= 0.0
            && let Some(key) = engine(name, adapter)
        {
            *totals.entry(key).or_insert(0.0) += percent;
        }
    }
    totals
        .into_values()
        .reduce(f64::max)
        .map(|p| p.min(100.0).round() as u32)
}

fn engine(name: &str, adapter: LUID) -> Option<(u32, u32)> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once("_luid_")?;
    pid.parse::<u32>().ok()?;
    let (high, rest) = rest.split_once('_')?;
    let (low, rest) = rest.split_once("_phys_")?;
    let hex = |part: &str| u32::from_str_radix(part.strip_prefix("0x")?, 16).ok();
    if hex(high)? != adapter.HighPart as u32 || hex(low)? != adapter.LowPart {
        return None;
    }
    let (physical, rest) = rest.split_once("_eng_")?;
    let (index, _) = rest.split_once("_engtype_")?;
    Some((physical.parse().ok()?, index.parse().ok()?))
}
