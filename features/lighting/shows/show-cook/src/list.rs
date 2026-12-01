//! A cue list following the transport, cooked: every DMX frame of a
//! stretch of the timeline played through the cue engine and encoded, as
//! old Studio's lighting runtime did each frame (`ignition` `Follower::follow`
//! then `ignition-viz` `tick_playback` and `apply_output`): the `Song`
//! speed master set to the tempo there, the `Song` playback's clock set to
//! the song's seconds and sought to its bar ("seek, don't fire"), every
//! playback ticked by the time since the last frame, the stack folded over
//! the rest values, and the fold encoded with the song player's colour
//! intents, the list's triggers (hits) advanced to the bar, released when
//! a cue is taken, their ringing summed over the fold and retired after it.
//! What isn't carried: the programmer (busking), which the engine doesn't
//! hold yet.

use std::collections::{BTreeMap, HashMap, HashSet};

use dmx_encode::{OutputFrame, Universes, encode};
use light_playback::{Class, Playbacks};
use light_show::{CueList, CuePlayer, SpeedMasters, TriggerBus};
use tempo_map::TempoMap;
use time::{SampleRate, Seconds};

use crate::schedule::{Builder, Schedule};
use crate::stage::{Stage, default_speeds};
use light_show::Show;

/// Where timeline second `at` is in bars, as a cue's position counts them.
#[must_use]
pub fn bars_at(tempo: &TempoMap, at: Seconds) -> show::Bars {
    let position = tempo.bar_at(at);
    show::Bars {
        bar: u32::try_from(position.bar.max(1)).unwrap_or(1),
        beat: f64::from(position.beat.max(1)) + position.fraction,
    }
}

/// The timeline sample DMX frame `k` shows: the last of its span.
#[must_use]
pub fn shows(k: u64, rate: SampleRate, hz: u32) -> u64 {
    show_player::frame_start(k + 1, rate.hz(), hz).saturating_sub(1)
}

/// What a cue list plays against, and how.
#[derive(Clone, Copy)]
pub struct ListCook<'a> {
    pub stage: &'a Stage,
    pub list: &'a CueList,
    pub tempo: &'a TempoMap,
    pub rate: SampleRate,
    /// DMX frames a second.
    pub hz: u32,
    /// The `Song` playback's master, 0 to 1.
    pub master: f32,
    /// The song's tempo map as the cue engine counts beats with it (cue
    /// timing in beats), if there is one.
    pub song: Option<&'a song_map::TempoMap>,
}

/// The cue list played frame by frame from the start of the timeline.
pub struct ListPlayer<'a> {
    cook: ListCook<'a>,
    playbacks: Playbacks,
    speeds: SpeedMasters,
    /// The time of the last frame played, in seconds.
    last: Option<f64>,
    triggers: TriggerBus,
    /// The cue the song was on last frame (taking one releases held hits).
    last_cue: Option<usize>,
}

