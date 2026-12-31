//! The recorder: what `recording` says a recording is, done. Only an
//! assembly depends on it.
//!
//! Three parts, made together by [`recorder`]:
//! - [`InputTap`], for the device callback: each block's input onto a
//!   lock-free ring before the graph runs (the graph has no input node yet).
//! - [`Capture`], a processor the assembly puts in the graph after the
//!   transport: while armed, every frame whose playhead is in the
//!   recording's window goes onto the writer's rings; and the inputs the
//!   monitoring hears go out of its `monitor` port. It never allocates,
//!   locks, waits or touches a file.
//! - [`Recorder`], the control side: [`start`](Recorder::start) checks the
//!   start with the contract (`recording::Recorder`), makes each armed
//!   track's file (`<track>-NN.wav`, 24-bit PCM or 32-bit float, in the media
//!   folder: `recording::take_file_name`) and arms the capture;
//!   [`stop`](Recorder::stop) disarms it, has the writer close the files,
//!   and returns the takes (`recording::Finished::takes`, moved earlier by
//!   the [`recording::Compensation`]) placed on lanes by the take-lane
//!   policy (`recording::Take::place`) as ordinary item and lane actions,
//!   one step for the project. A MIDI-armed track's take is a MIDI item,
//!   or edits of the one playing there ([`recording::MidiMerge`]).
//!
//! Every MIDI message is kept for a while though nothing records it
//! ([`HEARD_FOR`]): [`Recorder::capture_recent`] puts what was just played
//! in the song, and [`Recorder::live_notes`] is what's being played now.
//! The armed inputs' audio is too, for as long as it's asked to be
//! ([`Recorder::keep_before`]): [`Recorder::capture_audio`].
//!
//! The writer runs on a thread of its own (`writer`): how late it may run
//! is the ring's length, [`Setup::headroom`]; past that frames are written
//! as silence and counted in [`Done::dropped`], never hidden.
//!
//! A whole show, whatever song is open, is [`show`]'s.
//!
//! A recording never stopped (a crash) leaves its files and a log of them
//! in its folder: [`left_over`] finds it, and places its takes as the stop
//! would have.

mod before;
mod capture;
mod heard;
mod log;
mod merge;
mod notes;
pub mod show;
pub mod writer;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::Ordering,
        mpsc::{self, Sender},
    },
    time::{Duration, Instant},
};

use architect::rt::CommandSender;
use comping::{CompId, Comping, CompingAction, LaneId};
use item::{Item, ItemAction, ItemId, KindData};
use midi_item::{MidiItem, MidiItemAction};
use mixer::{Input, MidiPort, Monitoring};
use recording::{
    Compensation, Finished, InputQuantize, LanePolicy, MidiMerge, Pass, RecorderAction, RecorderContext, RecorderStep, RecordingError,
    RecordingSettings, Take,
};
use tempo_map::TempoMap;
use track::TrackId;

pub use crate::{
    before::{CaptureContext, MOST_BEFORE},
    capture::{Capture, InputTap, MAX_CHANNELS, MAX_MONITORED},
    heard::{Captured, HEARD_FOR},
    log::{LeftOver, left_over},
    writer::{Disk, Files, Sink, WriteFailed, Written},
};
use crate::{
    capture::{Command, Monitor, Plan, Shared, tap},
    writer::{ToWriter, Track},
};

/// What the recorder is made for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setup {
    pub rate: u32,
    /// The device's input channels.
    pub inputs: u16,
    pub block_frames: u32,
    /// How long the writer may fall behind before frames have no room, in
    /// seconds of every input recording at once.
    pub headroom: f64,
}

/// The MIDI arriving for the recorder: push each message with the device
/// clock's frame it came on and the input slot it came in on (the MIDI
/// ports'). Real-time safe; false (and counted lost when recording) if
/// there's no room.
pub struct MidiIn(rtrb::Producer<(u64, u16, [u8; 3])>);

impl MidiIn {
    pub fn push(&mut self, frame: u64, slot: u16, bytes: [u8; 3]) -> bool {
        self.0.push((frame, slot, bytes)).is_ok()
    }
}

