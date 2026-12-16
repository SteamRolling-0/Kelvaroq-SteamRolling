// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct2D::Common::ID2D1SimplifiedGeometrySink;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, w};

pub type Point = [f32; 2];

#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    Cubic(Point, Point, Point),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub from: Point,
    pub segments: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub advance: f32,
    pub contours: Vec<Contour>,
}

pub struct Face {
    face: IDWriteFontFace,
    name: &'static str,
    units: f32,
    cap_height: f32,
    read: Mutex<HashMap<char, Option<Outline>>>,
}

impl Face {
    pub fn system() -> Option<&'static Face> {
        static FACE: OnceLock<Option<Face>> = OnceLock::new();
        FACE.get_or_init(|| {
            let face = Face::find();
            match &face {
                Some(face) => tracing::info!(face = face.name, "prompts: keys lettered in {}", face.name),
                None => tracing::warn!("prompts: no system font for the keys' letters (Segoe UI, Arial)"),
            }
            face
        })
        .as_ref()
    }

    fn find() -> Option<Face> {
        let choices = [
            (w!("Segoe UI"), 600, "Segoe UI Semibold"),
            (w!("Segoe UI"), 700, "Segoe UI Bold"),
            (w!("Arial"), 700, "Arial Bold"),
        ];
        let collection = unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false).ok()?;
            collection?
        };
        choices.into_iter().find_map(|(family, weight, name)| Face::open(&collection, family, weight, name))
    }

    fn open(collection: &IDWriteFontCollection, family: PCWSTR, weight: i32, name: &'static str) -> Option<Face> {
        unsafe {
            let mut index = 0;
            let mut exists = windows::core::BOOL(0);
            collection.FindFamilyName(family, &mut index, &mut exists).ok()?;
            if !exists.as_bool() {
                return None;
            }
            let font = collection.GetFontFamily(index).ok()?.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            ).ok()?;
            if font.GetSimulations() != DWRITE_FONT_SIMULATIONS_NONE || font.GetWeight() != DWRITE_FONT_WEIGHT(weight) {
                return None;
            }
            let face = font.CreateFontFace().ok()?;
            let mut metrics = DWRITE_FONT_METRICS::default();
            face.GetMetrics(&mut metrics);
            if metrics.designUnitsPerEm == 0 || metrics.capHeight == 0 {
                return None;
            }
            let units = f32::from(metrics.designUnitsPerEm);
            Some(Face { face, name, units, cap_height: f32::from(metrics.capHeight) / units, read: Mutex::default() })
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn cap_height(&self) -> f32 {
        self.cap_height
    }

    pub fn outline(&self, character: char) -> Option<Outline> {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.entry(character).or_insert_with(|| self.read_outline(character)).clone()
    }

    fn read_outline(&self, character: char) -> Option<Outline> {
        let code = u32::from(character);
        let mut index = 0u16;
        let mut metrics = DWRITE_GLYPH_METRICS::default();
        unsafe {
            self.face.GetGlyphIndices(&code, 1, &mut index).ok()?;
            if index == 0 {
                return None;
            }
            self.face.GetDesignGlyphMetrics(&index, 1, &mut metrics, false).ok()?;
        }
        let sink = Sink::new();
        let raw = std::ptr::from_ref(&sink).cast_mut().cast::<c_void>();
        let borrowed = unsafe { ID2D1SimplifiedGeometrySink::from_raw_borrowed(&raw) };
        unsafe { self.face.GetGlyphRunOutline(self.units, &index, None, None, 1, false, false, borrowed) }.ok()?;
        let em = |[x, y]: Point| [x / self.units, y / self.units];
        let contours = sink
            .contours
            .into_inner()
            .into_iter()
            .map(|contour| Contour {
                from: em(contour.from),
                segments: contour
                    .segments
                    .into_iter()
                    .map(|segment| match segment {
                        Segment::Line(to) => Segment::Line(em(to)),
                        Segment::Cubic(a, b, to) => Segment::Cubic(em(a), em(b), em(to)),
                    })
                    .collect(),
            })
            .collect();
        Some(Outline { advance: metrics.advanceWidth as f32 / self.units, contours })
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pair {
    x: f32,
    y: f32,
}

#[repr(C)]
struct SinkMethods {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    set_fill_mode: unsafe extern "system" fn(*mut c_void, i32),
    set_segment_flags: unsafe extern "system" fn(*mut c_void, i32),
    begin_figure: unsafe extern "system" fn(*mut c_void, Pair, i32),
    add_lines: unsafe extern "system" fn(*mut c_void, *const Pair, u32),
    add_beziers: unsafe extern "system" fn(*mut c_void, *const [Pair; 3], u32),
    end_figure: unsafe extern "system" fn(*mut c_void, i32),
    close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

static SINK_METHODS: SinkMethods = SinkMethods {
    query_interface,
    add_ref,
    release,
    set_fill_mode,
    set_segment_flags,
    begin_figure,
    add_lines,
    add_beziers,
    end_figure,
    close,
};

#[repr(C)]
struct Sink {
    methods: &'static SinkMethods,
    references: AtomicU32,
    contours: RefCell<Vec<Contour>>,
}

impl Sink {
    fn new() -> Self {
        Sink { methods: &SINK_METHODS, references: AtomicU32::new(1), contours: RefCell::new(Vec::new()) }
    }
}

const S_OK: HRESULT = HRESULT(0);
const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);

unsafe fn sink<'a>(this: *mut c_void) -> &'a Sink {
    unsafe { &*this.cast::<Sink>() }
}

unsafe extern "system" fn query_interface(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IUnknown::IID || iid == ID2D1SimplifiedGeometrySink::IID {
        unsafe {
            sink(this).references.fetch_add(1, Ordering::Relaxed);
            out.write(this);
        }
        S_OK
    } else {
        unsafe { out.write(std::ptr::null_mut()) };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    unsafe { sink(this) }.references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    unsafe { sink(this) }.references.fetch_sub(1, Ordering::Relaxed).saturating_sub(1)
}

unsafe extern "system" fn set_fill_mode(_: *mut c_void, _: i32) {}

unsafe extern "system" fn set_segment_flags(_: *mut c_void, _: i32) {}

unsafe extern "system" fn begin_figure(this: *mut c_void, at: Pair, _: i32) {
    let sink = unsafe { sink(this) };
    sink.contours.borrow_mut().push(Contour { from: [at.x, at.y], segments: Vec::new() });
}

unsafe extern "system" fn add_lines(this: *mut c_void, points: *const Pair, count: u32) {
    if points.is_null() || count == 0 {
        return;
    }
    let (sink, points) = unsafe { (sink(this), std::slice::from_raw_parts(points, count as usize)) };
    if let Some(contour) = sink.contours.borrow_mut().last_mut() {
        contour.segments.extend(points.iter().map(|p| Segment::Line([p.x, p.y])));
    }
}

unsafe extern "system" fn add_beziers(this: *mut c_void, curves: *const [Pair; 3], count: u32) {
    if curves.is_null() || count == 0 {
        return;
    }
    let (sink, curves) = unsafe { (sink(this), std::slice::from_raw_parts(curves, count as usize)) };
    if let Some(contour) = sink.contours.borrow_mut().last_mut() {
        contour.segments.extend(curves.iter().map(|[a, b, to]| Segment::Cubic([a.x, a.y], [b.x, b.y], [to.x, to.y])));
    }
}

unsafe extern "system" fn end_figure(_: *mut c_void, _: i32) {}

unsafe extern "system" fn close(_: *mut c_void) -> HRESULT {
    S_OK
}
