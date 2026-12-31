//! What came in on the armed inputs before anybody recorded: kept for a
//! while in memory, so it can be a take after the fact
//! ([`Recorder::capture_audio`]).
//!
//! [`Capture`](crate::Capture) puts each block of those inputs on a ring
//! ([`Listens::block`]), saying where the playhead was; a thread of its own
//! takes them off it into [`Memory`], which forgets the oldest. The audio
//! thread allocates, frees and waits for nothing: what it's given is made
//! whole beforehand, and handed back when another takes its place.
//!
//! What's taken is what was played last: every pass since the transport was
//! started, each where it was played, or, played with it stopped, from the
//! last long quiet on, put at the playhead. What a recording has already is
//! left to it.

use std::{
    collections::{BTreeSet, VecDeque},
    ops::Range,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{JoinHandle, Thread},
    time::Duration,
};

use audio::AudioBuffer;
use mixer::Input;
use recording::{Compensation, RecordingError};
use track::TrackId;
use transport::Run;

use crate::{
    Armed, Done, Recorded, Recorder, RecorderError, StopContext,
    capture::{MAX_CHANNELS, PULL},
    lock, new_file, place, place_of,
    writer::{self, Written},
};

/// The longest that's kept, seconds.
pub const MOST_BEFORE: u16 = 300;
/// The most memory it takes, bytes: many inputs are kept for less time.
const MOST_MEMORY: usize = 512 << 20;
/// How long its thread may be late, seconds.
const HEADROOM: usize = 2;
const NAP: Duration = Duration::from_millis(100);
/// Stopped, a quiet this long (seconds) is before what was "just played",
/// and played with the transport running it's still the last thing played
/// this long after a stop.
const REST: f64 = 8.0;
/// Under this it's quiet (−50 dBFS); a track with nothing over it gets no take.
const QUIET: f32 = 0.003;
/// A pass shorter than this (seconds) is a loop that had just come round.
const SHORTEST: f64 = 0.1;

/// What the playhead was doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum While {
    Stopped,
    Running,
    /// A recording took it.
    Recorded,
}

/// Frames on the ring, and where they sit.
#[derive(Debug, Clone, Copy)]
struct Mark {
    /// The device clock's first.
    clock: u64,
    /// The timeline's, where it ran.
    at: i64,
    frames: u32,
    during: While,
    /// The ring had no room for them.
    dropped: bool,
}

/// What the audio thread is given.
pub(crate) struct Keep {
    channels: [u16; MAX_CHANNELS],
    count: usize,
    samples: rtrb::Producer<f32>,
    marks: rtrb::Producer<Mark>,
}

/// The audio thread's end.
pub(crate) struct Listens {
    new: rtrb::Consumer<Option<Box<Keep>>>,
    keep: Option<Box<Keep>>,
    old: rtrb::Producer<Box<Keep>>,
}

impl Listens {
    /// Take what's come in its place; whether anything is kept now.
    pub fn refresh(&mut self) -> bool {
        while let Ok(next) = self.new.pop() {
            if let Some(old) = std::mem::replace(&mut self.keep, next)
                && let Err(rtrb::PushError::Full(old)) = self.old.push(old)
            {
                // Never freed on this thread: it has room for more than are
                // sent between two looks.
                std::mem::forget(old);
            }
        }
        self.keep.is_some()
    }

    /// A block from `clock` on, its `runs`, and the timeline's frames a
    /// recording takes.
    pub fn block<'a>(&mut self, clock: u64, input: &AudioBuffer, runs: impl Iterator<Item = &'a Run>, recording: Option<Range<i64>>) {
        let Some(keep) = &mut self.keep else { return };
        for run in runs {
            let at = run.position.0;
            // At practice speed it has no place on the timeline of its own length.
            let during = match (run.playing && (run.rate - 1.0).abs() <= PULL, &recording) {
                (true, Some(taken)) if taken.contains(&at) => While::Recorded,
                (true, _) => While::Running,
                (false, _) => While::Stopped,
            };
            keep.put(
                input,
                run.offset as usize..(run.offset + run.frames) as usize,
                Mark {
                    clock: clock + u64::from(run.offset),
                    at,
                    frames: run.frames,
                    during,
                    dropped: false,
                },
            );
        }
    }
}

