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

/// Keep small songs ready to switch back to. Never evict a waveform
/// while its song is open: the view asks the builder for it only once.
const CLOSED_BYTES: usize = 128 << 20;

#[derive(Default)]
struct Waveforms {
    files: HashMap<PathBuf, Arc<MediaPeaks>>,
    bytes: usize,
}

impl Waveforms {
    fn insert(&mut self, path: PathBuf, peaks: MediaPeaks, current: bool) {
        let bytes = path.as_os_str().len()
            + size_of::<MediaPeaks>()
            + peaks.levels.capacity() * size_of::<PeakLevel>()
            + peaks.levels.iter().map(|level| level.pairs.reserved_bytes()).sum::<usize>();
        // A build started before the switch can still finish afterwards.
        if (current || self.bytes + bytes <= CLOSED_BYTES)
            && let std::collections::hash_map::Entry::Vacant(entry) = self.files.entry(path)
        {
            self.bytes += bytes;
            entry.insert(Arc::new(peaks));
        }
    }
}

/// The store: peaks by the file they're of, held once built. Two songs may
/// each have a `Media/Vox.wav`: one id, two files.
pub struct PeakFiles {
    media: MediaStoreRef,
    jobs: Option<JobsRef>,
    folder: Mutex<PathBuf>,
    held: Mutex<Waveforms>,
    version: AtomicU64,
}

/// A media id's file, as found from one folder: worked out once a build, so
/// one still running when another folder is set ends where it began.
struct Found {
    folder: PathBuf,
    path: PathBuf,
    /// Where the session keeps its peaks of its own, when it has a folder.
    carried: Option<PathBuf>,
}

impl Found {
    fn from(folder: PathBuf, id: &MediaId) -> Found {
        Found {
            path: folder.join(&id.0),
            carried: (folder != Path::new(".")).then(|| carried_path(&folder, &id.0)),
            folder,
        }
    }

    /// Whether the file is inside the session folder (a cache may be written beside it).
    fn inside(&self) -> bool {
        self.folder != Path::new(".")
            && !self.path.components().any(|part| matches!(part, std::path::Component::ParentDir))
            && self.path.starts_with(&self.folder)
    }

    /// `peaks` cached: beside the file only inside the session; else in the
    /// session's own `Peaks/`; with no session, nowhere.
    fn cache(&self, peaks: &ReaPeaks) -> Option<PathBuf> {
        if self.inside() {
            return sessionpeaks::write(&self.path, peaks).ok();
        }
        let at = self.carried.clone()?;
        // Never the session's folder: on a drive that has gone, one made again
        // is on this computer's own disk, and passes for the song.
        if !self.folder.is_dir() {
            return None;
        }
        std::fs::create_dir_all(at.parent()?).ok()?;
        peaks.write(&at).ok()?;
        Some(at)
    }
}

fn cancelled(id: &MediaId) -> MediaError {
    MediaError::Unreadable {
        id: id.clone(),
        why: "its peaks were cancelled".into(),
    }
}

impl PeakFiles {
    /// Load existing caches immediately. For uncached media let the worker
    /// yield before opening, between chunks and before publishing to disk.
    /// Returning false abandons this build without writing a partial cache.
    pub fn build_when(&self, id: MediaId, mut resume: impl FnMut() -> bool) -> Result<Built, MediaError> {
        let found = self.find(&id);
        if self.held(&found.path).is_some() {
            return Ok(Built::Held);
        }
        if !found.path.is_file() {
            // The file isn't here: the session's own peaks of it, if it has them.
            let read = found
                .carried
                .as_ref()
                .and_then(|at| ReaPeaks::read(at).ok().map(|peaks| (at, peaks)));
            let Some((at, peaks)) = read else {
                return Err(MediaError::NotFound { id });
            };
            let at = at.display().to_string();
            self.hold(&found.folder, found.path, peaks_of(&peaks));
            return Ok(Built::Cache { path: at });
        }
        if let Some((cache, peaks)) = current_cache(&found.path, found.carried.as_deref()) {
            self.hold(&found.folder, found.path, peaks_of(&peaks));
            return Ok(Built::Cache {
                path: cache.display().to_string(),
            });
        }
        if !resume() {
            return Err(cancelled(&id));
        }
        let peaks = self.compute(&id, &found.path, &mut resume)?;
        if !resume() {
            return Err(cancelled(&id));
        }
        let written = found.cache(&peaks);
        self.hold(&found.folder, found.path, peaks_of(&peaks));
        Ok(Built::File {
            path: written.map(|path| path.display().to_string()),
        })
    }

