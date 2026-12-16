// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{BOOL, Interface, PCSTR, PCWSTR, Result, s, w};

use super::scene::{self, Vertex};
use super::text::Language;
use super::Stage;
use crate::overlay::design::fonts::{self as design_fonts, Embedded};
use crate::overlay::design::{dark, tokens};

pub const WIDTH_DIP: f32 = 720.0;
pub const HEIGHT_DIP: f32 = 440.0;
const CUT_DIP: f32 = tokens::shape::cut::DIALOG;
const BORDER_DIP: f32 = tokens::shape::EDGE_WIDTH;
const TAB_DIP: [f32; 2] = [tokens::shape::tab::WIDTH, tokens::shape::tab::HEIGHT];
const MARK_AT: (f32, f32) = (0.5, 0.5 - scene::SHIFT / 2.0);
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const MARGIN: f32 = 30.0;
const TEXT: u32 = dark::INK.rgb;
const MUTED: u32 = dark::MUTED.rgb;
const FAINT: u32 = dark::FAINT.rgb;
const MINT: u32 = dark::ACCENT.rgb;
const TEAL: u32 = dark::TEAL.rgb;

#[repr(C)]
struct Frame {
    model: scene::Mat,
    view_proj: scene::Mat,
    glow: [f32; 4],
    params: [f32; 4],
    viewport: [f32; 4],
    card: [f32; 4],
}

pub struct What<'a> {
    pub t: f32,
    pub pointer: (f32, f32),
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
    pub detail: &'a str,
    pub language: Language,
}

struct Shaders {
    card_vs: ID3D11VertexShader,
    card_ps: ID3D11PixelShader,
    glow_vs: ID3D11VertexShader,
    glow_ps: ID3D11PixelShader,
    mark_vs: ID3D11VertexShader,
    mark_ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
}

struct States {
    opaque: ID3D11BlendState,
    additive: ID3D11BlendState,
    depth_on: ID3D11DepthStencilState,
    depth_off: ID3D11DepthStencilState,
    raster: ID3D11RasterizerState,
}

struct Targets {
    width: u32,
    height: u32,
    back: ID3D11Texture2D,
    msaa: Option<ID3D11Texture2D>,
    rtv: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    bitmap: ID2D1Bitmap1,
}

struct Fonts {
    wordmark: IDWriteTextFormat,
    stage: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    footer: IDWriteTextFormat,
    _embedded: Option<Embedded>,
}

