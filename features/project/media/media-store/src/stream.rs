//! Reading long files while they play: the store's reader thread, and a
//! WAV file read a piece at a time ([`WavFrames`]).
//!
//! The thread goes round every open [`Window`], filling each toward where
//! its player wants, a piece at a time, and sleeps a little when none
//! needed anything. A window nobody plays any more (only the reader holds
//! it) is dropped, its underruns kept in the total.
//!
//! The windows it reads are its own, never locked while it reads: a
//! window given to it waits in a queue it empties at the top of each pass.
//! (Locked through a whole pass, the list kept whoever gave it a window
//! waiting for every read of every window, and longer, the lock not being
//! fair: a second a track as a song with many long files opened.)

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use media::{Frames, Window};

/// How many frames the reader reads into one window before going on to
/// the next: a tenth of a second at 48 kHz.
pub const PIECE: u64 = 4_800;

/// Frames ahead of where a window is wanted under which the reader comes
/// to it first, and how much it reads it then.
pub const URGENT: u64 = 1_024;

/// A window and where its frames come from.
type Reading = (Arc<Window>, Box<dyn Frames>);

/// What the reader thread and the store share. Each lock is held only to
/// push, take or look, never through a read.
struct Shared {
    /// Windows given to the reader and not yet taken by it.
    given: Mutex<Vec<Reading>>,
    /// Every window the reader has been given and still holds, to count
    /// what they hold and miss.
    listed: Mutex<Vec<Weak<Window>>>,
    stop: AtomicBool,
    /// Underruns of the windows dropped since.
    gone: AtomicU64,
}

