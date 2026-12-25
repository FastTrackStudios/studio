//! The show evaluated live: each DMX frame worked out when it's due, from
//! the show as it is now and the time, and nothing worked out ahead.
//!
//! [`Lights`] is everything one frame reads and what it changes, built on
//! the control side whenever the show, the patch or the tempo changes
//! ([`Lights::build`]) and then owned by whoever evaluates (the show
//! engine's processor, or its lighting tick). [`Lights::evaluate`] works
//! out frame `k` exactly as old Studio's runtime did (the `list` cook is
//! that sequence, kept as the tests' oracle) and **allocates nothing**:
//!
//! - its working memory is an arena made with the lights, sized on the
//!   control side by evaluating the show's frames once there, and reset
//!   before each frame (`light-arena`);
//! - what time doesn't change is worked out when the lights are built:
//!   the player as it stands once each positioned cue has landed (the cue
//!   list played forward over the frame grid, as play-through takes each
//!   cue: one cloned cue player per cue), every recipe's units on the rig
//!   (`CuePlayer::prepare`, `TriggerBus::prepare`), the rest values, the
//!   patch's emitters. Evaluating a frame swaps the landed player of the
//!   cue under the playhead into the playback stack and works out its
//!   values at the frame's time: phasers, hits, fades in progress, colour.
//!
//! **Hand playback** is a second `Song` playback in the same stack, above
//! the timeline's (the `show` contract's "hand and timeline"): the stack
//! decides who wins. Its player runs on wall time (`evaluate`'s `wall_dt`).
//! A GO is taken on the control side, on a copy of the hand player brought
//! to the evaluator's hand time, and the result swapped in
//! ([`Lights::take_hand`]); the one it replaces goes back to be freed.

use std::sync::Arc;

use dmx_encode::{CHANNELS, encode_in};
use fixture::{Attribute, ChanId};
use light_arena::{Alloc, Arena, GlobalMap};
use light_playback::{Class, Playback, Playbacks};
use light_show::{CueList, CuePlayer, Show, SpeedMasters, TriggerBus};
use tempo_map::TempoMap;
use time::{SampleRate, Samples, Seconds};

use crate::list::{bars_at, shows};
use crate::stage::{Stage, default_speeds};

/// The most universes a frame carries (`dmx::UNIVERSES`).
pub const UNIVERSES: usize = dmx::UNIVERSES;

/// One evaluated frame: each universe's 512 channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Which universe each slot is; 0 for a slot not in use.
    pub numbers: [u16; UNIVERSES],
    pub levels: Box<[[u8; CHANNELS]; UNIVERSES]>,
}

impl Frame {
    /// A frame of `universes` (at most [`UNIVERSES`]), all at zero.
    #[must_use]
    pub fn new(universes: &[u16]) -> Frame {
        let mut numbers = [0; UNIVERSES];
        for (slot, number) in numbers.iter_mut().zip(universes) {
            *slot = *number;
        }
        Frame {
            numbers,
            levels: Box::new([[0; CHANNELS]; UNIVERSES]),
        }
    }

    /// Universe `number`'s levels, if the frame carries it.
    #[must_use]
    pub fn universe(&self, number: u16) -> Option<&[u8; CHANNELS]> {
        self.numbers
            .iter()
            .position(|n| *n == number && number != 0)
            .map(|slot| &self.levels[slot])
    }
}

/// What a frame reads and changes, besides its working memory.
#[derive(Clone)]
struct State {
    stage: Arc<Stage>,
    defaults: GlobalMap<(ChanId, Attribute), f32>,
    tempo: TempoMap,
    song: Option<song_map::TempoMap>,
    rate: SampleRate,
    hz: u32,
    /// The timeline's playback (entry 0) and the hand's (entry 1).
    playbacks: Playbacks,
    /// The landed player of each cue, by index, and one before any cue
    /// (the last); the one in use is in `playbacks`, `current` says which.
    landed: Vec<CuePlayer>,
    current: usize,
    /// The frame each cue first lands on, by index (0 before any cue).
    starts: Vec<u64>,
    triggers: TriggerBus,
    last_cue: Option<usize>,
    speeds: SpeedMasters,
    /// The timeline time and frame of the last frame evaluated.
    last: Option<f64>,
    last_k: Option<u64>,
    /// A new hand take was swapped in since the last frame.
    hand_starts: bool,
}