struct Composition {
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual3,
    opacity: f32,
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    samples: u32,
    shaders: Shaders,
    states: States,
    vertices: ID3D11Buffer,
    count: u32,
    constants: ID3D11Buffer,
    d2d: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    gradient: ID2D1LinearGradientBrush,
    fonts: Fonts,
    swap: IDXGISwapChain1,
    composition: Composition,
    targets: Option<Targets>,
    dpi: f32,
    pub adapter: String,
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn point<T: Copy>(x: f32, y: f32) -> T {
    assert_eq!(size_of::<T>(), size_of::<[f32; 2]>());
    unsafe { std::mem::transmute_copy(&[x, y]) }
}

fn slant(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, x: f32, y: f32, w: f32, h: f32, rgb: u32) {
    unsafe {
        let Ok(factory) = dc.GetFactory() else { return };
        let Ok(path) = factory.CreatePathGeometry() else { return };
        let Ok(sink) = path.Open() else { return };
        let p = |x: f32, y: f32| point(x, y);
        sink.BeginFigure(p(x + h, y), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&[p(x + w, y), p(x + w - h, y + h), p(x, y + h)]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        if sink.Close().is_ok() {
            brush.SetColor(&color(rgb, 1.0));
            dc.FillGeometry(&path, brush, None::<&ID2D1Brush>);
        }
    }
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    const SOURCE: &str = include_str!("splash.hlsl");
    let mut code = None;
    let mut errors = None;
    unsafe {
        let made = D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("splash.hlsl"),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(e) = made {
            let text = errors.map(|b: ID3DBlob| {
                String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned()
            });
            tracing::warn!(error = %e, compiler = text.as_deref().unwrap_or(""), "launch window: a shader did not compile");
            return Err(e);
        }
        let code: ID3DBlob = code.ok_or_else(windows::core::Error::empty)?;
        Ok(std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec())
    }
}

fn device(warp: bool) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let make = |kind: D3D_DRIVER_TYPE| -> Result<(ID3D11Device, ID3D11DeviceContext)> {
        let (mut d, mut c) = (None, None);
        unsafe {
            crate::diag::start_memory::watch(
                crate::diag::start_memory::Made::Own,
                || "the launch window's Direct3D 11 device".to_owned(),
                || {
                    D3D11CreateDevice(
                        None,
                        kind,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        Some(&levels),
                        D3D11_SDK_VERSION,
                        Some(&mut d),
                        None,
                        Some(&mut c),
                    )
                },
            )?;
        }
        Ok((d.ok_or_else(windows::core::Error::empty)?, c.ok_or_else(windows::core::Error::empty)?))
    };
    if !warp && let Ok(made) = make(D3D_DRIVER_TYPE_HARDWARE) {
        return Ok(made);
    }
    make(D3D_DRIVER_TYPE_WARP)
}

fn font_family(dwrite: &IDWriteFactory, names: &[PCWSTR]) -> PCWSTR {
    let mut collection = None;
    unsafe {
        if dwrite.GetSystemFontCollection(&mut collection, false).is_ok()
            && let Some(collection) = collection
        {
            for name in names {
                let (mut index, mut exists) = (0, BOOL(0));
                if collection.FindFamilyName(*name, &mut index, &mut exists).is_ok() && exists.as_bool() {
                    return *name;
                }
            }
        }
    }
    w!("Segoe UI")
}

fn text_format(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    collection: Option<&IDWriteFontCollection>,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat> {
    unsafe {
        let f = dwrite.CreateTextFormat(family, collection, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
        f.SetTextAlignment(align)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(f)
    }
}

impl Renderer {
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: f32, warp: bool, plain: bool) -> Result<Self> {
        let (device, context) = device(warp)?;
        unsafe {
            let dxgi: IDXGIDevice = device.cast()?;
            let adapter = dxgi.GetAdapter()?.GetDesc()?;
            let name = String::from_utf16_lossy(&adapter.Description);
            let adapter_name = name.trim_end_matches('\0').to_owned();
            let samples = match device.CheckMultisampleQualityLevels(FORMAT, 4) {
                Ok(q) if q > 0 => 4,
                _ => 1,
            };
            let code = |e, t| compile(e, t);
            let card_vs = code(s!("card_vs"), s!("vs_4_0"))?;
            let glow_vs = code(s!("glow_vs"), s!("vs_4_0"))?;
            let mark_vs = code(s!("mark_vs"), s!("vs_4_0"))?;
            let [card_ps, glow_ps, mark_ps] =
                [s!("card_ps"), s!("glow_ps"), s!("mark_ps")].map(|e| code(e, s!("ps_4_0")));
            let vs = |b: &[u8]| -> Result<ID3D11VertexShader> {
                let mut o = None;
                crate::diag::start_memory::watch(
                    crate::diag::start_memory::Made::Own,
                    || "a launch window's vertex shader (Direct3D 11)".to_owned(),
                    || device.CreateVertexShader(b, None, Some(&mut o)),
                )?;
                o.ok_or_else(windows::core::Error::empty)
            };
            let ps = |b: Result<Vec<u8>>| -> Result<ID3D11PixelShader> {
                let b = b?;
                let mut o = None;
                crate::diag::start_memory::watch(
                    crate::diag::start_memory::Made::Own,
                    || "a launch window's pixel shader (Direct3D 11)".to_owned(),
                    || device.CreatePixelShader(&b, None, Some(&mut o)),
                )?;
                o.ok_or_else(windows::core::Error::empty)
            };
            let elements = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    Format: DXGI_FORMAT_R32G32B32_FLOAT,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    ..Default::default()
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("NORMAL"),
                    Format: DXGI_FORMAT_R32G32B32_FLOAT,
                    AlignedByteOffset: 12,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    ..Default::default()
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("TEXCOORD"),
                    Format: DXGI_FORMAT_R32_FLOAT,
                    AlignedByteOffset: 24,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    ..Default::default()
                },
            ];
            let mut layout = None;
            device.CreateInputLayout(&elements, &mark_vs, Some(&mut layout))?;
            let shaders = Shaders {
                card_vs: vs(&card_vs)?,
                card_ps: ps(card_ps)?,
                glow_vs: vs(&glow_vs)?,
                glow_ps: ps(glow_ps)?,
                mark_vs: vs(&mark_vs)?,
                mark_ps: ps(mark_ps)?,
                layout: layout.ok_or_else(windows::core::Error::empty)?,
            };
            let blend = |on: bool| -> Result<ID3D11BlendState> {
                let mut d = D3D11_BLEND_DESC::default();
                d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: on.into(),
                    SrcBlend: D3D11_BLEND_ONE,
                    DestBlend: D3D11_BLEND_ONE,
                    BlendOp: D3D11_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D11_BLEND_ZERO,
                    DestBlendAlpha: D3D11_BLEND_ONE,
                    BlendOpAlpha: D3D11_BLEND_OP_ADD,
                    RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
                };
                let mut o = None;
                device.CreateBlendState(&d, Some(&mut o))?;
                o.ok_or_else(windows::core::Error::empty)
            };
            let depth_state = |on: bool| -> Result<ID3D11DepthStencilState> {
                let d = D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: on.into(),
                    DepthWriteMask: if on { D3D11_DEPTH_WRITE_MASK_ALL } else { D3D11_DEPTH_WRITE_MASK_ZERO },
                    DepthFunc: D3D11_COMPARISON_LESS,
                    ..Default::default()
                };
                let mut o = None;
                device.CreateDepthStencilState(&d, Some(&mut o))?;
                o.ok_or_else(windows::core::Error::empty)
            };
            let mut raster = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    MultisampleEnable: (samples > 1).into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            let states = States {
                opaque: blend(false)?,
                additive: blend(true)?,
                depth_on: depth_state(true)?,
                depth_off: depth_state(false)?,
                raster: raster.ok_or_else(windows::core::Error::empty)?,
            };
            let mark = scene::mark();
            let mut vertices = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: (mark.len() * size_of::<Vertex>()) as u32,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    ..Default::default()
                },
                Some(&D3D11_SUBRESOURCE_DATA { pSysMem: mark.as_ptr().cast(), ..Default::default() }),
                Some(&mut vertices),
            )?;
            let mut constants = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Frame>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = crate::diag::start_memory::watch(
                crate::diag::start_memory::Made::Own,
                || "the launch window's Direct2D device".to_owned(),
                || factory.CreateDevice(&dxgi),
            )?
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let brush = d2d.CreateSolidColorBrush(&color(TEXT, 1.0), None)?;
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: color(TEAL, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color(dark::ACCENT_LINE.rgb, 1.0) },
            ];
            let target: &ID2D1RenderTarget = &d2d;
            let collection = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let gradient = target.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: point(MARGIN, 0.0), endPoint: point(WIDTH_DIP - MARGIN, 0.0) },
                None,
                &collection,
            )?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let embedded = Embedded::new(&dwrite)
                .map_err(|e| tracing::warn!(error = %e, "launch window: the embedded typefaces could not be loaded, the system's are used"))
                .ok();
            let ours = embedded.as_ref().and_then(|e| e.collection().ok()).filter(|c| {
                let (mut index, mut exists) = (0, BOOL(0));
                let name = wide_z(design_fonts::TEXT);
                c.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool()
            });
            let (text_name, mono_name) = (wide_z(design_fonts::TEXT), wide_z(design_fonts::MONO));
            let display = font_family(&dwrite, &[w!("Segoe UI Variable Display"), w!("Segoe UI")]);
            let body = font_family(&dwrite, &[w!("Segoe UI Variable Text"), w!("Segoe UI")]);
            let mono = font_family(&dwrite, &[w!("Cascadia Mono"), w!("Consolas"), w!("Segoe UI")]);
            let ours_ref = ours.as_deref();
            let (wordmark, text, figures) = match ours_ref {
                Some(_) => (PCWSTR(text_name.as_ptr()), PCWSTR(text_name.as_ptr()), PCWSTR(mono_name.as_ptr())),
                None => (display, body, mono),
            };
            let (words, words_figures, words_ref) = if plain { (body, mono, None) } else { (text, figures, ours_ref) };
            let fonts = Fonts {
                wordmark: text_format(&dwrite, wordmark, ours_ref, DWRITE_FONT_WEIGHT_SEMI_BOLD, 28.0, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                stage: text_format(&dwrite, words, words_ref, DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.5, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                detail: text_format(&dwrite, words_figures, words_ref, DWRITE_FONT_WEIGHT_MEDIUM, 12.0, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                footer: text_format(&dwrite, figures, ours_ref, DWRITE_FONT_WEIGHT_MEDIUM, 10.5, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                _embedded: embedded,
            };
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForComposition(&device, &desc, None)?;
            let comp: IDCompositionDesktopDevice = DCompositionCreateDevice3(&dxgi)?;
            let target = comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = comp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            let visual: IDCompositionVisual3 = visual.cast()?;
            visual.SetOpacity2(0.0)?;
            comp.Commit()?;
            let composition = Composition { device: comp, _target: target, visual, opacity: 0.0 };
            let mut r = Renderer {
                device,
                context,
                samples,
                shaders,
                states,
                vertices: vertices.ok_or_else(windows::core::Error::empty)?,
                count: mark.len() as u32,
                constants: constants.ok_or_else(windows::core::Error::empty)?,
                d2d,
                brush,
                gradient,
                fonts,
                swap,
                composition,
                targets: None,
                dpi,
                adapter: adapter_name,
            };
            r.resize(width, height, dpi)?;
            Ok(r)
        }
    }

    pub fn resize(&mut self, width: u32, height: u32, dpi: f32) -> Result<()> {
        unsafe {
            self.d2d.SetTarget(None);
            self.targets = None;
            self.context.ClearState();
            self.context.Flush();
            self.swap.ResizeBuffers(2, width, height, FORMAT, DXGI_SWAP_CHAIN_FLAG(0))?;
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let texture = |format, bind: D3D11_BIND_FLAG| -> Result<ID3D11Texture2D> {
                let mut t = None;
                self.device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Width: width,
                        Height: height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: self.samples, Quality: 0 },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: bind.0 as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut t),
                )?;
                t.ok_or_else(windows::core::Error::empty)
            };
            let msaa = if self.samples > 1 { Some(texture(FORMAT, D3D11_BIND_RENDER_TARGET)?) } else { None };
            let mut rtv = None;
            self.device.CreateRenderTargetView(msaa.as_ref().unwrap_or(&back), None, Some(&mut rtv))?;
            let depth_texture = texture(DXGI_FORMAT_D24_UNORM_S8_UINT, D3D11_BIND_DEPTH_STENCIL)?;
            let mut depth = None;
            self.device.CreateDepthStencilView(&depth_texture, None, Some(&mut depth))?;
            let surface: IDXGISurface = back.cast()?;
            let bitmap = self.d2d.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: FORMAT, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                }),
            )?;
            self.dpi = dpi;
            self.targets = Some(Targets {
                width,
                height,
                back,
                msaa,
                rtv: rtv.ok_or_else(windows::core::Error::empty)?,
                depth: depth.ok_or_else(windows::core::Error::empty)?,
                bitmap,
            });
        }
        Ok(())
    }

    pub fn draw(&mut self, what: &What) -> Result<()> {
        let Some(t) = &self.targets else {
            return Ok(());
        };
        let (w, h) = (t.width as f32, t.height as f32);
        let px = self.dpi / 96.0;
        let pose = scene::pose(what.t, what.pointer);
        let (centre, size) = pose.glow_quad();
        let frame = Frame {
            model: pose.model(),
            view_proj: scene::view_projection(w / h),
            glow: [centre[0], centre[1], centre[2], size],
            params: [pose.glow, what.t, 0.0, 0.0],
            viewport: [w, h, (CUT_DIP * px).round(), BORDER_DIP * px],
            card: [MARK_AT.0, MARK_AT.1, (TAB_DIP[0] * px).round(), (TAB_DIP[1] * px).round()],
        };
        let c = &self.context;
        let s = &self.shaders;
        unsafe {
            c.ClearState();
            c.OMSetRenderTargets(Some(&[Some(t.rtv.clone())]), &t.depth);
            c.ClearRenderTargetView(&t.rtv, &[0.0; 4]);
            c.ClearDepthStencilView(&t.depth, D3D11_CLEAR_DEPTH.0, 1.0, 0);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.RSSetState(&self.states.raster);
            c.UpdateSubresource(&self.constants, 0, None, (&raw const frame).cast(), 0, 0);
            c.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.OMSetBlendState(&self.states.opaque, None, u32::MAX);
            c.OMSetDepthStencilState(&self.states.depth_off, 0);
            c.VSSetShader(&s.card_vs, None);
            c.PSSetShader(&s.card_ps, None);
            c.Draw(3, 0);
            c.OMSetBlendState(&self.states.additive, None, u32::MAX);
            c.VSSetShader(&s.glow_vs, None);
            c.PSSetShader(&s.glow_ps, None);
            c.Draw(6, 0);
            c.OMSetBlendState(&self.states.opaque, None, u32::MAX);
            c.OMSetDepthStencilState(&self.states.depth_on, 0);
            c.IASetInputLayout(&s.layout);
            let (stride, offset) = (size_of::<Vertex>() as u32, 0u32);
            c.IASetVertexBuffers(0, 1, Some(&Some(self.vertices.clone())), Some(&stride), Some(&offset));
            c.VSSetShader(&s.mark_vs, None);
            c.PSSetShader(&s.mark_ps, None);
            c.Draw(self.count, 0);
            if let Some(msaa) = &t.msaa {
                c.ResolveSubresource(&t.back, 0, msaa, 0, FORMAT);
            }
        }
        self.words(what)
    }

    fn words(&self, what: &What) -> Result<()> {
        let Some(t) = &self.targets else {
            return Ok(());
        };
        let (w, h) = (WIDTH_DIP, HEIGHT_DIP);
        let dc = &self.d2d;
        let b = &self.brush;
        let language = what.language;
        unsafe {
            dc.SetTarget(&t.bitmap);
            dc.SetDpi(self.dpi, self.dpi);
            dc.BeginDraw();
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let text = |words: &str, format: &IDWriteTextFormat, r: D2D_RECT_F, rgb: u32, a: f32| {
                b.SetColor(&color(rgb, a));
                dc.DrawText(&wide(words), format, &r, b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            };
            let under = h * (MARK_AT.1 + 0.20) + 22.0;
            text("Kelvaroq", &self.fonts.wordmark, rect(0.0, under, w, 36.0), TEXT, 1.0);
            let margin = MARGIN;
            let line = h - 84.0;
            let (sw, sh) = (tokens::shape::slant::WIDTH, tokens::shape::slant::HEIGHT);
            slant(dc, b, margin, line + 11.0 - sh / 2.0, sw, sh, MINT);
            text(language.stage(what.stage), &self.fonts.stage, rect(margin + sw + 10.0, line, w - 2.0 * margin - sw - 10.0, 22.0), TEXT, 1.0);
            if !what.detail.is_empty() {
                text(what.detail, &self.fonts.detail, rect(margin, line, w - 2.0 * margin, 22.0), MUTED, 1.0);
            }
            let (bx, by, bw, bh) = (margin, h - 54.0, w - 2.0 * margin, 3.0);
            b.SetColor(&color(TEXT, 0.10));
            dc.FillRectangle(&rect(bx, by, bw, bh), b);
            let (from, to) = if what.total > 0 && what.stage == Stage::Shaders {
                (0.0, (what.done as f32 / what.total as f32).clamp(0.0, 1.0))
            } else {
                let x = (what.t / 1.8).fract();
                let e = x * x * (3.0 - 2.0 * x);
                ((e * 1.3 - 0.3).max(0.0), (e * 1.3).min(1.0))
            };
            if to > from {
                let fill = rect(bx + bw * from, by, bw * (to - from), bh);
                b.SetColor(&color(TEAL, 0.10));
                dc.FillRectangle(&D2D_RECT_F { left: fill.left, top: fill.top - 3.0, right: fill.right, bottom: fill.bottom + 3.0 }, b);
                dc.FillRectangle(&fill, &self.gradient);
            }
            text("THE KELVAROQ CONTRIBUTORS", &self.fonts.footer, rect(margin, h - 36.0, w - 2.0 * margin, 22.0), FAINT, 1.0);
            dc.EndDraw(None, None)?;
        }
        Ok(())
    }

    pub fn present(&self, interval: u32) -> Result<()> {
        unsafe { self.swap.Present(interval, DXGI_PRESENT(0)).ok() }
    }

    pub fn set_opacity(&mut self, opacity: f32) -> Result<()> {
        let c = &mut self.composition;
        if (c.opacity - opacity).abs() > 1e-3 {
            c.opacity = opacity;
            unsafe {
                c.visual.SetOpacity2(opacity)?;
                c.device.Commit()?;
            }
        }
        Ok(())
    }
}

pub fn describe(r: &Renderer) -> String {
    format!("{} ({}x MSAA)", r.adapter, r.samples)
}
