//! The writer: a thread of its own that takes what the capture put on the
//! rings and writes each track's file. It may run late (a slow disk, a
//! busy machine) by as much as the ring holds ([`crate::Setup::headroom`]);
//! past that the capture writes headers saying frames had no room, and the
//! writer keeps the file in time with silence there. Every file is flushed
//! (its header brought up to date) at least every [`FLUSH_FRAMES`], so a
//! crash mid-take leaves a file readable up to the last flush, and beside
//! the files is a log of what they are ([`crate::log`]), so the takes can
//! still be put in the song. A write that fails (a full disk, a folder
//! gone) stops the recording: the capture stops writing, and the stop gives
//! what was whole on disk before it, and says why.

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

use crate::{
    capture::{PULL, Piece, Shared},
    log::Log,
};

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
    pub wav: audio_files::wave::Writer<Box<dyn Sink>>,
}

/// What the writer is told.
pub(crate) enum ToWriter {
    Begin {
        epoch: u64,
        files: Vec<Track>,
        log: Option<Log>,
    },
    /// Write out everything for `epoch`, close its files, and say what was
    /// written.
    Finish {
        epoch: u64,
        reply: Sender<Written>,
    },
}

/// A run of frames the timeline played straight through: a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    /// File-relative runs, append-only so a checkpoint only logs new ones.
    pub gaps: Vec<(u64, u64)>,
    /// Why writing the files stopped, and how many frames of every one are
    /// whole on disk: the passes may go on past them (the MIDI does).
    pub failed: Option<(WriteFailed, u64)>,
}

impl Written {
    /// How many frames were recorded before the one on timeline frame `at`,
    /// in the last pass over it.
    fn into_file(&self, at: i64) -> Option<i64> {
        let mut starts = self.passes.iter().map(|pass| pass.frames as i64).sum::<i64>();
        self.passes.iter().enumerate().rev().find_map(|(n, pass)| {
            let frames = pass.frames as i64;
            starts -= frames;
            // The pass under way, pulled to a clock it follows, is a little
            // further on the timeline than it's long.
            let pulled = if n + 1 == self.passes.len() {
                (pass.frames as f64 * PULL) as i64
            } else {
                0
            };
            (pass.at..pass.at + frames + pulled)
                .contains(&at)
                .then(|| starts + (at - pass.at).min(frames - 1))
        })
    }

    /// The passes as far as the files hold them.
    pub fn passes_on_disk(&self) -> Vec<Run> {
        let mut left = self.failed.as_ref().map_or(u64::MAX, |(_, whole)| *whole);
        self.passes
            .iter()
            .map_while(|run| {
                let frames = run.frames.min(left);
                left -= frames;
                (frames > 0).then_some(Run { frames, ..*run })
            })
            .collect()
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
    log: Option<Log>,
    written: Written,
    since_flush: u64,
    /// Where the last block written ended on the timeline.
    last_end: Option<i64>,
    last_frames: u32,
    /// Frames of every file, and those of them whole on disk.
    frames: u64,
    flushed: u64,
}

impl Session {
    fn new(files: Vec<Track>, log: Option<Log>) -> Session {
        Session {
            files,
            log,
            written: Written::default(),
            since_flush: 0,
            last_end: None,
            last_frames: 0,
            frames: 0,
            flushed: 0,
        }
    }

    fn fail(&mut self, path: &Path, why: impl ToString, shared: &Shared) {
        if self.written.failed.is_none() {
            let failed = WriteFailed {
                path: path.display().to_string(),
                why: why.to_string(),
            };
            self.written.failed = Some((failed, self.flushed));
            shared.failed.store(true, Ordering::Release);
        }
    }

    fn frames(&mut self, at: i64, frames: u32, samples: &[f32], channels: usize, shared: &Shared) {
        // Pulled to a clock it follows, a block starts a few samples off
        // where the last ended: the same pass. A jump is further.
        let near = (f64::from(frames.max(self.last_frames)) * PULL) as u64 + 1;
        self.last_frames = frames;
        match self.written.passes.last_mut() {
            Some(pass) if self.last_end.is_some_and(|end| end.abs_diff(at) <= near) => pass.frames += u64::from(frames),
            _ => self.written.passes.push(Run {
                at,
                frames: u64::from(frames),
            }),
        }
        self.last_end = Some(at + i64::from(frames));
        self.since_flush += u64::from(frames);
        let due = self.since_flush >= FLUSH_FRAMES;
        if self.written.failed.is_some() {
            // The MIDI goes on: it's in the log, not the files.
            if due {
                self.since_flush = 0;
                self.note();
            }
            return;
        }
        let mut failure = None;
        for track in &mut self.files {
            'frames: for frame in 0..frames as usize {
                for place in &track.places {
                    let sample = samples.get(frame * channels + place).copied().unwrap_or(0.0);
                    if let Err(why) = track.wav.write_input(sample) {
                        failure = Some((track.path.clone(), why));
                        break 'frames;
                    }
                }
            }
            if failure.is_some() {
                break;
            }
        }
        if failure.is_none() {
            self.frames += u64::from(frames);
            if due {
                self.since_flush = 0;
                failure = self.flush();
            }
        }
        if let Some((path, why)) = failure {
            self.fail(&path, why, shared);
        }
    }

