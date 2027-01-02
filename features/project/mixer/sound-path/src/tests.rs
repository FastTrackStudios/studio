//! A made-up kit, its gains and EQs set by hand, and what a trace adds up.

use automation::{AutomationAction, Envelope, EnvelopeId};
use curve::{Point, Scaling};
use effect_chains::{EffectsAction, Owner};
use mixer::MixerAction;
use parameters::{Address, Holder};
use project::{ProjectAction, ProjectState};
use render::{LeftOutWhy, SoundTraced, StepKind, TraceSound};
use routing::{RoutingAction, Send, SendId};
use signal::{Block, BlockKind, ChainAction};
use track::{Track, TrackId};

use super::{Plays, Strips, drum_of, trace};

const DRUMS: TrackId = TrackId(1);
const TOMS: TrackId = TrackId(2);
const MIC: TrackId = TrackId(3);
const SAMPLE: TrackId = TrackId(4);
const OTHER_TOM: TrackId = TrackId(5);
const VERB: TrackId = TrackId(6);

/// Strips by their numbers alone: a gain each, no pan.
struct Simple<'a>(&'a ProjectState);

fn gain(gain: f64) -> Plays {
    Plays {
        gains: [gain, 0.0, 0.0, gain],
        automated: false,
    }
}

impl Strips for Simple<'_> {
    fn trim(&self, track: TrackId) -> Plays {
        gain(10f64.powf(self.0.mixer.strip(track).trim / 20.0))
    }
    fn pre_fx(&self, _: TrackId, _: f64) -> Plays {
        gain(1.0)
    }
    fn fader(&self, track: Option<TrackId>, _: f64) -> Plays {
        let strip = track.map_or(self.0.mixer.master, |track| self.0.mixer.strip(track));
        gain(if strip.muted { 0.0 } else { strip.gain })
    }
    fn send(&self, send: SendId, _: f64) -> Plays {
        gain(self.0.routing.send(send).unwrap().gain)
    }
}

fn db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn kit() -> ProjectState {
    let inside = |id, name: &str, parent| Track {
        parent: Some(parent),
        ..Track::new(id, name)
    };
    ProjectState::from_parts(
        [
            Track::new(DRUMS, "Drums"),
            inside(TOMS, "Toms", DRUMS),
            inside(MIC, "T1 Mic", TOMS),
            inside(SAMPLE, "Tom 1 Sample", TOMS),
            inside(OTHER_TOM, "T2 Mic", TOMS),
            Track::new(VERB, "Verb"),
        ],
        [],
    )
}

fn done(song: &ProjectState, actions: Vec<ProjectAction>) -> ProjectState {
    song.apply_all(&actions).expect("allowed")
}

fn block(owner: Owner, id: &str, kind: &str, params: &[(String, f64)]) -> ProjectAction {
    let mut block = Block::new(id, BlockKind::Signal(kind.into()));
    block.params.extend(params.iter().cloned());
    let layer = signal::MAIN.to_owned();
    ProjectAction::Effects(EffectsAction {
        owner,
        action: ChainAction::AddBlock { layer, block, at: None },
    })
}

/// A bell on band 3 and nothing else.
fn bell(hz: f64, gain: f64) -> Vec<(String, f64)> {
    use eq::id;
    let of = |id: &str, value: f64| (eq::band_id(id, 2), value);
    vec![of(id::BAND_ON, 1.0), of(id::BAND_FREQ, hz), of(id::BAND_GAIN, gain)]
}

fn ask(tracks: &[TrackId]) -> TraceSound {
    TraceSound {
        tracks: tracks.to_vec(),
        at: 0.0,
        alone: false,
    }
}

fn traced(song: &ProjectState, asked: &TraceSound) -> SoundTraced {
    trace(song, &Simple(song), asked).expect("traced")
}

fn at(traced: &SoundTraced, curve: &[f64], hz: f64) -> f64 {
    let near = |a: &f64, b: &f64| (a / hz).ln().abs().total_cmp(&(b / hz).ln().abs());
    let band = (0..traced.hz.len()).min_by(|a, b| near(&traced.hz[*a], &traced.hz[*b])).unwrap();
    curve[band]
}