/// Make the three parts.
pub fn recorder(setup: Setup, files: Arc<dyn Files>) -> (Recorder, Capture, InputTap, MidiIn) {
    let shared = Arc::new(Shared::default());
    let capacity = ((setup.headroom * f64::from(setup.rate)) as usize * usize::from(setup.inputs.max(1))).max(1);
    let (supply, receive) = rtrb::RingBuffer::new(1);
    let (commands, receiver) = architect::rt::commands(64);
    let (input_tap, tap_out) = tap(setup.inputs, setup.block_frames);
    let (midi_in, midi_out) = rtrb::RingBuffer::new(4096);
    let (heard, heard_out) = rtrb::RingBuffer::new(4096);
    let (before, listens) = before::before(setup.rate);
    let (writer, told) = mpsc::channel();
    let capture = Capture {
        heard,
        before: listens,
        commands: receiver,
        tap: tap_out,
        midi: midi_out,
        input: audio::AudioBuffer::new(setup.inputs, setup.block_frames),
        receive,
        rings: None,
        shared: Arc::clone(&shared),
        plan: None,
        cut: None,
        monitors: [Monitor::default(); MAX_MONITORED],
        monitored: 0,
        follow: transport::Follow::default(),
        runs: [None; 8],
        capacity,
    };
    let recorder = Recorder {
        setup,
        files,
        shared,
        commands,
        writer,
        first: Mutex::new(Some(First { told, supply, capacity })),
        state: Mutex::new(State::Idle),
        epoch: Mutex::new(0),
        heard: Mutex::new(heard::Log::new(heard_out, setup.rate)),
        before: Mutex::new(before),
    };
    (recorder, capture, input_tap, MidiIn(midi_in))
}

/// A track armed to record: what it's called (its file is named after it)
/// and what it listens to.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Armed {
    pub track: TrackId,
    pub name: String,
    pub input: Input,
    /// Its MIDI device's port, where the track keeps one, and the input
    /// slot that device is open on as the recording starts (none while it
    /// isn't there): what the take is of, whatever is unplugged, or chosen
    /// on the track, before it stops.
    pub port: Option<MidiPort>,
    pub midi_slot: Option<u16>,
}

/// What starting needs.
pub struct StartContext<'a> {
    pub settings: &'a RecordingSettings,
    /// The armed tracks, in track order.
    pub armed: Vec<Armed>,
    /// Where the transport is, in seconds.
    pub at: f64,
    /// How long a measure is there, for the pre-roll.
    pub measure_seconds: f64,
    /// Where the files go: the media folder.
    pub folder: &'a Path,
    /// The song's own folder, where the log of the recording is kept while
    /// it runs: found there, its takes are that song's. None for a song
    /// with no folder, which nothing could put them back in.
    pub song: Option<&'a Path>,
    /// The media the song names, wherever it is: a take is never given the
    /// name of one, though it isn't on this disk (somebody else's take not
    /// here yet, or a disk that's away).
    pub named: &'a [String],
    /// As known now, for a recording that never stops.
    pub compensation: Compensation,
}

/// A new file at `path` for `channels` channels at `rate`.
pub(crate) fn new_file(
    files: &dyn Files,
    path: &Path,
    channels: u16,
    rate: u32,
    depth: recording::Depth,
) -> Result<audio_files::wave::Writer<Box<dyn Sink>>, RecorderError> {
    let refused = |why: String| RecorderError::Create {
        path: path.display().to_string(),
        why,
    };
    let sink = files.create(path).map_err(|why| refused(why.to_string()))?;
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: depth.bits(),
        sample_format: match depth {
            recording::Depth::Pcm16 | recording::Depth::Pcm24 => hound::SampleFormat::Int,
            recording::Depth::Float32 => hound::SampleFormat::Float,
        },
    };
    audio_files::wave::Writer::new(sink, spec).map_err(|why| refused(why.to_string()))
}

/// The name of the file at `path`, whichever system's path it is.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// What stopping needs to place the takes.
pub struct StopContext<'a> {
    /// The media folder of the song the takes go in: a file elsewhere is
    /// named by its whole path.
    pub folder: &'a Path,
    pub compensation: Compensation,
    pub policy: LanePolicy,
    /// A track's lanes, and what's on its track now.
    pub lanes: &'a dyn Fn(TrackId) -> Comping,
    pub items: &'a dyn Fn(TrackId) -> Vec<Item>,
    /// Fresh ids no one has used.
    pub next_item: &'a mut dyn FnMut() -> ItemId,
    pub next_lane: &'a mut dyn FnMut() -> LaneId,
    pub next_comp: &'a mut dyn FnMut() -> CompId,
    /// The project's: what a MIDI take's notes are counted in.
    pub tempo: &'a TempoMap,
    /// Where MIDI goes, and the grid it's moved to.
    pub midi_merge: MidiMerge,
    pub input_quantize: Option<InputQuantize>,
    /// The input slot a MIDI device (the mixer's number, and the port kept
    /// beside it) came to be open on, for one that wasn't there when the
    /// recording started ([`Armed::midi_slot`]): a track naming a device
    /// records that slot only.
    pub midi_slot: &'a dyn Fn(u8, Option<&MidiPort>) -> Option<u16>,
}

