//! What was just played on the MIDI inputs, whether or not anything
//! recorded it: kept for a while on the control side, so it can be put in
//! the song after the fact ([`Recorder::capture_recent`]) and drawn while
//! it's recorded ([`Recorder::live_notes`]).
//!
//! Played with the transport running, it goes back where it was played.
//! Played with it stopped there's no such place: it starts at the playhead's
//! bar, and the tempo it was played at is worked out from when its notes
//! were struck ([`guess_tempo`]), so that its beats are the song's.

use std::collections::{BTreeMap, VecDeque};

use mixer::Input;
use recording::{Compensation, LiveNote, MidiMerge, RecordingError};
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

use crate::{
    Armed, Done, Recorded, Recorder, RecorderError, State, StopContext, capture, lock, place,
    writer::{Run, Written},
};

/// How long what was played is kept, seconds.
pub const HEARD_FOR: u64 = 300;
/// The most messages kept: a wheel moved all that time stays bounded.
const MOST: usize = 60_000;
/// Stopped, a rest this long (seconds) is before what was "just played".
const PHRASE_REST: f64 = 8.0;

/// The messages lately heard, oldest first.
pub(crate) struct Log {
    out: rtrb::Consumer<capture::Heard>,
    rate: u32,
    kept: VecDeque<capture::Heard>,
    /// How many have ever come.
    count: u64,
    recording: Option<Under>,
}

/// The recording under way, for its notes to be drawn.
#[derive(Debug, Clone, Copy)]
struct Under {
    /// The last message before it started.
    since: Option<u64>,
    /// The timeline's frames it records.
    from: i64,
    to: i64,
    /// Each pass is a take of its own: only the one under way is drawn.
    pass_only: bool,
}

impl Log {
    pub fn new(out: rtrb::Consumer<capture::Heard>, rate: u32) -> Log {
        Log {
            out,
            rate: rate.max(1),
            kept: VecDeque::new(),
            count: 0,
            recording: None,
        }
    }

    /// Take in what came since it was last asked, and let go of the old.
    pub fn drain(&mut self) {
        while let Ok(heard) = self.out.pop() {
            // The device's clock started again (another device): what was
            // kept can't be placed beside this.
            if self.kept.back().is_some_and(|last| heard.frame < last.frame) {
                self.kept.clear();
            }
            self.kept.push_back(heard);
            self.count += 1;
        }
        let Some(newest) = self.kept.back().map(|last| last.frame) else {
            return;
        };
        let oldest = newest.saturating_sub(HEARD_FOR * u64::from(self.rate));
        while self.kept.len() > MOST || self.kept.front().is_some_and(|first| first.frame < oldest) {
            self.kept.pop_front();
        }
    }

    /// A recording of the timeline's frames `from` to `to` starts.
    pub fn begin(&mut self, (from, to): (i64, i64), merge: MidiMerge) {
        self.drain();
        self.recording = Some(Under {
            since: self.kept.back().map(|last| last.frame),
            from,
            to,
            pass_only: merge == MidiMerge::NewTake,
        });
    }

    pub fn end(&mut self) {
        self.recording = None;
    }
}

/// What a track hears of what's played.
struct Listens {
    /// None: every slot.
    slot: Option<Option<u16>>,
    /// 1 to 16; none: every one.
    channel: Option<u8>,
}

impl Listens {
    fn of(armed: &Armed) -> Listens {
        match armed.input {
            Input::Midi { device, channel } => Listens {
                slot: device.map(|_| armed.midi_slot),
                channel,
            },
            // Asked for by name with no MIDI input of its own: anything.
            Input::Audio { .. } | Input::Stereo { .. } => Listens { slot: None, channel: None },
        }
    }

    fn hears(&self, heard: &capture::Heard) -> bool {
        self.slot.is_none_or(|slot| slot == Some(heard.slot)) && self.channel.is_none_or(|channel| (heard.bytes[0] & 0x0f) + 1 == channel)
    }
}

fn strikes([status, _, velocity]: [u8; 3]) -> bool {
    status & 0xf0 == 0x90 && velocity > 0
}

/// What was just played, put in the song.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    pub done: Done,
    /// Played with the transport stopped: the tempo it was at, as near as
    /// can be told. None when there was too little to tell, or it ran.
    pub tempo: Option<f64>,
}

