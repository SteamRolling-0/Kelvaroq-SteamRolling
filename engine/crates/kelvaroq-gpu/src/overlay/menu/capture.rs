use crate::diag::snaps;
use crate::overlay::{bench::jpeg, curtain, panel, perf};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

pub struct Capture {
    prep: Option<String>,
    queue: ID3D12CommandQueue,
    target: ID3D12Resource,
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
}

const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1000;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

pub fn start() -> Capture {
    crate::host::install_menu_warp();
    let device = &crate::host::made().expect("installed WARP").device;
    let target = render_target(device);
    let desc = unsafe { target.GetDesc() };
    let (buffer, footprint) = snaps::read_back_buffer(device, &desc).expect("readback");
    let queue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
    Capture {
        prep: None,
        queue,
        target,
        buffer,
        footprint,
    }
}

fn render_target(device: &ID3D12Device) -> ID3D12Resource {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let canvas = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: WIDTH.into(),
        Height: HEIGHT,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: FORMAT,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    let mut surface = None;
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &canvas,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut surface,
            )
            .unwrap();
    }
    surface.unwrap()
}

impl Capture {
    pub fn jpeg(&self) -> Vec<u8> {
        let image = self.render(false);
        assert!(
            image
                .data
                .chunks_exact(3)
                .any(|p| p.iter().all(|&v| v > 170))
        );
        jpeg::encode(&image, 94)
    }

    pub fn preparation(&mut self, caption: &str, full: bool, lower: bool) -> Vec<u8> {
        use crate::overlay;
        if lower {
            overlay::set_corner(1);
            overlay::show_corner();
        }
        self.prep = Some(caption.to_owned());
        let image = self.render(true);
        self.prep = None;
        if lower {
            overlay::hide_corner();
            overlay::set_corner(0);
        }
        let mut ink = 0;
        for (i, pixel) in image.data.chunks_exact(3).enumerate() {
            if pixel == [255; 3] {
                continue;
            }
            ink += 1;
            if !full {
                let x = i as u32 % WIDTH;
                let y = i as u32 / WIDTH;
                assert!(
                    x > WIDTH - 420 && if lower { y >= HEIGHT - 80 } else { y < 80 },
                    "unexpected preparation pixel at {x},{y}"
                );
            }
        }
        if full {
            assert!(ink > 1_500_000, "missing curtain");
        } else {
            assert!(
                (2500..25_000).contains(&ink),
                "unexpected badge coverage {ink}"
            );
        }
        jpeg::encode(&image, 94)
    }

    pub fn prepare_panel(&self) {
        perf::capture_frames();
        panel::system::capture_sample();
        self.render(true);
        std::thread::sleep(Duration::from_millis(200));
    }

    pub fn panel_jpeg(&self, transparent: bool) -> Vec<u8> {
        let image = self.render(true);
        let dark = image
            .data
            .chunks_exact(3)
            .filter(|p| p.iter().all(|&v| v < 100))
            .count();
        assert!(dark > 200, "missing ink on the white target");
        assert_eq!(
            dark < 25_000,
            transparent,
            "unexpected background coverage: {dark}"
        );
        jpeg::encode(&image, 94)
    }

    pub fn simple(&self, width: u32) -> Vec<u8> {
        assert!((576..WIDTH).contains(&width));
        let image = self.paint(false, [width, 720]);
        assert!(
            image
                .data
                .chunks_exact(3)
                .any(|p| p.iter().all(|&v| v > 170))
        );
        jpeg::encode(&image, 94)
    }

    fn render(&self, simple: bool) -> jpeg::Rgb {
        self.paint(simple, [WIDTH, HEIGHT])
    }

    fn paint(&self, simple: bool, size: [u32; 2]) -> jpeg::Rgb {
        let host = crate::host::made().expect("installed WARP");
        let device = &host.device;
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        unsafe {
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(direct).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, direct, &alloc, None).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let rtv = host.rtv(0, Some(&self.target), None);
            let dst = D3D12_RESOURCE_STATE_COPY_DEST;
            let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
            list.ResourceBarrier(&[crate::host::transition(&self.target, dst, rt)]);
            let clear = if simple {
                [1.0; 4]
            } else {
                [0.02, 0.03, 0.05, 1.0]
            };
            list.ClearRenderTargetView(rtv, &clear, None);
            list.ResourceBarrier(&[crate::host::transition(&self.target, rt, dst)]);
            let until = Instant::now() + Duration::from_secs(30);
            let _keep = if size != [WIDTH, HEIGHT] {
                panel::ui::capture::draw(host, &list, &self.target, FORMAT, size)
            } else {
                let record = if simple { panel::record } else { super::record };
                loop {
                    let data = match self.prep.as_deref() {
                        Some(caption) => curtain::drawing::record_view(
                            host,
                            &list,
                            &self.target,
                            FORMAT,
                            size,
                            curtain::preparation::capture_view(),
                            Some(caption),
                        ),
                        None => record(host, &list, &self.target, FORMAT, size),
                    };
                    if let Some(data) = data {
                        break data;
                    }
                    assert!(Instant::now() < until, "menu painter timed out");
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
            list.ResourceBarrier(&[crate::host::transition(&self.target, dst, src)]);
            snaps::record_copy(&list, &self.target, &self.buffer, self.footprint);
            list.ResourceBarrier(&[crate::host::transition(&self.target, src, dst)]);
            list.Close().unwrap();
            self.queue
                .ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            self.queue.Signal(&fence, 1).unwrap();
            assert!(snaps::passed(&fence, 1) && fence.GetCompletedValue() == 1);
            let mut ptr = std::ptr::null_mut();
            self.buffer.Map(0, None, Some(&mut ptr)).unwrap();
            let pitch = self.footprint.Footprint.RowPitch as usize;
            assert_eq!(pitch, 4 * WIDTH as usize);
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), pitch * HEIGHT as usize);
            let image = jpeg::rgb(jpeg::Layout::Rgba8, size[0], size[1], pitch, bytes).unwrap();
            self.buffer.Unmap(0, None);
            image
        }
    }
}
