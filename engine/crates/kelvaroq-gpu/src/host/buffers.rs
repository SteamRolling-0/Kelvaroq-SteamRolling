// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) static MADE: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

impl Host {
    #[track_caller]
    pub(crate) fn read_back_buffer(&self, pool: Pool, size: u64) -> Option<ID3D12Resource> {
        if let Some(buffer) = crate::memory::heaps::buffer(
            &self.device,
            crate::memory::heaps::Kind::ReadBack,
            pool,
            size,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_FLAG_NONE,
        ) {
            note_buffer("read-back", &buffer, size);
            return Some(buffer);
        }
        crate::diag::objects_made::at("read-back buffer", size);
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let made = unsafe {
            self.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        };
        match made {
            Ok(()) => buffer.inspect(|b| {
                crate::memory::host_pools::committed(pool, &heap, b);
                note_buffer("read-back", b, size);
            }),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, size, "host buffers: no read-back buffer");
                None
            }
        }
    }

    #[track_caller]
    pub(crate) fn upload_buffer(&self, pool: Pool, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        self.upload_with(pool, size, crate::memory::heaps::Wait::Immediate)
    }

    #[track_caller]
    pub(crate) fn upload_unlocked(&self, pool: Pool, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        self.upload_with(pool, size, crate::memory::heaps::Wait::Unlocked)
    }

    #[track_caller]
    fn upload_with(
        &self,
        pool: Pool,
        size: u64,
        wait: crate::memory::heaps::Wait,
    ) -> Option<(ID3D12Resource, *mut u8)> {
        MADE[0].fetch_add(1, Ordering::Relaxed);
        MADE[1].fetch_add(size, Ordering::Relaxed);
        if let Some(buffer) = crate::memory::heaps::buffer_with(
            &self.device,
            crate::memory::heaps::Kind::Upload,
            pool,
            size,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_FLAG_NONE,
            wait,
        ) {
            let mut data = std::ptr::null_mut();
            if unsafe { buffer.Map(0, None, Some(&mut data)) }.is_ok() {
                note_buffer("upload", &buffer, size);
                return Some((buffer, data.cast()));
            }
        }
        crate::diag::objects_made::at("upload buffer", size);
        let heap = upload_heap(&self.device);
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let mut data = std::ptr::null_mut();
        let made = unsafe {
            self.device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                    &mut buffer,
                )
                .and_then(|()| {
                    let b = buffer.as_ref().ok_or_else(windows::core::Error::empty)?;
                    b.Map(0, None, Some(&mut data))
                })
        };
        match made {
            Ok(()) => Some((
                buffer.inspect(|b| {
                    crate::memory::host_pools::committed(pool, &heap, b);
                    note_buffer("upload", b, size);
                })?,
                data.cast(),
            )),
            Err(e) => {
                arc::upload_failed(&self.device);
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, size, "host buffers: no upload buffer");
                None
            }
        }
    }

    #[track_caller]
    pub(crate) fn shared_scratch(&self, pool: Pool, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        if let Some(buffer) = crate::memory::heaps::buffer(
            &self.device,
            crate::memory::heaps::Kind::Shared,
            pool,
            size,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ) {
            let mut data = std::ptr::null_mut();
            if unsafe { buffer.Map(0, None, Some(&mut data)) }.is_ok() {
                return Some((buffer, data.cast()));
            }
        }
        self.shared_buffer(pool, size)
    }

    #[track_caller]
    pub(crate) fn shared_buffer(&self, pool: Pool, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        crate::diag::objects_made::at("shared buffer", size);
        MADE[2].fetch_add(1, Ordering::Relaxed);
        MADE[3].fetch_add(size, Ordering::Relaxed);
        if pool == Pool::Copies
            && let Some(buffer) = crate::memory::heaps::fresh_buffer(
                &self.device,
                crate::memory::heaps::Kind::Shared,
                pool,
                size,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )
        {
            let mut data = std::ptr::null_mut();
            if unsafe { buffer.Map(0, None, Some(&mut data)) }.is_ok() {
                note_buffer("shared, a fresh piece", &buffer, size);
                return Some((buffer, data.cast()));
            }
        }
        let started = std::time::Instant::now();
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let mut data = std::ptr::null_mut();
        let made = unsafe {
            self.device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut buffer,
                )
                .and_then(|()| {
                    let b = buffer.as_ref().ok_or_else(windows::core::Error::empty)?;
                    b.Map(0, None, Some(&mut data))
                })
        };
        if pool == Pool::Copies && made.is_ok() {
            crate::host::create_times::note(crate::host::create_times::Kind::CopiesBuffer, started);
            crate::memory::heaps::committed_small(
                crate::memory::heaps::Kind::Shared,
                size,
                started.elapsed().as_micros() as u64,
            );
        }
        match made {
            Ok(()) => Some((
                buffer.inspect(|b| {
                    crate::memory::host_pools::committed(pool, &heap, b);
                    note_buffer("shared", b, size);
                })?,
                data.cast(),
            )),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, size, "host buffers: no shared buffer");
                None
            }
        }
    }

    #[track_caller]
    pub(crate) fn uav_buffer(&self, pool: Pool, size: u64) -> Option<ID3D12Resource> {
        crate::diag::objects_made::at("card buffer", size);
        MADE[4].fetch_add(1, Ordering::Relaxed);
        MADE[5].fetch_add(size, Ordering::Relaxed);
        if pool == Pool::Copies
            && let Some(buffer) = crate::memory::heaps::fresh_buffer(
                &self.device,
                crate::memory::heaps::Kind::Card,
                pool,
                size,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )
        {
            note_buffer("unordered access, a fresh piece", &buffer, size);
            return Some(buffer);
        }
        let started = std::time::Instant::now();
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let made = unsafe {
            self.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut buffer,
            )
        };
        if pool == Pool::Copies && made.is_ok() {
            crate::host::create_times::note(crate::host::create_times::Kind::CopiesBuffer, started);
            crate::memory::heaps::committed_small(
                crate::memory::heaps::Kind::Card,
                size,
                started.elapsed().as_micros() as u64,
            );
        }
        match made {
            Ok(()) => buffer.inspect(|b| {
                crate::memory::host_pools::committed(pool, &heap, b);
                note_buffer("unordered access", b, size);
            }),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, size, "host buffers: no unordered-access buffer");
                None
            }
        }
    }

    #[track_caller]
    pub(crate) fn uav_buffer_in_heap(&self, pool: Pool, size: u64, below: u64) -> Option<(ID3D12Resource, ID3D12Heap)> {
        crate::diag::objects_made::at("card buffer", size);
        MADE[4].fetch_add(1, Ordering::Relaxed);
        MADE[5].fetch_add(size, Ordering::Relaxed);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: below.saturating_add(size).max(1),
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        };
        crate::memory::card_budget::required_heap(desc.SizeInBytes);
        let mut heap: Option<ID3D12Heap> = None;
        let made = unsafe { self.device.CreateHeap(&desc, &mut heap) };
        let heap = match made.ok().and(heap) {
            Some(heap) => heap,
            None => {
                tracing::warn!(target: "kelvaroq_gpu::host", size, "host buffers: no heap in the card's memory for an unordered-access buffer");
                return None;
            }
        };
        crate::memory::host_pools::heap(pool, &heap);
        let buffer = self.uav_buffer_from(&heap, below, size)?;
        note_buffer("unordered access, over a heap of its own", &buffer, size);
        Some((buffer, heap))
    }

    pub(crate) fn uav_buffer_from(&self, heap: &ID3D12Heap, from: u64, size: u64) -> Option<ID3D12Resource> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let made =
            unsafe { self.device.CreatePlacedResource(heap, from, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer) };
        match made {
            Ok(()) => buffer,
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, from, size, "host buffers: no unordered-access buffer placed in its heap");
                None
            }
        }
    }
}

pub(crate) fn upload_heap(device: &ID3D12Device) -> D3D12_HEAP_PROPERTIES {
    let kind = if super::gpu_upload::on(device) {
        D3D12_HEAP_TYPE_GPU_UPLOAD
    } else {
        D3D12_HEAP_TYPE_UPLOAD
    };
    D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }
}

static FILL_WAYS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
pub(crate) const FILL_ON_CPU: usize = 0;
pub(crate) const FILL_WAITED: usize = 1;

pub(crate) fn fill_way(how: usize) {
    FILL_WAYS[how].fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn fill_line() {
    static SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let from = *since.get_or_insert(now);
    if now - from < std::time::Duration::from_secs(30) {
        return;
    }
    *since = Some(now);
    let [cpu, waited] = FILL_WAYS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "scratch fills over the last {:.0} s: on the CPU={cpu} waited={waited}; {}",
        (now - from).as_secs_f64(),
        super::scratch::copy_sources(),
    );
}