/// How far before the cue under the playhead a jump replays the hits, in
/// frames: a hit fired then may still ring.
const HIT_TAIL: u64 = 80;

/// The show as it plays now, and the memory to evaluate it in.
pub struct Lights {
    state: State,
    arena: Arena,
    frame: Frame,
}

/// What [`Lights::build`] plays.
pub struct Playing<'s> {
    pub stage: Arc<Stage>,
    /// The cue list following the transport, its section places resolved;
    /// `None` plays every fixture at rest (and hand takes on it).
    pub list: Option<&'s CueList>,
    pub tempo: &'s TempoMap,
    pub rate: SampleRate,
    /// DMX frames a second.
    pub hz: u32,
    /// The `Song` playback's master, 0 to 1.
    pub master: f32,
}

impl Lights {
    /// Build on the control side: the landed player of each positioned
    /// cue, every recipe prepared, the rest values, and an arena as big as
    /// the show's biggest frame needs (found by evaluating its frames here,
    /// once, on a copy).
    #[must_use]
    pub fn build(playing: &Playing<'_>) -> Lights {
        let Playing {
            stage,
            list,
            tempo,
            rate,
            hz,
            master,
        } = playing;
        let empty = CueList::default();
        let list = list.unwrap_or(&empty);
        let song = crate::list::song_tempo(tempo);
        let mut speeds = default_speeds();
        let (mut landed, starts) = landed(stage, list, tempo, &song, *rate, *hz, &mut speeds);
        let current = landed.len() - 1;
        let mut playbacks = Playbacks::new();
        let timeline = playbacks.push(Class::Song, landed[current].clone());
        playbacks.set_master(timeline, *master);
        // The hand's, above it in the stack; off until a take plays.
        playbacks.entries.push(Playback {
            class: Class::Song,
            player: CuePlayer::new(Vec::new()),
            enabled: false,
            master: 1.0,
        });
        let show = Show {
            tempo: Some(&song),
            ..stage.show(&speeds)
        };
        let mut triggers = TriggerBus::new(list.triggers.clone());
        triggers.prepare(&show);
        let defaults = GlobalMap::collect(stage.defaults.iter().map(|(k, v)| (k.clone(), *v)));
        let state = State {
            stage: stage.clone(),
            defaults,
            tempo: (*tempo).clone(),
            song: Some(song),
            rate: *rate,
            hz: *hz,
            playbacks,
            landed: std::mem::take(&mut landed),
            current,
            starts,
            triggers,
            last_cue: None,
            speeds,
            last: None,
            last_k: None,
            hand_starts: false,
        };
        let frame = Frame::new(&stage.table.universes());
        // How much memory a frame takes: every cue's first frame and the
        // frames around it, evaluated on a copy.
        let mut trial = Lights {
            state: state.clone(),
            arena: Arena::new(),
            frame: frame.clone(),
        };
        let mut most = 0;
        for k in trial.state.sample_frames() {
            trial.evaluate(k, 1.0 / (*hz).max(1) as f32);
            most = most.max(trial.arena.allocated_bytes());
        }
        Lights {
            state,
            arena: Arena::with_capacity(most.saturating_mul(2).max(1 << 20)),
            frame,
        }
    }

    /// The arena's room, in bytes: what a frame may use without asking the
    /// allocator for more.
    #[must_use]
    pub fn room(&self) -> usize {
        self.arena.allocated_bytes()
    }

