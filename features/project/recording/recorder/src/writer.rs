//! The writer: a thread of its own that takes what the capture put on the
//! rings and writes each track's file. It may run late (a slow disk, a
//! busy machine) by as much as the ring holds ([`crate::Setup::headroom`]);
//! past that the capture writes headers saying frames had no room, and the
//! writer keeps the file in time with silence there. Every file is flushed
//! (its header brought up to date) at least every [`FLUSH_FRAMES`], so a
//! crash mid-take leaves a file readable up to the last flush. A write that
//! fails (a full disk, a folder gone) stops the recording: the capture
//! stops writing, and the stop says why, with what every file holds (up to
//! its last flush) still the recording's.

use std::{
    collections::BTreeMap,
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::Duration,
};

use crate::capture::{Piece, Shared};

/// How often (in frames written) every file is brought up to date on disk.
pub const FLUSH_FRAMES: u64 = 12_000;

/// How long the writer waits for work before looking again.
const NAP: Duration = Duration::from_millis(2);

/// Somewhere a file can be written and moved about in.
pub trait Sink: Write + Seek + Send {}
impl<T: Write + Seek + Send> Sink for T {}

/// Where recordings are written: the disk, or a test's stand-in.
pub trait Files: Send + Sync {
    /// A new file at `path`, refused if it can't be made.
    fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>>;
    /// Whether something is at `path` already.
    fn exists(&self, path: &Path) -> bool;
}

/// The disk.
pub struct Disk;

impl Files for Disk {
    fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>> {
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        Ok(Box::new(io::BufWriter::new(file)))
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
}

/// One file being written: a track's, from one input channel of the
/// recording, or a stereo pair's two (their places in the interleaved
/// frames, left first: the file's channels).
pub(crate) struct Track {
    pub places: Vec<usize>,
    pub path: PathBuf,
    pub wav: hound::WavWriter<Box<dyn Sink>>,
}

/// What the writer is told.
pub(crate) enum ToWriter {
    Begin {
        epoch: u64,
        files: Vec<Track>,
    },
    /// Write out everything for `epoch`, close its files, and say what was
    /// written.
    Finish {
        epoch: u64,
        reply: Sender<Written>,
    },
}

/// A run of frames the timeline played straight through: a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Timeline frame of its first frame.
    pub at: i64,
    pub frames: u64,
}

/// What a finished recording wrote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Written {
    /// The passes, in order: each a run of frames, the files holding them
    /// one after the other.
    pub passes: Vec<Run>,
    /// The MIDI that came, with its input slot, each by how many frames had
    /// been recorded when it did (its place in the files, had it any).
    pub midi: Vec<(i64, u16, [u8; 3])>,
    /// Frames written as silence because the ring had no room.
    pub dropped: u64,
    /// Why writing stopped before the recording did; the passes are what
    /// the files hold.
    pub failed: Option<WriteFailed>,
}

impl Written {
    /// How many frames were recorded before the one on timeline frame `at`,
    /// in the last pass over it.
    fn into_file(&self, at: i64) -> Option<i64> {
        let mut starts = self.passes.iter().map(|pass| pass.frames as i64).sum::<i64>();
        self.passes.iter().rev().find_map(|pass| {
            starts -= pass.frames as i64;
            (pass.at..pass.at + pass.frames as i64).contains(&at).then(|| starts + at - pass.at)
        })
    }

    /// Only the first `frames` frames of it.
    fn cut_to(&mut self, mut frames: u64) {
        for pass in &mut self.passes {
            pass.frames = pass.frames.min(frames);
            frames -= pass.frames;
        }
        self.passes.retain(|pass| pass.frames > 0);
    }
}

/// Why writing failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("writing {path}: {why}")]
pub struct WriteFailed {
    pub path: String,
    pub why: String,
}

struct Session {
    files: Vec<Track>,
    written: Written,
    /// Where the timeline goes on from the last frame, if it goes on.
    next: i64,
    since_flush: u64,
    /// Frames in every file as of the last flush: what can be read back
    /// whatever fails after it.
    flushed: u64,
}

impl Session {
    fn new(files: Vec<Track>) -> Session {
        Session {
            files,
            written: Written::default(),
            next: 0,
            since_flush: 0,
            flushed: 0,
        }
    }

    fn fail(&mut self, path: &Path, why: impl ToString, shared: &Shared) {
        if self.written.failed.is_none() {
            self.written.failed = Some(WriteFailed {
                path: path.display().to_string(),
                why: why.to_string(),
            });
            shared.failed.store(true, Ordering::Release);
        }
    }