    /// Every file, then the log of them, brought up to date.
    fn flush(&mut self) -> Option<(PathBuf, hound::Error)> {
        let failed = self
            .files
            .iter_mut()
            .find_map(|track| track.wav.flush().err().map(|why| (track.path.clone(), why)));
        if failed.is_none() {
            self.flushed = self.frames;
            self.note();
        }
        failed
    }

    /// The log brought up to date. It's only there for a crash: one that
    /// can't be written never stops the recording.
    fn note(&mut self) {
        if let Some(log) = &mut self.log
            && let Err(why) = log.note(&self.written, self.flushed)
        {
            tracing::warn!(%why, "the recording's log can't be written: a crash now would leave its takes to be found by hand");
            self.log = None;
        }
    }

    fn finish(mut self, shared: &Shared) -> Written {
        if self.written.failed.is_none()
            && let Some((path, why)) = self.flush()
        {
            self.fail(&path, why, shared);
        }
        // BWF v0. The first pass anchors the continuous file. Subsequent
        // loop positions and latency compensation belong to the take log.
        let mut bext = [0u8; 610];
        bext[..4].copy_from_slice(b"bext");
        bext[4..8].copy_from_slice(&602u32.to_le_bytes());
        let first = self.written.passes.first().map_or(0, |run| run.at.max(0) as u64);
        bext[346..354].copy_from_slice(&first.to_le_bytes());
        let chunks: &[u8] = if self.written.failed.is_none() { &bext } else { &[] };
        let mut closing = None;
        for track in std::mem::take(&mut self.files) {
            if let Err(why) = track.wav.finish_with(chunks) {
                closing.get_or_insert((track.path, why));
            }
        }
        if let Some((path, why)) = closing {
            self.fail(&path, why, shared);
        }
        self.note();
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
                    ToWriter::Begin { epoch, files, log } => {
                        sessions.insert(epoch, Session::new(files, log));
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
                        session.written.gaps.push((session.frames, u64::from(frames)));
                        session.written.dropped += u64::from(frames);
                    }
                    session.frames(at, frames, scratch, channels, shared);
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
            None if sessions.is_empty() => match told.recv() {
                Ok(message) => message,
                Err(_) => return,
            },
            None => match told.recv_timeout(NAP) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        match message {
            ToWriter::Begin { epoch, files, log } => {
                sessions.insert(epoch, Session::new(files, log));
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

/// Exercise the real disk writer without a sound card or hours of wall time.
#[test]
#[ignore = "writes 4 GiB, run on a scratch volume with ffprobe"]
fn large_take_after_kill() {
    use std::{
        io::{BufRead, Write},
        process::{Command, Stdio},
    };
    const BLOCK: usize = 65536;
    const END: u64 = (1 << 30) + BLOCK as u64;
    let signal = |i: u64| (i % 65521) as f32 / 65536.;
    if let Some(folder) = std::env::var_os("SESSION_LARGE_TAKE_CHILD") {
        let folder = PathBuf::from(folder);
        let path = folder.join("take.wav");
        let id = track::TrackId(1);
        let recorded = crate::Recorded {
            rate: 48000,
            audio: vec![(id, "take.wav".into())],
            midi: vec![],
            tracks: vec![(id, "Test".into())],
            compensation: Default::default(),
            elsewhere: None,
            folder: folder.clone(),
            log: None,
        };
        let log = Log::begin(&Disk, &folder, &recorded).unwrap();
        let wav = audio_files::wave::Writer::new(
            Disk.create(&path).unwrap(),
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        let mut session = Session::new(
            vec![Track {
                places: vec![0],
                path,
                wav,
            }],
            Some(log),
        );
        let shared = Shared::default();
        let mut samples = vec![0.; BLOCK];
        for at in (0..END).step_by(BLOCK) {
            for (i, s) in samples.iter_mut().enumerate() {
                *s = signal(at + i as u64)
            }
            session.frames(at as i64, BLOCK as u32, &samples, 1, &shared);
            assert_eq!(session.flushed, at + BLOCK as u64);
        }
        println!("checkpoint complete");
        std::io::stdout().flush().unwrap();
        std::io::stdin().read_line(&mut String::new()).unwrap();
        panic!("parent did not kill writer");
    }
    let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["large_take_after_kill", "--ignored", "--nocapture"])
        .env("SESSION_LARGE_TAKE_CHILD", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(
        std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .any(|line| line.unwrap().contains("checkpoint complete"))
    );
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let left = crate::left_over(dir.path()).pop().unwrap();
    let done = crate::tests::recorder::placed(left, dir.path()).unwrap();
    assert_eq!((done.takes[0].length * 48000.).round() as u64, END);
    let path = dir.path().join("take.wav");
    assert!(
        Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,duration_ts,sample_rate"])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let mut reader = audio_files::wave::Reader::open(&path).unwrap();
    assert_eq!(reader.duration(), END);
    let at = END - 2 * BLOCK as u64;
    reader.seek(at).unwrap();
    let mut samples = reader.samples::<f32>();
    for i in at..END {
        assert_eq!(samples.next().unwrap().unwrap(), signal(i))
    }
    assert!(samples.next().is_none());
    println!(
        "{} bytes, {} frames recovered, {} exact samples",
        path.metadata().unwrap().len(),
        END,
        END - at
    );
}
