//! What the song's recordings look like: that computer has the files and says
//! what each looks like, asked for as it's drawn.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use media::{Built, MediaError, MediaId, MediaPeaks, PeakStore};

#[derive(Default)]
struct Now {
    /// None: asked for, and not here yet.
    known: HashMap<MediaId, Option<Arc<MediaPeaks>>>,
    wanted: VecDeque<MediaId>,
    version: u64,
}

/// The recordings drawn, as far as they're known here.
#[derive(Default)]
pub struct Shapes(Mutex<Now>);

impl Shapes {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One that was drawn and isn't known, to be asked for: each once.
    pub fn next(&self) -> Option<MediaId> {
        self.now().wanted.pop_front()
    }

    /// What `media` looks like; none that nobody can say yet, to be asked
    /// again when it's next drawn.
    pub fn shows(&self, media: MediaId, peaks: Option<MediaPeaks>) {
        let mut now = self.now();
        match peaks {
            Some(peaks) => _ = now.known.insert(media, Some(Arc::new(peaks))),
            None => _ = now.known.remove(&media),
        }
        now.version += 1;
    }

    /// Another song: its recordings may have the last one's names.
    pub fn forget(&self) {
        let version = self.now().version + 1;
        *self.now() = Now { version, ..Now::default() };
    }
}

impl PeakStore for Shapes {
    fn peaks(&self, id: MediaId) -> Option<Arc<MediaPeaks>> {
        let mut now = self.now();
        if let Some(known) = now.known.get(&id) {
            return known.clone();
        }
        now.known.insert(id.clone(), None);
        now.wanted.push_back(id);
        None
    }

    fn build(&self, id: MediaId) -> Result<Built, MediaError> {
        self.peaks(id);
        Ok(Built::Held)
    }

    fn build_beside(&self, id: MediaId) -> Result<Built, MediaError> {
        self.build(id)
    }

    fn set_folder(&self, _folder: String) {}

    fn version(&self) -> u64 {
        self.now().version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_drawn_is_asked_for_once_and_again_only_when_nobody_could_say() {
        let shapes = Shapes::default();
        let bass = MediaId("bass.wav".into());
        assert!(shapes.peaks(bass.clone()).is_none() && shapes.peaks(bass.clone()).is_none());
        assert_eq!((shapes.next(), shapes.next()), (Some(bass.clone()), None));
        shapes.shows(bass.clone(), None);
        assert!(shapes.peaks(bass.clone()).is_none());
        assert_eq!(shapes.next(), Some(bass.clone()));
        let before = shapes.version();
        let peaks = MediaPeaks {
            rate: 48_000,
            levels: Vec::new(),
        };
        shapes.shows(bass.clone(), Some(peaks));
        assert!(shapes.peaks(bass.clone()).is_some() && shapes.version() != before);
        shapes.forget();
        assert!(shapes.peaks(bass).is_none(), "another song's");
    }
}
