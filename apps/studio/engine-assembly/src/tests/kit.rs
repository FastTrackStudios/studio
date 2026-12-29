//! A kit of layered sounds at the head of a track's chain (`fts:layers`), on
//! a pack made here: it plays its track's MIDI, an edit of it is followed as
//! it plays, and it is made again only when it can't be.

use std::path::Path;

use effect_making::EffectStatus;
use project::Project as _;
use sound_layers::{Action, Instrument, LayerChange, LayerId, LayerSettings, Part, PartId, Saved, Source};
use track::TrackId;

use super::instruments::{RATE, by_frame, by_hand, engine_with, left, play};
use crate::Engine;

const BLOCK: u32 = 512;
const TRACK: effect_chains::Owner = effect_chains::Owner::Track(TrackId(1));
const LAYER: LayerId = LayerId(1);

/// A folder with one pack: a second of 220 Hz under every key.
pub(super) struct Pack {
    _dir: tempfile::TempDir,
    file: std::path::PathBuf,
}

impl Pack {
    pub(super) fn new() -> Pack {
        let sine = super::instruments::Sine::new();
        let dir = tempfile::tempdir().expect("a temp dir");
        let file = dir.path().join("sine.signalpack");
        let root = sine.spec.parent().expect("its folder");
        let sound = root.join("sine.wav");
        sample_stream::cache::create_signal_pack(&file, &sine.spec, root, [sound.as_path()].into_iter()).expect("a pack");
        Pack { _dir: dir, file }
    }

    /// One part under all the keys, playing this pack.
    pub(super) fn kit(&self) -> Instrument {
        let part = Part {
            name: "All".into(),
            hits: vec![sound_layers::Hit {
                name: "Key".into(),
                low_key: 0,
                high_key: 127,
                cut: sound_layers::Cut::Nothing,
            }],
            ..Part::default()
        };
        let layer = Action::AddLayer {
            part: PartId(0),
            at: 0,
            source: Source {
                pack: self.file.display().to_string(),
                ..Source::default()
            },
            settings: LayerSettings::default(),
        };
        let kit = Instrument::default().apply(&Action::AddPart { at: 0, part }).expect("a part");
        kit.apply(&layer).expect("a layer")
    }
}

pub(super) fn text(kit: &Instrument) -> String {
    serde_json::to_string(&Saved::new(kit.clone())).expect("plain data")
}

pub(super) fn set(kit: &Instrument, change: LayerChange) -> Instrument {
    kit.apply(&Action::SetLayer { layer: LAYER, change }).expect("a change it takes")
}

/// `kit`, on a player of its own.
fn player(kit: &Instrument) -> (sound_layers_engine::Follower, sound_layers_engine::SoundLayersProcessor) {
    let setup = sound_layers_engine::Setup {
        rate: RATE.hz(),
        max_frames: BLOCK,
        find: sound_layers_engine::on_this_computer(),
    };
    let sounds = Box::new(|troubles: &[sound_layers_engine::Trouble]| assert_eq!(troubles, []));
    sound_layers_engine::Follower::new(setup, Some(&text(kit)), true, sounds).expect("a player")
}

/// The kit's state set to `state`, as its window would.
fn edit(engine: &Engine, state: &str) {
    let action = signal::ChainAction::SetBlockState {
        layer: signal::MAIN.into(),
        block: "10".into(),
        state: Some(state.into()),
    };
    engine
        .project
        .execute(project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner: TRACK,
            action,
        }))
        .unwrap();
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()))
}

fn made(engine: &Engine) -> u64 {
    engine.mix.lock().unwrap().made_effects
}

#[test]
fn a_midi_item_into_a_kit_renders_what_the_kit_plays_on_the_frames_worked_out_by_hand() {
    let pack = Pack::new();
    let kit = pack.kit();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    let ready = EffectStatus::Ready {
        name: "sound layers",
        latency: 0,
    };
    assert_eq!(engine.effects()[0].status, ready);
    play(&engine);
    let heard = left(engine.render_wav(96_000).unwrap());
    let (_follower, mut by_itself) = player(&kit);
    assert!(heard.iter().any(|sample| sample.abs() > 0.01), "it sounds");
    assert_eq!(heard, by_hand(&mut by_itself, &by_frame(false), 96_000));
}

#[test]
fn an_edit_is_followed_while_the_kit_plays_and_it_isnt_made_again() {
    let pack = Pack::new();
    let kit = pack.kit();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    play(&engine);
    // Up to 40,960: the first note rings, the second hasn't come.
    let before = left(engine.render_wav(80 * 512).unwrap());
    let was = made(&engine);
    edit(&engine, &text(&set(&kit, LayerChange::LevelDb(-6.0))));
    let after = left(engine.render_wav(96_000 - 80 * 512).unwrap());
    assert_eq!(made(&engine), was, "the same player goes on");
    // The second note, once the level has glided there: struck less hard
    // than the first, so against the same note unedited.
    let (_follower, mut by_itself) = player(&kit);
    let unedited = by_hand(&mut by_itself, &by_frame(false), 96_000);
    let second = 74_000 - 80 * 512;
    let ratio = loudest(&after[second..second + 4_000]) / loudest(&unedited[74_000..78_000]);
    assert!((ratio - 0.501).abs() < 0.01, "6 dB quieter ({ratio})");
    assert_eq!(before, unedited[..80 * 512]);
}

