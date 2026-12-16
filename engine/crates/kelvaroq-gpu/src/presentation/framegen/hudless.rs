// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_STATE_COPY_DEST,
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATES, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::device::object::This;
use crate::host::{HostList, transition};
use crate::submission::barriers::{ACCESS_COPY_SOURCE, LAYOUT_RENDER_TARGET, LAYOUT_UNORDERED_ACCESS};

mod window;

pub(crate) const COMPOSITE: [&str; 2] = ["0602c2384acbb3b2", "a78d088fa55aa495"];

pub(crate) const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

const MOST_PICTURES: usize = 3;

const MOST_WAITING: usize = 8;

const LOOKED_FOR: u32 = 120;

const REPORT_EVERY: u64 = 1800;

pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_FG_HUDLESS").is_ok_and(|v| v.trim() == "0"))
}

#[inline]
pub(crate) fn looking() -> bool {
    (crate::presentation::framegen::dlssfg::generated_each() != 0
        || crate::presentation::framegen::streamline::on()
        || crate::presentation::framegen::xefg::on()
        || crate::presentation::framewarp::input::wanted())
        && wanted()
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

static SHOWN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static SHOWN_NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn presents(resource: This) {
    let at = resource as usize;
    if at == 0 || SHOWN.iter().any(|s| s.load(Relaxed) == at) {
        return;
    }
    SHOWN[SHOWN_NEXT.fetch_add(1, Relaxed) % SHOWN.len()].store(at, Relaxed);
}

fn presented(target: usize) -> bool {
    target != 0 && SHOWN.iter().any(|s| s.load(Relaxed) == target)
}

fn is_composite(programs: &[&str]) -> bool {
    COMPOSITE.iter().all(|hash| programs.contains(hash))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bracket {
    AsIs,
    Around,
    Refused,
}

fn bracket_for(layout: u32) -> Bracket {
    match layout {
        LAYOUT_RENDER_TARGET | LAYOUT_UNORDERED_ACCESS => Bracket::Around,
        l if crate::submission::barriers::layout_permits(l, ACCESS_COPY_SOURCE) => Bracket::AsIs,
        _ => Bracket::Refused,
    }
}

struct Ledger<T> {
    waiting: Vec<(usize, u64, usize, T)>,
    submitted: Vec<(usize, T)>,
}

impl<T> Ledger<T> {
    const fn new() -> Self {
        Ledger { waiting: Vec::new(), submitted: Vec::new() }
    }

    fn copied_in(&self, list: usize, recording: u64) -> bool {
        self.waiting.iter().any(|(l, r, _, _)| (*l, *r) == (list, recording))
    }

    fn recorded(&mut self, list: usize, recording: u64, target: usize, item: T) {
        self.waiting.retain(|(l, _, _, _)| *l != list);
        if self.waiting.len() >= MOST_WAITING {
            self.waiting.remove(0);
        }
        self.waiting.push((list, recording, target, item));
    }

    fn submit(&mut self, lists: &[usize]) {
        for list in lists {
            while let Some(i) = self.waiting.iter().position(|(l, _, _, _)| l == list) {
                let (_, _, target, item) = self.waiting.remove(i);
                if self.submitted.iter().any(|(t, _)| *t == target) {
                    continue;
                }
                if self.submitted.len() >= MOST_WAITING {
                    self.submitted.remove(0);
                }
                self.submitted.push((target, item));
            }
        }
    }

    fn present(&mut self, target: usize) -> Option<T> {
        let i = self.submitted.iter().position(|(t, _)| *t == target)?;
        Some(self.submitted.remove(i).1)
    }

    fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn clear(&mut self) {
        self.waiting.clear();
        self.submitted.clear();
    }
}

static LEDGER: Mutex<Ledger<Arc<Picture>>> = Mutex::new(Ledger::new());
static WAITING: AtomicBool = AtomicBool::new(false);

pub(crate) struct Picture {
    pub(crate) texture: ID3D12Resource,
    made_for: ([u32; 2], i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Free(usize),
    Make,
    Held,
}

fn pick(held: &[bool], most: usize) -> Pick {
    match held.iter().position(|h| !h) {
        Some(i) => Pick::Free(i),
        None if held.len() < most => Pick::Make,
        None => Pick::Held,
    }
}

struct Pool {
    made_for: ([u32; 2], i32),
    pictures: Vec<Arc<Picture>>,
}

static POOL: Mutex<Option<Pool>> = Mutex::new(None);

fn free_picture(size: [u32; 2], format: DXGI_FORMAT) -> Option<Arc<Picture>> {
    let made_for = (size, format.0);
    let mut pool = held(&POOL);
    if pool.as_ref().is_none_or(|p| p.made_for != made_for) {
        *pool = Some(Pool { made_for, pictures: Vec::new() });
    }
    pool.as_mut()?.acquire(window::retained(), window::room, |desc| super::dlssfg::texture(desc, REST))
}

const GIVEN: usize = 0;
const MISSING: usize = 1;
const COPIES: usize = 2;
const COMPOSITES: usize = 3;
const AGAIN: usize = 4;
const HELD: usize = 5;
const OTHERS: usize = 6;
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
static FRAMES: AtomicU64 = AtomicU64::new(0);

pub(super) fn held_count() -> u64 {
    COUNTS[HELD].load(Relaxed)
}

static OTHERS_SEEN: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());

pub(crate) fn before_draw(list: &HostList, title: This, target: usize, pipeline: This) {
    if !presented(target) {
        return;
    }
    let programs: Vec<&str> = crate::pipeline::program_hashes(pipeline).collect();
    let (key, recording) = (title as usize, list.id());
    if !is_composite(&programs) {
        let copied = held(&LEDGER).copied_in(key, recording);
        other(pipeline as usize, &programs, copied);
        return;
    }
    COUNTS[COMPOSITES].fetch_add(1, Relaxed);
    if held(&LEDGER).copied_in(key, recording) {
        COUNTS[AGAIN].fetch_add(1, Relaxed);
        return;
    }
    let Some((shown, picture)) = copy(list, target as This) else { return };
    COUNTS[COPIES].fetch_add(1, Relaxed);
    held(&LEDGER).recorded(key, recording, shown, picture);
    WAITING.store(true, Relaxed);
    static FIRST: AtomicBool = AtomicBool::new(false);
    if !FIRST.swap(true, Relaxed) {
        tracing::info!(
            programs = %programs.join(" + "),
            "frame generation, the picture without the interface: first copied, in front of the title's interface \
             composite into the texture it presents"
        );
    }
}

fn other(pipeline: usize, programs: &[&str], after_the_copy: bool) {
    COUNTS[OTHERS].fetch_add(1, Relaxed);
    let mut seen = held(&OTHERS_SEEN);
    if seen.len() >= 16 || seen.iter().any(|(p, _)| *p == pipeline) {
        return;
    }
    let named = programs.join(" + ");
    tracing::info!(
        programs = %named,
        after_the_copy,
        "frame generation, the picture without the interface: another pipeline draws into the texture the title \
         presents (drawn before the composite, it is in the picture without the interface; said once each)"
    );
    seen.push((pipeline, named));
}

fn copy(list: &HostList, target: This) -> Option<(usize, Arc<Picture>)> {
    let _native = list.list.native_section();
    let (host, _) = crate::textures::resource::host_side(target)?;
    if host.rest().is_some() {
        return None;
    }
    let texture = &host.texture;
    let desc = unsafe { texture.GetDesc() };
    let plain = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.DepthOrArraySize == 1
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1;
    let Some(format) = crate::host::display_format(desc.Format).filter(|_| plain) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                format = desc.Format.0,
                levels = desc.MipLevels,
                slices = desc.DepthOrArraySize,
                samples = desc.SampleDesc.Count,
                "frame generation, the picture without the interface: the texture the title presents is not one \
                 picture of a format it is shown in; not copied (said once)"
            );
        }
        return None;
    };
    let layout = list.layout_here(&host, 0);
    let bracket = bracket_for(layout);
    if bracket == Bracket::Refused {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                layout,
                "frame generation, the picture without the interface: the texture the title presents stands in a \
                 layout a copy cannot be taken from at the composite; not copied (said once)"
            );
        }
        return None;
    }
    let picture = free_picture([desc.Width as u32, desc.Height], format)?;
    let [to, back] = crate::submission::barriers::around(texture, crate::submission::barriers::WHOLE, layout, ACCESS_COPY_SOURCE);
    unsafe {
        if bracket == Bracket::Around {
            crate::submission::barriers::record_textures(&list.list, std::slice::from_ref(&to));
        }
        list.list.ResourceBarrier(&[transition(&picture.texture, REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
        list.list.CopyResource(&picture.texture, texture);
        list.list.ResourceBarrier(&[transition(&picture.texture, D3D12_RESOURCE_STATE_COPY_DEST, REST)]);
        if bracket == Bracket::Around {
            crate::submission::barriers::record_textures(&list.list, std::slice::from_ref(&back));
        }
    }
    list.keep(&picture.texture);
    list.hold(Box::new(host.clone()));
    Some((texture.as_raw() as usize, picture))
}

pub(crate) fn submitted(lists: &[This]) {
    if !WAITING.load(Relaxed) {
        return;
    }
    let keys: Vec<usize> = lists.iter().map(|&l| l as usize).collect();
    let mut ledger = held(&LEDGER);
    ledger.submit(&keys);
    WAITING.store(ledger.waits(), Relaxed);
}

static SAID_OFF: AtomicBool = AtomicBool::new(false);
static SAID_PLANES: AtomicBool = AtomicBool::new(false);
static SAID_GIVEN: AtomicBool = AtomicBool::new(false);
static SAID_NOT_FOUND: AtomicBool = AtomicBool::new(false);
static SAID_OTHER_SIZE: AtomicBool = AtomicBool::new(false);
static WITHOUT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn take(shown: &ID3D12Resource, one_plane: bool, size: [u32; 2], format: DXGI_FORMAT, generator: &str) -> Option<Arc<Picture>> {
    if !wanted() {
        if !SAID_OFF.swap(true, Relaxed) {
            tracing::info!(
                "frame generation, the picture without the interface: not given (KELVAROQ_FG_HUDLESS=0): an \
                 interface the title draws into its picture is moved with the scene in the generated frames"
            );
        }
        return None;
    }
    let found = held(&LEDGER).present(shown.as_raw() as usize);
    let frames = FRAMES.fetch_add(1, Relaxed) + 1;
    if frames.is_multiple_of(REPORT_EVERY) {
        report();
    }
    if !one_plane {
        if !SAID_PLANES.swap(true, Relaxed) {
            tracing::info!(
                "frame generation, the picture without the interface: not needed, the title presents its interface as a \
                 plane of its own, laid over every picture shown and never generated"
            );
        }
        return None;
    }
    let Some(found) = found else {
        COUNTS[MISSING].fetch_add(1, Relaxed);
        if !SAID_GIVEN.load(Relaxed) && WITHOUT.fetch_add(1, Relaxed) + 1 == LOOKED_FOR && !SAID_NOT_FOUND.swap(true, Relaxed) {
            let drew: Vec<String> = held(&OTHERS_SEEN).iter().map(|(_, named)| named.clone()).collect();
            tracing::warn!(
                frames = LOOKED_FOR,
                composite = %COMPOSITE.join(" + "),
                drew_into_the_picture = ?drew,
                "frame generation, the picture without the interface: not given, the title's interface composite was \
                 not found drawing into the texture it presents in the first frames with frame generation; the \
                 interface is moved with the scene"
            );
        }
        return None;
    };
    let picture = (size, format.0);
    if found.made_for != picture {
        if !SAID_OTHER_SIZE.swap(true, Relaxed) {
            tracing::warn!(
                copied = format_args!("{}x{} format {}", found.made_for.0[0], found.made_for.0[1], found.made_for.1),
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                "frame generation, the picture without the interface: copied at another size or format than the \
                 picture's; not given (said once)"
            );
        }
        COUNTS[MISSING].fetch_add(1, Relaxed);
        return None;
    }
    COUNTS[GIVEN].fetch_add(1, Relaxed);
    if !SAID_GIVEN.swap(true, Relaxed) {
        tracing::info!(
            generator,
            picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
            "frame generation, the picture without the interface: given (KELVAROQ_FG_HUDLESS=0 leaves it out), copied on the card \
             in front of the title's interface composite; the interface is left out of what is generated"
        );
    }
    Some(found)
}

fn report() {
    let since = |n: usize| COUNTS[n].swap(0, Relaxed);
    tracing::info!(
        given = since(GIVEN),
        without = since(MISSING),
        copies = since(COPIES),
        composites = since(COMPOSITES),
        again_in_a_list = since(AGAIN),
        every_picture_held = since(HELD),
        other_draws_into_the_picture = since(OTHERS),
        "frame generation, the picture without the interface: the last {REPORT_EVERY} frames with frame generation"
    );
}

pub(crate) fn forget() {
    held(&LEDGER).clear();
    WAITING.store(false, Relaxed);
    *held(&POOL) = None;
    for s in &SHOWN {
        s.store(0, Relaxed);
    }
}