impl Keep {
    fn put(&mut self, input: &AudioBuffer, frames: Range<usize>, mark: Mark) {
        // With no word of them they'd be taken for the next block's.
        if mark.frames == 0 || self.marks.slots() == 0 {
            return;
        }
        let channels = &self.channels[..self.count];
        let room = self.samples.write_chunk_uninit(frames.len() * channels.len()).map(|chunk| {
            let sample = |channel: u16, frame: usize| {
                if usize::from(channel) < input.channels() {
                    input.channel(usize::from(channel)).get(frame).copied().unwrap_or(0.0)
                } else {
                    0.0
                }
            };
            chunk.fill_from_iter(frames.flat_map(|frame| channels.iter().map(move |channel| sample(*channel, frame))));
        });
        let _ = self.marks.push(Mark {
            dropped: room.is_err(),
            ..mark
        });
    }
}

/// Frames kept, one after the other on the clock and the timeline.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    /// The first of all the frames ever kept.
    first: u64,
    frames: u64,
    /// The device clock after its last.
    clock_end: u64,
    at: i64,
    at_end: i64,
    during: While,
}

/// What's kept: the newest frames, over the oldest.
struct Memory {
    channels: usize,
    ring: rtrb::Consumer<f32>,
    marks: rtrb::Consumer<Mark>,
    samples: Vec<f32>,
    /// How many frames have ever been kept: the last of them are here.
    count: u64,
    stretches: VecDeque<Stretch>,
    gaps: VecDeque<(u64, u64)>,
}

impl Memory {
    /// How many frames it holds.
    fn holds(&self) -> u64 {
        (self.samples.len() / self.channels) as u64
    }

    fn drain(&mut self) {
        while let Ok(mark) = self.marks.pop() {
            let frames = u64::from(mark.frames);
            let holds = self.holds();
            for frame in self.count..self.count + frames {
                let to = (frame % holds) as usize * self.channels;
                for sample in &mut self.samples[to..to + self.channels] {
                    *sample = if mark.dropped { 0.0 } else { self.ring.pop().unwrap_or(0.0) };
                }
            }
            if mark.dropped {
                self.gaps.push_back((self.count, self.count + frames));
            }
            let at_end = mark.at + i64::from(mark.frames);
            // Pulled to a clock it follows, each block starts a little off.
            let slack = 2 + (f64::from(mark.frames) * PULL).ceil() as i64;
            let on = self.stretches.back_mut().filter(|last| {
                last.during == mark.during
                    && last.clock_end == mark.clock
                    && (mark.during == While::Stopped || (last.at_end - mark.at).abs() <= slack)
            });
            match on {
                Some(last) => {
                    last.frames += frames;
                    (last.clock_end, last.at_end) = (mark.clock + frames, at_end);
                }
                None => self.stretches.push_back(Stretch {
                    first: self.count,
                    frames,
                    clock_end: mark.clock + frames,
                    at: mark.at,
                    at_end,
                    during: mark.during,
                }),
            }
            self.count += frames;
        }
        self.forget();
    }

    fn forget(&mut self) {
        let oldest = self.count.saturating_sub(self.holds());
        while self
            .stretches
            .front()
            .is_some_and(|stretch| stretch.first + stretch.frames <= oldest)
        {
            self.stretches.pop_front();
        }
        if let Some(front) = self.stretches.front_mut().filter(|front| front.first < oldest) {
            let gone = oldest - front.first;
            (front.first, front.frames, front.at) = (oldest, front.frames - gone, front.at + gone as i64);
        }
        while self.gaps.front().is_some_and(|(_, end)| *end <= oldest) {
            self.gaps.pop_front();
        }
    }

    fn frame(&self, frame: u64) -> &[f32] {
        let from = (frame % self.holds()) as usize * self.channels;
        &self.samples[from..from + self.channels]
    }

