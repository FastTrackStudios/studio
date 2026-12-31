//! A whole show recorded: the inputs and what is played, whatever song is
//! open. It stands beside the graph, not in it: [`ShowTap`] is called once
//! a block by the device's callback with what came in and what goes out,
//! and nothing that's done to a song, a set or the graph reaches it.
//!
//! Each stretch the sound card is there is a *piece*: files of its own,
//! written by a thread of its own as a take's are ([`crate::writer`]), with
//! a log beside them for a crash ([`crate::log`]). When the card goes its
//! piece is closed, and once it's back another begins, as much later in the
//! show as it was gone ([`ShowRecorder::look`]).

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use audio::AudioBuffer;
use show_recording::{Piece, Print, Recorded as RecordedFile, Rolling, SHOW_FILE, Show, Source};
use track::TrackId;

use crate::{
    Recorded, RecorderError,
    capture::{Piece as Header, Rings, Shared},
    left_over,
    log::Log,
    writer::{self, Files, ToWriter, Track, Written},
};

/// How long the writer may be late, seconds of everything recorded.
const HEADROOM: usize = 5;
/// The most channels one piece writes at once.
const MOST: usize = 250;
/// A clock that went on without its sound, up to this many frames, is
/// silence in the piece. Further, the card went, and another piece begins.
const SKIPPED: u64 = 480_000;
/// Held while a show is being recorded in its folder: whoever finds it held
/// doesn't take the show for one cut short.
const HELD: &str = ".recording";

/// Where a channel written comes from.
#[derive(Clone, Copy)]
enum Heard {
    Input(usize),
    Output(usize),
}

/// What the audio thread is given for a piece, made whole beforehand.
struct Plan {
    from: Vec<Heard>,
    rings: Rings,
    count: Arc<Count>,
    /// The clock's frame after the last block.
    next: Option<u64>,
    /// Frames whose header had no room: said with the next.
    owed: u32,
}

/// How far a piece is, for the control side.
struct Count {
    /// The clock at its first frame.
    first: AtomicU64,
    frames: AtomicU64,
    dropped: AtomicU64,
}

impl Default for Count {
    fn default() -> Self {
        Count {
            first: AtomicU64::new(u64::MAX),
            frames: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        }
    }
}

/// The device callback's end.
pub struct ShowTap {
    plans: rtrb::Consumer<Option<Box<Plan>>>,
    plan: Option<Box<Plan>>,
    /// Plans done with: dropped on the control side.
    done: rtrb::Producer<Box<Plan>>,
}

impl ShowTap {
    /// One block of the device: what came in, and what goes out before this
    /// room's own level. Real-time safe.
    pub fn block(&mut self, start: u64, frames: u32, input: &AudioBuffer, out: &AudioBuffer) {
        while let Ok(next) = self.plans.pop() {
            if let Some(old) = std::mem::replace(&mut self.plan, next)
                && let Err(rtrb::PushError::Full(old)) = self.done.push(old)
            {
                // Never freed on this thread. It has room for more than are
                // ever sent between two looks.
                std::mem::forget(old);
            }
        }
        if let Some(plan) = &mut self.plan {
            plan.block(start, frames, input, out);
        }
    }
}

impl Plan {
    fn block(&mut self, start: u64, frames: u32, input: &AudioBuffer, out: &AudioBuffer) {
        match self.next {
            None => self.count.first.store(start, Ordering::Release),
            // The clock went on: so does the piece, and its frames stay the clock's.
            Some(next) if start > next && start - next <= SKIPPED => {
                let skipped = u32::try_from(start - next).unwrap_or(u32::MAX);
                self.say(next, skipped, true);
            }
            Some(_) => {}
        }
        self.next = Some(start + u64::from(frames));
        let wanted = frames as usize * self.from.len();
        let room = self.rings.samples.slots() >= wanted;
        if room && let Ok(chunk) = self.rings.samples.write_chunk_uninit(wanted) {
            let sample = |from: &Heard, frame: usize| {
                let (buffer, channel) = match *from {
                    Heard::Input(channel) => (input, channel),
                    Heard::Output(channel) => (out, channel),
                };
                if channel < buffer.channels() {
                    buffer.channel(channel).get(frame).copied().unwrap_or(0.0)
                } else {
                    0.0
                }
            };
            let from = &self.from;
            chunk.fill_from_iter((0..frames as usize).flat_map(|frame| from.iter().map(move |from| sample(from, frame))));
        }
        self.say(start, frames, !room);
    }