    /// The frame last evaluated.
    #[must_use]
    pub const fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Work out timeline frame `k` (its state at the last sample of its
    /// span), `wall_dt` seconds of wall time after the last one (what the
    /// hand take runs on). Allocates nothing.
    pub fn evaluate(&mut self, k: u64, wall_dt: f32) -> &Frame {
        let at = seconds_of(k, self.state.rate, self.state.hz);
        self.evaluate_at(k, at, wall_dt)
    }

    /// Frame `k` of a run worked out at the timeline time `at` instead of
    /// the time its last sample is (a frame-golden harness's exact
    /// instants: `light-frames`). `k` only tells play (the next frame)
    /// from a jump. Allocates nothing.
    pub fn evaluate_at(&mut self, k: u64, at: Seconds, wall_dt: f32) -> &Frame {
        let state = &mut self.state;
        // The same frame again: the transport stopped, a hand take running
        // over it.
        let again = state.last_k == Some(k);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the show clock and tempo run in f32, as the old runtime's did"
        )]
        let (secs, bpm) = (at.0 as f32, state.tempo.tempo_at(at) as f32);
        let jumped = state.last_k.is_some_and(|last| last + 1 != k && !again);
        state.last = Some(at.0);
        state.last_k = Some(k);
        if let Some(song) = state.speeds.get_mut("Song") {
            *song = bpm;
        }
        let position = bars_at(&state.tempo, at);
        // The landed player of the cue under the playhead.
        let index = state.playbacks.entries[0].player.index_at(position);
        let slot = index.unwrap_or(state.landed.len() - 1);
        if slot != state.current {
            std::mem::swap(&mut state.playbacks.entries[0].player, &mut state.landed[state.current]);
            std::mem::swap(&mut state.playbacks.entries[0].player, &mut state.landed[slot]);
            state.current = slot;
        }
        if jumped {
            state.replay_hits(slot, k, &mut self.arena);
        }
        self.arena.reset();
        let alloc = Alloc::Arena(&self.arena);
        if let Some(song) = state.speeds.get_mut("Song") {
            *song = bpm;
        }
        let show = Show {
            tempo: state.song.as_ref(),
            alloc,
            ..state.stage.show(&state.speeds)
        };
        state.playbacks.entries[0].player.set_clock(secs);
        state.triggers.advance(position, secs);
        let clock = state.playbacks.entries[0].player.clock();
        if index != state.last_cue {
            state.triggers.release();
            state.last_cue = index;
        }
        let ringing = state.triggers.output_in(&show, clock);
        // The timeline's player isn't ticked: its clock is the timeline's
        // time, set above, and the cue under the playhead has landed (`seek`
        // lands each at the end of its fade). Old Studio's recorder did the
        // same (`frozen_at`: `set_clock`, never `tick`; viz
        // `playback.rs:775-778,827-832`). A tick ran every effect a frame
        // ahead of the song, and a landed stage's progress on to exactly 1
        // where landing leaves it a rounding short.
        let wall_dt = if std::mem::take(&mut state.hand_starts) { 0.0 } else { wall_dt };
        state.playbacks.entries[1].player.tick_holding(wall_dt);
        let (mut values, mut intents) = state.playbacks.output_in(&show, state.defaults.get());
        // A hit that sets a fixture's emitters directly (a lamp's ring
        // red, its blinder alone) is what that fixture shows while it
        // rings: the cue's colour beneath isn't solved over the hit's
        // values (old Studio's viz `playback.rs`, the recital show,
        // voyager f2941105).
        for (chan, attr) in ringing.keys() {
            if matches!(attr, Attribute::ColorAdd { .. }) && state.stage.mixes(*chan) {
                intents.remove(chan);
            }
        }
        // Hits sum over the show: two landing together are two hits.
        for (key, delta) in ringing {
            *values.entry(key).or_insert(0.0) += delta;
        }
        state.triggers.retire(&show, clock);
        let parked = std::collections::BTreeMap::new();
        let bytes = encode_in(&state.stage.table, &values, &intents, &parked, alloc);
        let frame = &mut self.frame;
        for levels in frame.levels.iter_mut() {
            levels.fill(0);
        }
        for (universe, channel, level) in bytes {
            if let Some(slot) = frame.numbers.iter().position(|n| *n == universe && universe != 0)
                && let Some(byte) = frame.levels[slot].get_mut(usize::from(channel))
            {
                *byte = level;
            }
        }
        &self.frame
    }

    /// Carry what plays on from `older` (an earlier build of the same show,
    /// replaced by an edit): the hand take, the hits ringing, where the
    /// playhead was. Allocates nothing.
    pub fn carry_from(&mut self, older: &mut Lights) {
        let (new, old) = (&mut self.state, &mut older.state);
        std::mem::swap(&mut new.playbacks.entries[1], &mut old.playbacks.entries[1]);
        new.triggers.carry_from(&old.triggers);
        new.last_cue = old.last_cue;
        new.last = old.last;
        new.last_k = old.last_k;
    }

    /// Put `hand` in as the hand take (made on the control side); the one
    /// it replaces comes back in `hand`, to be freed there. A take that goes
    /// on from the one playing is first brought to its time: the control
    /// side made it from a copy a moment behind. Allocates nothing.
    pub fn take_hand(&mut self, hand: &mut Hand) {
        let entry = &mut self.state.playbacks.entries[1];
        let behind = entry.player.clock() - hand.player.clock();
        if !hand.fresh && entry.enabled && behind > 0.0 {
            hand.player.tick_holding(behind);
        }
        std::mem::swap(&mut entry.player, &mut hand.player);
        std::mem::swap(&mut entry.enabled, &mut hand.on);
        // A new take starts at its first frame, not the time since the
        // frame before it.
        self.state.hand_starts = hand.fresh;
    }

    /// The hand player's clock (seconds since its take began, on wall time).
    #[must_use]
    pub fn hand_clock(&self) -> f32 {
        self.state.playbacks.entries[1].player.clock()
    }

    /// A hand take plays.
    #[must_use]
    pub fn hand_on(&self) -> bool {
        self.state.playbacks.entries[1].enabled
    }
}