    /// Whether anything over [`QUIET`] is in `frames`, on any of `places`.
    fn sounds(&self, mut frames: Range<u64>, places: &[usize]) -> bool {
        frames.any(|frame| {
            let samples = self.frame(frame);
            places.iter().any(|place| samples[*place].abs() > QUIET)
        })
    }

    /// The stretches of what was played last, oldest first; none when
    /// nothing was.
    fn last_played(&self, rate: u32) -> Vec<Stretch> {
        let all: Vec<usize> = (0..self.channels).collect();
        let (rest, shortest) = ((REST * f64::from(rate)) as u64, (SHORTEST * f64::from(rate)) as u64);
        let mut stopped = None;
        let mut end = self.stretches.len();
        while end > 0 {
            let during = self.stretches[end - 1].during;
            let start = self
                .stretches
                .range(..end)
                .rposition(|other| other.during != during)
                .map_or(0, |at| at + 1);
            let group: Vec<Stretch> = self.stretches.range(start..end).copied().collect();
            let sounds = |group: &[Stretch]| group.iter().any(|one| self.sounds(one.first..one.first + one.frames, &all));
            match during {
                While::Recorded => {}
                While::Running => {
                    let mut passes: Vec<Stretch> = group.iter().filter(|one| one.frames >= shortest).copied().collect();
                    if passes.is_empty() {
                        passes = group;
                    }
                    if sounds(&passes) {
                        return passes;
                    }
                }
                While::Stopped if stopped.is_none() => {
                    // Between passes played at practice speed or a card away
                    // the clock may jump: only what's after the last jump.
                    let phrase = group.last().and_then(|last| self.phrase(last, rest));
                    let lasted: u64 = group.iter().map(|one| one.frames).sum();
                    if lasted >= rest && phrase.is_some() {
                        return phrase.into_iter().collect();
                    }
                    stopped = phrase;
                }
                While::Stopped => {}
            }
            end = start;
        }
        stopped.into_iter().collect()
    }

    /// `stretch` from the sound after its last quiet of `rest` frames.
    fn phrase(&self, stretch: &Stretch, rest: u64) -> Option<Stretch> {
        let all: Vec<usize> = (0..self.channels).collect();
        let step = (rest / 80).max(1);
        let (mut first, mut quiet) = (None, 0);
        let mut end = stretch.first + stretch.frames;
        while end > stretch.first && (first.is_none() || quiet < rest) {
            let from = end.saturating_sub(step).max(stretch.first);
            if self.sounds(from..end, &all) {
                (first, quiet) = (Some(from), 0);
            } else {
                quiet += end - from;
            }
            end = from;
        }
        first.map(|first| Stretch {
            first,
            frames: stretch.first + stretch.frames - first,
            ..*stretch
        })
    }
}

/// What's kept now, and the thread keeping it.
struct Keeping {
    channels: Vec<u16>,
    seconds: u16,
    memory: Arc<Mutex<Memory>>,
    on: Arc<AtomicBool>,
    thread: Thread,
}

impl Drop for Keeping {
    fn drop(&mut self) {
        self.on.store(false, Ordering::Release);
        self.thread.unpark();
    }
}

/// The control side's end.
pub(crate) struct Before {
    rate: u32,
    seconds: u16,
    channels: Vec<u16>,
    now: Option<Keeping>,
    new: rtrb::Producer<Option<Box<Keep>>>,
    old: rtrb::Consumer<Box<Keep>>,
}

pub(crate) fn before(rate: u32) -> (Before, Listens) {
    let (new, taken) = rtrb::RingBuffer::new(16);
    let (back, old) = rtrb::RingBuffer::new(64);
    let before = Before {
        rate: rate.max(1),
        seconds: 0,
        channels: Vec::new(),
        now: None,
        new,
        old,
    };
    let listens = Listens {
        new: taken,
        keep: None,
        old: back,
    };
    (before, listens)
}