/// The reader thread: fills every window it's given until it's dropped.
pub struct Reader {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    /// A reader thread that sleeps `rest` when nothing needed reading.
    pub fn start(rest: Duration) -> std::io::Result<Reader> {
        let shared = Arc::new(Shared {
            given: Mutex::new(Vec::new()),
            listed: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            gone: AtomicU64::new(0),
        });
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new().name("media reader".into()).spawn(move || {
                let (mut windows, mut scratch) = (Vec::new(), Vec::new());
                while !shared.stop.load(Ordering::Relaxed) {
                    if pass(&shared, &mut windows, &mut scratch) == 0 {
                        std::thread::sleep(rest);
                    }
                }
            })?
        };
        Ok(Reader {
            shared,
            thread: Some(thread),
        })
    }

    /// Keep `window` filled from `source` from now on. Never waits on a
    /// read: the reader takes it at the top of its next pass.
    pub fn add(&self, window: Arc<Window>, source: Box<dyn Frames>) {
        let mut listed = self.shared.listed.lock().unwrap_or_else(PoisonError::into_inner);
        listed.retain(|window| window.strong_count() > 0);
        listed.push(Arc::downgrade(&window));
        drop(listed);
        self.shared
            .given
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((window, source));
    }

    /// The windows it fills, and the memory they hold for their frames.
    pub fn held(&self) -> (usize, usize) {
        let windows = self.listed();
        (windows.len(), windows.iter().map(|window| window.bytes()).sum())
    }

    /// Every window's underruns, those dropped included.
    pub fn underruns(&self) -> u64 {
        self.shared.gone.load(Ordering::Relaxed) + self.listed().iter().map(|window| window.underruns()).sum::<u64>()
    }

    /// The windows the reader holds now.
    fn listed(&self) -> Vec<Arc<Window>> {
        self.shared
            .listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One round of every window, those given since the last taken first;
/// the frames it read.
fn pass(shared: &Shared, windows: &mut Vec<Reading>, scratch: &mut Vec<f32>) -> u64 {
    windows.append(&mut shared.given.lock().unwrap_or_else(PoisonError::into_inner));
    windows.retain(|(window, _)| {
        // Only the reader, and whoever is counting them for a moment.
        let played = Arc::strong_count(window) > 1;
        if !played {
            shared.gone.fetch_add(window.underruns(), Ordering::Relaxed);
        }
        played
    });
    // The windows least read ahead of where they're wanted first, a little
    // each (after a locate, every clip at the new place gets its next
    // frames before any gets more); then everyone a piece.
    let mut urgent: Vec<(u64, usize)> = windows
        .iter()
        .enumerate()
        .map(|(n, (window, _))| (window.ahead(), n))
        .filter(|(ahead, _)| *ahead < URGENT)
        .collect();
    urgent.sort_unstable();
    let mut read = 0;
    for (_, n) in urgent {
        let (window, source) = &mut windows[n];
        read += window.fill(source.as_mut(), scratch, URGENT);
    }
    read + windows
        .iter_mut()
        .map(|(window, source)| window.fill(source.as_mut(), scratch, PIECE))
        .sum::<u64>()
}

/// A WAV file read where it's asked, as [`crate::read_wav`] reads it
/// whole: the same samples. One that stops reading is opened again: a drive
/// that dropped out comes back at the same path, and what was open on it
/// never reads again.
pub struct WavFrames {
    path: PathBuf,
    /// None while the file is away…
    reader: Option<audio_files::wave::Reader>,
    /// …and looked for again from then.
    look_at: Instant,
    /// Where it's there and doesn't read, and since when.
    failing: Option<(u64, Instant)>,
    spec: hound::WavSpec,
    frames: u64,
}

/// How long a file that's away is left before it's looked for again.
pub(crate) const AWAY: Duration = Duration::from_millis(250);

/// How long a place that doesn't read is tried before it's silence: a drive
/// just pulled still has its files listed, a bad spot on the disk stays bad.
/// Well within what's read ahead.
pub(crate) const BAD_SPOT: Duration = Duration::from_millis(1_500);

impl WavFrames {
    pub fn open(path: &Path) -> Result<WavFrames, hound::Error> {
        let reader = audio_files::wave::Reader::open(path)?;
        let spec = reader.spec();
        let frames = reader.duration();
        Ok(WavFrames {
            path: path.to_path_buf(),
            reader: Some(reader),
            look_at: Instant::now(),
            failing: None,
            spec,
            frames,
        })
    }

    /// The file ends before what it says it holds.
    fn is_short(&self) -> bool {
        let bytes = self.frames * u64::from(self.spec.channels) * u64::from(self.spec.bits_per_sample / 8);
        std::fs::metadata(&self.path).is_ok_and(|file| file.len() < bytes)
    }

    /// The file opened again; none while it's away, or another is there.
    fn again(&self) -> Option<audio_files::wave::Reader> {
        let reader = audio_files::wave::Reader::open(&self.path).ok()?;
        (reader.spec() == self.spec && reader.duration() == self.frames).then_some(reader)
    }
}

impl Frames for WavFrames {
    fn channels(&self) -> usize {
        usize::from(self.spec.channels.max(1))
    }

    fn rate(&self) -> u32 {
        self.spec.sample_rate
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    /// Nothing while the file is away; where it's here and doesn't read (cut
    /// short, a bad spot on the disk), silence.
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let channels = self.channels();
        let count = (into.len() / channels).min(self.frames.saturating_sub(from) as usize);
        let at = from;
        if count == 0 {
            return 0;
        }
        let into = &mut into[..count * channels];
        if let Some(reader) = &mut self.reader
            && read_at(reader, at, into) == into.len()
        {
            self.failing = None;
            return count;
        }
        // A reader that failed is out of step with its file from then on.
        if self.reader.take().is_none() && Instant::now() < self.look_at {
            return 0;
        }
        let Some(mut reader) = self.again() else {
            self.look_at = Instant::now() + AWAY;
            return 0;
        };
        let read = read_at(&mut reader, at, into);
        if read == into.len() {
            self.failing = None;
            self.reader = Some(reader);
            return count;
        }
        let since = match self.failing {
            // The rest of one spot isn't waited for again.
            Some((place, since)) if from.abs_diff(place) <= u64::from(self.spec.sample_rate) => since,
            _ => Instant::now(),
        };
        self.failing = Some((from, since));
        if !self.is_short() && since.elapsed() < BAD_SPOT {
            self.look_at = Instant::now() + AWAY;
            return 0;
        }
        into[read..].fill(0.0);
        self.reader = self.again();
        count
    }
}

/// `into` from `reader`'s frame `at`; how many samples it read.
fn read_at(reader: &mut audio_files::wave::Reader, at: u64, into: &mut [f32]) -> usize {
    if reader.seek(at).is_err() {
        return 0;
    }
    reader.read_f32(into)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drive that drops out and comes back (its file away, then there
    /// again, what was open on it dead): silent only while it's gone.
    #[test]
    fn a_file_that_comes_back_reads_on_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Bass.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..48_000 {
            writer.write_sample(n * 100).unwrap();
            writer.write_sample(-n * 100).unwrap();
        }
        writer.finalize().unwrap();
        let whole = std::fs::read(&path).unwrap();
        let mut file = WavFrames::open(&path).unwrap();
        let mut read = |from: u64, now: bool| {
            if now {
                file.look_at = Instant::now();
            }
            let mut into = vec![9.0; 2_000];
            let count = file.read(from, &mut into);
            into.truncate(count * 2);
            into
        };
        let (first, later) = (read(0, true), read(30_000, true));
        assert_eq!((first.len(), later.len()), (2_000, 2_000));

        std::fs::write(&path, []).unwrap();
        assert!(read(30_000, true).is_empty(), "away");
        std::fs::write(&path, &whole).unwrap();
        assert!(read(30_000, false).is_empty(), "not looked for at every pass");
        assert_eq!(read(30_000, true), later);
        assert_eq!(read(0, true), first);

        // Cut short and still called as long: silence where it ends.
        std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
        assert_eq!(read(0, true), first);
        assert_eq!(read(30_000, true), vec![0.0; 2_000]);
    }
}

#[test]
fn streaming_beyond_four_billion_frames() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.wav");
    let file = std::fs::File::create(&path).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    audio_files::wave::Writer::new(file, spec).unwrap().finalize().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    let frames = (1u64 << 32) + 2;
    file.set_len(80 + 4 * frames).unwrap();
    audio_files::wave::recover_take(&path, frames, 48000).unwrap();
    file.seek(SeekFrom::End(-8)).unwrap();
    file.write_all(&0.25f32.to_le_bytes()).unwrap();
    file.write_all(&(-0.5f32).to_le_bytes()).unwrap();
    for tag in [b"RF64", b"BW64"] {
        file.rewind().unwrap();
        file.write_all(tag).unwrap();
        let mut reader = super::open_file(&path).unwrap();
        assert_eq!(reader.frames(), frames);
        let mut out = [0.; 3];
        assert_eq!(reader.read(frames - 3, &mut out), 3);
        assert_eq!(out, [0., 0.25, -0.5]);
        assert_eq!(reader.read(frames - 1, &mut out), 1);
        assert_eq!(out[0], -0.5);
    }
}

