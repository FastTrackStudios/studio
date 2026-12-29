//! What a plug-in can ask of the host, and on which thread. Every request
//! that can come from any thread only raises a flag in [`Notices`]; the
//! host's main thread acts on the flags between its jobs
//! ([`crate::main_thread`]). Nothing here calls back into the plug-in
//! (CLAP forbids re-entering it from inside one of its calls).

use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::ThreadId,
    time::{Duration, Instant},
};

use clack_extensions::{
    gui::{GuiSize, HostGui, HostGuiImpl},
    latency::{HostLatency, HostLatencyImpl},
    log::{HostLog, HostLogImpl, LogSeverity},
    params::{HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamRescanFlags},
    state::{HostState, HostStateImpl},
    tail::{HostTail, HostTailImpl},
    thread_check::{HostThreadCheck, HostThreadCheckImpl},
    timer::{HostTimer, HostTimerImpl, TimerId},
};
use clack_host::prelude::*;

thread_local! {
    /// Whether this thread is running a hosted plug-in's block: what CLAP's
    /// `thread-check` calls the audio thread. Set by the processor.
    static AUDIO: Cell<bool> = const { Cell::new(false) };
}

/// Mark this thread as an audio thread (a processor's first block does).
pub(crate) fn mark_audio_thread() {
    AUDIO.with(|audio| audio.set(true));
}

/// What a plug-in asked for since the main thread last looked.
#[derive(Default)]
pub(crate) struct Notices {
    /// `request_callback`: run its `on_main_thread` on the main thread.
    pub callback: AtomicBool,
    /// `request_restart`: deactivate and activate it again.
    pub restart: AtomicBool,
    /// `params.request_flush` while it isn't processing.
    pub flush: AtomicBool,
    /// A gesture was taken by process, even if another is waiting now.
    pub flushed: AtomicU32,
    /// `latency.changed`: ask its latency again.
    pub latency: AtomicBool,
    /// `tail.changed`, from the audio thread.
    pub tail: AtomicBool,
    /// `params.rescan`: the parameters' descriptions changed.
    pub rescan: AtomicBool,
    /// `state.mark_dirty`, or its window closed: its state is worth
    /// keeping again (`ParameterChange::State`).
    pub dirty: AtomicBool,
    /// The editor closed itself (`gui.closed`).
    pub editor_closed: AtomicBool,
    /// The editor asked for a new size, as `width << 16 | height`.
    pub editor_size: AtomicU32,
}

impl Notices {
    pub fn take(flag: &AtomicBool) -> bool {
        flag.swap(false, Ordering::AcqRel)
    }
}

/// What every thread of one instance shares on the host's side.
pub(crate) struct Shared {
    pub notices: Arc<Notices>,
    pub main: ThreadId,
    /// FastTrackStudio's extensions, for this instance (`crate::fts`).
    pub fts: Arc<crate::fts::Fts>,
}

impl<'a> SharedHandler<'a> for Shared {
    fn request_restart(&self) {
        self.notices.restart.store(true, Ordering::Release);
    }

    /// The engine runs every instance's processor every block already.
    fn request_process(&self) {}

    fn request_callback(&self) {
        self.notices.callback.store(true, Ordering::Release);
    }
}

impl HostThreadCheckImpl for Shared {
    fn is_main_thread(&self) -> bool {
        std::thread::current().id() == self.main
    }

    fn is_audio_thread(&self) -> bool {
        AUDIO.with(Cell::get)
    }
}

/// A plug-in's log lines go nowhere: the engine's telemetry is its own, and
/// a line from the audio thread must not allocate or lock.
impl HostLogImpl for Shared {
    fn log(&self, _severity: LogSeverity, _message: &str) {}
}

impl HostParamsImplShared for Shared {
    fn request_flush(&self) {
        self.notices.flush.store(true, Ordering::Release);
    }
}

impl HostGuiImpl for Shared {
    fn resize_hints_changed(&self) {}