    /// `frames` more of the piece, from `at` of the clock: on the ring, or
    /// none there.
    fn say(&mut self, at: u64, frames: u32, dropped: bool) {
        let channels = self.from.len() as u8;
        let mut header = |at: u64, frames: u32, dropped: bool| {
            let piece = Header::Frames {
                epoch: 1,
                at: at as i64,
                frames,
                channels,
                dropped,
            };
            self.rings.pieces.push(piece).is_ok()
        };
        if self.owed > 0 && header(at.saturating_sub(u64::from(self.owed)), self.owed, true) {
            self.owed = 0;
        }
        // Samples with no header would be the next block's: the ring of
        // headers is longer than any the samples fill.
        if self.owed > 0 || !header(at, frames, dropped) {
            self.owed = self.owed.saturating_add(frames);
        }
        if dropped {
            self.count.dropped.fetch_add(u64::from(frames), Ordering::Relaxed);
        }
        self.count.frames.fetch_add(u64::from(frames), Ordering::Release);
    }
}

/// What starting needs.
pub struct ShowStart<'a> {
    /// The folder the show's own is made in, and what that's called.
    pub folder: &'a Path,
    pub name: &'a str,
    pub set: String,
    pub began: i64,
    /// The show's log.
    pub log: Option<String>,
    /// The sound card's inputs recorded, by channel, and what each is called.
    pub inputs: Vec<(u16, String)>,
    pub prints: Vec<Print>,
    pub depth: recording::Depth,
}

/// A piece being written.
struct Open {
    count: Arc<Count>,
    shared: Arc<Shared>,
    writer: Sender<ToWriter>,
    log: Option<PathBuf>,
}

/// A piece closed, its files not whole yet.
struct Closing {
    piece: usize,
    written: Receiver<Written>,
    log: Option<PathBuf>,
}

struct Recording {
    show: Show,
    folder: PathBuf,
    sources: Vec<(String, Source)>,
    depth: recording::Depth,
    open: Option<Open>,
    closing: Vec<Closing>,
    /// The frames the piece had at the last look, and when they were new.
    seen: (u64, Instant),
    dropped: u64,
    _held: File,
}

/// The control side.
pub struct ShowRecorder {
    rate: u32,
    files: Arc<dyn Files>,
    state: Mutex<State>,
}

struct State {
    plans: rtrb::Producer<Option<Box<Plan>>>,
    done: rtrb::Consumer<Box<Plan>>,
    recording: Option<Recording>,
}

/// A recorder of shows at `rate`, and its end in the device's callback.
pub fn show_recorder(rate: u32, files: Arc<dyn Files>) -> (ShowRecorder, ShowTap) {
    let (plans, taken) = rtrb::RingBuffer::new(16);
    let (done, back) = rtrb::RingBuffer::new(32);
    let recorder = ShowRecorder {
        rate,
        files,
        state: Mutex::new(State {
            plans,
            done: back,
            recording: None,
        }),
    };
    let tap = ShowTap {
        plans: taken,
        plan: None,
        done,
    };
    (recorder, tap)
}

