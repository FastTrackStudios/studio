//! Playing through a chain live, with the transport stopped: a guitar riff
//! (made up, `view_fixtures::live`) looped at the offline engine's inputs,
//! a track hearing its input always, its chain a drive, an amp (a made-up
//! capture) and a cabinet (a made-up impulse response). The taps between
//! the blocks hear each one's sound; the drive's knob turned up is heard at
//! once, with nothing remade; a chain saved as a preset is in the engine's
//! list straight away.

use super::studio_parts;
use crate::{Config, Engine, Output};
use effect_chains::{EffectsAction, Owner};
use project::{Project as _, ProjectAction};
use render::Listening as _;
use render::{Point, ReadTaps, Tap};
use signal::{Block, BlockKind, Chain, ChainAction, PresetAction};
use transport::{Transport, TransportAction};
use view_fixtures::live::{self, GUITAR};

const RATE: u32 = 48_000;
const BLOCK: u32 = 480;

/// The live fixture on an offline engine whose inputs hear the riff, its
/// chain the drive, the amp and the cabinet (files in `dir`), stopped.
fn live_rig(dir: &std::path::Path) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    let (capture, cabinet) = (dir.join("clean.nam"), dir.join("2x12.wav"));
    std::fs::write(&capture, live::capture(RATE)).unwrap();
    std::fs::write(&cabinet, live::cabinet(RATE)).unwrap();
    let mut blocks = vec![Block {
        name: "Drive".into(),
        ..Block::new("10", BlockKind::Signal("saturation".into()))
    }];
    blocks.extend(live::amp_and_cab(
        "11",
        "12",
        &capture.display().to_string(),
        &cabinet.display().to_string(),
    ));
    let mut actions = live::live().project.building_actions();
    actions.push(ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(GUITAR),
        action: ChainAction::ReplaceChain {
            chain: Chain::serial("Guitar", blocks),
        },
    }));
    engine.project.execute_all(actions).unwrap();
    engine
}

/// What the tap at `at` measured over the last `seconds`, RMS dBFS.
fn rms(engine: &Engine, at: Tap, seconds: f64) -> f64 {
    let point = Point { track: GUITAR, at };
    let read = engine.listening.read_live_taps(ReadTaps {
        point: Some(point),
        seconds: Some(seconds),
    });
    read.first()
        .and_then(|reading| reading.figures.as_ref())
        .map_or(f64::NEG_INFINITY, |figures| figures.rms_dbfs)
}

fn render(engine: &Engine, seconds: f64) {
    let mut out = Vec::new();
    engine.render_into((seconds * f64::from(RATE)) as u64, &mut out).unwrap();
}

#[test]
fn the_riff_plays_through_every_block_with_the_transport_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let engine = live_rig(dir.path());
    let taps = [
        Tap::FxIn { place: 1 },
        Tap::FxOut { place: 1 },
        Tap::FxOut { place: 2 },
        Tap::FxOut { place: 3 },
    ];
    for at in &taps {
        engine
            .listening
            .open_live_tap(
                Point {
                    track: GUITAR,
                    at: at.clone(),
                },
                Some(2.0),
            )
            .expect("a plain chain is tapped between its blocks");
    }
    render(&engine, 1.0);
    assert!(!engine.transport.state().playing, "stopped: heard through monitoring alone");
    let levels: Vec<f64> = taps.iter().map(|at| rms(&engine, at.clone(), 0.5)).collect();
    assert!(levels.iter().all(|db| *db > -45.0), "every block hears the riff: {levels:?}");
    assert!((levels[0] - levels[1]).abs() > 0.1, "the drive changes it: {levels:?}");
    assert!(
        (levels[2] - levels[3]).abs() > 0.1,
        "the cabinet's impulse response is read and changes it: {levels:?}"
    );
}