impl Before {
    /// Keep what's asked for now. The same as before goes on as it was;
    /// anything else starts again with nothing.
    fn follow(&mut self) {
        while self.old.pop().is_ok() {}
        let wanted = self.seconds > 0 && !self.channels.is_empty();
        let same = |now: &Keeping| wanted && (&now.channels, now.seconds) == (&self.channels, self.seconds);
        if self.now.as_ref().map_or(!wanted, same) {
            return;
        }
        let (keeping, keep) = match wanted {
            true => match self.keep() {
                Ok((keeping, keep)) => (Some(keeping), Some(keep)),
                Err(why) => {
                    tracing::warn!(%why, "what's played before a recording isn't kept: its thread didn't start");
                    (None, None)
                }
            },
            false => (None, None),
        };
        // Full only while no block runs: asked again with the next change.
        if self.new.push(keep).is_ok() {
            self.now = keeping;
        }
    }

    fn keep(&self) -> std::io::Result<(Keeping, Box<Keep>)> {
        let count = self.channels.len();
        let mut channels = [0; MAX_CHANNELS];
        channels[..count].copy_from_slice(&self.channels);
        let rate = self.rate as usize;
        let frames = (usize::from(self.seconds) * rate)
            .min(MOST_MEMORY / size_of::<f32>() / count)
            .max(1);
        let (samples, ring) = rtrb::RingBuffer::new(HEADROOM * rate * count);
        let (marks_in, marks) = rtrb::RingBuffer::new(1 << 14);
        let memory = Arc::new(Mutex::new(Memory {
            channels: count,
            ring,
            marks,
            samples: vec![0.0; frames * count],
            count: 0,
            stretches: VecDeque::new(),
            gaps: VecDeque::new(),
        }));
        let on = Arc::new(AtomicBool::new(true));
        let (kept, going) = (Arc::clone(&memory), Arc::clone(&on));
        let thread: JoinHandle<()> = std::thread::Builder::new().name("kept before".into()).spawn(move || {
            while going.load(Ordering::Acquire) {
                lock(&kept).drain();
                std::thread::park_timeout(NAP);
            }
        })?;
        let keeping = Keeping {
            channels: self.channels.clone(),
            seconds: self.seconds,
            memory,
            on,
            thread: thread.thread().clone(),
        };
        let keep = Box::new(Keep {
            channels,
            count,
            samples,
            marks: marks_in,
        });
        Ok((keeping, keep))
    }
}

/// The input channels `input` hears, left first; none for MIDI.
pub(crate) fn channels_of(input: Input) -> Range<u16> {
    match input {
        Input::Audio { channel } => channel as u16..channel as u16 + 1,
        Input::Stereo { channel } => channel as u16..channel as u16 + 2,
        Input::Midi { .. } => 0..0,
    }
}

/// Where a capture's takes go, and how.
pub struct CaptureContext<'a> {
    /// The playhead, seconds: where what was played with it stopped goes.
    pub playhead: f64,
    pub depth: recording::Depth,
    /// Where the files go: the media folder.
    pub folder: PathBuf,
    /// As [`StartContext::named`](crate::StartContext::named).
    pub named: &'a [String],
}

impl Recorder {
    /// Keep the last `seconds` of the inputs listened to (0: none of it, and
    /// what was kept is let go).
    pub fn keep_before(&self, seconds: u16) {
        let mut before = lock(&self.before);
        before.seconds = seconds.min(MOST_BEFORE);
        before.follow();
    }

    /// The inputs armed now: theirs is kept. Another set starts again.
    pub fn listen_to(&self, inputs: impl IntoIterator<Item = Input>) {
        let there = self.setup.inputs.min(MAX_CHANNELS as u16);
        let channels: BTreeSet<u16> = inputs
            .into_iter()
            .flat_map(channels_of)
            .filter(|channel| *channel < there)
            .collect();
        let mut before = lock(&self.before);
        before.channels = channels.into_iter().collect();
        before.follow();
    }