fn at(path: &Path, why: impl ToString) -> RecorderError {
    RecorderError::Create {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

/// `show` written down in its folder, whole or not at all.
fn write_down(folder: &Path, show: &Show) -> Result<(), RecorderError> {
    let (path, partial) = (folder.join(SHOW_FILE), folder.join(".show.partial"));
    let text = serde_json::to_string_pretty(show).expect("our own values serialize");
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|why| at(&path, why))
}

/// A show's file said to be one of its folder's own: a name, not a way out.
fn own_file(folder: &Path, name: &str) -> Option<PathBuf> {
    (Path::new(name).file_name() == Some(name.as_ref())).then(|| folder.join(name))
}

impl ShowRecorder {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Record from the next block on.
    ///
    /// # Errors
    /// One goes on, or its files can't be made: nothing is left of it.
    pub fn start(&self, with: ShowStart<'_>, now: Instant) -> Result<PathBuf, RecorderError> {
        let mut state = self.state();
        if state.recording.is_some() {
            return Err(at(with.folder, "a show is being recorded already"));
        }
        std::fs::create_dir_all(with.folder).map_err(|why| at(with.folder, why))?;
        let folder = (1..)
            .map(|n| match n {
                1 => with.folder.join(with.name),
                n => with.folder.join(format!("{} {n}", with.name)),
            })
            .find(|folder| !folder.exists())
            .expect("some number is free");
        std::fs::create_dir(&folder).map_err(|why| at(&folder, why))?;
        let held = File::create(folder.join(HELD)).map_err(|why| at(&folder, why))?;
        // A drive that locks nothing records all the same.
        let _ = held.try_lock();
        let sources = with
            .inputs
            .into_iter()
            .map(|(channel, name)| (name, Source::Input { channel }))
            .chain(with.prints.into_iter().map(|print| (said(print), Source::Print(print))))
            .collect();
        let mut recording = Recording {
            show: Show {
                set: with.set,
                began: with.began,
                rate: self.rate,
                log: with.log,
                pieces: Vec::new(),
            },
            folder: folder.clone(),
            sources,
            depth: with.depth,
            open: None,
            closing: Vec::new(),
            seen: (0, now),
            dropped: 0,
            _held: held,
        };
        self.begin_piece(&mut state, &mut recording, 0).inspect_err(|_| {
            // Made here a moment ago, with nothing in it yet.
            let _ = std::fs::remove_dir_all(&folder);
        })?;
        state.recording = Some(recording);
        Ok(folder)
    }

    /// A piece from `from` of the show's frames on.
    fn begin_piece(&self, state: &mut State, recording: &mut Recording, from: u64) -> Result<(), RecorderError> {
        let folder = &recording.folder;
        let (mut channels, mut tracks, mut files) = (Vec::new(), Vec::new(), Vec::new());
        for (name, of) in &recording.sources {
            let heard: Vec<Heard> = match *of {
                Source::Input { channel } => vec![Heard::Input(usize::from(channel))],
                Source::Print(Print::House) => vec![Heard::Output(0), Heard::Output(1)],
                Source::Print(Print::Outputs { first, count }) => (first..first.saturating_add(count))
                    .map(|n| Heard::Output(usize::from(n)))
                    .collect(),
            };
            if heard.is_empty() || channels.len() + heard.len() > MOST {
                tracing::warn!(name, "this isn't in the show's recording: too many channels at once");
                continue;
            }
            let file = recording::take_file_name(name, |file| {
                tracks.iter().any(|track: &Track| track.path.ends_with(file)) || self.files.exists(&folder.join(file))
            });
            let path = folder.join(&file);
            let wav = crate::new_file(&*self.files, &path, heard.len() as u16, self.rate, recording.depth)?;
            let places = (channels.len()..channels.len() + heard.len()).collect();
            channels.extend(heard);
            tracks.push(Track { places, path, wav });
            files.push(RecordedFile {
                file,
                name: name.clone(),
                of: of.clone(),
            });
        }
        let recorded = Recorded {
            rate: self.rate,
            audio: files.iter().zip(1..).map(|(file, n)| (TrackId(n), file.file.clone())).collect(),
            ..Recorded::default()
        };
        let log = Log::begin(&*self.files, folder, &recorded)
            .inspect_err(|why| tracing::warn!(%why, "this piece of the show has no log: its files' lengths say what a crash left"))
            .ok();
        let (samples, samples_out) = rtrb::RingBuffer::new((HEADROOM * self.rate as usize * channels.len()).max(1));
        let (pieces, pieces_out) = rtrb::RingBuffer::new(1 << 16);
        let (count, shared) = (Arc::new(Count::default()), Arc::new(Shared::default()));
        let (writer, told) = mpsc::channel();
        let open = Open {
            count: Arc::clone(&count),
            shared: Arc::clone(&shared),
            writer,
            log: log.as_ref().map(|log| log.path.clone()),
        };
        std::thread::Builder::new()
            .name("show writer".into())
            .spawn(move || writer::run(told, samples_out, pieces_out, shared))
            .map_err(|_| RecorderError::WriterGone)?;
        open.writer
            .send(ToWriter::Begin {
                epoch: 1,
                files: tracks,
                log,
            })
            .map_err(|_| RecorderError::WriterGone)?;
        recording.show.pieces.push(Piece {
            at: from,
            clock: None,
            frames: None,
            gaps: Vec::new(),
            files,
        });
        write_down(folder, &recording.show)?;
        let plan = Box::new(Plan {
            from: channels,
            rings: Rings { samples, pieces },
            count,
            next: None,
            owed: 0,
        });
        state.plans.push(Some(plan)).map_err(|_| RecorderError::WriterGone)?;
        recording.open = Some(open);
        Ok(())
    }

    /// End the piece being written: its writer closes its files.
    fn close_piece(state: &mut State, recording: &mut Recording) {
        let Some(open) = recording.open.take() else { return };
        let _ = state.plans.push(None);
        // Till the callback let go of it: it writes no more. One that isn't
        // running (a card that went, an engine that renders) never says so.
        let (mut frames, mut moved) = (open.count.frames.load(Ordering::Acquire), Instant::now());
        while moved.elapsed() < Duration::from_millis(100) {
            if state.done.pop().is_ok_and(|plan| Arc::ptr_eq(&plan.count, &open.count)) {
                break;
            }
            let by_now = open.count.frames.load(Ordering::Acquire);
            if by_now != frames {
                (frames, moved) = (by_now, Instant::now());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        recording.note_first(&open.count);
        recording.seen.0 = open.count.frames.load(Ordering::Acquire);
        recording.dropped += open.count.dropped.load(Ordering::Relaxed);
        let (reply, written) = mpsc::channel();
        let _ = open.writer.send(ToWriter::Finish { epoch: 1, reply });
        recording.closing.push(Closing {
            piece: recording.show.pieces.len() - 1,
            written,
            log: open.log,
        });
    }

    /// Look at the recording, a few times a second: the sound card `lost`
    /// or back. Why it ended, when it did by itself.
    pub fn look(&self, lost: bool, now: Instant) -> Option<String> {
        let mut state = self.state();
        let state = &mut *state;
        while state.done.pop().is_ok() {}
        let mut recording = state.recording.take()?;
        recording.closed(false);
        let mut ended = None;
        if let Some(open) = &recording.open {
            let frames = open.count.frames.load(Ordering::Acquire);
            if frames != recording.seen.0 {
                recording.seen = (frames, now);
            }
            let (count, failed) = (Arc::clone(&open.count), open.shared.failed.load(Ordering::Acquire));
            if recording.note_first(&count) {
                recording.write_down();
            }
            if failed {
                ended = Some("its files can't be written".to_string());
            } else if lost {
                Self::close_piece(state, &mut recording);
                recording.write_down();
            }
        } else if !lost {
            // As much later as the card was silent.
            let gone = now.saturating_duration_since(recording.seen.1).as_secs_f64();
            let last = recording.show.pieces.last().map_or(0, |piece| piece.at) + recording.seen.0;
            let from = last + (gone * f64::from(self.rate)) as u64;
            let begun = self.begin_piece(state, &mut recording, from);
            recording.seen = (0, now);
            ended = begun.err().map(|why| why.to_string());
        }
        state.recording = Some(recording);
        let ended = ended?;
        // Why its files stopped says more than that they did.
        Some(self.end(state).err().map_or(ended, |why| why.to_string()))
    }

    /// End it: every file whole. Its folder, or why its files aren't.
    fn end(&self, state: &mut State) -> Result<PathBuf, RecorderError> {
        let mut recording = state.recording.take().ok_or(RecorderError::WriterGone)?;
        Self::close_piece(state, &mut recording);
        let failed = recording.closed(true);
        recording.write_down();
        match failed {
            Some(why) => Err(why),
            None => Ok(recording.folder),
        }
    }

    /// End it. Its folder; none when none was going on.
    ///
    /// # Errors
    /// Its files couldn't be written to the end: they hold what they could.
    pub fn stop(&self) -> Option<Result<PathBuf, RecorderError>> {
        let mut state = self.state();
        state.recording.is_some().then(|| self.end(&mut state))
    }

    /// The recording going on.
    pub fn rolling(&self) -> Option<Rolling> {
        let state = self.state();
        let recording = state.recording.as_ref()?;
        let open = recording.open.as_ref().map(|open| &open.count);
        let into = open.map_or(recording.seen.0, |count| count.frames.load(Ordering::Acquire));
        let frames = recording.show.pieces.last().map_or(0, |piece| piece.at) + into;
        let written = |of: &Source| match of {
            Source::Input { .. } => 1,
            Source::Print(Print::House) => 2,
            Source::Print(Print::Outputs { count, .. }) => u64::from(*count),
        };
        Some(Rolling {
            folder: recording.folder.display().to_string(),
            began: recording.show.began,
            seconds: frames / u64::from(self.rate.max(1)),
            channels: recording.sources.iter().map(|(_, of)| written(of)).sum(),
            waits: open.is_none(),
            dropped: recording.dropped + open.map_or(0, |count| count.dropped.load(Ordering::Relaxed)),
        })
    }
}

/// The program ending ends it whole.
impl Drop for ShowRecorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Recording {
    /// The clock at the piece's first frame, once it came. Whether it's new.
    fn note_first(&mut self, count: &Count) -> bool {
        let first = count.first.load(Ordering::Acquire);
        let Some(piece) = self.show.pieces.last_mut() else { return false };
        let new = piece.clock.is_none() && first != u64::MAX;
        if new {
            piece.clock = Some(first);
        }
        new
    }

    /// The pieces whose files are whole by now, said so; with `wait`, all of
    /// them. Why one's aren't.
    fn closed(&mut self, wait: bool) -> Option<RecorderError> {
        let (mut left, mut failed, mut new) = (Vec::new(), None, false);
        for closing in std::mem::take(&mut self.closing) {
            let written = if wait {
                closing.written.recv().ok()
            } else {
                match closing.written.try_recv() {
                    Ok(written) => Some(written),
                    Err(TryRecvError::Empty) => {
                        left.push(closing);
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => None,
                }
            };
            let Some(written) = written else {
                failed = Some(RecorderError::WriterGone);
                continue;
            };
            new = true;
            let piece = &mut self.show.pieces[closing.piece];
            piece.frames = Some(written.passes_on_disk().iter().map(|run| run.frames).sum());
            piece.gaps = written.gaps;
            if let Some(why) = written.failed {
                failed = Some(at(Path::new(&why.0.path), why.0.why));
            }
            if let Some(log) = closing.log {
                let _ = std::fs::remove_file(log);
            }
        }
        self.closing = left;
        if new {
            self.write_down();
        }
        failed
    }

    fn write_down(&self) {
        if let Err(why) = write_down(&self.folder, &self.show) {
            tracing::warn!(%why, "the show's recording can't be written down: its files are whole");
        }
    }
}

/// What a print is called.
fn said(print: Print) -> String {
    match print {
        Print::House => "House".into(),
        Print::Outputs { first, count: 1 } => format!("Output {}", first + 1),
        Print::Outputs { first, count } => format!("Outputs {}-{}", first + 1, u32::from(first) + u32::from(count)),
    }
}

/// The show recorded in `folder`: one the program ended in the middle of is
/// put right first, every file as long as what was whole on the disk.
///
/// # Errors
/// There is none, it doesn't read, or it's being recorded now.
pub fn read_show(folder: &Path) -> Result<Show, RecorderError> {
    let path = folder.join(SHOW_FILE);
    let text = std::fs::read_to_string(&path).map_err(|why| at(&path, why))?;
    let mut show: Show = serde_json::from_str(&text).map_err(|why| at(&path, why))?;
    if !show.cut_short() {
        return Ok(show);
    }
    let held = File::options().read(true).write(true).open(folder.join(HELD));
    if let Ok(held) = &held
        && matches!(held.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        return Err(at(folder, "it's being recorded now"));
    }
    let logs = left_over(folder);
    for piece in show.pieces.iter_mut().filter(|piece| piece.frames.is_none()) {
        let of_it = |log: &&crate::LeftOver| log.recorded.audio.first().map(|(_, file)| file) == piece.files.first().map(|file| &file.file);
        let log = logs.iter().find(of_it);
        let whole = log.map(|log| log.whole);
        let mut shortest = u64::MAX;
        for file in &piece.files {
            let file = own_file(folder, &file.file).ok_or_else(|| at(folder, "a file it names isn't one of its own"))?;
            if let Some(whole) = whole {
                audio_files::wave::recover_take(&file, whole, show.rate).map_err(|why| at(&file, why))?;
            }
            let length = audio_files::wave::Reader::open(&file).map_or(0, |wave| u64::from(wave.duration()));
            shortest = shortest.min(length);
        }
        piece.frames = Some(whole.unwrap_or(shortest).min(shortest));
        if let Some(log) = log {
            piece.gaps.clone_from(&log.written.gaps);
            piece.clock = piece.clock.or(log.written.passes.first().map(|pass| pass.at as u64));
        }
    }
    write_down(folder, &show)?;
    for log in logs.iter().filter_map(|log| log.recorded.log.as_ref()) {
        let _ = std::fs::remove_file(log);
    }
    Ok(show)
}
