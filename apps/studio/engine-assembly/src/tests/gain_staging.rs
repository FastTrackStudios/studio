//! Gain staging through the engine, offline: two sines of known loudness
//! brought to a target by their trims, each or together, as one undo step.

use super::studio_parts;
use project::Project as _;

use gain_staging::{GainStagingAction, Held, MatchLoudness, Staged, Target, Where};
use serde_json::json;
use time::SampleRate;
use track::TrackId;

use crate::{Config, Engine, Output};

const RATE: u32 = 48_000;

/// Track `n`, a second of a 1 kHz sine on both sides at each of
/// `amplitudes` (LUFS is the amplitude in dB), and a silent track.
fn song(dir: &std::path::Path, amplitudes: &[f64]) -> Engine {
    tones(dir, amplitudes, 2)
}

pub(super) fn tones(dir: &std::path::Path, amplitudes: &[f64], seconds: u32) -> Engine {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    let (mut tracks, mut items) = (Vec::new(), Vec::new());
    for (n, amplitude) in amplitudes.iter().enumerate() {
        let id = n + 1;
        let mut writer = hound::WavWriter::create(dir.join(format!("Media/{id}.wav")), spec).unwrap();
        for k in 0..seconds * RATE {
            let amplitude = if k < seconds.saturating_sub(3) * RATE {
                amplitude * 0.45
            } else {
                *amplitude
            };
            writer
                .write_sample(((f64::from(k) / 48.0 * std::f64::consts::TAU).sin() * amplitude) as f32)
                .unwrap();
        }
        writer.finalize().unwrap();
        tracks.push(json!({"id": id, "name": format!("Sine {id}")}));
        items.push(
            json!({"id": id, "track": id, "kind": "audio", "position": 0, "length": seconds, "data": {"source": format!("Media/{id}.wav")}}),
        );
    }
    tracks.push(json!({"id": 9, "name": "Silent"}));
    let description = dir.join("song.json");
    std::fs::write(&description, json!({"tracks": tracks, "items": items}).to_string()).unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine.open(&description).unwrap();
    engine
}

fn ask(tracks: &[u64]) -> MatchLoudness {
    let tracks = tracks.iter().map(|id| TrackId(*id)).collect();
    MatchLoudness {
        tracks,
        span: None,
        target: Target {
            lufs: -23.0,
            max_true_peak: -6.0,
        },
        control: Where::Trim,
        together: false,
        dry_run: false,
    }
}

fn stage(engine: &Engine, wanted: MatchLoudness) -> Result<Staged, actions::Refusal> {
    let action = actions::Action::GainStaging(GainStagingAction::MatchLoudness(wanted));
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action,
        })
        .map(|answer| serde_json::from_value(answer.expect("the moves")).expect("reads"))
}

fn trims(engine: &Engine) -> Vec<f64> {
    let state = engine.project.state();
    [1, 2]
        .map(|id| (state.mixer.strip(TrackId(id)).trim * 10.0).round() / 10.0)
        .to_vec()
}

#[test]
fn each_track_is_brought_to_the_target_by_its_trim_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    // -20 and -32 LUFS.
    let engine = song(dir.path(), &[0.1, 0.025_119]);
    let dry = stage(
        &engine,
        MatchLoudness {
            dry_run: true,
            ..ask(&[1, 2, 9])
        },
    )
    .unwrap();
    assert!(!dry.done && trims(&engine) == [0.0, 0.0], "asked only what it would do");
    assert_eq!(
        dry.moves.iter().find(|one| one.track == TrackId(9)).and_then(|one| one.held),
        Some(Held::Silent)
    );

    let staged = stage(&engine, ask(&[1, 2, 9])).unwrap();
    assert!(staged.done);
    assert_eq!(trims(&engine), [-3.0, 9.0]);
    // Staged already: measured after the trims, nothing's left to move.
    let again = stage(&engine, ask(&[1, 2])).unwrap();
    assert!(again.moves.iter().all(|one| one.by_db.abs() < 0.1), "{again:?}");
    engine
        .project
        .execute(project::ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    if trims(&engine) != [0.0, 0.0] {
        // The second asking moved hundredths of a dB: a step of its own.
        engine
            .project
            .execute(project::ProjectAction::History(project::HistoryAction::Undo))
            .unwrap();
    }
    assert_eq!(trims(&engine), [0.0, 0.0], "both back in one step");
}

#[test]
fn together_their_balance_stays() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &[0.1, 0.025_119]);
    stage(
        &engine,
        MatchLoudness {
            together: true,
            ..ask(&[1, 2])
        },
    )
    .unwrap();
    assert_eq!(trims(&engine), [-3.0, -3.0]);
}

#[test]
fn a_silent_track_alone_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &[0.1]);
    let refused = stage(&engine, ask(&[9])).unwrap_err();
    assert!(refused.to_string().contains("nothing is heard"), "{refused}");
}