    /// What `armed`'s tracks just heard, as takes: files of their own, in
    /// the song as a recording's are. A track that heard nothing gets none.
    ///
    /// # Errors
    /// None of it is kept; nothing was played; it's recording now; a file
    /// that can't be made or written (nothing is left of it).
    pub fn capture_audio(&self, armed: &[Armed], with: &CaptureContext<'_>, context: StopContext<'_>) -> Result<Done, RecorderError> {
        if self.state().recording() {
            return Err(RecordingError::AlreadyRecording.into());
        }
        let rate = self.setup.rate;
        // Not held while files are written: an edit asks for it too.
        let kept = lock(&self.before)
            .now
            .as_ref()
            .map(|now| (Arc::clone(&now.memory), now.channels.clone()));
        let (memory, mut kept) = kept.ok_or(RecordingError::NothingKept)?;
        let mut memory = lock(&memory);
        memory.drain();
        let played = memory.last_played(rate);
        let ran = played.first().is_some_and(|first| first.during == While::Running);

        let mut made: Vec<(TrackId, String)> = Vec::new();
        let written = armed
            .iter()
            .filter(|armed| !matches!(armed.input, Input::Midi { .. }))
            .try_for_each(|armed| {
                let places: Vec<usize> = channels_of(armed.input).map(|channel| place_of(&mut kept, channel)).collect();
                let heard = places.iter().all(|place| *place < memory.channels)
                    && played.iter().any(|one| memory.sounds(one.first..one.first + one.frames, &places));
                if !heard {
                    return Ok(());
                }
                let name = recording::take_file_name(&armed.name, |name| {
                    made.iter().any(|(_, used)| used == name)
                        || with.named.iter().any(|named| crate::file_name(named).eq_ignore_ascii_case(name))
                        || self.files.exists(&with.folder.join(name))
                });
                let path = with.folder.join(&name);
                let mut wav = new_file(&*self.files, &path, places.len() as u16, rate, with.depth)?;
                made.push((armed.track, name));
                let mut samples = played
                    .iter()
                    .flat_map(|one| one.first..one.first + one.frames)
                    .flat_map(|frame| places.iter().map(move |place| (frame, *place)));
                let wrote = samples.try_for_each(|(frame, place)| wav.write_input(memory.frame(frame)[place]));
                wrote.and_then(|()| wav.finalize()).map_err(|why| {
                    RecorderError::from(RecordingError::Write {
                        path: path.display().to_string(),
                        why: why.to_string(),
                    })
                })
            });
        let gaps = file_gaps(&memory.gaps, &played);
        drop(memory);
        let refused = match written {
            Err(why) => Some(why),
            Ok(()) if made.is_empty() => Some(RecordingError::NothingCaptured.into()),
            Ok(()) => None,
        };
        if let Some(why) = refused {
            for (_, file) in &made {
                let _ = std::fs::remove_file(with.folder.join(file));
            }
            return Err(why);
        }
        let at = |one: &Stretch| if ran { one.at } else { crate::frames(with.playhead, rate) };
        let written = Written {
            passes: played
                .iter()
                .map(|one| writer::Run {
                    at: at(one),
                    frames: one.frames,
                })
                .collect(),
            gaps,
            ..Written::default()
        };
        let recorded = Recorded {
            rate,
            tracks: armed
                .iter()
                .filter(|armed| made.iter().any(|(track, _)| *track == armed.track))
                .map(|armed| (armed.track, armed.name.clone()))
                .collect(),
            audio: made,
            folder: with.folder.clone(),
            ..Recorded::default()
        };
        // Stopped, it was played to nothing: there's nothing to be late for.
        let compensation = if ran { context.compensation } else { Compensation::default() };
        Ok(place(written, recorded, StopContext { compensation, ..context }))
    }
}

/// `gaps` (of all the frames ever kept) as the file of `played` has them:
/// where each starts, and how many frames it is.
fn file_gaps(gaps: &VecDeque<(u64, u64)>, played: &[Stretch]) -> Vec<(u64, u64)> {
    let mut start = 0;
    let mut in_file = Vec::new();
    for one in played {
        let end = one.first + one.frames;
        in_file.extend(gaps.iter().filter(|(from, to)| *from < end && *to > one.first).map(|(from, to)| {
            let place = |frame: u64| start + frame.clamp(one.first, end) - one.first;
            (place(*from), place(*to) - place(*from))
        }));
        start += one.frames;
    }
    in_file
}