/// The mic +6 dB at 100 Hz, its sample +4, their folder +3; a trim of -2 on
/// the mic, its fader -5 and the folder's +1.
fn boosted() -> ProjectState {
    done(
        &kit(),
        vec![
            MixerAction::SetTrim { id: MIC, db: -2.0 }.into(),
            MixerAction::SetVolume {
                id: MIC.into(),
                gain: db(-5.0),
            }
            .into(),
            MixerAction::SetVolume {
                id: TOMS.into(),
                gain: db(1.0),
            }
            .into(),
            block(Owner::Track(MIC), "10", "eq", &bell(100.0, 6.0)),
            block(Owner::Track(SAMPLE), "20", "eq", &bell(100.0, 4.0)),
            block(Owner::Track(TOMS), "30", "eq", &bell(100.0, 3.0)),
        ],
    )
}

#[test]
fn a_mic_brings_its_sample_and_their_boosts_add_up() {
    let song = boosted();
    let traced = traced(&song, &ask(&[MIC]));
    let names: Vec<&str> = traced.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(names, ["T1 Mic", "Tom 1 Sample"], "and not the other tom");
    let way = &traced.layers[0].ways[0];
    assert_eq!(way.through, ["T1 Mic", "Toms", "Drums"]);
    assert!((way.gain_db.unwrap() + 6.0).abs() < 1e-6, "-2 -5 +1: {:?}", way.gain_db);
    assert!((at(&traced, &way.eq_db, 100.0) - 9.0).abs() < 0.1, "6 + 3");
    assert!(at(&traced, &way.eq_db, 5_000.0).abs() < 0.1);
    let low = &traced.stacks[0];
    assert_eq!((low.of.as_str(), low.shares.len()), ("Tom 1", 3));
    assert!(low.from_hz < 100.0 && low.to_hz > 90.0 && low.to_hz < 400.0, "{low:?}");
    let shares: Vec<f64> = low.shares.iter().map(|share| share.db.round()).collect();
    assert_eq!(shares, [6.0, 4.0, 3.0], "the folder's once");
    assert!(traced.findings[0].starts_with("Tom 1: "), "{:?}", traced.findings);
}

#[test]
fn alone_is_the_one_asked_for_and_a_folder_is_what_is_in_it() {
    let song = boosted();
    let alone = TraceSound {
        alone: true,
        ..ask(&[MIC])
    };
    assert_eq!(traced(&song, &alone).layers.len(), 1);
    let toms = traced(&song, &ask(&[TOMS]));
    let names: Vec<&str> = toms.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(names, ["T1 Mic", "Tom 1 Sample", "T2 Mic"]);
    let missing = trace(&song, &Simple(&song), &ask(&[TrackId(99)]));
    assert_eq!(missing, Err(render::ListenError::NoSuchTrack { track: TrackId(99) }));
}

/// A send after the fader has the fader in it, one before the effects has
/// neither; each is a way of its own after the main one.
#[test]
fn each_send_is_a_way_of_its_own_from_where_it_taps() {
    let send = |id, tap| Send {
        gain: db(-10.0),
        tap,
        ..Send::to_track(SendId(id), MIC, VERB)
    };
    let sends = [send(1, routing::Tap::PostFader), send(2, routing::Tap::PreFx)];
    let song = done(&boosted(), sends.map(|send| RoutingAction::AddSend { send }.into()).to_vec());
    let traced = traced(&song, &ask(&[MIC]));
    let ways = &traced.layers[0].ways;
    let gains: Vec<f64> = ways.iter().map(|way| way.gain_db.unwrap().round()).collect();
    assert_eq!(gains, [-6.0, -17.0, -12.0]);
    assert_eq!(ways[1].through, ["T1 Mic", "Verb"]);
    assert!((at(&traced, &ways[1].eq_db, 100.0) - 6.0).abs() < 0.1);
    assert!(at(&traced, &ways[2].eq_db, 100.0).abs() < 1e-9, "tapped before the EQ");
}

/// A track out of its folder goes the way its output says; one with no way
/// out at all doesn't reach the master.
#[test]
fn an_output_is_the_main_way_and_no_way_is_said() {
    let off = RoutingAction::SetParentSend { track: MIC, on: false };
    let song = done(&boosted(), vec![off.into()]);
    let nowhere = traced(&song, &ask(&[MIC]));
    assert!(nowhere.layers[0].ways.is_empty());
    assert!(
        nowhere.findings.contains(&"T1 Mic doesn't reach the master".to_owned()),
        "{:?}",
        nowhere.findings
    );
    let send = Send::to_track(SendId(1), MIC, VERB);
    let out = traced(&done(&song, vec![RoutingAction::AddSend { send }.into()]), &ask(&[MIC]));
    assert_eq!(out.layers[0].ways[0].through, ["T1 Mic", "Verb"]);
}

