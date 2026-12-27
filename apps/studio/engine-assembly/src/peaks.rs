//! Peaks for every audio item's media, built off the audio thread as the
//! project gains them: what the arrangement draws its waveforms from.
//!
//! A thread of its own takes each media id once and builds it through the
//! peak store (from a current cache, or read from the file, its progress a
//! job). A new media folder (another session) asks for all of them again.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

use media::MediaId;
use project::ProjectState;

pub(crate) struct Builder {
    asking: mpsc::Sender<(u64, Vec<MediaId>)>,
    song: Arc<AtomicU64>,
    asked: Mutex<(HashSet<MediaId>, Option<item::Items>)>,
    /// Whether any are built ([`crate::Config::peaks`]).
    on: bool,
    pub(crate) paused: std::sync::atomic::AtomicBool,
}

impl Builder {
    /// A builder for `peaks`, its thread started. The thread ends when the
    /// builder is dropped. A thread that couldn't start builds nothing:
    /// items draw their blocks, and everything else works.
    pub(crate) fn start(
        peaks: Arc<architect::Traced<peak_store::PeakFiles>>,
        jobs: jobs::JobsRef,
        on: bool,
        busy: impl Fn() -> bool + Send + 'static,
    ) -> Builder {
        let (asking, asked) = mpsc::channel::<(u64, Vec<MediaId>)>();
        let song = Arc::new(AtomicU64::new(0));
        let current = Arc::downgrade(&song);
        let _ = std::thread::Builder::new().name("peaks".into()).spawn(move || {
            use jobs::Jobs as _;
            for (generation, batch) in asked {
                let same_song = || current.upgrade().is_some_and(|s| s.load(Ordering::Acquire) == generation);
                let total = batch.len() as u64;
                let job = jobs.start("Loading waveforms".into(), total, false);
                for (index, id) in batch.into_iter().enumerate() {
                    // Media that can't be read draws no waveform; its item
                    // still plays (or is offline) as it would.
                    if !same_song() {
                        break;
                    }
                    let _ = peaks.0.build_when(id, || {
                        while same_song() && busy() {
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                        same_song()
                    });
                    // The worker owns the job until the entire batch finishes.
                    let _ = jobs.progress(job, index as u64 + 1, total);
                }
                jobs.finish(job);
            }
        });
        Builder {
            asking,
            song,
            asked: Mutex::default(),
            on,
            paused: Default::default(),
        }
    }

    /// Build the peaks of every audio item's media in `project` not asked
    /// for yet.
    #[tracing::instrument(skip_all, name = "peaks.want")]
    pub(crate) fn want(&self, project: &ProjectState) {
        if !self.on || self.paused.load(Ordering::Acquire) {
            return;
        }
        let mut batch = Vec::new();
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let (asked, seen) = &mut *asked;
        // A fader edit, a plugin arrival and an undo outside the arrangement
        // all keep the same item list. Don't decode its source IDs again.
        if seen.as_ref().is_some_and(|items| items.shares(&project.items)) {
            return;
        }
        *seen = Some(project.items.clone());
        for item in project.items.all() {
            if item.kind != audio_item::KIND {
                continue;
            }
            let Some(audio) = audio_item::AudioItem::from_data(&item.data) else {
                continue;
            };
            if asked.insert(audio.source.clone()) {
                batch.push(audio.source);
            }
        }
        if !batch.is_empty() {
            // A stopped worker leaves items without a waveform.
            let _ = self.asking.send((self.song.load(Ordering::Acquire), batch));
        }
    }

    /// Ask again for everything (the media folder changed).
    pub(crate) fn forget(&self) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        self.song.fetch_add(1, Ordering::Release);
        asked.0.clear();
        asked.1 = None;
    }
}