impl Recorder {
    /// Take in what was played since: often enough that the queue from the
    /// audio thread (thousands of messages) never fills.
    pub fn follow_heard(&self) {
        lock(&self.heard).drain();
    }

    /// What was played after the first `after` messages, and how many there
    /// have been; with none, nothing yet: ask again with the count.
    pub fn played(&self, after: Option<u64>) -> (Vec<[u8; 3]>, u64) {
        let mut log = lock(&self.heard);
        log.drain();
        let new = after.map_or(0, |after| log.count.saturating_sub(after)) as usize;
        let from = log.kept.len().saturating_sub(new);
        (log.kept.range(from..).map(|heard| heard.bytes).collect(), log.count)
    }

    /// The notes being recorded now, in the order they were struck.
    pub fn live_notes(&self) -> Vec<LiveNote> {
        let state = lock(&self.state);
        let State::Recording { recorded, .. } = &*state else {
            return Vec::new();
        };
        let mut log = lock(&self.heard);
        log.drain();
        let Some(under) = log.recording else { return Vec::new() };
        let late = i64::from(recorded.compensation.output_frames) + i64::from(recorded.compensation.manual_frames);
        let seconds = |at: i64| ((at - late).max(under.from)) as f64 / f64::from(log.rate);
        let mut live = Vec::new();
        for armed in &recorded.midi {
            let listens = Listens::of(armed);
            let mut notes: Vec<LiveNote> = Vec::new();
            let mut held: BTreeMap<(u8, u8), usize> = BTreeMap::new();
            let mut last = i64::MIN;
            for heard in log.kept.iter().filter(|heard| under.since.is_none_or(|since| heard.frame > since)) {
                let Some(at) = heard.at.filter(|at| (under.from..under.to).contains(at)) else {
                    continue;
                };
                if at < last {
                    // Round again: what was held ended with the pass.
                    for n in std::mem::take(&mut held).into_values() {
                        notes[n].end = Some(under.to as f64 / f64::from(log.rate));
                    }
                    if under.pass_only {
                        notes.clear();
                    }
                }
                last = at;
                if !listens.hears(heard) {
                    continue;
                }
                let [status, pitch, velocity] = heard.bytes;
                let key = (status & 0x0f, pitch);
                if !matches!(status & 0xf0, 0x80 | 0x90) {
                    continue;
                }
                if let Some(n) = held.remove(&key) {
                    notes[n].end = Some(seconds(at));
                }
                if strikes(heard.bytes) {
                    held.insert(key, notes.len());
                    notes.push(LiveNote {
                        track: armed.track,
                        start: seconds(at),
                        end: None,
                        pitch,
                        velocity,
                    });
                }
            }
            live.extend(notes);
        }
        live
    }

