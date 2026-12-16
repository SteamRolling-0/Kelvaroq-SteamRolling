// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

use super::Opt;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Applied {
    pub output: Option<[u32; 2]>,
    pub render: Option<[u32; 2]>,
    pub upscaler: &'static str,
    pub mode: &'static str,
    pub rt: bool,
    pub frame_cap: u32,
    pub fg: u32,
    pub series_s: bool,
    pub gi: Option<&'static str>,
    pub title_aa: bool,
}

impl Applied {
    pub fn line(&self) -> String {
        let size = |s: Option<[u32; 2]>| s.map_or_else(|| "-".to_owned(), |[w, h]| format!("{w}x{h}"));
        format!(
            "applied: output={} render={} upscaler={} mode={} rt={} frame_cap={} fg={} console={}{}{}",
            size(self.output),
            size(self.render),
            self.upscaler,
            if self.upscaler == "off" { "-" } else { self.mode },
            if self.rt { "dxr" } else { "off" },
            if self.frame_cap == 0 { "unlocked".to_owned() } else { self.frame_cap.to_string() },
            if self.fg <= 1 { "off".to_owned() } else { format!("{}x", self.fg) },
            if self.series_s { "series-s" } else { "series-x" },
            self.gi.map_or_else(String::new, |level| format!(" gi={level}")),
            if self.title_aa { " aa=title" } else { "" },
        )
    }
}

static LAST: Mutex<Option<String>> = Mutex::new(None);

pub(super) fn look_once_a_second(opts: &[Opt]) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let now = std::time::Instant::now();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| now.duration_since(at) < std::time::Duration::from_secs(1)) {
            return;
        }
        *last = Some(now);
    }
    look(opts);
}

fn look(opts: &[Opt]) {
    if !kelvaroq_gpu::diag::capture::world_shown() {
        return;
    }
    let line = now(opts).line();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(line.as_str()) {
        return;
    }
    println!("{line}");
    tracing::info!("{line}");
    if last.is_none() {
        for line in bench_lines() {
            println!("{line}");
            tracing::info!("{line}");
        }
    }
    *last = Some(line);
}

fn bench_lines() -> Vec<String> {
    let paths = module_paths();
    let name = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or(p).to_owned();
    let Some(core) = paths.iter().find(|p| name(p).eq_ignore_ascii_case("shvi_core.dll")) else {
        return Vec::new();
    };
    let revision = std::path::Path::new(core)
        .parent()
        .and_then(|dir| std::fs::read_to_string(dir.join("revision.txt")).ok())
        .and_then(|text| text.lines().map(str::trim).find(|l| !l.is_empty()).and_then(|l| l.split_whitespace().next()).map(str::to_owned))
        .unwrap_or_else(|| "-".to_owned());
    paths
        .iter()
        .filter(|p| name(p).to_ascii_lowercase().ends_with(".asi"))
        .map(|p| {
            let digest = std::fs::read(p).ok().and_then(|bytes| sha256(&bytes)).map_or_else(|| "-".to_owned(), |d| d[..16].to_owned());
            bench_line(&name(p), &digest, &revision)
        })
        .collect()
}

fn bench_line(scenario: &str, digest: &str, revision: &str) -> String {
    format!("bench: plugin=virage scenario={scenario} sha256={digest} shvi={revision}")
}

fn module_paths() -> Vec<String> {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModulesEx, LIST_MODULES_ALL};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut handles: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    let listed = unsafe {
        K32EnumProcessModulesEx(GetCurrentProcess(), handles.as_mut_ptr(), size_of_val(handles.as_slice()) as u32, &mut needed, LIST_MODULES_ALL)
    } != 0;
    if !listed {
        return Vec::new();
    }
    let count = (needed as usize / size_of::<HMODULE>()).min(handles.len());
    let mut path = vec![0u16; 1024];
    handles[..count]
        .iter()
        .filter_map(|&module| {
            let n = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
            (n > 0).then(|| String::from_utf16_lossy(&path[..n.min(path.len())]))
        })
        .collect()
}

fn sha256(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), len, out.as_mut_ptr(), 32) };
    (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

fn now(opts: &[Opt]) -> Applied {
    use kelvaroq_gpu::presentation::upscale::dlss;
    let (upscaler, mode, render) = dlss::applied();
    let output = kelvaroq_gpu::presentation::display::title_output();
    let frame_cap = opts
        .iter()
        .find(|o| o.def.key == "frame_rate")
        .and_then(Opt::value)
        .map_or(0, |v| if v >= 1000.0 { 0 } else { v as u32 });
    Applied {
        output,
        render: if upscaler == "off" {
            dlss::title_sizes::render(output).or(output)
        } else {
            render.or(output)
        },
        upscaler,
        mode,
        rt: !kelvaroq_gpu::raytracing::structures::title_shadows_off(),
        frame_cap,
        fg: kelvaroq_gpu::presentation::framegen::dlssfg::running()
            .map_or(1, |_| kelvaroq_gpu::presentation::framegen::dlssfg::generated_each() + 1),
        series_s: kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS,
        gi: super::ffx_gi::active(),
        title_aa: dlss::title_aa_in_place_of().is_some(),
    }
}