#[test]
fn the_drives_knob_turned_up_is_heard_at_once_and_nothing_is_remade() {
    let dir = tempfile::tempdir().unwrap();
    let engine = live_rig(dir.path());
    let after_drive = Point {
        track: GUITAR,
        at: Tap::FxOut { place: 1 },
    };
    engine.listening.open_live_tap(after_drive.clone(), Some(2.0)).unwrap();
    render(&engine, 0.6);
    let before = rms(&engine, after_drive.at.clone(), 0.5);
    let made = engine.effects_made();
    engine
        .project
        .execute(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::SetBlockParameter {
                layer: "Main".into(),
                block: "10".into(),
                parameter: saturation::id::OUTPUT.into(),
                value: 9.0,
            },
        }))
        .unwrap();
    render(&engine, 0.6);
    let after = rms(&engine, after_drive.at, 0.5);
    assert!(after > before + 6.0, "9 dB more out of the drive: {before} → {after}");
    assert_eq!(engine.effects_made(), made, "a value moved live: no effect made again");
}

#[test]
fn a_chain_saved_as_a_preset_is_in_the_engines_list_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let engine = live_rig(dir.path());
    assert!(engine.presets().chains.is_empty());
    let save = PresetAction::SaveChainPreset {
        id: signal::PresetId::new("my-tone"),
        name: "My tone".into(),
        owner: signal::Owner::Track(GUITAR.0),
    };
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Presets(save),
        })
        .expect("saved");
    let chains = engine.presets().chains;
    assert_eq!(chains.iter().map(|preset| preset.name.as_str()).collect::<Vec<_>>(), ["My tone"]);
    assert_eq!(chains[0].chain.lanes[0].blocks.len(), 3, "the drive, the amp and the cabinet");
}

/// A preset change while it plays: a block preset of the same processor
/// moves its values live (nothing made again: no gap, no click); one that
/// puts another processor there makes that block's effect again (a new
/// node, not crossfaded: said where the preset list is drawn).
#[test]
fn a_preset_keeping_the_processors_loads_live_and_one_changing_a_processor_remakes_it() {
    let dir = tempfile::tempdir().unwrap();
    let engine = live_rig(dir.path());
    let owner = signal::Owner::Track(GUITAR.0);
    let run = |action: PresetAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::Presets(action),
            })
            .expect("a preset action")
    };
    let set_output = |value: f64| {
        engine
            .project
            .execute(ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(GUITAR),
                action: ChainAction::SetBlockParameter {
                    layer: "Main".into(),
                    block: "10".into(),
                    parameter: saturation::id::OUTPUT.into(),
                    value,
                },
            }))
            .unwrap();
    };
    set_output(9.0);
    run(PresetAction::SaveBlockPreset {
        id: signal::PresetId::new("loud"),
        name: "Loud".into(),
        owner,
        layer: "Main".into(),
        block: "10".into(),
    });
    set_output(0.0);
    render(&engine, 0.2);
    let made = engine.effects_made();
    run(PresetAction::LoadBlockPreset {
        id: signal::PresetId::new("loud"),
        owner,
        layer: "Main".into(),
        block: "10".into(),
    });
    render(&engine, 0.2);
    assert_eq!(engine.effects_made(), made, "the same processor: its values moved live");
    let drive = engine.project.state().effects.chain(Owner::Track(GUITAR)).unwrap().lanes[0].blocks[0].clone();
    assert_eq!(drive.params.get(saturation::id::OUTPUT).copied(), Some(9.0));
    // The amp's preset onto the drive: another processor there.
    run(PresetAction::SaveBlockPreset {
        id: signal::PresetId::new("amp"),
        name: "Amp".into(),
        owner,
        layer: "Main".into(),
        block: "11".into(),
    });
    run(PresetAction::LoadBlockPreset {
        id: signal::PresetId::new("amp"),
        owner,
        layer: "Main".into(),
        block: "10".into(),
    });
    render(&engine, 0.2);
    assert_eq!(engine.effects_made(), made + 1, "another processor: that one effect made again");
}

/// Taps opened and closed many times between blocks (two windows following
/// one chain): the graph's changes queue up for the real-time side, and
/// the offline engine renders on, taking them, rather than refusing for ever.
#[test]
fn many_graph_changes_between_blocks_dont_stop_the_offline_engine() {
    let dir = tempfile::tempdir().unwrap();
    let engine = live_rig(dir.path());
    let point = Point {
        track: GUITAR,
        at: Tap::PreFx,
    };
    for _ in 0..40 {
        engine.listening.open_live_tap(point.clone(), Some(1.0)).unwrap();
        engine.listening.close_live_tap(point.clone());
    }
    engine.listening.open_live_tap(point.clone(), Some(1.0)).unwrap();
    // A window's frames: each render takes what's waiting, the next commits on.
    for _ in 0..10 {
        render(&engine, 0.1);
    }
    assert!(rms(&engine, Tap::PreFx, 0.2) > -45.0, "it rendered, and the tap hears the riff");
}

