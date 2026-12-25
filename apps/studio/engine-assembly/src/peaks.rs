//! Peaks for every audio item's media, built off the audio thread as the
//! project gains them: what the arrangement draws its waveforms from.
//!
//! A thread of its own takes each media id once and builds it through the
//! peak store (from a current cache, or read from the file, its progress a
//! job). A new media folder (another session) asks for all of them again.

use std::{
    collections::HashSet,
    sync::{Mutex, PoisonError, mpsc},
};

use media::{MediaId, PeakStore as _, PeakStoreRef};
use project::ProjectState;

pub(crate) struct Builder {
    asking: mpsc::Sender<MediaId>,
    asked: Mutex<HashSet<MediaId>>,
    /// Whether any are built ([`crate::Config::peaks`]).
    on: bool,
}

impl Builder {
    /// A builder for `peaks`, its thread started. The thread ends when the
    /// builder is dropped. A thread that couldn't start builds nothing:
    /// items draw their blocks, and everything else works.
    pub(crate) fn start(peaks: PeakStoreRef, on: bool) -> Builder {
        let (asking, asked) = mpsc::channel::<MediaId>();
        let _ = std::thread::Builder::new().name("peaks".into()).spawn(move || {
            for id in asked {
                // Media that can't be read draws no waveform; its item
                // still plays (or is offline) as it would.
                let _ = peaks.build(id);
            }
        });
        Builder {
            asking,
            asked: Mutex::new(HashSet::new()),
            on,
        }
    }

    /// Build the peaks of every audio item's media in `project` not asked
    /// for yet.
    #[tracing::instrument(skip_all, name = "peaks.want")]
    pub(crate) fn want(&self, project: &ProjectState) {
        if !self.on {
            return;
        }
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        for item in project.items.all() {
            if item.kind != audio_item::KIND {
                continue;
            }
            let Some(audio) = audio_item::AudioItem::from_data(&item.data) else {
                continue;
            };
            if asked.insert(audio.source.clone()) {
                let _ = self.asking.send(audio.source);
            }
        }
    }

    /// Ask again for everything (the media folder changed).
    pub(crate) fn forget(&self) {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}
