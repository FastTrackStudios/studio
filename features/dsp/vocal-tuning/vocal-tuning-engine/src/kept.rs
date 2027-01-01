//! What was heard in a recording, kept on disk, so a song opened again
//! isn't listened to again.
//!
//! It's kept where the recording's peaks are (`peak-store`):
//! `Media/Peaks/<name>.sessionpitch` beside it, or, for a recording outside
//! the song's folder, in the song's own `Peaks/`; nowhere without a song.
//! Like peaks, it stands for the file at the size and time it was made
//! from. One that's cut short, damaged, for another file or from another
//! version is as good as none.
//!
//! The file, little-endian: what it's for ([`Kept::header`]), then the parts
//! of [`Heard`] in order, each list after its length, then a checksum.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};

use media::{MediaId, PEAKS_FOLDER, REAPER_PEAKS_FOLDER};
use pitch_detection_dsp::swift_f0::F0Frame;
use vocal_tuning_dsp::{Heard, Mark, Run};

const MAGIC: [u8; 4] = *b"FTSH";
/// Raised when the file's layout changes.
const FORMAT: u32 = 1;
const EXTENSION: &str = "sessionpitch";

/// Where what's heard in one recording is kept.
pub struct Kept {
    /// The song's folder.
    song: PathBuf,
    recording: PathBuf,
    made: Made,
    at: PathBuf,
}

/// A file's size, and when it was last written.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    size: u64,
    seconds: u64,
    nanos: u32,
}

impl Made {
    fn of(file: &Path) -> Option<Made> {
        let file = fs::metadata(file).ok().filter(fs::Metadata::is_file)?;
        let written = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Made {
            size: file.len(),
            seconds: written.as_secs(),
            nanos: written.subsec_nanos(),
        })
    }
}

impl Kept {
    /// For the recording `source` of the song in `folder`, as its file is
    /// now. None without a song or a file.
    pub fn of(folder: &str, source: &MediaId) -> Option<Kept> {
        if matches!(folder, "" | ".") {
            return None;
        }
        let folder = std::path::absolute(folder).ok()?;
        let recording = folder.join(&source.0);
        Some(Kept {
            made: Made::of(&recording)?,
            at: place(&folder, &recording, source)?,
            recording,
            song: folder,
        })
    }

    /// The recording by its full path: the very file this is for, whichever
    /// folder the media store is in by now.
    pub fn recording(&self) -> Option<MediaId> {
        self.recording.to_str().map(MediaId::from)
    }

    /// What was heard in it, if that's kept and still true.
    pub fn read(&self) -> Option<Heard> {
        let bytes = fs::read(&self.at).ok()?;
        let (kept, sum) = bytes.split_last_chunk()?;
        let parts = kept.strip_prefix(self.header().as_slice())?;
        (checksum(kept) == u64::from_le_bytes(*sum)).then(|| decode(parts))?
    }

    /// Keep `heard`, unless the recording has changed meanwhile. Written
    /// aside and renamed into place, so there's never half of one.
    pub fn write(&self, heard: &Heard) -> io::Result<()> {
        if Made::of(&self.recording) != Some(self.made) {
            return Ok(());
        }
        let mut bytes = self.header();
        encode(heard, &mut bytes);
        let sum = checksum(&bytes);
        bytes.extend(sum.to_le_bytes());
        self.make_folder()?;
        // Of this writing's own: two processes, or two threads (a song made
        // ready as it's gone to), may be hearing the same recording.
        static WRITING: AtomicU64 = AtomicU64::new(0);
        let (process, writing) = (std::process::id(), WRITING.fetch_add(1, Ordering::Relaxed));
        let partial = self.at.with_extension(format!("{EXTENSION}.partial.{process}.{writing}"));
        let written = fs::write(&partial, bytes).and_then(|()| fs::rename(&partial, &self.at));
        if written.is_err() {
            let _ = fs::remove_file(&partial);
        }
        written
    }