impl<'a> ListPlayer<'a> {
    #[must_use]
    pub fn new(cook: ListCook<'a>) -> ListPlayer<'a> {
        let mut playbacks = Playbacks::new();
        let song = playbacks.push(Class::Song, CuePlayer::from_list(cook.list));
        playbacks.set_master(song, cook.master);
        ListPlayer {
            cook,
            playbacks,
            speeds: default_speeds(),
            last: None,
            triggers: TriggerBus::new(cook.list.triggers.clone()),
            last_cue: None,
        }
    }

    /// Move on to DMX frame `k` (frames are played in order), and say what
    /// it puts on the wire if `encode_it`.
    pub fn frame(&mut self, k: u64, encode_it: bool) -> Option<Universes> {
        let ListCook { stage, tempo, rate, hz, .. } = self.cook;
        let at = rate.seconds(time::Samples(i64::try_from(shows(k, rate, hz)).unwrap_or(i64::MAX)));
        #[expect(clippy::cast_possible_truncation, reason = "the show clock and tempo run in f32, as the old runtime's did")]
        let (secs, bpm, dt) = (at.0 as f32, tempo.tempo_at(at) as f32, self.last.map_or(0.0, |last| (at.0 - last) as f32));
        self.last = Some(at.0);
        self.speeds.insert("Song".to_string(), bpm);
        let show = Show {
            tempo: self.cook.song,
            ..stage.show(&self.speeds)
        };
        let position = bars_at(tempo, at);
        if let Some(song) = self.playbacks.of_class(Class::Song) {
            song.set_clock(secs);
            song.seek(position, &show);
        }
        self.triggers.advance(position, secs);
        // A new cue releases every held hit: the look has moved on.
        let song = self.playbacks.of_class(Class::Song);
        let now = song.as_ref().and_then(|p| p.current_index());
        let clock = song.map_or(secs, |p| p.clock());
        if now != self.last_cue {
            self.triggers.release();
            self.last_cue = now;
        }
        let ringing = self.triggers.output(&show, clock);
        self.playbacks.tick(dt);
        if !encode_it {
            self.triggers.retire(&show, clock);
            return None;
        }
        let keys: HashSet<_> = ringing.keys().cloned().collect();
        let mut values = self.playbacks.output_with_defaults(&show, &keys, &stage.defaults);
        // Hits sum over the show: two landing together are two hits.
        for (key, delta) in ringing {
            *values.entry(key).or_insert(0.0) += delta;
        }
        self.triggers.retire(&show, clock);
        let intents = self.playbacks.of_class(Class::Song).map(|song| song.output_intents(&show)).unwrap_or_default();
        let parked: BTreeMap<(u16, u16), u8> = BTreeMap::new();
        let mut universes = Universes::new();
        universes.set_channels(encode(
            &stage.table,
            &OutputFrame {
                values: &values,
                intents: &intents,
                parked_dmx: &parked,
            },
        ));
        Some(universes)
    }
}

/// Frames `from .. until` of `cook`, played from the start of the
/// timeline (frames before `from` are played and not encoded, so the
/// tracking, fades and clock are as they would be).
#[must_use]
pub fn cook_list(cook: ListCook<'_>, from: u64, until: u64) -> Schedule {
    let mut player = ListPlayer::new(cook);
    let mut builder = Builder::new(&cook.stage.table.universes(), from, cook.rate.hz(), cook.hz);
    for k in 0..until {
        if let Some(state) = player.frame(k, k >= from) {
            builder.push(&state);
        }
    }
    builder.finish()
}

/// The number of DMX frames that cover `seconds` of timeline.
#[must_use]
pub fn frames_for(seconds: f64, rate: SampleRate, hz: u32) -> u64 {
    let samples = rate.samples(Seconds(seconds)).0.max(0);
    let k = u128::try_from(samples).unwrap_or(0) * u128::from(hz.max(1)) / u128::from(rate.hz());
    u64::try_from(k).unwrap_or(u64::MAX) + 1
}

/// Nothing to play: a schedule of every patched universe at its rest.
#[must_use]
pub fn at_rest(stage: &Stage, rate: SampleRate, hz: u32) -> Schedule {
    let mut builder = Builder::new(&stage.table.universes(), 0, rate.hz(), hz);
    let values: HashMap<_, _> = stage.defaults.clone();
    let mut universes = Universes::new();
    universes.set_channels(dmx_encode::encode_values(&stage.table, &values));
    builder.push(&universes);
    builder.finish()
}

/// A cue list following the transport, owned, for the cook thread.
pub struct ListSource {
    pub stage: std::sync::Arc<Stage>,
    pub list: CueList,
    pub tempo: TempoMap,
    pub rate: SampleRate,
    pub hz: u32,
    pub master: f32,
    /// How much timeline to cook, in seconds.
    pub seconds: f64,
    /// The song's tempo map as the cue engine reads it.
    pub song: Option<song_map::TempoMap>,
}

impl crate::cooker::Source for ListSource {
    fn rate(&self) -> SampleRate {
        self.rate
    }
    fn hz(&self) -> u32 {
        self.hz
    }
    fn universes(&self) -> Vec<u16> {
        self.stage.table.universes()
    }
    fn frames(&self) -> u64 {
        frames_for(self.seconds, self.rate, self.hz)
    }
    fn stateless(&self) -> bool {
        false
    }
    fn play(&self) -> crate::cooker::Play<'_> {
        let mut player = ListPlayer::new(ListCook {
            stage: &self.stage,
            list: &self.list,
            tempo: &self.tempo,
            rate: self.rate,
            hz: self.hz,
            master: self.master,
            song: self.song.as_ref(),
        });
        Box::new(move |k, encode| player.frame(k, encode))
    }
}

/// Every patched universe at rest, for as long as the timeline runs.
pub struct RestSource {
    pub stage: std::sync::Arc<Stage>,
    pub rate: SampleRate,
    pub hz: u32,
    pub seconds: f64,
}

impl crate::cooker::Source for RestSource {
    fn rate(&self) -> SampleRate {
        self.rate
    }
    fn hz(&self) -> u32 {
        self.hz
    }
    fn universes(&self) -> Vec<u16> {
        self.stage.table.universes()
    }
    fn frames(&self) -> u64 {
        frames_for(self.seconds, self.rate, self.hz)
    }
    fn stateless(&self) -> bool {
        true
    }
    fn play(&self) -> crate::cooker::Play<'_> {
        let mut universes = Universes::new();
        universes.set_channels(dmx_encode::encode_values(&self.stage.table, &self.stage.defaults));
        Box::new(move |_, encode| encode.then(|| universes.clone()))
    }
}

/// The project's tempo map as the cue engine's (`song_map`): each tempo
/// point at the bar and beat it falls on, with its tempo and meter. A ramp
/// is a step at its start (the cue engine's map has no ramps).
#[must_use]
pub fn song_tempo(tempo: &TempoMap) -> song_map::TempoMap {
    let signature = |s: tempo_map::TimeSignature| song_map::TimeSignature {
        numerator: s.numerator,
        denominator: s.denominator,
    };
    let mut points = vec![song_map::TempoPoint {
        at: show::Bars::START,
        bpm: tempo.bpm,
        time_signature: signature(tempo.signature),
    }];
    let mut meter = tempo.signature;
    for point in tempo.points() {
        meter = point.signature.unwrap_or(meter);
        let at = bars_at(tempo, Seconds(point.at));
        let point = song_map::TempoPoint {
            at,
            bpm: point.bpm,
            time_signature: signature(meter),
        };
        if at == show::Bars::START {
            points[0] = point;
        } else {
            points.push(point);
        }
    }
    song_map::TempoMap::new(points)
}