/// The worship bass profile's patches as the rig's.
fn worship_patches() -> signal::Patches {
    let profile = studio_parts::rig::starter();
    let rig = profile.rig_patches();
    let patches = rig
        .patches
        .into_iter()
        .map(|(id, mut chain)| {
            // The owner's captures are on his laptop only: elsewhere, the
            // scenes without them.
            for layer in &mut chain.lanes {
                layer.blocks.retain(|block| {
                    block.kind != signal::BlockKind::Signal("nam".into())
                        || block.state.as_deref().is_some_and(|path| std::path::Path::new(path).exists())
                });
            }
            (id, chain)
        })
        .collect();
    signal::Patches {
        patches,
        playing: rig.playing,
    }
}

/// Tonight's rig: every patch of the worship bass profile built, the riff
/// at the input heard at the output through the playing patch with the
/// transport stopped, and every switch heard with no step and no silence.
#[test]
fn the_rig_plays_every_patch_of_the_profile_live_and_switches_without_a_step() {
    let engine = std::sync::Arc::new(
        studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 128,
            ..Config::default()
        })
        .expect("the offline output always opens"),
    );
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    let patches = worship_patches();
    let control = engine.start_rig("Worship Bass", &patches, 0).expect("every patch builds");
    assert_eq!(control.patches().len(), patches.patches.len());
    let mut out = Vec::new();
    engine.render_into(u64::from(RATE) / 2, &mut out).unwrap();
    assert!(!engine.transport.state().playing, "stopped: heard through monitoring alone");
    let loudest = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(loudest(&out) > 0.01, "the riff is heard through the rig");
    for id in control.patches() {
        assert!(control.play(&id));
        let mut heard = Vec::new();
        engine.render_into(u64::from(RATE) / 2, &mut heard).unwrap();
        assert!(heard.iter().all(|s| s.is_finite()), "{id}: finite");
        assert!(loudest(&heard) > 0.01, "{id}: heard");
        assert!(
            loudest(&heard) < 1.0,
            "{id}: no clipping at the starting values ({})",
            loudest(&heard)
        );
        assert_eq!(control.playing(), id);
    }
}

/// The browser's capture swap: the playing scene rebuilt live with another
/// Tone Hammer capture (the owner's, on his laptop only), heard at once,
/// nothing lost, the same scene playing.
#[test]
fn a_capture_swapped_into_the_playing_scene_is_heard_at_once() {
    let profile = studio_parts::rig::starter();
    let clean = profile.stacks.iter().find(|stack| stack.id.0 == "clean").expect("Clean");
    let mut chain = clean.patches[0].chain.clone();
    let Some(hammer) = chain.lanes[0].blocks.iter_mut().find(|block| block.id == "hammer") else {
        return;
    };
    let Some(path) = hammer.state.clone().filter(|path| std::path::Path::new(path).exists()) else {
        return;
    };
    let other = std::path::Path::new(&path).with_file_name("AGS Med- AGS. Gain 5, Bass 5, Mid 5, Treble 5.nam");
    if !other.exists() {
        return;
    }
    let engine = std::sync::Arc::new(
        studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 128,
            ..Config::default()
        })
        .expect("the offline output always opens"),
    );
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    let control = engine.start_rig("Worship Bass", &worship_patches(), 0).expect("every patch builds");
    assert!(control.play("clean/clean"));
    let mut before = Vec::new();
    engine.render_into(u64::from(RATE) / 2, &mut before).unwrap();
    hammer.state = Some(other.display().to_string());
    control.replace_patch("clean/clean", &chain).expect("rebuilt live");
    let mut after = Vec::new();
    engine.render_into(u64::from(RATE) / 2, &mut after).unwrap();
    let loudest = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(after.iter().all(|s| s.is_finite()));
    assert!(loudest(&after) > 0.01, "heard after the swap");
    assert_eq!(control.playing(), "clean/clean");
    assert_eq!(control.bypassed("clean/clean", "hammer"), Some(false));
}

