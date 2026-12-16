// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

use super::super::{pad_effects, playstation};
use super::wave::{CHANNELS, RATE, Wave};
use super::{Why, endpoint};

const SDL_INIT_AUDIO: u32 = 0x10;
const F32: u32 = 0x8120;
const AUDIO_EVENTS: [u32; 3] = [0x1100, 0x1101, 0x1102];

const LOOK: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(2);

const CHUNK: usize = 256;

#[repr(C)]
struct Spec {
    format: u32,
    channels: c_int,
    freq: c_int,
}

type Stream = *mut c_void;
type Callback = unsafe extern "C" fn(*mut c_void, Stream, c_int, c_int);
type Put = unsafe extern "C" fn(Stream, *const c_void, c_int) -> bool;

struct Api {
    init: unsafe extern "C" fn(u32) -> bool,
    quit: unsafe extern "C" fn(u32),
    error: unsafe extern "C" fn() -> *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    devices: unsafe extern "C" fn(*mut c_int) -> *mut u32,
    name: unsafe extern "C" fn(u32) -> *const c_char,
    format: unsafe extern "C" fn(u32, *mut Spec, *mut c_int) -> bool,
    open: unsafe extern "C" fn(u32, *const Spec, Option<Callback>, *mut c_void) -> Stream,
    resume: unsafe extern "C" fn(Stream) -> bool,
    destroy: unsafe extern "C" fn(Stream),
    put: Put,
    event_enabled: unsafe extern "C" fn(u32, bool),
}

impl Api {
    fn bind(dll: &Path) -> Result<Api, String> {
        let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
        let module = unsafe { GetModuleHandleW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!("{} is not loaded", dll.display()));
        }
        let find = |name: &CStr| -> Result<usize, String> {
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .map(|f| f as usize)
                .ok_or_else(|| format!("{} has no {}", dll.display(), name.to_string_lossy()))
        };
        Ok(Api {
            init: typed(find(c"SDL_InitSubSystem")?),
            quit: typed(find(c"SDL_QuitSubSystem")?),
            error: typed(find(c"SDL_GetError")?),
            free: typed(find(c"SDL_free")?),
            devices: typed(find(c"SDL_GetAudioPlaybackDevices")?),
            name: typed(find(c"SDL_GetAudioDeviceName")?),
            format: typed(find(c"SDL_GetAudioDeviceFormat")?),
            open: typed(find(c"SDL_OpenAudioDeviceStream")?),
            resume: typed(find(c"SDL_ResumeAudioStreamDevice")?),
            destroy: typed(find(c"SDL_DestroyAudioStream")?),
            put: typed(find(c"SDL_PutAudioStreamData")?),
            event_enabled: typed(find(c"SDL_SetEventEnabled")?),
        })
    }

    fn error(&self) -> String {
        unsafe { text((self.error)()) }
    }

    fn playback(&self) -> Vec<(u32, String, i32)> {
        let mut count = 0;
        let list = unsafe { (self.devices)(&mut count) };
        if list.is_null() {
            return Vec::new();
        }
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        unsafe { (self.free)(list.cast()) };
        ids.into_iter()
            .map(|id| {
                let mut spec = Spec {
                    format: 0,
                    channels: 0,
                    freq: 0,
                };
                let mut frames = 0;
                let channels = if unsafe { (self.format)(id, &mut spec, &mut frames) } {
                    spec.channels
                } else {
                    0
                };
                (id, unsafe { text((self.name)(id)) }, channels)
            })
            .collect()
    }
}

fn typed<F: Copy>(address: usize) -> F {
    unsafe { std::mem::transmute_copy(&address) }
}

unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

struct Feeder {
    put: Put,
    wave: Mutex<Wave>,
}

unsafe extern "C" fn feed(user: *mut c_void, stream: Stream, wanted: c_int, _queued: c_int) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let feeder = unsafe { &*(user as *const Feeder) };
        super::fed();
        let frame = CHANNELS * size_of::<f32>();
        let mut frames = (wanted.max(0) as usize).div_ceil(frame);
        let levels = super::levels();
        let mut wave = feeder
            .wave
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut chunk = [0.0f32; CHUNK * CHANNELS];
        while frames > 0 {
            let now = frames.min(CHUNK);
            let samples = &mut chunk[..now * CHANNELS];
            wave.fill(levels, samples);
            if !unsafe {
                (feeder.put)(
                    stream,
                    samples.as_ptr().cast(),
                    size_of_val(samples) as c_int,
                )
            } {
                return;
            }
            frames -= now;
        }
    }));
}

struct Open {
    stream: Stream,
    device: u32,
    name: String,
    pad: u64,
    feeder: Box<Feeder>,
}

pub struct Player {
    dll: std::path::PathBuf,
    api: Option<Result<Api, String>>,
    started: bool,
    open: Option<Open>,
    looked: Option<Instant>,
    tried: Option<Instant>,
    said: Option<String>,
}

