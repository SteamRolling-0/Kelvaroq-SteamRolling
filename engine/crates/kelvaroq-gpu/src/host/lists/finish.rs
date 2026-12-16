use super::HostList;
use std::fmt;
use std::panic::Location;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::core::Error;

const SWITCH: &str = "KELVAROQ_COMMAND_LIST_FINISH";

fn enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

type Site = &'static Location<'static>;

#[derive(Default, Clone, Copy)]
struct Tail {
    accesses: u32,
    recent: [Option<Site>; 4],
    closing: bool,
    epilogue: Option<Site>,
    texture: Option<([u32; 2], [u32; 6])>,
    rest: Option<(usize, usize)>,
}

pub(in crate::host) struct Trace(Mutex<Tail>);

impl Trace {
    pub(in crate::host) fn for_recording() -> Option<Arc<Self>> {
        static ON: OnceLock<bool> = OnceLock::new();
        ON.get_or_init(|| enabled(std::env::var(SWITCH).ok().as_deref()))
            .then(|| Arc::new(Self(Mutex::default())))
    }

    fn tail(&self) -> std::sync::MutexGuard<'_, Tail> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(in crate::host) fn native(&self, site: Site) {
        let mut tail = self.tail();
        if tail.closing {
            tail.epilogue = Some(site);
        } else {
            tail.accesses = tail.accesses.saturating_add(1);
            tail.recent.rotate_left(1);
            tail.recent[3] = Some(site);
        }
    }

    pub(in crate::host) fn texture(&self, layout: [u32; 2], sub: [u32; 6]) {
        self.tail().texture = Some((layout, sub));
    }

    pub(super) fn epilogue(&self) {
        self.tail().closing = true;
    }

    pub(super) fn restoring(&self, away: usize, barriers: usize) {
        self.tail().rest = Some((away, barriers));
    }

    pub(in crate::host) fn clear(&self) {
        *self.tail() = Tail::default();
    }
}

fn site_text(f: &mut fmt::Formatter<'_>, site: Site) -> fmt::Result {
    let file = site.file().rsplit(['/', '\\']).next().unwrap_or_default();
    write!(f, "{file:.40}:{}:{}", site.line(), site.column())
}

impl fmt::Display for Tail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "native={} sites=[", self.accesses)?;
        for (i, site) in self.recent.iter().flatten().enumerate() {
            if i != 0 {
                f.write_str(",")?;
            }
            site_text(f, site)?;
        }
        f.write_str("]")?;
        if let Some(site) = self.epilogue {
            f.write_str(" epilogue=")?;
            site_text(f, site)?;
        }
        if let Some(([from, to], sub)) = self.texture {
            write!(f, " last_layout={from}->{to} sub={sub:?}")?;
        }
        if let Some((away, barriers)) = self.rest {
            write!(f, " rest_barriers={barriers}/{away}")?;
        }
        Ok(())
    }
}

fn context(list: &HostList, trace: &Trace) -> String {
    let tail = *trace.tail();
    let id = list.id();
    let pass = list.markers.list.load(Ordering::Relaxed);
    let kind = list.list.native_type().0;
    let work = list.list.work_bits();
    let (started, finished) = crate::host::submissions();
    let textures = list.named.lock().unwrap_or_else(|e| e.into_inner()).len();
    let layouts = list.entries.lock().unwrap_or_else(|e| e.into_inner()).len();
    let (objects, mirrors, uploads, held) = {
        let d = list.deferred();
        (
            d.kept.len(),
            d.copies_held.len(),
            d.uploads.len(),
            d.held.len(),
        )
    };
    format!(
        " [inline list={id} pass={pass} type={kind} work={work:#x} \
         last_started={started} last_finished={finished} textures={textures} \
         layouts={layouts} objects={objects} mirrors={mirrors} uploads={uploads} \
         held={held} {tail}]"
    )
}

#[derive(Debug)]
pub(super) struct Refusal {
    error: Error,
    context: Option<String>,
}

impl Refusal {
    pub(super) fn new(list: &HostList, error: Error) -> Self {
        let context = list
            .list
            .finish
            .as_ref()
            .filter(|_| error.code() == E_INVALIDARG)
            .map(|trace| context(list, trace));
        Self { error, context }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let e = &self.error;
        write!(
            f,
            "a host command list did not close ({e}): a command recorded into it was invalid"
        )?;
        if let Some(context) = &self.context {
            f.write_str(context)?;
        }
        Ok(())
    }
}