/// Beside a session: the rig takes a track of its own after the session's
/// (theirs untouched), and starting it again reuses that track.
#[test]
fn the_rig_beside_a_session_plays_on_a_track_of_its_own_and_starts_again_there() {
    use project::Project as _;
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(live_rig(dir.path()));
    let before: Vec<track::TrackId> = engine.project.state().tracks.all().iter().map(|track| track.id).collect();
    assert!(!before.is_empty(), "the session has tracks");
    let rig = signal::Patches {
        patches: vec![("a/1".into(), Chain::serial("one", vec![Block::signal("eq", "eq")]))],
        playing: "a/1".into(),
    };
    engine.start_rig("Bass", &rig, 0).expect("the rig starts beside the session");
    let after: Vec<track::TrackId> = engine.project.state().tracks.all().iter().map(|track| track.id).collect();
    assert_eq!(after.len(), before.len() + 1, "one track more");
    let rig_track = *after.iter().find(|id| !before.contains(id)).expect("the rig's track");
    assert!(before.iter().all(|id| id.0 < rig_track.0), "numbered after the session's");
    assert_eq!(
        engine.project.state().tracks.get(GUITAR).map(|track| track.name.clone()).as_deref(),
        Some("Guitar"),
        "theirs untouched"
    );
    let again = engine.start_rig("Bass", &rig, 0).expect("started again");
    assert_eq!(engine.project.state().tracks.all().len(), after.len(), "the same track");
    assert_eq!(again.patches(), ["a/1"]);
}

/// The rig started on an engine keeps the contract's promises.
fn started(patches: &signal::Patches) -> std::sync::Arc<dyn signal_performance::LiveRig> {
    let engine = std::sync::Arc::new(
        studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 128,
            ..Config::default()
        })
        .expect("the offline output always opens"),
    );
    engine.start_rig("Bass", patches, 0).expect("the rig starts")
}

signal_performance_conformance::suite!(rig, started);

fn two_patches() -> signal::Patches {
    signal::Patches {
        patches: vec![
            ("clean/one".into(), Chain::serial("clean", vec![Block::signal("eq", "eq")])),
            ("drive/one".into(), Chain::serial("drive", vec![Block::signal("comp", "comp")])),
        ],
        playing: "clean/one".into(),
    }
}

fn offline() -> std::sync::Arc<Engine> {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 128,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    std::sync::Arc::new(engine)
}

/// The rig is a track's Signal fx: its `patch` value, set as any block's
/// value is (automation, a mapped controller, the action), switches the
/// patch live, with nothing made again.
#[test]
fn the_signal_fxs_patch_value_switches_live_and_nothing_is_remade() {
    use project::Project as _;
    let engine = offline();
    let rig = engine.start_rig("Bass", &two_patches(), 0).expect("the rig starts");
    let track = engine
        .project
        .state()
        .tracks
        .all()
        .iter()
        .find(|track| track.name == "Bass")
        .map(|track| track.id)
        .expect("a track named after the profile");
    render(&engine, 0.2);
    let made = engine.effects_made();
    engine
        .project
        .execute(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(track),
            action: ChainAction::SetBlockParameter {
                layer: "Main".into(),
                block: "1".into(),
                parameter: signal::PATCH.into(),
                value: 1.0,
            },
        }))
        .expect("a value of the block");
    render(&engine, 0.2);
    assert_eq!(rig.playing(), "drive/one");
    assert_eq!(engine.effects_made(), made, "a value moved live: nothing made again");
    let chain = engine.project.state().effects.chain(Owner::Track(track)).cloned().expect("its fx");
    assert_eq!(
        chain.lanes[0].blocks[0].kind,
        BlockKind::Signal("signal".into()),
        "a Signal fx, nothing else"
    );
}

/// A session `signal-live` saved: its rig block (`rig`, the same patches)
/// still plays, as a Signal fx with patches.
#[test]
fn a_rig_block_signal_live_saved_still_plays() {
    use project::Project as _;
    let engine = offline();
    let mut block = Block::signal("1", crate::rig::NAME);
    block.state = Some(serde_json::to_string(&two_patches()).unwrap());
    let actions: Vec<ProjectAction> = vec![
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "Rig"),
        }
        .into(),
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(track::TrackId(1)),
            action: ChainAction::ReplaceChain {
                chain: Chain::serial("Rig", vec![block]),
            },
        }),
    ];
    engine.project.execute_all(actions).unwrap();
    render(&engine, 0.1);
    let control = engine.rig().expect("its patches were made");
    assert_eq!(control.patches(), ["clean/one", "drive/one"]);
}