    /// `frames` frames from timeline frame `at`, after which it goes on at
    /// `next`.
    fn frames(&mut self, (at, next): (i64, i64), frames: u32, samples: &[f32], channels: usize, shared: &Shared) {
        if self.written.failed.is_some() {
            return;
        }
        // Following a clock a hair off ours, the timeline goes on within a
        // frame of where it was.
        let goes_on = (at - self.next).abs() <= 1;
        match self.written.passes.last_mut() {
            Some(pass) if goes_on => pass.frames += u64::from(frames),
            _ => self.written.passes.push(Run {
                at,
                frames: u64::from(frames),
            }),
        }
        self.next = next;
        let mut failure = None;
        for track in &mut self.files {
            'frames: for frame in 0..frames as usize {
                for place in &track.places {
                    let sample = samples.get(frame * channels + place).copied().unwrap_or(0.0);
                    if let Err(why) = track.wav.write_sample(sample) {
                        failure = Some((track.path.clone(), why));
                        break 'frames;
                    }
                }
            }
            if failure.is_some() {
                break;
            }
        }
        self.since_flush += u64::from(frames);
        if failure.is_none() && self.since_flush >= FLUSH_FRAMES {
            failure = self.flush();
        }
        if let Some((path, why)) = failure {
            self.fail(&path, why, shared);
        }
    }

    fn flush(&mut self) -> Option<(PathBuf, hound::Error)> {
        let failed = self
            .files
            .iter_mut()
            .find_map(|track| track.wav.flush().err().map(|why| (track.path.clone(), why)));
        if failed.is_none() {
            self.since_flush = 0;
            self.flushed = self.written.passes.iter().map(|pass| pass.frames).sum();
        }
        failed
    }

    fn finish(mut self, shared: &Shared) -> Written {
        if self.written.failed.is_none()
            && let Some((path, why)) = self.flush()
        {
            self.fail(&path, why, shared);
        }
        let mut closing = None;
        for track in std::mem::take(&mut self.files) {
            if let Err(why) = track.wav.finalize() {
                closing.get_or_insert((track.path, why));
            }
        }
        if let (None, Some((path, why))) = (&self.written.failed, closing) {
            self.fail(&path, why, shared);
        }
        if self.written.failed.is_some() {
            self.written.cut_to(self.flushed);
        }
        self.written
    }
}

/// Everything waiting on the rings, written in order. A piece of a
/// recording not begun yet reads the messages first: its `Begin` was sent
/// before the capture was armed, so it's there (a `Finish` met on the way
/// waits in `later`).
fn drain(
    samples: &mut rtrb::Consumer<f32>,
    pieces: &mut rtrb::Consumer<Piece>,
    sessions: &mut BTreeMap<u64, Session>,
    scratch: &mut Vec<f32>,
    shared: &Shared,
    told: &Receiver<ToWriter>,
    later: &mut Vec<ToWriter>,
) {
    while let Ok(piece) = pieces.pop() {
        let epoch = match piece {
            Piece::Frames { epoch, .. } | Piece::Midi { epoch, .. } => epoch,
        };
        if !sessions.contains_key(&epoch) {
            while let Ok(message) = told.try_recv() {
                match message {
                    ToWriter::Begin { epoch, files } => {
                        sessions.insert(epoch, Session::new(files));
                    }
                    finish => later.push(finish),
                }
            }
        }
        match piece {
            Piece::Frames {
                epoch,
                at,
                next,
                frames,
                channels,
                dropped,
            } => {
                let channels = usize::from(channels);
                let length = frames as usize * channels;
                scratch.clear();
                if dropped {
                    scratch.resize(length, 0.0);
                } else {
                    // Pushed before their header: they're there.
                    scratch.extend(std::iter::from_fn(|| samples.pop().ok()).take(length));
                }
                if let Some(session) = sessions.get_mut(&epoch) {
                    if dropped {
                        session.written.dropped += u64::from(frames);
                    }
                    session.frames((at, next), frames, scratch, channels, shared);
                }
            }
            Piece::Midi { epoch, at, slot, bytes } => {
                if let Some(session) = sessions.get_mut(&epoch)
                    && let Some(at) = session.written.into_file(at)
                {
                    session.written.midi.push((at, slot, bytes));
                }
            }
        }
    }
}

/// Run the writer until every sender is gone.
pub(crate) fn run(told: Receiver<ToWriter>, mut samples: rtrb::Consumer<f32>, mut pieces: rtrb::Consumer<Piece>, shared: Arc<Shared>) {
    let mut sessions: BTreeMap<u64, Session> = BTreeMap::new();
    let mut scratch: Vec<f32> = Vec::new();
    let mut later: Vec<ToWriter> = Vec::new();
    loop {
        drain(&mut samples, &mut pieces, &mut sessions, &mut scratch, &shared, &told, &mut later);
        let message = match later.pop() {
            Some(message) => message,
            None => match told.recv_timeout(NAP) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        match message {
            ToWriter::Begin { epoch, files } => {
                sessions.insert(epoch, Session::new(files));
            }
            ToWriter::Finish { epoch, reply } => {
                // What the capture wrote before it stopped is on the rings.
                drain(&mut samples, &mut pieces, &mut sessions, &mut scratch, &shared, &told, &mut later);
                let result = sessions
                    .remove(&epoch)
                    .map_or_else(Written::default, |session| session.finish(&shared));
                shared.failed.store(false, Ordering::Release);
                let _ = reply.send(result);
            }
        }
    }
}