/// A hand take as the control side hands it over: the hand's cue player
/// (prepared against the stage), whether a take plays at all, and whether
/// it starts now (a first GO) or goes on from the one playing.
#[derive(Debug, Clone)]
pub struct Hand {
    pub player: CuePlayer,
    pub on: bool,
    pub fresh: bool,
}

impl crate::tick::Evaluate for Lights {
    type Hand = Hand;
    fn evaluate(&mut self, k: u64, wall_dt: f32) -> &Frame {
        Lights::evaluate(self, k, wall_dt)
    }
    fn carry_from(&mut self, older: &mut Self) {
        Lights::carry_from(self, older);
    }
    fn rate_hz(&self) -> (u32, u32) {
        (self.state.rate.hz(), self.state.hz)
    }
    fn take_hand(&mut self, hand: &mut Hand) {
        Lights::take_hand(self, hand);
    }
    fn hand_on(&self) -> bool {
        Lights::hand_on(self)
    }
    fn hand_clock(&self) -> f32 {
        Lights::hand_clock(self)
    }
    fn hand_starts(&self) -> bool {
        self.state.hand_starts
    }
}

impl State {
    /// After a jump to frame `k` (cue slot `slot` under it): the hits as
    /// play-through has them ringing there, the bus replayed from a little
    /// before the cue's first frame. Allocates nothing.
    fn replay_hits(&mut self, slot: usize, k: u64, arena: &mut Arena) {
        let from = self.starts.get(slot).copied().unwrap_or(0).saturating_sub(HIT_TAIL);
        let before = seconds_of(from.saturating_sub(1), self.rate, self.hz);
        self.triggers.locate(bars_at(&self.tempo, before));
        let mut cue = self.playbacks.entries[0].player.index_at(bars_at(&self.tempo, before));
        for j in from..k {
            let at = seconds_of(j, self.rate, self.hz);
            #[expect(clippy::cast_possible_truncation, reason = "the show clock and tempo run in f32")]
            let (secs, bpm) = (at.0 as f32, self.tempo.tempo_at(at) as f32);
            if let Some(song) = self.speeds.get_mut("Song") {
                *song = bpm;
            }
            let position = bars_at(&self.tempo, at);
            self.triggers.advance(position, secs);
            let now = self.playbacks.entries[0].player.index_at(position);
            if now != cue {
                self.triggers.release();
                cue = now;
            }
            arena.reset();
            let show = Show {
                tempo: self.song.as_ref(),
                alloc: Alloc::Arena(arena),
                ..self.stage.show(&self.speeds)
            };
            self.triggers.retire(&show, secs);
        }
        self.last_cue = cue;
    }

