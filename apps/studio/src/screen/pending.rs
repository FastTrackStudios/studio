//! Save the latest visible large edit off the frame thread. A serial writer
//! orders replacements. The confirmation wait never delays the next choice.

use std::{
    cell::{Cell, OnceCell, RefCell},
    sync::{Arc, Condvar, Mutex, PoisonError, Weak, mpsc},
};

use crate::studio::Apart;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

// layout:allow(static) process exit runs after the last window has gone
static WRITES: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

// layout:allow(static) the signal thread cannot read the window's signals
#[cfg(feature = "window")]
static SHOWN: Mutex<Option<(sync::Version, Arc<project::ProjectState>)>> = Mutex::new(None);

#[cfg(feature = "window")]
pub(crate) fn shown() -> Option<(sync::Version, Arc<project::ProjectState>)> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

struct Writing(Instant);

impl Writing {
    fn start() -> Self {
        *WRITES.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self(Instant::now())
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut count = WRITES.0.lock().unwrap_or_else(PoisonError::into_inner);
        *count -= 1;
        if *count == 0 {
            WRITES.1.notify_all();
        }
    }
}

#[cfg(feature = "window")]
pub(crate) fn writing() -> bool {
    *WRITES.0.lock().unwrap_or_else(PoisonError::into_inner) != 0
}

/// Only used on the existing bounded exit thread. A choice dropped because
/// it was superseded releases its guard just as a finished write does.
#[cfg(feature = "window")]
pub(crate) fn drain() {
    let count = WRITES.0.lock().unwrap_or_else(PoisonError::into_inner);
    drop(WRITES.1.wait_while(count, |n| *n != 0).unwrap_or_else(PoisonError::into_inner));
}

enum Job {
    Shown(
        u64,
        Apart,
        sync::Version,
        Arc<project::ProjectState>,
        Option<sync::Version>,
        Writing,
    ),
    Written(u64),
}

#[derive(Default)]
pub(super) struct Choices {
    writer: OnceCell<Writer>,
    base: RefCell<Option<sync::Version>>,
    number: Cell<u64>,
    waiting: Arc<AtomicU64>,
    // A written side is already in the song. Its causal version fits in a
    // small record even for a kit with tens of thousands of slices.
    sides: RefCell<Vec<(Weak<project::ProjectState>, sync::Version)>>,
}

impl Choices {
    pub(super) fn shown(&self, apart: Apart, version: sync::Version, state: Arc<project::ProjectState>, pair: &project::StepView) {
        let mut sides = self.sides.borrow_mut();
        let state_id = Arc::downgrade(&state);
        let other = if Arc::ptr_eq(&state, &pair.before) {
            &pair.after
        } else if Arc::ptr_eq(&state, &pair.after) {
            &pair.before
        } else {
            return;
        };
        if self.base.borrow().is_none() {
            sides.retain(|(side, _)| side.ptr_eq(&state_id));
            sides.push((Arc::downgrade(other), version.clone()));
        }
        let target = sides.iter().find(|(side, _)| side.ptr_eq(&state_id)).map(|(_, at)| at.clone());
        let number = self.number.get() + 1;
        self.number.set(number);
        self.waiting.store(number, Ordering::Release);
        let base = self.base.borrow_mut().get_or_insert(version).clone();
        let writer = self.writer.get_or_init(start);
        #[cfg(feature = "window")]
        {
            *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = Some((base.clone(), state.clone()));
        }
        writer.send(Job::Shown(number, apart, base, state, target, Writing::start()));
    }

    pub(super) fn settled(&self, studio: &crate::studio::Studio, version: &sync::Version) {
        if self.base.take().is_none() {
            return;
        }
        #[cfg(feature = "window")]
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(apart) = studio.apart() else {
            self.waiting.store(u64::MAX, Ordering::Release);
            return;
        };
        let Some(writer) = self.writer.get().cloned() else { return };
        let number = self.number.get();
        let version = version.clone();
        let waiting = self.waiting.clone();
        let started = std::thread::Builder::new().name("pending-confirm".into()).spawn(move || {
            let confirmed = apart.confirmed(&version);
            if confirmed {
                writer.send(Job::Written(number));
            }
            finish(&waiting, number, confirmed);
        });
        if started.is_err() {
            finish(&self.waiting, number, false);
        }
    }