/// One action a finished recording leaves, in order: a lane added or
/// chosen on a track, an item, or an edit of the MIDI item recorded into.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum TakeAction {
    Lanes { track: TrackId, action: CompingAction },
    Item(ItemAction),
    Midi(MidiItemAction),
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// Every take, as the contract made them.
    pub takes: Vec<Take>,
    /// The project's step: lanes and items, in order.
    pub actions: Vec<TakeAction>,
    /// The files written, by media id (relative to the song's media folder).
    pub media: Vec<String>,
    /// Frames written as silence because the writer fell behind.
    pub dropped: u64,
    /// Frames (or MIDI messages) lost outright: no room even to say so.
    pub lost: u64,
    /// The most frames that waited for the writer at once.
    pub high_water: u64,
    /// The tracks that recorded, called as they were when it started.
    pub tracks: Vec<(TrackId, String)>,
    /// Why writing the files stopped before the recording did. The takes
    /// are what was whole on disk by then; the MIDI is all of it.
    pub failed: Option<WriteFailed>,
    /// The log kept for a crash: remove it ([`Done::placed`]) once the
    /// takes are in the song.
    log: Option<PathBuf>,
}

impl Done {
    /// This and `other` as one step: `other` placed with this one's in.
    #[must_use]
    pub fn with(mut self, other: Done) -> Done {
        self.takes.extend(other.takes);
        self.actions.extend(other.actions);
        self.media.extend(other.media);
        self.tracks.extend(other.tracks);
        (self.dropped, self.lost) = (self.dropped + other.dropped, self.lost + other.lost);
        self.failed = self.failed.or(other.failed);
        self
    }

    /// The takes are in the song, and the song is on disk: the log kept in
    /// case they never got there goes.
    pub fn placed(&self) {
        if let Some(log) = &self.log
            && let Err(why) = std::fs::remove_file(log)
            && why.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%why, log = %log.display(), "the recording's log stays: its takes are in the song");
        }
    }
}

impl From<RecorderError> for RecordingError {
    /// As the contract says it: a file that couldn't be made or written is
    /// `Write`, with its path.
    fn from(why: RecorderError) -> RecordingError {
        match why {
            RecorderError::Refused(why) => why,
            RecorderError::Create { path, why } => RecordingError::Write { path, why },
            RecorderError::WriterGone => RecordingError::NoRecorder {
                why: "its writer has stopped".into(),
            },
        }
    }
}

/// Why the recorder refused, or a recording failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RecorderError {
    #[error(transparent)]
    Refused(#[from] RecordingError),
    #[error("{path} couldn't be made: {why}")]
    Create { path: String, why: String },
    #[error("the recorder's writer has stopped")]
    WriterGone,
}

enum State {
    Idle,
    Recording {
        recording: recording::InProgress,
        epoch: u64,
        recorded: Box<Recorded>,
        cut: Option<Cut>,
    },
}

/// A recording cut before it's stopped ([`Recorder::cut`]).
#[derive(Clone, Copy)]
struct Cut {
    /// Still going on till the frame it's cut at, or till this at the
    /// latest (a device that stopped never gets there).
    lasts: Option<Instant>,
}

/// What a recording is of.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Recorded {
    rate: u32,
    /// Each audio track and its file.
    audio: Vec<(TrackId, String)>,
    midi: Vec<Armed>,
    /// Every track, called as it was.
    tracks: Vec<(TrackId, String)>,
    compensation: Compensation,
    /// Its files' folder, when that isn't the one its log is in.
    elsewhere: Option<PathBuf>,
    /// Its files' folder, and its log's file.
    #[serde(skip)]
    folder: PathBuf,
    #[serde(skip)]
    log: Option<PathBuf>,
}

/// Keep monitoring independent of disk capture. Only a successful first
/// recording needs the full safety margin and a writer. Later takes reuse
/// the rings, including an offline stop whose final block has yet to run.
struct First {
    told: mpsc::Receiver<ToWriter>,
    supply: rtrb::Producer<capture::Rings>,
    capacity: usize,
}

