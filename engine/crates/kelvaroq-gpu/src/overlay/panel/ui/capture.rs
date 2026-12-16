use super::{DrawList, Inputs, Words, corner, graph, next_action};
use crate::host::Host;
use crate::overlay::menu::font;
use crate::overlay::panel::gpu::{self, Buffer};
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

pub(in crate::overlay) fn draw(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    target: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Vec<Arc<Buffer>> {
    let words = Words::load();
    assert_eq!(words.key, "F2");
    let ordering = std::sync::atomic::Ordering::Relaxed;
    let enabled = crate::overlay::SIMPLE_TOP_CENTER.load(ordering);
    let scale = if enabled {
        assert_eq!(crate::overlay::panel_scale(), 1.25);
        1.25
    } else {
        assert!(!crate::overlay::perf::opens_advanced());
        assert!(crate::overlay::SIMPLE_CLOSE.load(ordering));
        assert_eq!(next_action(&words, false, false, true), words.hide);
        assert!(matches!(words.hide.as_str(), "Masquer" | "Hide"));
        2.0
    };
    let mut sample = super::fixture::sample(words);
    sample.output = Some(size);
    sample.pacing = Some(crate::overlay::panel::pacing::Summary {
        frames: 600,
        seconds: 10.0,
        average_fps: 60.0,
        low1: Some(52.4),
        ..Default::default()
    });
    if !enabled {
        sample.generating = None;
        sample.pipelines = [0; 4];
        sample.warning = None;
    }
    let font = font::build(scale, crate::presentation::window::script()).unwrap();
    let input = Inputs {
        font: &font,
        sample: &sample,
        info: None,
        fps: 60.0,
        frame_ms: 16.7,
        displayed: if enabled { 120.0 } else { 60.0 },
        per_second: [Some(6.5), None, None],
        card: Some(12.1),
        advanced: false,
        hidden: 0,
        output: (size[0], size[1]),
        opacity: f32::from(crate::overlay::OPACITY.load(ordering)) / 100.0,
        corner: crate::overlay::CORNER.load(ordering),
        simple_top_center: enabled,
        ease: 1.0,
        fade: 1.0,
    };
    let mut out = DrawList::new();
    let (rect, at) = corner(&mut out, &input);
    assert!(rect.right() < size[0] as f32 && rect.bottom() < size[1] as f32);
    if enabled {
        assert_eq!((input.corner, input.opacity), (3, 0.55));
        if size[0] == 640 {
            assert!(rect.x > 0.0 && rect.y > 100.0 && rect.w < 400.0);
        } else {
            assert!(rect.w > 900.0 && (rect.x + rect.w / 2.0 - size[0] as f32 / 2.0).abs() <= 1.0);
        }
    }
    let times = (0..180).map(|i| 16.7 + (i % 7) as f32 * 0.15).collect();
    let mut top = 0.0;
    graph(
        &mut out,
        &font,
        &sample.words,
        &times,
        at.unwrap(),
        16.7,
        None,
        &mut top,
    );
    let mut making = crate::overlay::panel::PAINTER.lock().unwrap();
    let painter = crate::overlay::panel::painter(&mut making, format).expect("capture menu first");
    let pipeline = painter.pipeline(host, format).unwrap();
    let atlas = Arc::new(gpu::atlas(host, &font).unwrap());
    let vertices = painter.upload(host, &out.verts).unwrap();
    painter.draw(
        host,
        list,
        target,
        format,
        size,
        &pipeline,
        &atlas,
        font.width,
        &[(&vertices, out.quads())],
    );
    vec![atlas, vertices]
}