#[test]
fn a_folder_isnt_staged_by_a_trim_nothing_goes_through() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &[0.1]);
    engine
        .project
        .execute(
            track::TrackAction::MoveTrack {
                id: TrackId(1),
                to: 1,
                parent: Some(TrackId(9)),
            }
            .into(),
        )
        .unwrap();
    let staged = stage(&engine, ask(&[1, 9])).unwrap();
    let held = |id: u64| staged.moves.iter().find(|one| one.track == TrackId(id)).and_then(|one| one.held);
    assert_eq!((held(1), held(9)), (None, Some(Held::Received)));
    assert_eq!(engine.project.state().mixer.strip(TrackId(9)).trim, 0.0);
}

/// A folder and what's in it, by their faders: together the folder alone
/// moves, each alone what's inside it does, and one moved by hand while it
/// was measured stays.
#[test]
fn a_folder_and_its_tracks_arent_moved_twice() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &[0.1]);
    let inside = track::TrackAction::MoveTrack {
        id: TrackId(1),
        to: 1,
        parent: Some(TrackId(9)),
    };
    engine.project.execute(inside.into()).unwrap();
    let wanted = |together| MatchLoudness {
        control: Where::Fader,
        together,
        dry_run: true,
        ..ask(&[1, 9])
    };
    let held = |staged: &Staged| [1, 9].map(|id| staged.moves.iter().find(|one| one.track == TrackId(id)).and_then(|one| one.held));
    assert_eq!(held(&stage(&engine, wanted(true)).unwrap()), [Some(Held::Nested), None]);
    let each = stage(&engine, wanted(false)).unwrap();
    assert_eq!(held(&each), [None, Some(Held::Nested)]);
    // The same through a bus, in place of the folder.
    let out = track::TrackAction::MoveTrack {
        id: TrackId(1),
        to: 0,
        parent: None,
    };
    let send = routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(9));
    let bussed = |on| routing::RoutingAction::SetParentSend { track: TrackId(1), on };
    engine
        .project
        .execute_all(vec![
            out.into(),
            routing::RoutingAction::AddSend { send }.into(),
            bussed(false).into(),
        ])
        .unwrap();
    assert_eq!(held(&stage(&engine, wanted(true)).unwrap()), [Some(Held::Nested), None]);
    assert_eq!(held(&stage(&engine, wanted(false)).unwrap()), [None, Some(Held::Nested)]);
    // A reverb it's sent to isn't its way out, its folder on or off.
    let beside = |output| routing::RoutingAction::SetSendOutput {
        id: routing::SendId(1),
        output,
    };
    engine.project.execute(beside(false).into()).unwrap();
    assert_eq!(held(&stage(&engine, wanted(true)).unwrap()), [None, None]);
    engine.project.execute(beside(true).into()).unwrap();
    // Sent to an effect beside its folder, both move together.
    engine.project.execute(bussed(true).into()).unwrap();
    assert_eq!(held(&stage(&engine, wanted(true)).unwrap()), [None, None]);
    let mut state = engine.project.state();
    assert_eq!(crate::gain_staged(&each, &state).len(), 1);
    let by_hand = mixer::MixerAction::SetVolume {
        id: TrackId(1).into(),
        gain: 0.5,
    };
    state = state.apply(&by_hand.into()).unwrap();
    assert!(crate::gain_staged(&each, &state).is_empty(), "somebody's hand was there since");
}

#[test]
fn prepared_trim_and_fader_match_the_offline_strip() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &[0.137]);
    let mut request = render::Listen {
        points: [render::Tap::PreFx, render::Tap::PostFader]
            .map(|at| render::Point { track: TrackId(1), at })
            .to_vec(),
        span: render::Span {
            from: 0.,
            to: engine.project.state().end(),
        },
        solo: Default::default(),
        fresh: true,
        exact: false,
        bands: Default::default(),
    };
    let reference = engine.levels.get(&request).unwrap();
    engine.levels.prepare(&[TrackId(1)], &|| true);
    let files = std::fs::read_dir(dir.path().join("Peaks"))
        .unwrap()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "levels"))
        .count();
    assert_eq!(files, 2);
    request.fresh = false;
    assert_eq!(engine.levels.get(&request).unwrap(), reference);
}

#[test]
fn stage_the_loudest_three_seconds_and_lock_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let engine = tones(dir.path(), &[0.1], 9);
    let strip = || engine.project.state().mixer.strip(TrackId(1));
    let mut wanted = ask(&[1]);
    wanted.control = serde_json::from_value(json!("lock_short_term")).unwrap();
    wanted.dry_run = true;
    let preview = stage(&engine, wanted.clone()).unwrap();
    assert!((preview.moves[0].by_db + 3.).abs() < 0.1, "{preview:?}");
    assert!(!strip().volume_locked && strip().gain == 1.);
    wanted.dry_run = false;
    stage(&engine, wanted.clone()).unwrap();
    assert!(strip().volume_locked);
    let level = strip().locked_level.expect("locked at a level");
    assert_eq!(level.target_lufs, -23.);
    assert!(level.holds(level.measured_lufs), "{level:?}");
    assert!((20. * strip().gain.log10() + 3.).abs() < 0.1);
    assert!(stage(&engine, wanted.clone()).is_err());
    wanted.dry_run = true;
    assert!(stage(&engine, wanted).unwrap().moves[0].by_db.abs() < 0.1);
    engine
        .project
        .execute(project::ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    assert!(!strip().volume_locked && strip().gain == 1. && strip().locked_level.is_none());
}
