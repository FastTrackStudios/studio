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
//!   track's file (`<track>-NN.wav`, mono 32-bit float, in the media
//!   folder: `recording::take_file_name`) and arms the capture;
//!   [`stop`](Recorder::stop) disarms it, has the writer close the files,
//!   and returns the takes (`recording::Finished::takes`, moved earlier by
//!   the [`recording::Compensation`]) placed on lanes by the take-lane
//!   policy (`recording::Take::place`) as ordinary item and lane actions,
//!   one step for the project. A MIDI-armed track's take is a MIDI item.
//!
//! The writer runs on a thread of its own (`writer`): how late it may run
//! is the ring's length, [`Setup::headroom`]; past that frames are written
//! as silence and counted in [`Done::dropped`], never hidden.

mod capture;
pub mod writer;

use std::{
    collections::BTreeMap,
    path::Path,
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
use midi_item::{MidiItem, Note, NoteId};
use mixer::{Input, MidiPort, Monitoring};
use recording::{
    Compensation, Finished, LanePolicy, Pass, Recorded, RecorderAction, RecorderContext, RecorderStep, RecordingError, RecordingSettings,
    Take,
};
use track::TrackId;

pub use crate::{
    capture::{Capture, InputTap, MAX_CHANNELS, MAX_MONITORED},
    writer::{Disk, Files, Sink, WriteFailed, Written},
};
use crate::{
    capture::{Command, Monitor, Plan, Seek, Shared, tap},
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
    let (samples, samples_out) = rtrb::RingBuffer::new(capacity);
    let (pieces, pieces_out) = rtrb::RingBuffer::new(1 << 16);
    let (commands, receiver) = architect::rt::commands(64);
    let (input_tap, tap_out) = tap(setup.inputs, setup.block_frames);
    let (midi_in, midi_out) = rtrb::RingBuffer::new(4096);
    let (writer, told) = mpsc::channel();
    let for_writer = Arc::clone(&shared);
    std::thread::Builder::new()
        .name("recorder writer".into())
        .spawn(move || writer::run(told, samples_out, pieces_out, for_writer))
        .expect("a thread for the recorder's writer");
    let capture = Capture {
        commands: receiver,
        tap: tap_out,
        midi: midi_out,
        input: audio::AudioBuffer::new(setup.inputs, setup.block_frames),
        samples,
        pieces,
        shared: Arc::clone(&shared),
        plan: None,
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
        state: Mutex::new(State::Idle),
        epoch: Mutex::new(0),
    };
    (recorder, capture, input_tap, MidiIn(midi_in))
}

/// A track armed to record: what it's called (its file is named after it)
/// and what it listens to.
#[derive(Debug, Clone, PartialEq)]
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
    /// Where the transport is, in seconds…
    pub at: f64,
    /// …and whether it's playing.
    pub playing: bool,
    /// How long a measure is there, for the pre-roll.
    pub measure_seconds: f64,
    /// Where the files go: the media folder, which their names are relative to.
    pub folder: &'a Path,
}

/// What stopping needs to place the takes.
pub struct StopContext<'a> {
    pub compensation: Compensation,
    pub policy: LanePolicy,
    /// A track's lanes, and what's on its track now.
    pub lanes: &'a dyn Fn(TrackId) -> Comping,
    pub items: &'a dyn Fn(TrackId) -> Vec<Item>,
    /// Fresh ids no one has used.
    pub next_item: &'a mut dyn FnMut() -> ItemId,
    pub next_lane: &'a mut dyn FnMut() -> LaneId,
    pub next_comp: &'a mut dyn FnMut() -> CompId,
    /// The project's ticks at a time in seconds (for a MIDI take's notes).
    pub ticks: &'a dyn Fn(f64) -> i64,
    /// The input slot a MIDI device (the mixer's number, and the port kept
    /// beside it) came to be open on, for one that wasn't there when the
    /// recording started ([`Armed::midi_slot`]): a track naming a device
    /// records that slot only.
    pub midi_slot: &'a dyn Fn(u8, Option<&MidiPort>) -> Option<u16>,
}

/// One action a finished recording leaves, in order: a lane added or
/// chosen on a track, or an item.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum TakeAction {
    Lanes { track: TrackId, action: CompingAction },
    Item(ItemAction),
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// Every take, as the contract made them.
    pub takes: Vec<Take>,
    /// The project's step: lanes and items, in order.
    pub actions: Vec<TakeAction>,
    /// The files written, by media id (relative to the folder).
    pub media: Vec<String>,
    /// Frames written as silence because the writer fell behind.
    pub dropped: u64,
    /// Frames (or MIDI messages) lost outright: no room even to say so.
    pub lost: u64,
    /// The most frames that waited for the writer at once.
    pub high_water: u64,
    /// Why writing stopped before the recording did: the takes are what
    /// was written by then.
    pub failed: Option<WriteFailed>,
}