#[test]
fn what_follows_the_level_is_named_and_not_added() {
    let off = ChainAction::BypassBlock {
        layer: signal::MAIN.into(),
        block: "40".into(),
        bypass: true,
    };
    let mut moving = bell(100.0, 2.0);
    moving.push((eq::band_id(eq::id::BAND_DYN_RANGE, 2), -6.0));
    let song = done(
        &kit(),
        vec![
            block(Owner::Track(MIC), "10", "comp", &[]),
            block(Owner::Track(MIC), "11", "eq", &moving),
            block(Owner::Track(MIC), "12", "saturation", &[]),
            block(Owner::Track(MIC), "40", "gate", &[]),
            ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(MIC),
                action: off,
            }),
        ],
    );
    let traced = traced(&song, &ask(&[MIC]));
    let way = &traced.layers[0].ways[0];
    let left: Vec<(&str, LeftOutWhy)> = way.left_out.iter().map(|one| (one.block.as_deref().unwrap(), one.why)).collect();
    use LeftOutWhy::{FollowsLevel, Other};
    assert_eq!(
        left,
        [("10", FollowsLevel), ("11", FollowsLevel), ("12", Other)],
        "a gate that's off is nowhere"
    );
    assert!((at(&traced, &way.eq_db, 100.0) - 2.0).abs() < 0.1, "the still part is in");
    assert!(way.gain_db.unwrap().abs() < 1e-9);
}

/// An EQ's gain under an envelope is where that is at the time asked.
#[test]
fn an_automated_eq_is_read_at_the_time_asked() {
    let id = eq::band_id(eq::id::BAND_GAIN, 2);
    let parameter = eq::parameters()[eq::position(&id).unwrap()].clone();
    let ride = Envelope {
        points: vec![
            Point::new(0.0, parameter.normalize(0.0).get()),
            Point::new(1.0, parameter.normalize(0.0).get()),
            Point::new(1.001, parameter.normalize(8.0).get()),
        ],
        scaling: Scaling::Amplitude,
        ..Envelope::new(EnvelopeId(1), Address::new(Holder::Slot(10), parameter.id.clone()))
    };
    let song = done(&boosted(), vec![AutomationAction::AddEnvelope { envelope: ride }.into()]);
    for (when, wanted) in [(0.5, 0.0), (2.0, 8.0)] {
        let asked = TraceSound {
            at: when,
            alone: true,
            ..ask(&[MIC])
        };
        let traced = traced(&song, &asked);
        let eq = traced.layers[0].ways[0]
            .steps
            .iter()
            .find(|step| step.kind == StepKind::Eq)
            .unwrap();
        assert!(eq.automated);
        assert!((at(&traced, &eq.eq_db, 100.0) - wanted).abs() < 0.1, "at {when}: {:?}", eq.eq_db);
    }
}

#[test]
fn a_drum_is_known_by_its_name_and_its_folders() {
    let song = kit();
    let drum = |id| drum_of(&song.tracks, id);
    assert_eq!(drum(MIC).as_deref(), Some("Tom 1"));
    assert_eq!(drum(SAMPLE).as_deref(), Some("Tom 1"));
    assert_eq!(drum(OTHER_TOM).as_deref(), Some("Tom 2"));
    assert_eq!(drum(DRUMS), None);
    assert_eq!(drum(VERB), None);
    let inside = |id, name: &str, parent| Track {
        parent: Some(TrackId(parent)),
        ..Track::new(TrackId(id), name)
    };
    let tracks = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Snare", 1),
            inside(3, "Bottom", 2),
            inside(4, "S Samp", 1),
            inside(5, "OH", 1),
            Track::new(TrackId(6), "S Vox"),
            inside(7, "Floor Tom", 1),
        ],
        [],
    )
    .tracks;
    let drum = |id| drum_of(&tracks, TrackId(id));
    assert_eq!([drum(3).as_deref(), drum(4).as_deref()], [Some("Snare"), Some("Snare")]);
    assert_eq!(
        [drum(5), drum(6)],
        [None, None],
        "the kit together; a letter means nothing outside it"
    );
    assert_eq!(drum(7).as_deref(), Some("Floor Tom"));
}