    /// Frames that between them use as much memory as any: each cue's
    /// first frame, and the four after it (hits, fades in progress).
    fn sample_frames(&self) -> Vec<u64> {
        let mut frames = vec![0];
        for at in self.playbacks.entries[0].player.cues().iter().filter_map(light_show::Cue::position) {
            let seconds = song_seconds(&self.tempo, at);
            let k = crate::list::frames_for(seconds, self.rate, self.hz).saturating_sub(1);
            frames.extend(k..k + 5);
        }
        frames.sort_unstable();
        frames.dedup();
        frames
    }
}

/// Where bar position `at` is in seconds on the project's tempo map.
fn song_seconds(tempo: &TempoMap, at: show::Bars) -> f64 {
    let whole = at.beat.floor();
    #[expect(clippy::cast_possible_truncation, reason = "a beat in a bar is small")]
    let position = tempo_map::BarPosition {
        bar: i32::try_from(at.bar).unwrap_or(i32::MAX),
        beat: whole as i32,
        fraction: at.beat - whole,
    };
    tempo.seconds_at_bar(position).0
}

/// The player as play-through leaves it once each cue under the playhead
/// has landed: the list played forward over the frame grid as the old
/// runtime did (`set_clock`, `seek`), a copy kept at each cue's first
/// frame, every one prepared. One more, last: before any cue.
fn landed(
    stage: &Stage,
    list: &CueList,
    tempo: &TempoMap,
    song: &song_map::TempoMap,
    rate: SampleRate,
    hz: u32,
    speeds: &mut SpeedMasters,
) -> (Vec<CuePlayer>, Vec<u64>) {
    let mut player = CuePlayer::from_list(list);
    let empty = player.clone();
    let mut slots: Vec<Option<CuePlayer>> = vec![None; list.cues.len()];
    let mut starts = vec![0; list.cues.len() + 1];
    let last_place = list
        .cues
        .iter()
        .filter_map(|c| c.position())
        .map(|p| song_seconds(tempo, p))
        .fold(0.0, f64::max);
    let until = crate::list::frames_for(last_place, rate, hz) + 1;
    let mut last: Option<usize> = None;
    for k in 0..=until {
        let at = rate.seconds(Samples(i64::try_from(shows(k, rate, hz)).unwrap_or(i64::MAX)));
        let position = bars_at(tempo, at);
        let index = player.index_at(position);
        if index == last {
            continue;
        }
        last = index;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the show clock and tempo run in f32, as the old runtime's did"
        )]
        let (secs, bpm) = (at.0 as f32, tempo.tempo_at(at) as f32);
        speeds.insert("Song".to_string(), bpm);
        let show = Show {
            tempo: Some(song),
            ..stage.show(speeds)
        };
        player.set_clock(secs);
        player.seek(position, &show);
        if let Some(i) = index
            && slots.get(i).is_some_and(Option::is_none)
        {
            slots[i] = Some(player.clone());
            starts[i] = k;
        }
    }
    let show = Show {
        tempo: Some(song),
        ..stage.show(speeds)
    };
    let mut landed: Vec<CuePlayer> = slots.into_iter().map(|slot| slot.unwrap_or_else(|| empty.clone())).collect();
    landed.push(empty);
    for player in &mut landed {
        player.prepare(&show);
    }
    (landed, starts)
}

/// The seconds of timeline frame `k` shows, for a caller that needs it.
#[must_use]
pub fn seconds_of(k: u64, rate: SampleRate, hz: u32) -> Seconds {
    rate.seconds(Samples(i64::try_from(shows(k, rate, hz)).unwrap_or(i64::MAX)))
}
