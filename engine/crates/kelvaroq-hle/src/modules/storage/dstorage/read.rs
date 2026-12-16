use super::*;
use std::ptr::NonNull;

struct FileRef(NonNull<Instance<File>>);

impl Drop for FileRef {
    fn drop(&mut self) {
        release(self.0.as_ptr());
    }
}

fn hold_files() -> bool {
    static HOLD: OnceLock<bool> = OnceLock::new();
    *HOLD.get_or_init(|| on_unless_zero(std::env::var_os("KELVAROQ_DS_FILE_HOLD").as_deref()))
}

pub(super) struct QueuedRead {
    pub(super) request: Request,
    into: Option<Destination>,
    _file: Option<FileRef>,
}

impl QueuedRead {
    pub(super) fn new(request: Request) -> Self {
        let into = request
            .written_range()
            .map(|(at, len)| kelvaroq_gpu::textures::mips::destination(at, len));
        let file = if request.options & !(OPT_ZLIB | OPT_BCPACK) == 0 && hold_files() {
            NonNull::new(request.source.cast_mut().cast::<Instance<File>>()).map(|file| {
                add_object_ref(file.as_ptr());
                FileRef(file)
            })
        } else {
            None
        };
        Self {
            request,
            into,
            _file: file,
        }
    }

    pub(super) fn submitted(&mut self, at: std::time::Instant, lower_running: bool) {
        if let Some(Destination::Buffer(hold)) = &mut self.into {
            hold.submitted(at, lower_running);
        }
    }

    pub(super) fn run(mut self, queued: SubmitTime) -> Result<(), HRESULT> {
        if let Some(Destination::Buffer(hold)) = &mut self.into {
            hold.started();
        }
        if self.request.options & OPT_MEMORY_SOURCE == 0
            && let Some(delay) = io_delay()
        {
            std::thread::sleep(delay);
        }
        stats::started(queued);
        let running = std::time::Instant::now();
        let result = execute(&self.request, self.into.as_ref());
        let us = running.elapsed().as_micros() as u64;
        RUN[0].fetch_add(1, Ordering::Relaxed);
        RUN[1].fetch_add(u64::from(self.request.destination_size), Ordering::Relaxed);
        RUN[2].fetch_add(us, Ordering::Relaxed);
        RUN[3].fetch_max(us, Ordering::Relaxed);
        run_line();
        if let Some(into) = self.into {
            kelvaroq_gpu::textures::mips::landed(into, result.is_ok());
        }
        stats::finished(&self.request, *result.as_ref().unwrap_or(&Served::Failed));
        result.map(drop)
    }
}
