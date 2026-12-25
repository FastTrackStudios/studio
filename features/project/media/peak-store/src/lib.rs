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
//!
//! A session also carries peaks of its own, for media that isn't beside it
//! (a song's files on another drive, or not on this machine at all):
//! `<session>/Peaks/<id, its leading `..` dropped>.reapeaks` (the golden
//! session's committed peaks are kept so). They are read when the file
//! isn't there, and taken when they're current for a file that is. A cache
//! is only ever written inside the session folder: media outside it (a
//! `../` id, an absolute one) is cached in the session's own `Peaks/`,
//! never beside the file, which may be someone's recording on a drive that
//! is not to be written. Only [`build_beside`](media::PeakStore::build_beside)
//! writes there: whoever calls it was asked to.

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

    fn folder(&self) -> PathBuf {
        self.folder.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Where the session keeps `id`'s peaks of its own, when it has a folder.
    fn carried(&self, id: &MediaId) -> Option<PathBuf> {
        let folder = self.folder();
        (folder != Path::new(".")).then(|| carried_path(&folder, &id.0))
    }

    /// Whether `path` is inside the session folder (a cache may be written beside it).
    fn inside(&self, path: &Path) -> bool {
        let folder = self.folder();
        folder != Path::new(".")
            && !Path::new(path)
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
            && path.starts_with(&folder)
    }

    /// `peaks` of the file at `path` kept as `id`'s, unless another song's
    /// folder is open by now, where `id` is another file.
    fn hold(&self, id: MediaId, path: &Path, peaks: MediaPeaks) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if self.path(&id) != path {
            return;
        }
        held.insert(id, Arc::new(peaks));
        drop(held);
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    /// The peaks of `id` (at `path`) read from its file.
    fn compute(&self, id: &MediaId, path: &Path) -> Result<ReaPeaks, MediaError> {
        let mut frames = self.media.read(MediaId(path.to_string_lossy().into_owned()))?;
        let channels = frames.channels().max(1);
        let total = frames.frames();
        let name = path
            .file_name()
            .map_or_else(|| id.0.clone(), |name| name.to_string_lossy().into_owned());
        let job = self
            .jobs
            .as_ref()
            .map(|jobs| (jobs, jobs.start(format!("Peaks for {name}"), total, true)));
        let mut builder = PeaksBuilder::new(channels, frames.rate());
        let mut buffer = vec![0.0; PIECE * channels];
        let mut at = 0;
        let outcome = loop {
            if job.is_some_and(|(jobs, job)| jobs.is_cancelled(job)) {
                break Err(MediaError::Unreadable {
                    id: id.clone(),
                    why: "its peaks were cancelled".into(),
                });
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
        Ok(peaks)
    }

    /// `peaks` cached for `id` (at `path`): beside the file only inside the
    /// session; else in the session's own `Peaks/`; with no session, nowhere.
    fn cache(&self, id: &MediaId, path: &Path, peaks: &ReaPeaks) -> Option<PathBuf> {
        if self.inside(path) {
            return sessionpeaks::write(path, peaks).ok();
        }
        let at = self.carried(id)?;
        std::fs::create_dir_all(at.parent()?).ok()?;
        peaks.write(&at).ok()?;
        Some(at)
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
        let carried = self.carried(&id);
        if !path.is_file() {
            // The file isn't here: the session's own peaks of it, if it has them.
            let read = carried.as_ref().and_then(|at| ReaPeaks::read(at).ok().map(|peaks| (at, peaks)));
            let Some((at, peaks)) = read else {
                return Err(MediaError::NotFound { id });
            };
            self.hold(id, &path, peaks_of(&peaks));
            return Ok(Built::Cache {
                path: at.display().to_string(),
            });
        }
        if let Some((cache, peaks)) = current_cache(&path, carried.as_deref()) {
            self.hold(id, &path, peaks_of(&peaks));
            return Ok(Built::Cache {
                path: cache.display().to_string(),
            });
        }
        let peaks = self.compute(&id, &path)?;
        // Another song open since has a folder of its own.
        let written = (self.path(&id) == path).then(|| self.cache(&id, &path, &peaks)).flatten();
        self.hold(id, &path, peaks_of(&peaks));
        Ok(Built::File {
            path: written.map(|path| path.display().to_string()),
        })
    }

    fn build_beside(&self, id: MediaId) -> Result<Built, MediaError> {
        let path = self.path(&id);
        if !path.is_file() {
            return Err(MediaError::NotFound { id });
        }
        // The first that's current: ours beside the file, which is all a
        // shared song is served with; else REAPER's, or the session's own
        // copy, which save reading the audio and are written there as ours.
        let ours = sessionpeaks::cache_path(&path);
        let (peaks, built) = match current_cache(&path, self.carried(&id).as_deref()) {
            Some((cache, peaks)) if ours.as_ref() == Some(&cache) => (
                peaks,
                Built::Cache {
                    path: cache.display().to_string(),
                },
            ),
            other => {
                let peaks = other.map_or_else(|| self.compute(&id, &path), |(_, peaks)| Ok(peaks))?;
                let written = sessionpeaks::write(&path, &peaks).ok();
                (
                    peaks,
                    Built::File {
                        path: written.map(|path| path.display().to_string()),
                    },
                )
            }
        };
        if self.peaks(id.clone()).is_none() {
            self.hold(id, &path, peaks_of(&peaks));
        }
        Ok(built)
    }

    fn set_folder(&self, folder: String) {
        let folder = PathBuf::from(folder);
        let before = std::mem::replace(&mut *self.folder.lock().unwrap_or_else(PoisonError::into_inner), folder.clone());
        if before == folder {
            return;
        }
        // Another song's names are other files.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let all = held.len();
        held.retain(|id, _| Path::new(&id.0).is_absolute());
        if held.len() < all {
            self.version.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
}

/// The first cache of `media` that reads and is still current: its own,
/// then REAPER's in its peaks folder, then REAPER's beside it.
fn current_cache(media: &Path, carried: Option<&Path>) -> Option<(PathBuf, ReaPeaks)> {
    sessionpeaks::candidates(media)
        .into_iter()
        .chain(carried.map(Path::to_path_buf))
        .find_map(|path| {
            ReaPeaks::read(&path)
                .ok()
                .filter(|peaks| sessionpeaks::is_current(peaks, media))
                .map(|peaks| (path, peaks))
        })
}

/// Where a session folder keeps media id `id`'s peaks of its own: the id's
/// plain parts (no `..`, no root) under `Peaks/`, `.reapeaks` added.
/// `../set in stone/Media/44-In.wav` → `Peaks/set in stone/Media/44-In.wav.reapeaks`.
#[must_use]
pub fn carried_path(folder: &Path, id: &str) -> PathBuf {
    let kept: PathBuf = Path::new(id)
        .components()
        .filter(|part| matches!(part, std::path::Component::Normal(_)))
        .collect();
    let mut name = kept.into_os_string();
    name.push(".reapeaks");
    folder.join(sessionpeaks::FOLDER).join(name)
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
                pairs: (0..level.count)
                    .flat_map(|peak| (0..channels).map(move |channel| level.pair(channels, channel, peak)))
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