/// The starter's scenes without their captures (files only his machine has).
fn made_up_profile(name: &str) -> signal_performance::Profile {
    let mut profile = signal_performance::worship_bass("/made/up/captures");
    profile.name = name.into();
    for lane in profile
        .stacks
        .iter_mut()
        .flat_map(|stack| stack.patches.iter_mut())
        .flat_map(|patch| patch.chain.lanes.iter_mut())
    {
        lane.blocks.retain(|block| block.kind != BlockKind::Signal("nam".into()));
    }
    profile
}

fn track_named(engine: &Engine, name: &str) -> track::TrackId {
    use project::Project as _;
    engine
        .project
        .state()
        .tracks
        .all()
        .iter()
        .find(|track| track.name == name)
        .map(|track| track.id)
        .expect("the track")
}

/// A profile loaded from the library is the session's: the track's Signal
/// fx holds it whole, and it plays.
#[test]
fn a_loaded_profile_is_held_whole_by_the_session_and_plays() {
    let engine = offline();
    let profile = made_up_profile("Made Up Bass");
    let (_, rig) = engine.load_profile(&profile, None, 0).expect("loaded");
    let track = track_named(&engine, "Made Up Bass");
    assert_eq!(
        engine.profile_on(track),
        Some(profile.clone()),
        "the session holds the whole profile"
    );
    assert_eq!(
        rig.patches(),
        profile.rig_patches().patches.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()
    );
    let mut out = Vec::new();
    engine.render_into(u64::from(RATE) / 4, &mut out).unwrap();
    assert!(out.iter().any(|s| *s != 0.0), "it plays");
}

/// Edited in the session: a value and a bypass reach the running patch,
/// and a patch given a block is built again inside the same fx: nothing
/// is made again, and the rig is the same track's.
#[test]
fn an_edited_profile_is_followed_live_and_nothing_is_remade() {
    use project::Project as _;
    let engine = offline();
    let mut profile = made_up_profile("Made Up Bass");
    let (_, rig) = engine.load_profile(&profile, None, 0).expect("loaded");
    let track = track_named(&engine, "Made Up Bass");
    render(&engine, 0.1);
    let made = engine.effects_made();
    let playing = profile.playing_id();
    let first = profile.blocks()[0].id.clone();
    profile.block_mut(&first).expect("a block").bypass = true;
    engine
        .project
        .execute(ProjectAction::Effects(
            engine.profile_edit(track, &profile).expect("the track holds a rig"),
        ))
        .expect("edited");
    render(&engine, 0.1);
    assert_eq!(rig.bypassed(&playing, &first), Some(true), "the bypass reached the running patch");
    let patch = profile.playing_patch_mut().expect("the playing patch");
    patch.chain.lanes[0].blocks.push(Block::signal("added", "eq"));
    engine
        .project
        .execute(ProjectAction::Effects(
            engine.profile_edit(track, &profile).expect("the track holds a rig"),
        ))
        .expect("edited");
    render(&engine, 0.1);
    assert_eq!(
        rig.bypassed(&playing, "added"),
        Some(false),
        "the patch was built again with its new block"
    );
    assert_eq!(engine.effects_made(), made, "nothing made again");
    assert_eq!(engine.profile_on(track), Some(profile));
}