#[test]
fn a_layer_set_early_makes_room_for_itself_and_gives_it_back() {
    let pack = Pack::new();
    let kit = pack.kit();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    assert_eq!(engine.latency().unwrap(), 0);
    edit(&engine, &text(&set(&kit, LayerChange::ShiftMs(-10.0))));
    assert_eq!(engine.latency().unwrap(), 480);
    edit(&engine, &text(&kit));
    assert_eq!(engine.latency().unwrap(), 0);
}

#[test]
fn a_state_that_is_no_kit_is_said_and_a_good_one_brings_it_back() {
    let pack = Pack::new();
    let engine = engine_with("fts:layers", Some(text(&pack.kit())));
    edit(&engine, "a kit");
    assert!(matches!(engine.effects()[0].status, EffectStatus::Unavailable { .. }));
    edit(&engine, &text(&pack.kit()));
    assert!(matches!(engine.effects()[0].status, EffectStatus::Ready { .. }));
}

#[test]
fn a_kit_whose_pack_is_gone_plays_the_rest() {
    let mut kit = Pack::new().kit();
    kit.parts[0].layers[0].source.pack = Path::new("/no/such.signalpack").display().to_string();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    assert!(matches!(engine.effects()[0].status, EffectStatus::Ready { .. }));
    play(&engine);
    assert!(left(engine.render_wav(48_000).unwrap()).iter().all(|sample| *sample == 0.0));
}

/// Stopped long enough for the whole mix to be asleep: a strike wakes it.
#[test]
fn a_key_struck_by_hand_is_heard_while_the_song_stands_still() {
    let pack = Pack::new();
    let kit = pack.kit();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    assert_eq!(loudest(&left(engine.render_wav(5 * 48_000).unwrap())), 0.0);
    assert!(engine.strike(10, 60, 100));
    let heard = left(engine.render_wav(24_000).unwrap());
    assert!(loudest(&heard) > 0.01, "{}", loudest(&heard));
    assert!(!engine.strike(11, 60, 100), "there is no such block");
}

#[test]
fn a_state_being_tried_is_heard_and_the_song_doesnt_have_it() {
    let pack = Pack::new();
    let kit = pack.kit();
    let engine = engine_with("fts:layers", Some(text(&kit)));
    let song = engine.project.state();
    let strike = || {
        // A level that was changed glides to where it is now.
        engine.render_wav(BLOCK.into()).unwrap();
        assert!(engine.strike(10, 60, 100));
        // The key is let go of after a second.
        loudest(&left(engine.render_wav(3 * 48_000).unwrap()))
    };
    let as_it_was = strike();
    assert!(engine.hear_state(10, &text(&set(&kit, LayerChange::LevelDb(-6.0)))));
    let ratio = strike() / as_it_was;
    assert!((ratio - 0.501).abs() < 0.01, "6 dB quieter ({ratio})");
    assert_eq!(engine.project.state(), song);
    assert!(!engine.hear_state(10, "a kit"), "and what is no kit isn't taken");
    // Put in the song it is the same.
    edit(&engine, &text(&set(&kit, LayerChange::LevelDb(-6.0))));
    assert!((strike() / as_it_was - 0.501).abs() < 0.01);
}

/// A kit in a patch of a rig, the rig on a track: an edit is heard in the
/// note that is down. Built again, the patch would leave it as it was.
#[test]
fn a_kit_in_a_rig_on_a_track_is_followed_in_the_note_it_plays() {
    let pack = Pack::new();
    let kit = pack.kit();
    let rig = |kit: &Instrument| {
        let mut block = signal::Block::signal("kit", "layers");
        block.state = Some(text(kit));
        let patches = vec![("a".to_owned(), signal::Chain::serial("patch", vec![block]))];
        let playing = "a".into();
        serde_json::to_string(&signal::Patches { patches, playing }).expect("plain data")
    };
    // The first note is down from 24,000 to 36,000; the edit comes at 28,672.
    let heard = |now: &Instrument| {
        let engine = engine_with("fts:signal", Some(rig(&kit)));
        play(&engine);
        engine.render_wav(56 * 512).unwrap();
        edit(&engine, &rig(now));
        let after = left(engine.render_wav(15 * 512).unwrap());
        after[4_000..7_000].iter().fold(0.0_f32, |most, sample| most.max(sample.abs()))
    };
    let (as_it_was, quieter) = (heard(&kit), heard(&set(&kit, LayerChange::LevelDb(-12.0))));
    assert!(as_it_was > 0.01, "it sounds");
    assert!(
        (quieter / as_it_was - 0.251).abs() < 0.01,
        "12 dB quieter: {quieter} of {as_it_was}"
    );
}
