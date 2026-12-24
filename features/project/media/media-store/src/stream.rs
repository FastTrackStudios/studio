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
    fs::File,
    io::BufReader,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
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
/// whole: the same samples.
pub struct WavFrames {
    reader: hound::WavReader<BufReader<File>>,
    spec: hound::WavSpec,
    frames: u64,
}

impl WavFrames {
    pub fn open(path: &Path) -> Result<WavFrames, hound::Error> {
        let reader = hound::WavReader::open(path)?;
        let spec = reader.spec();
        let frames = u64::from(reader.duration());
        Ok(WavFrames { reader, spec, frames })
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

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let channels = self.channels();
        let count = (into.len() / channels).min(self.frames.saturating_sub(from) as usize);
        let Ok(at) = u32::try_from(from) else { return 0 };
        if count == 0 || self.reader.seek(at).is_err() {
            return 0;
        }
        let wanted = count * channels;
        let read = match self.spec.sample_format {
            hound::SampleFormat::Float => fill(self.reader.samples::<f32>().map(|sample| sample.ok()), &mut into[..wanted]),
            hound::SampleFormat::Int => {
                let full_scale = (1_i64 << (self.spec.bits_per_sample - 1)) as f32;
                fill(
                    self.reader
                        .samples::<i32>()
                        .map(|sample| sample.ok().map(|sample| sample as f32 / full_scale)),
                    &mut into[..wanted],
                )
            }
        };
        read / channels
    }
}

/// `into` from `samples` until either ends or one fails; how many.
fn fill(samples: impl Iterator<Item = Option<f32>>, into: &mut [f32]) -> usize {
    let mut count = 0;
    for (into, sample) in into.iter_mut().zip(samples) {
        let Some(sample) = sample else { break };
        *into = sample;
        count += 1;
    }
    count
}
