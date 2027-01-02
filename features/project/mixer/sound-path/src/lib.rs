//! What a track's sound goes through on its way to the master, read off the
//! song at one time ([`trace`]): its trim, every EQ's curve, every send and
//! fader, its folders' and buses' too. Nothing is rendered.
//!
//! How loud a strip plays is the engine's to say ([`Strips`]): one rule for
//! automation, VCAs and pan, wherever it's asked. What an EQ does is the EQ's
//! own design ([`eq_dsp::stage::curve_db`]). What neither says is named and
//! left out ([`render::NotAdded`]).

mod drum;

pub use drum::drum_of;

use effect_chains::Owner;
use mixer_view_model::{effect_rides, inserts};
use project::ProjectState;
use render::{Bands, LayerTraced, NotAdded, LeftOutWhy, SoundTraced, Step, StepKind, TraceSound, Way};
use routing::{Send, SendId, Tap};
use signal::Block;
use track::TrackId;

/// The rate the EQs' curves are worked out at, Hz.
const RATE: f64 = 48_000.0;

/// What a strip does to a stereo sound: left to left, left to right, right
/// to left, right to right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plays {
    pub gains: [f64; 4],
    /// An envelope or a placed snapshot moves it.
    pub automated: bool,
}

impl Plays {
    /// Its gain as dB: of both sides' power together, for sides as loud as
    /// each other. None: silent.
    fn db(self) -> Option<f64> {
        let power = self.gains.iter().map(|gain| gain * gain).sum::<f64>() / 2.0;
        (power > 1e-15).then(|| 10.0 * power.log10())
    }

    fn does_nothing(self) -> bool {
        !self.automated && self.db().is_some_and(|db| db.abs() < 1e-6)
    }
}

/// The song's strips as they play `at` seconds in, whatever is soloed.
pub trait Strips {
    fn trim(&self, track: TrackId) -> Plays;
    /// Its volume and pan automation before its effects.
    fn pre_fx(&self, track: TrackId, at: f64) -> Plays;
    /// Its fader, or the master's; silent where it or a folder it's in is muted.
    fn fader(&self, track: Option<TrackId>, at: f64) -> Plays;
    fn send(&self, send: SendId, at: f64) -> Plays;
}

/// The sounds `asked` for, traced to the master.
///
/// # Errors
///
/// The request's own refusal, and a track that isn't there.
pub fn trace(song: &ProjectState, strips: &dyn Strips, asked: &TraceSound) -> Result<SoundTraced, render::ListenError> {
    asked.check()?;
    if let Some(track) = asked.tracks.iter().find(|track| song.tracks.get(**track).is_none()) {
        return Err(render::ListenError::NoSuchTrack { track: *track });
    }
    let hz = Bands::Third.centres();
    let way = Walk {
        song,
        strips,
        at: asked.at,
        hz: &hz,
    };
    let layers = sounds(song, asked).into_iter().map(|track| way.layer(track)).collect();
    Ok(SoundTraced::of(asked.at, hz.clone(), layers))
}

/// The tracks that are `asked` for: a folder's sounds in its place, then
/// those that play the same drums.
fn sounds(song: &ProjectState, asked: &TraceSound) -> Vec<TrackId> {
    let all = song.tracks.all();
    let is_sound = |id: TrackId| song.items.on(id).next().is_some() || !all.iter().any(|track| track.parent == Some(id));
    let mut out: Vec<TrackId> = Vec::new();
    let mut add = |id: TrackId| {
        if !out.contains(&id) {
            out.push(id);
        }
    };
    for asked in &asked.tracks {
        all.iter()
            .filter(|track| song.tracks.is_within(track.id, *asked) && is_sound(track.id))
            .for_each(|track| add(track.id));
    }
    if !asked.alone {
        let drums: Vec<String> = asked.tracks.iter().filter_map(|track| drum_of(&song.tracks, *track)).collect();
        all.iter()
            .filter(|track| is_sound(track.id) && !drum::is_only_heard_by_effects(&song.tracks, track.id))
            .filter(|track| drum_of(&song.tracks, track.id).is_some_and(|drum| drums.contains(&drum)))
            .for_each(|track| add(track.id));
    }
    out
}

/// A way so far.
#[derive(Clone, Default)]
struct Going {
    through: Vec<TrackId>,
    steps: Vec<Step>,
    left_out: Vec<NotAdded>,
}

struct Walk<'a> {
    song: &'a ProjectState,
    strips: &'a dyn Strips,
    at: f64,
    hz: &'a [f64],
}