    /// What `armed`'s track just heard, as a take (or into the item playing
    /// there: nothing that's there is ever taken away for it). `playhead` is
    /// the project's, seconds.
    ///
    /// # Errors
    /// Nothing was played; it's recording now.
    pub fn capture_recent(&self, armed: Armed, playhead: f64, context: StopContext<'_>) -> Result<Captured, RecorderError> {
        if self.state().recording() {
            return Err(RecordingError::AlreadyRecording.into());
        }
        let mut log = lock(&self.heard);
        log.drain();
        let listens = Listens::of(&armed);
        let heard: Vec<capture::Heard> = log.kept.iter().filter(|heard| listens.hears(heard)).copied().collect();
        let rate = log.rate;
        drop(log);
        let last = heard
            .iter()
            .rposition(|heard| strikes(heard.bytes))
            .ok_or(RecordingError::NothingCaptured)?;
        let ran = heard[last].at.is_some();
        // The release of the last note is after it, wherever playback is by then.
        let first = first_of(&heard[..=last], rate);
        let heard = &heard[first..];
        let frame = |seconds: f64| (seconds * f64::from(rate)).round() as i64;
        let (at, tempo, compensation) = if ran {
            // One stretch of the timeline: a message after it stopped is
            // carried on from the last one on it.
            let (from, on) = (heard[0].frame as i64, heard[0].at.unwrap_or(0));
            let mut ahead = on - from;
            let at: Vec<i64> = heard
                .iter()
                .enumerate()
                .map(|(n, heard)| match heard.at.filter(|_| n <= last - first) {
                    Some(at) => {
                        ahead = at - heard.frame as i64;
                        at
                    }
                    None => heard.frame as i64 + ahead,
                })
                .collect();
            (at, None, context.compensation)
        } else {
            let struck = heard.iter().position(|heard| strikes(heard.bytes)).unwrap_or(0);
            let since = |heard: &capture::Heard, from: &capture::Heard| (heard.frame as f64 - from.frame as f64) / f64::from(rate);
            let onsets: Vec<f64> = heard
                .iter()
                .filter(|heard| strikes(heard.bytes))
                .map(|at| since(at, &heard[struck]))
                .collect();
            let start = bar_start(context.tempo, playhead);
            let there = context.tempo.tempo_at(Seconds(start));
            let guessed = guess_tempo(&onsets, there);
            let bpm = guessed.unwrap_or(there);
            let beat = context.tempo.beats_at(Seconds(start)).0;
            let on = |played: &capture::Heard| {
                let beats = (since(played, &heard[struck]) * bpm / 60.0).max(0.0);
                frame(context.tempo.seconds_at(Beats(beat + beats)).0)
            };
            (heard.iter().map(on).collect(), guessed, Compensation::default())
        };
        let seconds = |at: i64| at as f64 / f64::from(rate);
        let late = i64::from(compensation.output_frames) + i64::from(compensation.manual_frames);
        // Its bars, whole: the first by its first note, as the ear counts.
        let from = frame(bar_start(context.tempo, seconds((at[0] - late).max(0)) + 0.05));
        let to = frame(bar_end(context.tempo, seconds(*at.last().unwrap_or(&from)))).max(from + 1);
        let written = Written {
            passes: vec![Run {
                at: from,
                frames: (to - from) as u64,
            }],
            midi: heard
                .iter()
                .zip(&at)
                .map(|(heard, at)| (at - from, heard.slot, heard.bytes))
                .collect(),
            ..Written::default()
        };
        let recorded = Recorded {
            rate,
            tracks: vec![(armed.track, armed.name.clone())],
            midi: vec![Armed {
                // Asked for by name: it takes anything.
                input: match armed.input {
                    input @ Input::Midi { .. } => input,
                    _ => Input::Midi {
                        device: None,
                        channel: None,
                    },
                },
                ..armed
            }],
            folder: context.folder.to_path_buf(),
            ..Recorded::default()
        };
        let midi_merge = match context.midi_merge {
            MidiMerge::NewTake => MidiMerge::NewTake,
            MidiMerge::Overdub | MidiMerge::Replace | MidiMerge::TouchReplace => MidiMerge::Overdub,
        };
        let done = place(
            written,
            recorded,
            StopContext {
                compensation,
                midi_merge,
                ..context
            },
        );
        Ok(Captured { done, tempo })
    }
}

/// Where what was just played starts: back from the last of `heard` for as
/// long as the timeline ran on without a jump, or, stopped, to a long rest.
fn first_of(heard: &[capture::Heard], rate: u32) -> usize {
    let rate = f64::from(rate);
    let follows = |before: &capture::Heard, after: &capture::Heard| {
        let passed = (after.frame - before.frame) as f64;
        match (before.at, after.at) {
            // At practice speed it covers less, or more.
            (Some(from), Some(to)) => {
                let (went, slack) = ((to - from) as f64, 0.05 * rate);
                (passed * 0.2 - slack..=passed * 4.0 + slack).contains(&went) && to >= from
            }
            (None, None) => passed < PHRASE_REST * rate,
            (Some(_), None) | (None, Some(_)) => false,
        }
    };
    let breaks = heard.windows(2).rposition(|pair| !follows(&pair[0], &pair[1]));
    let first = breaks.map_or(0, |at| at + 1);
    // From a note: a wheel or a pedal moved long before isn't its start.
    first + heard[first..].iter().position(|heard| strikes(heard.bytes)).unwrap_or(0)
}

/// Where the bar around `seconds` starts.
fn bar_start(tempo: &TempoMap, seconds: f64) -> f64 {
    let bar = tempo.bar_at(Seconds(seconds.max(0.0) + 1e-6)).bar;
    tempo.seconds_at_bar(BarPosition::in_bar(bar, 0, 0)).0.max(0.0)
}

