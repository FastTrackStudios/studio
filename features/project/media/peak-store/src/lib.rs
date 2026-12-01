//! Each media file's peaks, built once and held: what the arrangement
//! draws an audio item's waveform from.
//!
//! Old Studio's way, kept: a file's peaks are REAPER's `.reapeaks` format
//! (min and max per window, at the file's own rate, on the `rate/300`, ×15,
//! ×300 ladder; no RMS: old Studio drew none, and the format has no room for
//! it), cached as `Media/Peaks/<name>.sessionpeaks`. A cache REAPER wrote
//! (`Media/peaks/<name>.reapeaks`, or `<name>.reapeaks` beside the file) is
//! read just the same. A cache is used while it is current: the file's
//! size and modification time are what it was made from (REAPER's own
//! test, so each reads the other's). Otherwise the file is read through
//! the media store a piece at a time (a WAV from disk, never held whole),
//! its progress a cancellable job, and the cache written.
//!
//! The codec is `rpp`'s (`reapeaks`, `sessionpeaks`), the one old Studio
//! used for both.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use jobs::{Jobs as _, JobsRef};
use media::{Built, MediaError, MediaId, MediaPeaks, MediaStore as _, MediaStoreRef, PeakLevel};
use rpp::{
    reapeaks::{PeaksBuilder, ReaPeaks},
    sessionpeaks,
};

/// Frames read from the file at a time while computing.
const PIECE: usize = 65_536;

/// The store: peaks by media id, held once built.
pub struct PeakFiles {
    media: MediaStoreRef,
    jobs: Option<JobsRef>,
    folder: Mutex<PathBuf>,
    held: Mutex<HashMap<MediaId, Arc<MediaPeaks>>>,
    version: AtomicU64,
}

impl PeakFiles {
    /// Peaks of what `media` reads, relative ids found from the current
    /// folder until told otherwise.
    pub fn new(media: MediaStoreRef) -> PeakFiles {
        PeakFiles {
            media,
            jobs: None,
            folder: Mutex::new(PathBuf::from(".")),
            held: Mutex::new(HashMap::new()),
            version: AtomicU64::new(0),
        }
    }

    /// Building from a file shows as a job on `jobs`.
    pub fn with_jobs(self, jobs: JobsRef) -> PeakFiles {
        PeakFiles { jobs: Some(jobs), ..self }
    }

    fn path(&self, id: &MediaId) -> PathBuf {
        let path = Path::new(&id.0);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        self.folder.lock().unwrap_or_else(PoisonError::into_inner).join(path)
    }

    fn hold(&self, id: MediaId, peaks: MediaPeaks) {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).insert(id, Arc::new(peaks));
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    /// The peaks of `id` (at `path`) read from its file, the cache written.
    fn compute(&self, id: &MediaId, path: &Path) -> Result<(ReaPeaks, Option<PathBuf>), MediaError> {
        let mut frames = self.media.read(id.clone())?;
        let channels = frames.channels().max(1);
        let total = frames.frames();
        let name = path.file_name().map_or_else(|| id.0.clone(), |name| name.to_string_lossy().into_owned());
        let job = self.jobs.as_ref().map(|jobs| (jobs, jobs.start(format!("Peaks for {name}"), total, true)));
        let mut builder = PeaksBuilder::new(channels, frames.rate());
        let mut buffer = vec![0.0; PIECE * channels];
        let mut at = 0;
        let outcome = loop {
            if job.is_some_and(|(jobs, job)| jobs.is_cancelled(job)) {
                break Err(MediaError::Unreadable { id: id.clone(), why: "its peaks were cancelled".into() });
            }
            let read = frames.read(at, &mut buffer);
            if read == 0 {
                break Ok(());
            }
            builder.push_interleaved(&buffer[..read * channels]);
            at += read as u64;
            if let Some((jobs, job)) = job {
                let _ = jobs.progress(job, at, total);
            }
        };
        if let Some((jobs, job)) = job {
            jobs.finish(job);
        }
        outcome?;
        let mut peaks = builder.finish();
        peaks.source_stamp = sessionpeaks::media_stamp(path).unwrap_or(0);
        let written = sessionpeaks::write(path, &peaks).ok();
        Ok((peaks, written))
    }
}

impl media::PeakStore for PeakFiles {
    fn peaks(&self, id: MediaId) -> Option<Arc<MediaPeaks>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).get(&id).cloned()
    }

    fn build(&self, id: MediaId) -> Result<Built, MediaError> {
        if self.peaks(id.clone()).is_some() {
            return Ok(Built::Held);
        }
        let path = self.path(&id);
        if !path.is_file() {
            return Err(MediaError::NotFound { id });
        }
        if let Some((cache, peaks)) = current_cache(&path) {
            self.hold(id, peaks_of(&peaks));
            return Ok(Built::Cache {
                path: cache.display().to_string(),
            });
        }
        let (peaks, written) = self.compute(&id, &path)?;
        self.hold(id, peaks_of(&peaks));
        Ok(Built::File {
            path: written.map(|path| path.display().to_string()),
        })
    }

    fn set_folder(&self, folder: String) {
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = PathBuf::from(folder);
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
}

/// The first cache of `media` that reads and is still current: its own,
/// then REAPER's in its peaks folder, then REAPER's beside it.
fn current_cache(media: &Path) -> Option<(PathBuf, ReaPeaks)> {
    sessionpeaks::candidates(media)
        .into_iter()
        .find_map(|path| ReaPeaks::read(&path).ok().filter(|peaks| sessionpeaks::is_current(peaks, media)).map(|peaks| (path, peaks)))
}

/// A `.reapeaks` file's levels as the contract holds them: −1 to 1, at the
/// file's own rate.
pub fn peaks_of(peaks: &ReaPeaks) -> MediaPeaks {
    let channels = peaks.channels.max(1);
    MediaPeaks {
        rate: peaks.samplerate,
        levels: peaks
            .levels
            .iter()
            .map(|level| PeakLevel {
                samples_per_peak: level.samples_per_peak,
                channels: channels as u16,
                pairs: (0..level.count).flat_map(|peak| (0..channels).map(move |channel| level.pair(channels, channel, peak))).collect(),
            })
            .collect(),
    }
}