impl Walk<'_> {
    fn layer(&self, track: TrackId) -> LayerTraced {
        let mut going = Going::default();
        self.step(&mut going, StepKind::Trim, Some(track), self.strips.trim(track), String::new());
        let pre_fx = self.strips.pre_fx(track, self.at);
        self.step(&mut going, StepKind::PreFx, Some(track), pre_fx, String::new());
        let mut ways = Vec::new();
        self.through(track, going, &mut ways);
        LayerTraced {
            track,
            name: self.name(Some(track)),
            plays: drum_of(&self.song.tracks, track),
            ways,
        }
    }

    fn name(&self, track: Option<TrackId>) -> String {
        track.map_or_else(
            || "Master".to_owned(),
            |track| self.song.tracks.get(track).map_or_else(String::new, |track| track.name.clone()),
        )
    }

    /// A strip's part, where it does anything; a fader always.
    fn step(&self, going: &mut Going, kind: StepKind, track: Option<TrackId>, plays: Plays, name: String) {
        if kind != StepKind::Fader && plays.does_nothing() {
            return;
        }
        going.steps.push(Step {
            kind,
            track,
            on: self.name(track),
            name,
            block: None,
            gain_db: plays.db(),
            eq_db: Vec::new(),
            automated: plays.automated,
        });
    }

    /// On through `track`'s effects and out of it, each way out to its end.
    /// Its way to its folder or output is walked before its sends, so the
    /// first way to arrive is the main one.
    fn through(&self, track: TrackId, mut going: Going, ways: &mut Vec<Way>) {
        if going.through.contains(&track) || ways.len() >= render::MAX_WAYS {
            return;
        }
        going.through.push(track);
        let before = going.clone();
        self.effects(&mut going, Some(track), Owner::Track(track));
        let after_effects = going.clone();
        self.step(
            &mut going,
            StepKind::Fader,
            Some(track),
            self.strips.fader(Some(track), self.at),
            String::new(),
        );

        let routing = &self.song.routing;
        let parent = self.song.tracks.get(track).and_then(|track| track.parent);
        let parent = parent.filter(|parent| self.song.tracks.get(*parent).is_some());
        let sends: Vec<&Send> = routing.sends_from(track).filter(|send| is_sound(send)).collect();
        let in_folder = routing.parent_send(track);
        let out = routing::way_out(sends.iter().copied()).filter(|_| !in_folder).map(|send| send.id);
        if in_folder {
            match parent {
                Some(folder) => self.through(folder, going.clone(), ways),
                None => self.master(going.clone(), ways),
            }
        }
        let first = |send: &&&Send| Some(send.id) == out;
        for send in sends.iter().filter(first).chain(sends.iter().filter(|send| !first(send))) {
            let Some(to) = send.to_track_id() else { continue };
            let mut sent = match send.tap {
                Tap::PreFx => before.clone(),
                Tap::PreFader => after_effects.clone(),
                Tap::PostFader => going.clone(),
            };
            let plays = self.strips.send(send.id, self.at);
            self.step(&mut sent, StepKind::Send, Some(track), plays, self.name(Some(to)));
            self.through(to, sent, ways);
        }
    }

    fn master(&self, mut going: Going, ways: &mut Vec<Way>) {
        if ways.len() >= render::MAX_WAYS {
            return;
        }
        self.effects(&mut going, None, Owner::Master);
        self.step(&mut going, StepKind::Fader, None, self.strips.fader(None, self.at), String::new());
        let through = going.through.iter().map(|track| self.name(Some(*track))).collect();
        ways.push(Way::of(through, going.steps, going.left_out, self.hz.len()));
    }

    /// The effects of one chain: each EQ a step, everything else that
    /// changes the sound named.
    fn effects(&self, going: &mut Going, track: Option<TrackId>, owner: Owner) {
        let Some(chain) = self.song.effects.chain(owner).filter(|chain| !chain.bypass) else {
            return;
        };
        let on = self.name(track);
        let left = |name: String, block: Option<String>, why| NotAdded {
            track,
            on: on.clone(),
            name,
            block,
            why,
        };
        let Some(layer) = chain.plain() else {
            if chain
                .lanes
                .iter()
                .any(|layer| layer.blocks.iter().any(|block| !chain.is_block_off(layer, block)))
            {
                going.left_out.push(left(chain.name.clone(), None, LeftOutWhy::ParallelLayers));
            }
            return;
        };
        let plays = |block: &&Block| !chain.is_block_off(layer, block) && !makes_the_sound(block);
        for block in layer.blocks.iter().filter(plays) {
            let name = inserts::block_name(block);
            let id = Some(block.id.clone());
            match self.does(block) {
                Does::Eq(eq) => {
                    for why in eq.beside {
                        going.left_out.push(left(name.clone(), id.clone(), why));
                    }
                    going.steps.push(Step {
                        kind: StepKind::Eq,
                        track,
                        on: on.clone(),
                        name,
                        block: id,
                        gain_db: Some(eq.output_db),
                        eq_db: eq.curve,
                        automated: eq.automated,
                    });
                }
                Does::NotSaid(why) => going.left_out.push(left(name, id, why)),
            }
        }
        let make_up: f64 = layer
            .trims
            .iter()
            .filter(|trim| !layer.bypass_phases.contains(&trim.phase))
            .map(|trim| f64::from(trim.gain_db))
            .sum();
        if make_up.abs() > 1e-6 {
            let gain = 10f64.powf(make_up / 20.0);
            let plays = Plays {
                gains: [gain, 0.0, 0.0, gain],
                automated: false,
            };
            self.step(going, StepKind::Chain, track, plays, chain.name.clone());
        }
    }

    fn does(&self, block: &Block) -> Does {
        let processor = block.kind.processor().to_string();
        let Some(ours) = processor.strip_prefix("fts:") else {
            return Does::NotSaid(LeftOutWhy::Plugin);
        };
        match ours {
            "eq" if block.wet < 1.0 => Does::NotSaid(LeftOutWhy::PartlyMixed),
            "eq" => self.eq(block),
            _ if FOLLOW_THE_LEVEL.contains(&ours) => Does::NotSaid(LeftOutWhy::FollowsLevel),
            _ => Does::NotSaid(LeftOutWhy::Other),
        }
    }

    /// An EQ as it's set, with what its envelopes say there.
    fn eq(&self, block: &Block) -> Does {
        let known = eq::parameters();
        let mut plain: Vec<f64> = known
            .iter()
            .map(|parameter| {
                block
                    .params
                    .get(&signal::parameter_key(&parameter.id))
                    .copied()
                    .unwrap_or(parameter.default)
            })
            .collect();
        let rides = block
            .slot_number()
            .map(|id| effect_rides::Moving::on(self.song, id))
            .unwrap_or_default();
        effect_rides::show(&known, &mut plain, &rides.at(self.at));
        let mut values = eq_dsp::stage::Values::default();
        for (value, plain) in values.0.iter_mut().zip(plain) {
            *value = plain;
        }
        let bands = || (0..eq::BANDS).filter(|band| values.sounds(*band));
        let parametric = values.model() == 0;
        if parametric && (values.get(eq::id::DELTA) > 0.5 || (0..eq::BANDS).any(|band| values.band(band, eq::id::BAND_FOCUS) > 0.5)) {
            return Does::NotSaid(LeftOutWhy::Listening);
        }
        let mut beside = Vec::new();
        if parametric && bands().any(|band| values.band(band, eq::id::BAND_DYN_RANGE).abs() > 1e-3) {
            beside.push(LeftOutWhy::FollowsLevel);
        }
        if parametric && values.get(eq::id::AUTO_GAIN) > 0.5 {
            beside.push(LeftOutWhy::AutoGain);
        }
        Does::Eq(Eq {
            curve: eq_dsp::stage::curve_db(&values, RATE, self.hz),
            output_db: values.get(eq::id::OUTPUT),
            automated: !rides.is_empty(),
            beside,
        })
    }
}

/// Ours whose gain follows the level.
const FOLLOW_THE_LEVEL: [&str; 10] = [
    "comp",
    "gate",
    "limiter",
    "master-limiter",
    "de-esser",
    "transient",
    "multiband",
    "bass-channel",
    "vocal-leveling",
    "leveler",
];

struct Eq {
    curve: Vec<f64>,
    output_db: f64,
    automated: bool,
    /// What of it isn't in the curve.
    beside: Vec<LeftOutWhy>,
}

enum Does {
    Eq(Eq),
    NotSaid(LeftOutWhy),
}

/// Whether a send carries its track's sound onto the other's first pair: not
/// notes, not a key into a sidechain, not muted.
fn is_sound(send: &Send) -> bool {
    let first_pair = matches!(send.to, routing::Destination::Track { channels, .. } if channels.start < 2);
    send.audio.is_some() && !send.muted && first_pair
}

/// Whether a block is where the sound starts, or changes notes: nothing on
/// the sound's way.
fn makes_the_sound(block: &Block) -> bool {
    let processor = block.kind.processor().to_string();
    block.kind.is_instrument() || processor == "fts:layers" || inserts::NOTE_EFFECTS.iter().any(|(id, _)| *id == processor)
}

#[cfg(test)]
mod tests;