/// Time the reads that prime a live window. The nearest-rank 99th
/// percentile of at most 64 reads is their maximum. The ring is fixed
/// before publication, so the audio thread never sees a resize.
pub(crate) struct Head<'a> {
    source: &'a mut dyn Frames,
    longest: Duration,
}

impl<'a> Head<'a> {
    pub(crate) fn new(source: &'a mut dyn Frames) -> Self {
        Self {
            source,
            longest: Duration::ZERO,
        }
    }
}

impl Frames for Head<'_> {
    fn channels(&self) -> usize {
        self.source.channels()
    }
    fn rate(&self) -> u32 {
        self.source.rate()
    }
    fn frames(&self) -> u64 {
        self.source.frames()
    }

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let channels = self.channels().max(1);
        let piece = (self.rate() as usize).div_ceil(64).max(1);
        let mut total = 0;
        for part in into.chunks_mut(piece * channels) {
            let start = Instant::now();
            let read = self.source.read(from + total as u64, part);
            self.longest = self.longest.max(start.elapsed());
            total += read;
            if read < part.len() / channels {
                break;
            }
        }
        total
    }

    fn read_ahead(&self) -> u64 {
        ahead_for(self.longest, self.rate())
    }
}

fn ahead_for(latency: Duration, rate: u32) -> u64 {
    let seconds = (latency.as_secs_f64() * 8.0).clamp(1.2, 10.0);
    (seconds * f64::from(rate)).ceil() as u64
}

#[test]
fn a_slow_source_gets_more_time_without_growing_past_ten_seconds() {
    assert_eq!(ahead_for(Duration::from_millis(1), 48_000), 57_600);
    assert_eq!(ahead_for(Duration::from_millis(500), 48_000), 192_000);
    assert_eq!(ahead_for(Duration::from_secs(2), 48_000), 480_000);
}

#[test]
fn a_slow_head_reserves_enough_audio_to_cover_a_two_second_stall() {
    let mut source = media::Planar {
        rate: 100,
        channels: vec![vec![0.5; 2_000]],
    };
    let mut head = Head::new(&mut source);
    head.longest = Duration::from_secs(2);
    let info = media::MediaInfo {
        rate: 100,
        source_rate: 100,
        channels: 1,
        frames: 2_000,
    };
    let window = Window::open(info, &mut head, 0, media::Shape::seconds(100));
    let mut scratch = Vec::new();
    window.fill(&mut source, &mut scratch, 2_000);
    window.want(200);
    assert!(window.read(200, 1_200).is_some());
}
