//! The writer: a thread of its own that takes what the capture put on the
//! rings and writes each track's file. It may run late (a slow disk, a
//! busy machine) by as much as the ring holds ([`crate::Setup::headroom`]);
//! past that the capture writes headers saying frames had no room, and the
//! writer keeps the file in time with silence there. Every file is flushed
//! (its header brought up to date) at least every [`FLUSH_FRAMES`], so a
//! crash mid-take leaves a file readable up to the last flush. A write that
//! fails (a full disk, a folder gone) stops the recording: the capture
//! stops writing, and the stop says why.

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

use crate::capture::{PULL, Piece, Shared};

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
    /// The MIDI that came, on its timeline frames, with its input slot.
    pub midi: Vec<(i64, u16, [u8; 3])>,
    /// Frames written as silence because the ring had no room.
    pub dropped: u64,
    /// Why writing stopped before the recording did: what's above is what
    /// came until then.
    pub failed: Option<WriteFailed>,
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
    since_flush: u64,
    /// Where the last block written ended on the timeline.
    last_end: Option<i64>,
}

impl Session {
    fn new(files: Vec<Track>) -> Session {
        Session {
            files,
            written: Written::default(),
            since_flush: 0,
            last_end: None,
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

    fn frames(&mut self, at: i64, frames: u32, samples: &[f32], channels: usize, shared: &Shared) {
        if self.written.failed.is_some() {
            return;
        }
        // Pulled to a clock it follows, a block starts a sample or two off
        // where the last ended: the same pass. A jump is further.
        let near = (f64::from(frames) * PULL) as u64 + 1;
        match self.written.passes.last_mut() {
            Some(pass) if self.last_end.is_some_and(|end| end.abs_diff(at) <= near) => pass.frames += u64::from(frames),
            _ => self.written.passes.push(Run {
                at,
                frames: u64::from(frames),
            }),
        }
        self.last_end = Some(at + i64::from(frames));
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
            self.since_flush = 0;
            failure = self.flush();
        }
        if let Some((path, why)) = failure {
            self.fail(&path, why, shared);
        }
    }

    fn flush(&mut self) -> Option<(PathBuf, hound::Error)> {
        self.files
            .iter_mut()
            .find_map(|track| track.wav.flush().err().map(|why| (track.path.clone(), why)))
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
                    session.frames(at, frames, scratch, channels, shared);
                }
            }
            Piece::Midi { epoch, at, slot, bytes } => {
                if let Some(session) = sessions.get_mut(&epoch) {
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