/// Where the bar around `seconds` ends.
fn bar_end(tempo: &TempoMap, seconds: f64) -> f64 {
    let bar = tempo.bar_at(Seconds(seconds.max(0.0))).bar;
    tempo.seconds_at_bar(BarPosition::in_bar(bar + 1, 0, 0)).0
}

/// How well notes struck at `onsets` (seconds, the first on a beat) fall on
/// the beats, eighths and sixteenths of `bpm`: 1 is all on beats, which
/// eighths are little short of, or every tune would be heard at twice its
/// tempo.
fn fit(onsets: &[f64], bpm: f64) -> f64 {
    let on = |parts: f64| {
        let turns = onsets.iter().map(|at| (core::f64::consts::TAU * at * bpm / 60.0 * parts).cos());
        turns.sum::<f64>() / onsets.len() as f64
    };
    0.15 * on(1.0) + 0.35 * on(2.0) + 0.5 * on(4.0)
}

/// The tempo notes struck at `onsets` (seconds from the first) were played
/// at: the one whose beats and their halves and quarters they fall on best,
/// near `project`'s of two that do as well (one twice the other). None for
/// fewer than four apart, or when none fits.
pub(crate) fn guess_tempo(onsets: &[f64], project: f64) -> Option<f64> {
    let mut apart: Vec<f64> = Vec::new();
    for at in onsets {
        // A chord is one onset.
        if apart.last().is_none_or(|last| at - last > 0.04) {
            apart.push(*at);
        }
    }
    let total = *apart.last()?;
    if apart.len() < 4 {
        return None;
    }
    let best_of = |upto: f64, tempos: &mut dyn Iterator<Item = f64>| -> Option<(f64, f64)> {
        let onsets = &apart[..apart.partition_point(|at| *at <= upto).max(4)];
        tempos
            .map(|bpm| {
                let away = (bpm / project.max(1.0)).log2();
                (bpm, fit(onsets, bpm) - 0.2 * away * away)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
    };
    // Coarsely over the first bars, then finer over more and more of it: a
    // small error in the tempo is a large one a minute on.
    let mut upto = 8.0;
    let (mut bpm, mut score) = best_of(upto, &mut (0..=560).map(|n| 50.0 + f64::from(n) * 0.25))?;
    let mut step = 0.25;
    while upto < total {
        upto *= 2.0;
        step /= 2.0;
        (bpm, score) = best_of(upto, &mut (-4..=4).map(|n| bpm + f64::from(n) * step))?;
    }
    (score > 0.25).then(|| (bpm * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(bpm: f64, eighths: &[u32]) -> Vec<f64> {
        eighths.iter().map(|n| f64::from(*n) * 30.0 / bpm).collect()
    }

    #[test]
    fn the_tempo_played_at_is_told_from_the_notes() {
        let tune = [0, 2, 3, 4, 6, 8, 10, 11, 12, 14, 16, 18, 19, 20, 22, 24];
        for bpm in [72.0, 96.0, 120.0, 143.0] {
            // In a song set a little faster, or slower, than it's played.
            for project in [bpm * 1.2, bpm, bpm * 0.85] {
                let guessed = guess_tempo(&steps(bpm, &tune), project).unwrap();
                assert!((guessed - bpm).abs() < 1.0, "{bpm} in {project}: {guessed}");
            }
        }
        assert_eq!(guess_tempo(&steps(120.0, &[0, 2, 4]), 120.0), None, "three notes say nothing");
    }

    #[test]
    fn played_by_a_person_for_a_minute_it_stays_with_them() {
        // Up to 15 ms early or late, the same each run.
        let mut seed = 7u32;
        let mut late = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (f64::from(seed >> 16 & 0x7fff) / 32_767.0 - 0.5) * 0.03
        };
        let onsets: Vec<f64> = (0..100)
            .map(|n| f64::from(n) * 60.0 / 92.0 + if n == 0 { 0.0 } else { late() })
            .collect();
        let guessed = guess_tempo(&onsets, 120.0).unwrap();
        assert!((guessed - 92.0).abs() < 0.3, "{guessed}");
    }
}