    /// Peaks of what `media` reads, relative ids found from the current
    /// folder until told otherwise.
    pub fn new(media: MediaStoreRef) -> PeakFiles {
        PeakFiles {
            media,
            jobs: None,
            folder: Mutex::new(PathBuf::from(".")),
            held: Mutex::default(),
            version: AtomicU64::new(0),
        }
    }

    /// Building from a file shows as a job on `jobs`.
    pub fn with_jobs(self, jobs: JobsRef) -> PeakFiles {
        PeakFiles { jobs: Some(jobs), ..self }
    }

    /// `id`'s file, found from the folder there is now.
    fn find(&self, id: &MediaId) -> Found {
        let folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Found::from(folder, id)
    }

    fn held(&self, path: &Path) -> Option<Arc<MediaPeaks>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).files.get(path).cloned()
    }

    fn hold(&self, folder: &Path, path: PathBuf, peaks: MediaPeaks) {
        let open = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path, peaks, *open == folder);
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    /// The peaks of `id` (at `path`) read from its file.
    fn compute(&self, id: &MediaId, path: &Path, resume: &mut dyn FnMut() -> bool) -> Result<ReaPeaks, MediaError> {
        // By where it is: the media store may have another folder by now.
        let mut frames = self.media.read(if path.is_absolute() {
            MediaId(path.to_string_lossy().into_owned())
        } else {
            id.clone()
        })?;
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
            if !resume() || job.is_some_and(|(jobs, job)| jobs.is_cancelled(job)) {
                break Err(cancelled(id));
            }
            let read = frames.read(at, &mut buffer);
            if read == 0 {
                if at < total {
                    break Err(MediaError::Unreadable {
                        id: id.clone(),
                        why: "audio ended before all peaks could be read".into(),
                    });
                }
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
}

impl media::PeakStore for PeakFiles {
    fn peaks(&self, id: MediaId) -> Option<Arc<MediaPeaks>> {
        let path = self.folder.lock().unwrap_or_else(PoisonError::into_inner).join(&id.0);
        self.held(&path)
    }

    fn build(&self, id: MediaId) -> Result<Built, MediaError> {
        self.build_when(id, || true)
    }

    fn build_beside(&self, id: MediaId) -> Result<Built, MediaError> {
        let Found { path, carried, folder } = self.find(&id);
        if !path.is_file() {
            return Err(MediaError::NotFound { id });
        }
        // The first that's current: ours beside the file, which is all a
        // shared song is served with; else REAPER's, or the session's own
        // copy, which save reading the audio and are written there as ours.
        let ours = sessionpeaks::cache_path(&path);
        let (peaks, built) = match current_cache(&path, carried.as_deref()) {
            Some((cache, peaks)) if ours.as_ref() == Some(&cache) => (
                peaks,
                Built::Cache {
                    path: cache.display().to_string(),
                },
            ),
            other => {
                let peaks = other.map_or_else(|| self.compute(&id, &path, &mut || true), |(_, peaks)| Ok(peaks))?;
                let written = sessionpeaks::write(&path, &peaks).ok();
                (
                    peaks,
                    Built::File {
                        path: written.map(|path| path.display().to_string()),
                    },
                )
            }
        };
        if self.held(&path).is_none() {
            self.hold(&folder, path, peaks_of(&peaks));
        }
        Ok(built)
    }

    fn set_folder(&self, folder: String) {
        let folder = PathBuf::from(folder);
        let mut open = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        if *open == folder {
            return;
        }
        *open = folder;
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        // What a view has under an id may be another song's now: it asks again.
        if !held.files.is_empty() {
            self.version.fetch_add(1, Ordering::Relaxed);
        }
        if held.bytes > CLOSED_BYTES {
            let old = std::mem::take(&mut *held);
            drop(held);
            drop(open);
            drop(old);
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
                pairs: media::PeakPairs::Words(level.data.clone()),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