    fn request_resize(&self, size: GuiSize) -> Result<(), HostError> {
        let packed = (size.width.min(0xffff) << 16) | size.height.min(0xffff);
        self.notices.editor_size.store(packed, Ordering::Release);
        Ok(())
    }

    fn request_show(&self) -> Result<(), HostError> {
        Ok(())
    }

    fn request_hide(&self) -> Result<(), HostError> {
        Ok(())
    }

    fn closed(&self, _was_destroyed: bool) {
        self.notices.editor_closed.store(true, Ordering::Release);
    }
}

/// One timer a plug-in registered (`timer-support`), fired by the main
/// thread when due.
pub(crate) struct Timer {
    pub id: TimerId,
    pub period: Duration,
    pub due: Instant,
}

/// The host's main-thread side of one instance.
pub(crate) struct Main {
    pub notices: Arc<Notices>,
    pub timers: Vec<Timer>,
    next_timer: u32,
}

impl Main {
    pub fn new(notices: Arc<Notices>) -> Main {
        Main {
            notices,
            timers: Vec::new(),
            next_timer: 1,
        }
    }

    /// The timers due at `now`, each moved to its next time.
    pub fn due(&mut self, now: Instant) -> Vec<TimerId> {
        self.timers
            .iter_mut()
            .filter(|timer| timer.due <= now)
            .map(|timer| {
                timer.due = now + timer.period;
                timer.id
            })
            .collect()
    }
}

impl<'a> MainThreadHandler<'a> for Main {}

impl HostParamsImplMainThread for Main {
    fn rescan(&mut self, _flags: ParamRescanFlags) {
        self.notices.rescan.store(true, Ordering::Release);
    }

    fn clear(&mut self, _id: ClapId, _flags: ParamClearFlags) {}
}

impl HostLatencyImpl for Main {
    fn changed(&mut self) {
        self.notices.latency.store(true, Ordering::Release);
    }
}

impl HostStateImpl for Main {
    fn mark_dirty(&mut self) {
        self.notices.dirty.store(true, Ordering::Release);
    }
}

impl HostTimerImpl for Main {
    fn register_timer(&mut self, period_ms: u32) -> Result<TimerId, HostError> {
        let id = TimerId(self.next_timer);
        self.next_timer += 1;
        // CLAP lets a host fire less often than asked; under 10 ms is noise.
        let period = Duration::from_millis(u64::from(period_ms.max(10)));
        self.timers.push(Timer {
            id,
            period,
            due: Instant::now() + period,
        });
        Ok(id)
    }

    fn unregister_timer(&mut self, id: TimerId) -> Result<(), HostError> {
        let before = self.timers.len();
        self.timers.retain(|timer| timer.id != id);
        if self.timers.len() == before {
            return Err(HostError::Message("no such timer"));
        }
        Ok(())
    }
}

/// The host's audio-thread side of one instance.
pub(crate) struct Audio {
    pub notices: Arc<Notices>,
}

impl<'a> AudioProcessorHandler<'a> for Audio {}

impl HostTailImpl for Audio {
    fn changed(&mut self) {
        self.notices.tail.store(true, Ordering::Release);
    }
}

/// The host, as clack names its parts.
pub(crate) struct Host;

impl HostHandlers for Host {
    type Shared<'a> = Shared;
    type MainThread<'a> = Main;
    type AudioProcessor<'a> = Audio;

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Shared) {
        builder
            .register::<HostLog>()
            .register::<crate::fts::TimelineNotes2Extension>()
            .register::<crate::fts::TimelineNotesExtension>()
            .register::<crate::fts::HostTimelineExtension>()
            .register::<crate::fts::HostActionsExtension>()
            .register::<HostThreadCheck>()
            .register::<HostParams>()
            .register::<HostLatency>()
            .register::<HostTail>()
            .register::<HostState>()
            .register::<HostTimer>()
            .register::<HostGui>();
    }
}