    pub(super) fn waiting(&self) -> Result<bool, &'static str> {
        match self.waiting.load(Ordering::Acquire) {
            0 => Ok(false),
            u64::MAX => Err("The last edit has not been confirmed on disk."),
            _ => Ok(true),
        }
    }

    pub(super) fn switched(&self) {
        #[cfg(feature = "window")]
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).take();
        self.waiting.store(0, Ordering::Release);
        self.sides.borrow_mut().clear();
        self.base.take();
    }
}

fn finish(waiting: &AtomicU64, number: u64, confirmed: bool) {
    let next = if confirmed { 0 } else { u64::MAX };
    let _ = waiting.compare_exchange(number, next, Ordering::AcqRel, Ordering::Acquire);
}

#[test]
fn only_the_current_confirmation_can_release_a_save() {
    let choices = Choices::default();
    choices.waiting.store(2, Ordering::Release);
    finish(&choices.waiting, 1, true);
    assert_eq!(choices.waiting(), Ok(true));
    finish(&choices.waiting, 2, false);
    assert!(choices.waiting().is_err());
    choices.switched();
    finish(&choices.waiting, 2, true);
    assert_eq!(choices.waiting(), Ok(false));
}

impl Job {
    fn number(&self) -> u64 {
        match self {
            Self::Shown(n, ..) | Self::Written(n) => *n,
        }
    }
}

/// While the disk is stalled retain only the newest pending choice and
/// one wakeup. A delayed confirmation cannot evict a more recent choice.
#[derive(Clone)]
struct Writer {
    next: Arc<Mutex<Option<Job>>>,
    wake: mpsc::SyncSender<()>,
}

impl Writer {
    fn send(&self, job: Job) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        if next.as_ref().is_none_or(|old| old.number() <= job.number()) {
            *next = Some(job);
            if let Err(mpsc::TrySendError::Disconnected(())) = self.wake.try_send(()) {
                next.take();
            }
        }
    }
}

#[test]
fn a_stalled_writer_keeps_one_wakeup_and_the_latest_choice() {
    let (wake, receive) = mpsc::sync_channel(1);
    let writer = Writer {
        next: Arc::default(),
        wake,
    };
    for number in 0..1000 {
        writer.send(Job::Written(number));
    }
    writer.send(Job::Written(1));
    assert_eq!(receive.try_iter().count(), 1);
    assert!(matches!(writer.next.lock().unwrap().take(), Some(Job::Written(999))));
}

fn start() -> Writer {
    let (wake, ready) = mpsc::sync_channel(1);
    let writer = Writer {
        next: Arc::default(),
        wake,
    };
    let next = writer.next.clone();
    let started = std::thread::Builder::new().name("pending-edit".into()).spawn(move || {
        let mut saved: Option<(u64, studio_engine::Pending)> = None;
        while ready.recv().is_ok() {
            let Some(job) = next.lock().unwrap_or_else(PoisonError::into_inner).take() else {
                continue;
            };
            match job {
                Job::Shown(number, apart, base, state, target, writing) => match apart.remember(&base, &state, target.as_ref()) {
                    Ok(Some(record)) => {
                        saved = Some((number, record));
                        let recovery_ms = writing.0.elapsed().as_millis() as u64;
                        tracing::info!(
                            { telemetry::metric::UI_RECOVERY_MS } = recovery_ms,
                            number,
                            recovery_ms,
                            "pending edit written"
                        );
                    }
                    Ok(None) => {}
                    Err(why) => tracing::warn!(%why, "cannot keep the pending edit"),
                },
                Job::Written(number) => {
                    if saved.as_ref().is_some_and(|(choice, _)| *choice <= number)
                        && let Some((_, record)) = saved.take()
                        && let Err(why) = record.retire()
                    {
                        tracing::warn!(%why, "cannot retire pending edit");
                    }
                }
            }
        }
    });
    if let Err(why) = started {
        tracing::warn!(%why, "cannot start recovery writer");
    }
    writer
}