impl From<RecorderError> for RecordingError {
    /// As the contract says it: a file that couldn't be made or written is
    /// `Write`, with its path.
    fn from(why: RecorderError) -> RecordingError {
        match why {
            RecorderError::Refused(why) => why,
            RecorderError::Create { path, why } => RecordingError::Write { path, why },
            RecorderError::Write(failed) => RecordingError::Write {
                path: failed.path,
                why: failed.why,
            },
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
    #[error("the recording stopped: {0}")]
    Write(#[from] WriteFailed),
    #[error("the recorder's writer has stopped")]
    WriterGone,
}

enum State {
    Idle,
    Recording {
        recording: recording::InProgress,
        epoch: u64,
        audio: Vec<(TrackId, String)>,
        midi: Vec<Armed>,
    },
}

/// The control side.
pub struct Recorder {
    setup: Setup,
    files: Arc<dyn Files>,
    shared: Arc<Shared>,
    commands: CommandSender<Command>,
    writer: Sender<ToWriter>,
    state: Mutex<State>,
    epoch: Mutex<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
        for armed in &recordable {
            // The channels it hears, left first: one, or a pair's two.
            let (first, count) = match armed.input {
                Input::Audio { channel } => (channel as u16, 1),
                Input::Stereo { channel } => (channel as u16, 2),
                Input::Midi { .. } => continue,
            };
            let places: Vec<usize> = (first..first + count).map(|channel| place_of(&mut channels, channel)).collect();
            let name = recording::take_file_name(&armed.name, |name| {
                taken.iter().any(|used| used == name) || self.files.exists(&context.folder.join(name))
            });
            let path = context.folder.join(&name);
            let created = self.files.create(&path).map_err(|why| RecorderError::Create {
                path: path.display().to_string(),
                why: why.to_string(),
            });
            let wav = created.and_then(|sink| {
                let spec = hound::WavSpec {
                    channels: places.len() as u16,
                    sample_rate: self.setup.rate,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                };
                hound::WavWriter::new(sink, spec).map_err(|why| RecorderError::Create {
                    path: path.display().to_string(),
                    why: why.to_string(),
                })
            });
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

        let epoch = {
            let mut epoch = lock(&self.epoch);
            *epoch += 1;
            *epoch
        };
        self.writer
            .send(ToWriter::Begin { epoch, files })
            .map_err(|_| RecorderError::WriterGone)?;
        let mut plan = Plan {
            epoch,
            from: frames(record_from(&start), self.setup.rate),
            to: match context.settings.mode {
                recording::RecordMode::Normal => i64::MAX,
                recording::RecordMode::Punch { end, .. } | recording::RecordMode::Loop { end, .. } => frames(end, self.setup.rate),
            },
            channels: [0; MAX_CHANNELS],
            count: channels.len() as u8,
            midi: !midi.is_empty(),
            after_seek: (context.playing && start.play_from < context.at).then(|| Seek {
                before: frames(f64::midpoint(start.play_from, context.at), self.setup.rate),
                wait: self.setup.rate / 2,
            }),
        };
        plan.channels[..channels.len()].copy_from_slice(&channels);
        self.shared.failed.store(false, Ordering::Release);
        let _ = self.commands.send(Command::Arm(plan));
        *state = State::Recording {
            recording: start.recording.clone(),
            epoch,
            audio,
            midi,
        };
        Ok(start)
    }

    /// The frames a second it records.
    pub fn rate(&self) -> u32 {
        self.setup.rate
    }

    /// Whether the writer has failed: the recording should be stopped (its
    /// stop says why).
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }

    /// Stop: the takes placed, or why not. After a failed write they are
    /// what every file holds ([`Done::failed`]); with nothing written it is
    /// an error.
    pub fn stop(&self, context: StopContext<'_>) -> Result<Done, RecorderError> {
        let mut state = lock(&self.state);
        let State::Recording { epoch, audio, midi, .. } = std::mem::replace(&mut *state, State::Idle) else {
            return Err(RecordingError::NotRecording.into());
        };
        drop(state);
        let _ = self.commands.send(Command::Disarm { epoch });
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
        if let Some(failed) = written.failed.clone().filter(|_| written.passes.is_empty()) {
            return Err(failed.into());
        }
        Ok(self.place(written, audio, midi, context))
    }

    fn place(&self, written: Written, audio: Vec<(TrackId, String)>, midi: Vec<Armed>, context: StopContext<'_>) -> Done {
        let rate = self.setup.rate;
        let seconds = |frames: i64| frames as f64 / f64::from(rate.max(1));
        let passes: Vec<Pass> = written
            .passes
            .iter()
            .map(|run| Pass {
                start: seconds(run.at),
                end: seconds(run.at + run.frames as i64),
            })
            .collect();
        let media: BTreeMap<TrackId, String> = audio.iter().cloned().collect();
        let finished = Finished {
            tracks: audio.iter().map(|(track, _)| *track).collect(),
            passes: passes.clone(),
        };
        let mut takes = finished.takes(|track| media.get(&track).cloned().unwrap_or_default(), &context.compensation, rate);
        // A MIDI track's takes: one per pass, its notes in its item.
        for Armed { track, .. } in &midi {
            for (n, pass) in passes.iter().enumerate() {
                takes.push(Take {
                    track: *track,
                    media: String::new(),
                    pass: n as u32 + 1,
                    position: pass.start,
                    length: pass.end - pass.start,
                    offset: 0.0,
                });
            }
        }

        // Placed in order, each seeing the lanes and items placed before it.
        let mut lanes: BTreeMap<TrackId, Comping> = BTreeMap::new();
        let mut items: BTreeMap<TrackId, Vec<Item>> = BTreeMap::new();
        let mut actions = Vec::new();
        // Each track's passes on their lanes, and what was on it before them.
        let mut recorded: BTreeMap<TrackId, (Vec<Item>, Vec<Recorded>)> = BTreeMap::new();
        let lasts: f64 = passes.iter().map(|pass| pass.end - pass.start).sum();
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
                None => (midi_item::KIND, midi_data(&written, take, &context, rate, &midi)),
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
                if kind == midi_item::KIND {
                    // A MIDI item counts in the project's beats, as one made by hand does.
                    item.ruler = timebase::Ruler::Project;
                }
                if let Some(lane) = item.lane {
                    // The file ends with the recording, and what is heard of
                    // it is later by the round trip: the last pass is that
                    // much shorter than its item.
                    let written = if kind == audio_item::KIND {
                        lasts - take.offset
                    } else {
                        take.length
                    };
                    on_lanes.push(Recorded {
                        lane,
                        start: take.position,
                        end: take.position + take.length.min(written),
                    });
                }
                on_track.push(item.clone());
            }
            actions.push(TakeAction::Item(placed));
        }
        // What sounds: the last pass, as a tape machine plays the newest
        // take, and around it what played before.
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
            failed: written.failed,
            lost: self.shared.lost.swap(0, Ordering::Relaxed),
            high_water: self.shared.high_water.swap(0, Ordering::Relaxed),
        }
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

/// A MIDI take's notes: each note-on in the pass, ended by its note-off
/// (or the pass's end, or the same key struck again), from the device and on
/// the channel (1 to 16) its track listens to, in ticks from the take's
/// start. Played to what was heard, they are moved earlier by how late that
/// came out, as audio is.
fn midi_data(written: &Written, take: &Take, context: &StopContext<'_>, rate: u32, midi: &[Armed]) -> KindData {
    let (ticks, midi_slot) = (context.ticks, context.midi_slot);
    let listens = midi.iter().find(|armed| armed.track == take.track);
    let (device, channel) = match listens.map(|armed| armed.input) {
        Some(Input::Midi { device, channel }) => (device, channel),
        _ => (None, None),
    };
    // The slot the take is of: its device's as it started, or since it came.
    let from_slot = device.and_then(|device| {
        let armed = listens?;
        armed.midi_slot.or_else(|| midi_slot(device, armed.port.as_ref()))
    });
    let wanted = |slot: u16, status: u8| {
        (device.is_none() || from_slot == Some(slot)) && channel.is_none_or(|channel| (status & 0x0f) + 1 == channel)
    };
    let seconds = |frame: i64| frame as f64 / f64::from(rate.max(1));
    let (from, to) = (take.position, take.position + take.length);
    let origin = ticks(from);
    // The pass's frames among all that were recorded.
    let pass = (take.pass as usize).saturating_sub(1);
    let before: u64 = written.passes.iter().take(pass).map(|run| run.frames).sum();
    let lasts = written.passes.get(pass).map_or(0, |run| run.frames) as i64;
    let late = i64::from(context.compensation.output_frames) + i64::from(context.compensation.manual_frames);
    let into = |frame: i64| {
        let into = frame - late - before as i64;
        // Struck a little before the first pass began, for its first beat.
        let into = if pass == 0 { into.max(0) } else { into };
        (0..lasts).contains(&into).then_some(into)
    };
    let mut content = MidiItem::new();
    let mut held: BTreeMap<(u8, u8), (i64, u8)> = BTreeMap::new();
    let mut next = 0;
    let close = |content: &mut MidiItem, (channel, pitch): (u8, u8), (start, velocity): (i64, u8), end: i64, next: &mut u64| {
        let mut note = Note::new(start, (end - start).max(1), pitch, velocity);
        note.channel = channel;
        content.notes.insert(NoteId(*next), note);
        *next += 1;
    };
    for (frame, slot, [status, pitch, velocity]) in written.midi.iter().copied() {
        let Some(into) = into(frame).filter(|_| wanted(slot, status)) else {
            continue;
        };
        let tick = ticks(from + seconds(into)) - origin;
        let key = (status & 0x0f, pitch);
        match status & 0xf0 {
            0x90 if velocity > 0 => {
                if let Some(started) = held.insert(key, (tick, velocity)) {
                    close(&mut content, key, started, tick, &mut next);
                }
            }
            0x80 | 0x90 => {
                if let Some(started) = held.remove(&key) {
                    close(&mut content, key, started, tick, &mut next);
                }
            }
            _ => {}
        }
    }
    let end = ticks(to) - origin;
    for (key, started) in std::mem::take(&mut held) {
        close(&mut content, key, started, end, &mut next);
    }
    content.length = end.max(0);
    content.write_into(&KindData::new())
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