/// Two tracks, two rigs: each track's patches are its own.
#[test]
fn two_tracks_keep_their_own_rigs() {
    let engine = offline();
    let (_, bass) = engine.load_profile(&made_up_profile("Bass Rig"), None, 0).expect("loaded");
    let guitar_track = track::TrackId(77);
    {
        use project::Project as _;
        engine
            .project
            .execute(
                track::TrackAction::AddTrack {
                    track: track::Track::new(guitar_track, "Guitar Rig"),
                }
                .into(),
            )
            .unwrap();
    }
    let mut guitar_profile = made_up_profile("Guitar Rig");
    guitar_profile.stacks.truncate(2);
    guitar_profile.playing = signal_performance::Playing {
        stack: guitar_profile.stacks[0].id.clone(),
        patch: guitar_profile.stacks[0].patches[0].id.clone(),
    };
    guitar_profile.switches = signal_performance::worship_bass("/x").switches;
    for switch in guitar_profile
        .switches
        .main
        .iter_mut()
        .chain(guitar_profile.switches.hold.iter_mut())
    {
        if matches!(switch, signal_performance::Switch::Stack(id) if !guitar_profile.stacks.iter().any(|stack| &stack.id == id)) {
            *switch = signal_performance::Switch::Empty;
        }
    }
    let (on, guitar) = engine
        .load_profile(&guitar_profile, Some(guitar_track), 0)
        .expect("loaded on its track");
    assert_eq!(on, guitar_track);
    assert_ne!(bass.patches(), guitar.patches(), "each its own");
    assert!(engine.rig_on(guitar_track).is_some() && engine.rig_on(track_named(&engine, "Bass Rig")).is_some());
    assert!(guitar.play(&guitar.patches()[1]));
    assert_ne!(bass.playing(), guitar.playing());
}

/// A patch change item on the rig's track: as the song plays past its
/// start, the track's Signal fx switches to the patch it asks for (by
/// the patch's id, so a renamed patch still answers), nothing made again;
/// an item asking for a sound this rig hasn't changes nothing.
#[test]
fn a_patch_change_item_switches_the_tracks_rig_as_the_song_plays() {
    use project::Project as _;
    let engine = offline();
    let profile = made_up_profile("Made Up Bass");
    let (track, rig) = engine.load_profile(&profile, None, 0).expect("loaded");
    let first = rig.playing();
    let wanted = profile.rig_patches().patches[3].0.clone();
    let items: Vec<ProjectAction> = vec![
        item::ItemAction::AddItem {
            item: patch_change::PatchChange::of(&wanted).item(item::ItemId(500), track, 0.5, 2.0),
        }
        .into(),
        item::ItemAction::AddItem {
            item: patch_change::PatchChange::of("No Such Sound").item(item::ItemId(501), track, 1.0, 2.0),
        }
        .into(),
    ];
    engine.project.execute_all(items).expect("the items go on the track");
    render(&engine, 0.05);
    let made = engine.effects_made();
    engine.transport.execute(TransportAction::Play).expect("plays");
    render(&engine, 0.4);
    assert_eq!(rig.playing(), first, "before the item: what was playing");
    render(&engine, 0.3);
    assert_eq!(rig.playing(), wanted, "from the item's start: its patch");
    render(&engine, 0.6);
    assert_eq!(rig.playing(), wanted, "a sound the rig hasn't changes nothing");
    assert_eq!(engine.effects_made(), made, "nothing made again");
}

/// Played through a limiter whose true-peak switch looks 47 frames ahead, a
/// live rig is heard that much later, and its round trip says so: with the
/// switch off, it's the device's alone.
#[test]
fn a_rigs_round_trip_counts_what_its_patch_holds_back() {
    let heard = |on: bool| {
        let mut limiter = Block::signal("limiter", "limiter");
        limiter.params.insert("true_peak".into(), f64::from(u8::from(on)));
        let patches = signal::Patches {
            patches: vec![("a/a".into(), Chain::serial("a", vec![limiter]))],
            playing: "a/a".into(),
        };
        let engine = offline();
        let rig = engine.start_rig("Bass", &patches, 0).expect("the rig starts");
        let mut out = Vec::new();
        engine.render_into(u64::from(RATE) / 2, &mut out).unwrap();
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        (rig.health().round_trip_frames, left)
    };
    let ((device, now), (total, later)) = (heard(false), heard(true));
    assert_eq!(total, device + 47);
    let loudest = now.iter().fold(0.0f32, |loudest, s| loudest.max(s.abs()));
    assert!(loudest > 0.01, "the riff is heard");
    // Past the rig's fade in, which the one that looks ahead plays 47 frames early.
    let off = (4_800..now.len() - 47)
        .map(|k| (later[k + 47] - now[k]).abs())
        .fold(0.0f32, f32::max);
    assert!(off < 1e-3 * loudest, "the same riff, 47 frames later: {off} of {loudest}");
}