impl Player {
    pub fn new(dll: &Path) -> Player {
        Player {
            dll: dll.to_path_buf(),
            api: None,
            started: false,
            open: None,
            looked: None,
            tried: None,
            said: None,
        }
    }

    pub fn tick(&mut self) {
        if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        let choice = pad_effects::vibration();
        let wanted = super::audio_pad(super::switch(), choice, &playstation::usb_dualsenses());
        if let Some(open) = &self.open {
            let why = match wanted {
                Ok(pad) if pad != open.pad => Some("its DualSense went away".to_owned()),
                Ok(_) => self.lost(open),
                Err(why) => Some(why.text().to_owned()),
            };
            if let Some(why) = why {
                self.close(&why);
            }
        }
        if self.open.is_some() {
            return;
        }
        let pad = match wanted {
            Ok(pad) => pad,
            Err(why) => {
                endpoint::watch(None);
                if why == Why::NoPad {
                    self.said = None;
                } else {
                    self.say(why.text());
                }
                return;
            }
        };
        if self.tried.is_some_and(|at| at.elapsed() < RETRY) {
            return;
        }
        if let Err(why) = self.start(pad) {
            self.tried = Some(Instant::now());
            self.say(&why);
        }
    }

    fn lost(&self, open: &Open) -> Option<String> {
        let Some(Ok(api)) = &self.api else {
            return Some("SDL's audio is gone".into());
        };
        if !api.playback().iter().any(|(id, ..)| *id == open.device) {
            return Some("its audio device went away".into());
        }
        (endpoint::audible() == Some(false))
            .then(|| format!("Windows mutes {} (or its volume is at 0)", open.name))
    }

    fn start(&mut self, pad: u64) -> Result<(), String> {
        let api = match self.api.get_or_insert_with(|| Api::bind(&self.dll)) {
            Ok(api) => api,
            Err(why) => return Err(format!("no SDL audio: {why}")),
        };
        if !self.started {
            if !unsafe { (api.init)(SDL_INIT_AUDIO) } {
                let why = format!("SDL's audio did not start: {}", api.error());
                self.api = Some(Err(why.clone()));
                return Err(why);
            }
            for event in AUDIO_EVENTS {
                unsafe { (api.event_enabled)(event, false) };
            }
            self.started = true;
        }
        let devices = api.playback();
        let Some(device) = super::pick(&devices) else {
            return Err("no single 4-channel DualSense audio device (the pad's audio comes with its USB cable)".into());
        };
        let name = devices
            .iter()
            .find(|(id, ..)| *id == device)
            .map(|(_, name, _)| name.clone())
            .unwrap_or_default();
        endpoint::watch(Some(&name));
        match endpoint::audible() {
            None => return Ok(()),
            Some(false) => return Err(format!("Windows mutes {name} (or its volume is at 0)")),
            Some(true) => {}
        }
        let feeder = Box::new(Feeder {
            put: api.put,
            wave: Mutex::new(Wave::default()),
        });
        let spec = Spec {
            format: F32,
            channels: CHANNELS as c_int,
            freq: RATE as c_int,
        };
        super::aim(Some(pad));
        let stream = unsafe {
            (api.open)(
                device,
                &spec,
                Some(feed),
                (&*feeder as *const Feeder).cast_mut().cast(),
            )
        };
        if stream.is_null() {
            super::aim(None);
            return Err(format!("{name} did not open: {}", api.error()));
        }
        if !unsafe { (api.resume)(stream) } {
            let why = format!("{name} did not start: {}", api.error());
            unsafe { (api.destroy)(stream) };
            super::aim(None);
            return Err(why);
        }
        tracing::info!(
            device = %name,
            "DualSense vibration: the title's motors play on the pad's actuators (its audio's channels 3 and 4); the \
             pad's emulation takes them back if that audio stops (KELVAROQ_DUALSENSE_HAPTICS)"
        );
        self.said = None;
        self.open = Some(Open {
            stream,
            device,
            name,
            pad,
            feeder,
        });
        Ok(())
    }

    fn close(&mut self, why: &str) {
        let Some(open) = self.open.take() else {
            return;
        };
        super::aim(None);
        if let Some(Ok(api)) = &self.api {
            unsafe { (api.destroy)(open.stream) };
        }
        drop(open.feeder);
        tracing::info!(device = %open.name, "DualSense vibration: the pad's emulation plays the motors again: {why}");
        self.said = Some(why.to_owned());
    }

    fn say(&mut self, why: &str) {
        if self.said.as_deref() != Some(why) {
            tracing::info!("DualSense vibration: the pad's emulation plays the motors: {why}");
            self.said = Some(why.to_owned());
        }
    }

    pub fn stop(&mut self) {
        self.close("the input stops");
        if self.started
            && let Some(Ok(api)) = &self.api
        {
            unsafe { (api.quit)(SDL_INIT_AUDIO) };
            self.started = false;
        }
    }
}