/// The control side.
pub struct Recorder {
    first: Mutex<Option<First>>,
    setup: Setup,
    files: Arc<dyn Files>,
    shared: Arc<Shared>,
    commands: CommandSender<Command>,
    writer: Sender<ToWriter>,
    state: Mutex<State>,
    epoch: Mutex<u64>,
    /// Lately played, whether recorded or not.
    heard: Mutex<heard::Log>,
    before: Mutex<before::Before>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The longest a cut waits for its frame: more than a song is rolled into
/// ahead of the one before it ending.
const CUT_WITHIN: Duration = Duration::from_secs(3);

/// `path` from the root, however it was given.
fn whole(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// What the capture stores when it has applied an arm (even) or a disarm (odd).
const fn armed_mark(epoch: u64) -> u64 {
    epoch * 2
}

const fn disarmed_mark(epoch: u64) -> u64 {
    epoch * 2 + 1
}

impl Recorder {
    /// The contract's view: idle, or what's under way.
    pub fn state(&self) -> recording::Recorder {
        match &*lock(&self.state) {
            State::Idle => recording::Recorder::Idle,
            State::Recording { recording, .. } => recording::Recorder::Recording {
                recording: recording.clone(),
            },
        }
    }

    /// How each input is heard: `(input channel, monitoring)` of each armed
    /// track listening to one. Real-time side takes it at the next block.
    pub fn monitor(&self, inputs: &[(u32, Monitoring)]) {
        let mut monitors = [Monitor::default(); MAX_MONITORED];
        let mut count = 0;
        for (channel, monitoring) in inputs.iter().take(MAX_MONITORED) {
            monitors[count] = Monitor {
                channel: u16::try_from(*channel).unwrap_or(u16::MAX),
                mode: match monitoring {
                    Monitoring::Off => 0,
                    Monitoring::On => 1,
                    Monitoring::Auto => 2,
                },
            };
            count += 1;
        }
        let _ = self.commands.send(Command::Monitor {
            inputs: monitors,
            count: count as u8,
        });
    }

    /// Start: where to play from (the pre-roll before recording), or why
    /// not (the contract's refusals; a file that can't be made).
    pub fn start(&self, context: StartContext<'_>) -> Result<recording::Start, RecorderError> {
        self.start_take(context, recording::Depth::Float32)
    }

    /// The format is fixed at the start, even if preferences change mid-take.
    pub fn start_take(&self, context: StartContext<'_>, depth: recording::Depth) -> Result<recording::Start, RecorderError> {
        let mut state = lock(&self.state);
        let contract = match &*state {
            State::Idle => recording::Recorder::Idle,
            State::Recording { recording, .. } => recording::Recorder::Recording {
                recording: recording.clone(),
            },
        };
        let recordable: Vec<&Armed> = context
            .armed
            .iter()
            .filter(|armed| match armed.input {
                Input::Audio { channel } => channel < u32::from(self.setup.inputs) && (channel as usize) < MAX_CHANNELS,
                Input::Stereo { channel } => channel + 1 < u32::from(self.setup.inputs) && (channel as usize) + 1 < MAX_CHANNELS,
                Input::Midi { .. } => true,
            })
            .collect();
        let step = contract.apply(
            &RecorderAction::StartRecording,
            RecorderContext {
                settings: context.settings,
                armed: recordable.iter().map(|armed| armed.track).collect(),
                at: context.at,
                measure_seconds: context.measure_seconds,
            },
        )?;
        let RecorderStep::Started(start) = step else {
            unreachable!("a start starts")
        };

        // Each audio track's file, made now: a folder that can't take it is
        // a refusal before anything plays.
        let mut channels: Vec<u16> = Vec::new();
        let mut files = Vec::new();
        let mut audio = Vec::new();
        let mut taken: Vec<String> = Vec::new();
        let named: BTreeSet<String> = context.named.iter().map(|file| file_name(file).to_lowercase()).collect();
        for armed in &recordable {
            // The channels it hears, left first: one, or a pair's two.
            let (first, count) = match armed.input {
                Input::Audio { channel } => (channel as u16, 1),
                Input::Stereo { channel } => (channel as u16, 2),
                Input::Midi { .. } => continue,
            };
            let places: Vec<usize> = (first..first + count).map(|channel| place_of(&mut channels, channel)).collect();
            let name = recording::take_file_name(&armed.name, |name| {
                taken.iter().any(|used| used == name)
                    || named.contains(&name.to_lowercase())
                    || self.files.exists(&context.folder.join(name))
            });
            let path = context.folder.join(&name);
            let wav = new_file(&*self.files, &path, places.len() as u16, self.setup.rate, depth);
            let wav = match wav {
                Ok(wav) => wav,
                Err(why) => {
                    // What was made for this start goes again: nothing is left behind.
                    drop(files);
                    for made in &taken {
                        let _ = std::fs::remove_file(context.folder.join(made));
                    }
                    return Err(why);
                }
            };
            files.push(Track { places, path, wav });
            taken.push(name.clone());
            audio.push((armed.track, name));
        }
        let midi: Vec<Armed> = recordable
            .iter()
            .filter(|armed| matches!(armed.input, Input::Midi { .. }))
            .map(|armed| Armed::clone(armed))
            .collect();

        let mut recorded = Recorded {
            rate: self.setup.rate,
            audio,
            midi,
            tracks: recordable.iter().map(|armed| (armed.track, armed.name.clone())).collect(),
            compensation: context.compensation,
            elsewhere: context
                .song
                .and_then(|song| (whole(song) != whole(context.folder)).then(|| whole(context.folder))),
            folder: context.folder.to_path_buf(),
            log: None,
        };
        let log = context.song.and_then(|song| {
            log::Log::begin(&*self.files, song, &recorded)
                .inspect_err(|why| tracing::warn!(%why, "the recording has no log: a crash would leave its takes to be found by hand"))
                .ok()
        });
        recorded.log = log.as_ref().map(|log| log.path.clone());

        let epoch = {
            let mut epoch = lock(&self.epoch);
            *epoch += 1;
            *epoch
        };
        if let Some(First {
            told,
            mut supply,
            capacity,
        }) = lock(&self.first).take()
        {
            let (samples, samples_out) = rtrb::RingBuffer::new(capacity);
            let (pieces, pieces_out) = rtrb::RingBuffer::new(1 << 16);
            let shared = Arc::clone(&self.shared);
            std::thread::Builder::new()
                .name("recorder writer".into())
                .spawn(move || writer::run(told, samples_out, pieces_out, shared))
                .map_err(|_| RecorderError::WriterGone)?;
            supply
                .push(capture::Rings { samples, pieces })
                .map_err(|_| RecorderError::WriterGone)?;
        }
        self.writer
            .send(ToWriter::Begin { epoch, files, log })
            .map_err(|_| RecorderError::WriterGone)?;
        let mut plan = Plan {
            epoch,
            from: frames(record_from(&start), self.setup.rate),
            to: match context.settings.mode {
                recording::RecordMode::Normal => i64::MAX,
                recording::RecordMode::Punch { end, .. } | recording::RecordMode::Loop { end, .. } => frames(end, self.setup.rate),
            },
            lead: matches!(start.recording.phase, recording::Phase::Lead { .. }),
            channels: [0; MAX_CHANNELS],
            count: channels.len() as u8,
            midi: !recorded.midi.is_empty(),
        };
        plan.channels[..channels.len()].copy_from_slice(&channels);
        self.shared.failed.store(false, Ordering::Release);
        lock(&self.heard).begin((plan.from, plan.to), context.settings.midi_merge);
        let _ = self.commands.send(Command::Arm(plan));
        *state = State::Recording {
            recording: start.recording.clone(),
            epoch,
            recorded: Box::new(recorded),
            cut: None,
        };
        Ok(start)
    }

    /// Whether the writer has failed: the recording should be stopped (its
    /// stop says why).
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }

    /// Write nothing from the capture's next block on, or from frame `at` of
    /// the device's clock, without waiting for it: the timeline is another
    /// song's from there. [`stop`](Self::stop) still gives what was
    /// recorded, once it isn't [`cutting`](Self::cutting) any more.
    pub fn cut(&self, at: Option<u64>) {
        if let State::Recording { epoch, cut, .. } = &mut *lock(&self.state) {
            let _ = self.commands.send(Command::Disarm { epoch: *epoch, at });
            *cut = Some(Cut {
                lasts: at.map(|_| Instant::now() + CUT_WITHIN),
            });
        }
    }

    /// Whether the recording under way was cut: nothing more goes in it,
    /// and it should be stopped.
    pub fn is_cut(&self) -> bool {
        matches!(&*lock(&self.state), State::Recording { cut: Some(_), .. })
    }

    /// Whether it's cut at a frame that hasn't come yet: it records till
    /// then.
    pub fn cutting(&self) -> bool {
        let State::Recording {
            epoch,
            cut: Some(Cut { lasts: Some(lasts) }),
            ..
        } = &*lock(&self.state)
        else {
            return false;
        };
        self.shared.seen.load(Ordering::Acquire) < disarmed_mark(*epoch) && Instant::now() < *lasts
    }

    /// Stop: the takes placed, or why not. A write that failed takes
    /// nothing with it but what came after ([`Done::failed`]).
    pub fn stop(&self, context: StopContext<'_>) -> Result<Done, RecorderError> {
        let mut state = lock(&self.state);
        let State::Recording { epoch, recorded, .. } = std::mem::replace(&mut *state, State::Idle) else {
            return Err(RecordingError::NotRecording.into());
        };
        drop(state);
        lock(&self.heard).end();
        let _ = self.commands.send(Command::Disarm { epoch, at: None });
        // The capture takes it at its next block; a device not running
        // (an offline engine between renders) has nothing in flight.
        let block = Duration::from_secs_f64(f64::from(self.setup.block_frames) / f64::from(self.setup.rate.max(1)));
        let deadline = Instant::now() + (block * 4).max(Duration::from_millis(50));
        while self.shared.seen.load(Ordering::Acquire) < disarmed_mark(epoch) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (reply, written) = mpsc::channel();
        self.writer
            .send(ToWriter::Finish { epoch, reply })
            .map_err(|_| RecorderError::WriterGone)?;
        let written = written.recv().map_err(|_| RecorderError::WriterGone)?;
        let mut done = place(written, *recorded, context);
        done.lost = self.shared.lost.swap(0, Ordering::Relaxed);
        done.high_water = self.shared.high_water.swap(0, Ordering::Relaxed);
        Ok(done)
    }
}

/// What a recording `written` is in the project.
fn place(written: Written, recorded: Recorded, context: StopContext<'_>) -> Done {
    let Recorded {
        rate,
        audio,
        midi,
        tracks,
        folder,
        log,
        ..
    } = recorded;
    let beside = whole(&folder) == whole(context.folder);
    let audio: Vec<(TrackId, String)> = audio
        .into_iter()
        .map(|(track, file)| match beside {
            true => (track, file),
            false => (track, whole(&folder).join(file).display().to_string()),
        })
        .collect();
    let seconds = |frames: i64| frames as f64 / f64::from(rate.max(1));
    let pass = |run: &writer::Run| Pass {
        start: seconds(run.at),
        end: seconds(run.at + run.frames as i64),
    };
    let passes: Vec<Pass> = written.passes.iter().map(pass).collect();
    let media: BTreeMap<TrackId, String> = audio.iter().cloned().collect();
    let finished = Finished {
        tracks: audio.iter().map(|(track, _)| *track).collect(),
        passes: written.passes_on_disk().iter().map(pass).collect(),
    };
    let mut takes = finished.takes(|track| media.get(&track).cloned().unwrap_or_default(), &context.compensation, rate);
    for take in &mut takes {
        let start = (take.offset * f64::from(rate)).round() as u64;
        let len = (take.length * f64::from(rate)).round() as u64;
        take.gaps = take_gaps(&written.gaps, start, len);
    }
    // A MIDI track's: a take a pass, or the item it was played into.
    let mut contents: BTreeMap<(TrackId, u32), MidiItem> = BTreeMap::new();
    let mut actions = Vec::new();
    for Armed { track, .. } in &midi {
        let (made, edits) = midi_passes(&written, *track, &passes, &context, rate, &midi);
        actions.extend(edits.into_iter().map(TakeAction::Midi));
        for (take, content) in made {
            contents.insert((take.track, take.pass), content);
            takes.push(take);
        }
    }

    // Placed in order, each seeing the lanes and items placed before it.
    let mut lanes: BTreeMap<TrackId, Comping> = BTreeMap::new();
    let mut items: BTreeMap<TrackId, Vec<Item>> = BTreeMap::new();
    // Each track's passes on their lanes, and what was on it before them.
    let mut recorded: BTreeMap<TrackId, (Vec<Item>, Vec<recording::Recorded>)> = BTreeMap::new();
    let on_disk: u64 = written.passes_on_disk().iter().map(|run| run.frames).sum();
    let lasts = seconds(on_disk as i64);
    let spans: Vec<(f64, f64)> = passes.iter().map(|pass| (pass.start, pass.end)).collect();
    for take in &takes {
        let comping = lanes.entry(take.track).or_insert_with(|| (context.lanes)(take.track));
        let on_track = items.entry(take.track).or_insert_with(|| (context.items)(take.track));
        recorded.entry(take.track).or_insert_with(|| {
            let laned = recording::laned(comping, on_track, &spans, &mut *context.next_lane);
            for action in laned.lanes {
                if let Ok(next) = comping.apply(&action) {
                    *comping = next;
                }
                actions.push(TakeAction::Lanes { track: take.track, action });
            }
            for item in on_track.iter_mut() {
                if let Ok(at) = laned.moved.binary_search_by_key(&item.id, |(id, _)| *id) {
                    item.lane = Some(laned.moved[at].1);
                }
            }
            actions.extend(laned.items.into_iter().map(TakeAction::Item));
            (on_track.clone(), Vec::new())
        });
    }
    // Tracks recorded together have each pass on a lane of the same name.
    let together: Vec<(&Comping, &[Item])> = lanes.iter().map(|(track, lanes)| (lanes, items[track].as_slice())).collect();
    let names = if together.len() > 1 {
        recording::pass_lane_names(&together, &spans, context.policy)
    } else {
        Vec::new()
    };
    let mut pass_ids = BTreeMap::new();
    for take in &takes {
        let (Some(comping), Some(on_track), Some((_, on_lanes))) = (
            lanes.get_mut(&take.track),
            items.get_mut(&take.track),
            recorded.get_mut(&take.track),
        ) else {
            continue;
        };
        let (kind, data) = match media.get(&take.track) {
            Some(file) => (audio_item::KIND, audio_item::AudioItem::new(file.clone()).to_data()),
            None => {
                let content = contents.remove(&(take.track, take.pass)).unwrap_or_default();
                (midi_item::KIND, content.write_into(&KindData::new()))
            }
        };
        let (id, new_lane) = ((context.next_item)(), (context.next_lane)());
        let name = (take.pass as usize).checked_sub(1).and_then(|n| names.get(n));
        let placement = match name {
            Some(name) => take.place_on(id, kind, data, comping, on_track.iter(), name, new_lane),
            None => take.place(id, kind, data, comping, on_track.iter(), context.policy, new_lane),
        };
        if let Some(lane) = placement.lane {
            if let Ok(next) = comping.apply(&lane) {
                *comping = next;
            }
            actions.push(TakeAction::Lanes {
                track: take.track,
                action: lane,
            });
        }
        let mut placed = placement.item;
        if let ItemAction::AddItem { item } = &mut placed {
            pass_ids.entry(take.pass).or_insert(recording::PassId(id)).stamp(item);
            if !take.gaps.is_empty() {
                item.data.insert(
                    "recording_gaps".into(),
                    item::KindValue::Text(serde_json::to_string(&take.gaps).expect("frame pairs")),
                );
            }
            if kind == midi_item::KIND {
                // A MIDI item counts in the project's beats, as one made by hand does.
                item.ruler = timebase::Ruler::Project;
            }
            if let Some(lane) = item.lane {
                // The file ends with the recording, and what is heard of it
                // is later by the round trip: the last pass is that much
                // shorter than its item.
                let written = if kind == audio_item::KIND {
                    lasts - take.offset
                } else {
                    take.length
                };
                on_lanes.push(recording::Recorded {
                    lane,
                    start: take.position,
                    end: take.position + take.length.min(written),
                });
            }
            on_track.push(item.clone());
        }
        actions.push(TakeAction::Item(placed));
    }
    // What sounds: the last pass, as a tape machine plays the newest take,
    // and around it what played before.
    let name = recording::new_comp_name(lanes.values());
    for (track, (before, on_lanes)) in recorded {
        let crossfade = if media.contains_key(&track) {
            recording::PUNCH_CROSSFADE
        } else {
            0.0
        };
        let plays = recording::plays_after(&lanes[&track], &before, &on_lanes, crossfade, &name, &mut *context.next_comp);
        actions.extend(plays.into_iter().map(|action| TakeAction::Lanes { track, action }));
    }
    Done {
        takes,
        actions,
        media: audio.into_iter().map(|(_, file)| file).collect(),
        dropped: written.dropped,
        lost: 0,
        high_water: 0,
        tracks,
        failed: written.failed.map(|(failed, _)| failed),
        log,
    }
}

/// Where recording starts: the lead's end, or where it's recording from.
fn record_from(start: &recording::Start) -> f64 {
    match start.recording.phase {
        recording::Phase::Lead { record_from, .. } => record_from,
        recording::Phase::Recording { since, .. } => since,
        recording::Phase::PunchedOut => start.play_from,
    }
}

fn frames(seconds: f64, rate: u32) -> i64 {
    (seconds * f64::from(rate)).round() as i64
}

/// What `track` played in each pass: takes of its own with their content,
/// and edits of the items it was played into. A pass of a loop goes into the
/// take the one before it made.
fn midi_passes(
    written: &Written,
    track: TrackId,
    passes: &[Pass],
    context: &StopContext<'_>,
    rate: u32,
    midi: &[Armed],
) -> (Vec<(Take, MidiItem)>, Vec<MidiItemAction>) {
    let StopContext {
        tempo,
        midi_merge: how,
        input_quantize: quantize,
        ..
    } = *context;
    let into_items = how != MidiMerge::NewTake;
    let (on_track, comping) = match into_items {
        true => ((context.items)(track), (context.lanes)(track)),
        false => Default::default(),
    };
    let mut there: BTreeMap<ItemId, MidiItem> = BTreeMap::new();
    let (mut made, mut edits): (Vec<(Take, MidiItem)>, Vec<MidiItemAction>) = Default::default();
    for (n, pass) in passes.iter().enumerate() {
        let take = Take {
            gaps: Vec::new(),
            track,
            media: String::new(),
            pass: n as u32 + 1,
            position: pass.start,
            length: pass.end - pass.start,
            offset: 0.0,
        };
        let played = notes::Played::of(written, &take, context, rate, midi);
        let (from, to) = (notes::tick_at(tempo, pass.start), notes::tick_at(tempo, pass.end));
        // Round again from the same place: a loop.
        let again = passes.iter().filter(|other| (other.start - pass.start).abs() < 1e-6).count() > 1;
        let ends = (to, again.then_some(from));

        let target = merge::target(&on_track, &comping, pass.start).filter(|_| into_items);
        if let Some((item, place)) = target.and_then(|item| Some((item, notes::ticks_in(item, tempo)?)))
            && let Some(was) = MidiItem::of(item)
        {
            let content = there.entry(item.id).or_insert(was);
            let new = played.content(tempo, &place, quantize, ends);
            for edit in merge::merged(content, item.id, &new, (place(from), place(to)), how) {
                match content.apply(&edit) {
                    Ok(next) => *content = next,
                    Err(why) => {
                        tracing::error!(%why, "a pass couldn't go into its item");
                        continue;
                    }
                }
                edits.push(match edit {
                    MidiItemAction::AddNotes { .. } => MidiItemAction::EditItems {
                        first: item.id,
                        others: Vec::new(),
                        edit: Box::new(edit),
                        extend: true,
                    },
                    edit => edit,
                });
            }
            continue;
        }
        let over = made
            .iter_mut()
            .find(|(take, _)| into_items && take.position <= pass.start + 1e-6 && pass.start < take.position + take.length - 1e-6);
        let origin = notes::tick_at(tempo, over.as_ref().map_or(pass.start, |(take, _)| take.position));
        let place = move |tick: i64| tick - origin;
        let new = played.content(tempo, &place, quantize, ends);
        match over {
            Some((take, content)) => {
                for edit in merge::merged(content, ItemId(0), &new, (place(from), place(to)), how) {
                    if let Ok(next) = content.apply(&edit) {
                        *content = next;
                    }
                }
                take.length = take.length.max(pass.end - take.position);
                content.length = content.length.max(place(to));
            }
            None => {
                let mut content = new;
                content.length = place(to).max(0);
                made.push((take, content));
            }
        }
    }
    (made, edits)
}

/// Where `channel` is in the recording's interleaved frames: its place
/// among `channels`, added at the end the first time it's heard.
fn place_of(channels: &mut Vec<u16>, channel: u16) -> usize {
    match channels.iter().position(|have| *have == channel) {
        Some(place) => place,
        None => {
            channels.push(channel);
            channels.len() - 1
        }
    }
}

#[cfg(test)]
mod tests;

/// Intersect the file's missing runs with the compensated take. Adjacent
/// blocks form one gap even if a checkpoint fell between them.
fn take_gaps(gaps: &[(u64, u64)], start: u64, len: u64) -> Vec<(u64, u64)> {
    let end = start.saturating_add(len);
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    let first = gaps.partition_point(|&(at, n)| at.saturating_add(n) <= start);
    for &(at, n) in &gaps[first..] {
        if at >= end {
            break;
        }
        let from = at.max(start) - start;
        let to = at.saturating_add(n).min(end) - start;
        if let Some((last, count)) = ranges.last_mut()
            && *last + *count == from
        {
            *count = to - *last;
        } else if to > from {
            ranges.push((from, to - from));
        }
    }
    ranges
}

#[test]
fn a_gap_across_a_pass_boundary_is_clipped_and_rebased() {
    let gaps = [(5, 10), (15, 10), (40, 4)];
    assert_eq!(take_gaps(&gaps, 3, 10), [(2, 8)]);
    assert_eq!(take_gaps(&gaps, 13, 24), [(0, 12)]);
    assert!(take_gaps(&gaps, 25, 15).is_empty());
}