    /// The folder it goes in: `Peaks` and what's in that, never what `Peaks`
    /// is in. A song's folder on a drive that has gone, made again, is on this
    /// computer's own disk, and passes for the song.
    fn make_folder(&self) -> io::Result<()> {
        let Some(folder) = self.at.parent() else { return Ok(()) };
        let is_peaks = |folder: &&Path| folder.file_name().is_some_and(|name| name == PEAKS_FOLDER);
        // The outermost: a recording elsewhere may be in a `Peaks` of its own.
        let peaks = folder.ancestors().take_while(|at| *at != self.song).filter(is_peaks).last();
        if let Some(Err(why)) = peaks.map(fs::create_dir)
            && why.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(why);
        }
        fs::create_dir_all(folder)
    }

    /// What the file starts with: its versions, and the recording it's for.
    fn header(&self) -> Vec<u8> {
        let Made { size, seconds, nanos } = self.made;
        let mut bytes = MAGIC.to_vec();
        bytes.extend(FORMAT.to_le_bytes());
        bytes.extend(Heard::VERSION.to_le_bytes());
        bytes.extend(size.to_le_bytes());
        bytes.extend(seconds.to_le_bytes());
        bytes.extend(nanos.to_le_bytes());
        bytes
    }
}

/// Where it goes for `recording`, `source` of the song in `folder`: as its
/// peaks do, never beside a recording outside the song.
fn place(folder: &Path, recording: &Path, source: &MediaId) -> Option<PathBuf> {
    let inside = recording.starts_with(folder) && !recording.components().any(|part| part == Component::ParentDir);
    let place = if inside {
        let beside = recording.parent()?;
        // Nothing's kept for what's in a peaks folder itself.
        if beside
            .file_name()
            .is_some_and(|name| name == PEAKS_FOLDER || name == REAPER_PEAKS_FOLDER)
        {
            return None;
        }
        beside.join(PEAKS_FOLDER).join(recording.file_name()?)
    } else {
        let named: PathBuf = Path::new(&source.0)
            .components()
            .filter(|part| matches!(part, Component::Normal(_)))
            .collect();
        folder.join(PEAKS_FOLDER).join(named)
    };
    let mut place = place.into_os_string();
    place.push(".");
    place.push(EXTENSION);
    Some(place.into())
}

fn encode(heard: &Heard, bytes: &mut Vec<u8>) {
    let count = |bytes: &mut Vec<u8>, count: usize| bytes.extend((count as u64).to_le_bytes());
    bytes.extend(heard.rate.to_le_bytes());
    count(bytes, heard.frames);
    count(bytes, heard.runs.len());
    for run in &heard.runs {
        count(bytes, run.marks.len());
        for mark in &run.marks {
            bytes.extend(mark.at.to_le_bytes());
            bytes.extend(mark.period.to_le_bytes());
            bytes.extend(mark.clarity.to_le_bytes());
        }
    }
    for points in [&heard.curve, &heard.loudness] {
        count(bytes, points.len());
        bytes.extend(points.iter().flat_map(|point| point.to_le_bytes()));
    }
    count(bytes, heard.frames_16ms.len());
    for frame in &heard.frames_16ms {
        bytes.extend(frame.hz.to_le_bytes());
        bytes.extend(frame.confidence.to_le_bytes());
    }
}

/// What [`encode`] wrote, all of it and nothing more.
fn decode(parts: &[u8]) -> Option<Heard> {
    let mut left = Left(parts);
    // In the order they're written.
    let heard = Heard {
        rate: left.f64()?,
        frames: left.count()?,
        runs: left.list(|left| {
            let marks = left.list(|left| {
                Some(Mark {
                    at: left.f64()?,
                    period: left.f64()?,
                    clarity: left.f32()?,
                })
            })?;
            Some(Run { marks })
        })?,
        curve: left.list(|left| left.f32())?,
        loudness: left.list(|left| left.f32())?,
        frames_16ms: left.list(|left| {
            Some(F0Frame {
                hz: left.f32()?,
                confidence: left.f32()?,
            })
        })?,
    };
    left.0.is_empty().then_some(heard)
}

/// What's left to read.
struct Left<'a>(&'a [u8]);

impl<'a> Left<'a> {
    fn next<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (next, left) = self.0.split_first_chunk::<N>()?;
        self.0 = left;
        Some(*next)
    }

    fn f32(&mut self) -> Option<f32> {
        self.next().map(f32::from_le_bytes)
    }

    fn f64(&mut self) -> Option<f64> {
        self.next().map(f64::from_le_bytes)
    }

    fn count(&mut self) -> Option<usize> {
        self.next().and_then(|count| usize::try_from(u64::from_le_bytes(count)).ok())
    }

    fn list<T>(&mut self, one: impl Fn(&mut Left<'a>) -> Option<T>) -> Option<Vec<T>> {
        let count = self.count()?;
        (0..count).map(|_| one(self)).collect()
    }
}

/// FNV-1a, 64 bits: enough to tell a damaged file.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
