//! The page's sound into a track: a Signal rig's node (or a microphone)
//! into the worklet's input, heard through an armed, monitored track as the
//! desktop hears the sound card's.

use crate::{Command, WebEngine};
use mixer::{Input, MixerAction, Monitoring};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};
use transport::TransportAction;

const RATE: u32 = 48_000;
const BLOCK: u32 = 128;

/// A track taking input channel 2, armed, with `monitoring`.
fn project(monitoring: Monitoring) -> ProjectState {
    let id = TrackId(1);
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(id, "Guitar"),
        }
        .into(),
        MixerAction::SetInput {
            id,
            input: Some(Input::Audio { channel: 2 }),
            port: None,
        }
        .into(),
        MixerAction::SetRecordArm { id, armed: true }.into(),
        MixerAction::SetMonitoring { id, monitoring }.into(),
    ];
    actions
        .iter()
        .fold(ProjectState::default(), |project, action| project.apply(action).unwrap())
}

/// The loudest sample out over `blocks` blocks, with a constant 0.5 on
/// input `channel`.
fn loudest(engine: &mut WebEngine, channel: usize, blocks: usize) -> f32 {
    let mut loudest = 0.0f32;
    for _ in 0..blocks {
        engine.input_mut(channel).unwrap().fill(0.5);
        engine.render(BLOCK);
        let n = BLOCK as usize;
        loudest = engine.left()[..n]
            .iter()
            .chain(&engine.right()[..n])
            .fold(loudest, |most, s| most.max(s.abs()));
    }
    loudest
}

#[test]
fn a_monitored_track_hears_its_input_channel() {
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(project(Monitoring::On)).unwrap();
    assert!(loudest(&mut engine, 2, 40) > 0.2, "heard through the track");
    let mut other = WebEngine::new(RATE).unwrap();
    other.load(project(Monitoring::On)).unwrap();
    assert_eq!(loudest(&mut other, 0, 40), 0.0, "another channel isn't the track's");
}

#[test]
fn monitoring_follows_the_strip_and_auto_hears_only_while_stopped() {
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(project(Monitoring::Off)).unwrap();
    assert_eq!(loudest(&mut engine, 2, 20), 0.0, "monitoring off");
    let id = TrackId(1);
    let auto = MixerAction::SetMonitoring {
        id,
        monitoring: Monitoring::Auto,
    };
    engine.command(Command::Project(auto.into())).unwrap();
    assert!(loudest(&mut engine, 2, 20) > 0.2, "auto, stopped");
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    // Faders glide; past the glide, nothing.
    loudest(&mut engine, 2, 20);
    assert_eq!(loudest(&mut engine, 2, 20), 0.0, "auto, playing");
}

#[test]
fn saturation_insert_follows_settings_bypass_replacement_and_removal() {
    use effect_chains::{EffectChains, OwnedChain, Owner};
    let mut engine = WebEngine::new(RATE).unwrap();
    let with = |block: signal::Block| {
        let mut song = project(Monitoring::On);
        song.effects = EffectChains::from_parts(
            [OwnedChain {
                owner: Owner::Track(TrackId(1)),
                chain: signal::Chain::serial("input", vec![block]),
            }],
            |_| true,
        );
        song
    };
    let mut slot = signal::Block::signal("71", "saturation");
    slot.params.insert("mb_enabled".into(), 1.);
    slot.params.insert("mb_mute_1".into(), 1.);
    slot.params.insert("mb_oversample".into(), 2.);
    slot.state = Some(r#"{"b":true,"other":{"mb_enabled":1.0},"saved":{"Verse":{"mb_mute_1":1.0}}}"#.into());
    let song = with(slot.clone());
    let saved = serde_json::to_vec(&song).unwrap();
    let restored: project::ProjectState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.effects, song.effects);
    engine.load(restored).unwrap();
    loudest(&mut engine, 2, 100);
    assert!(loudest(&mut engine, 2, 10) < 1e-4);
    slot.bypass = true;
    engine.load(with(slot)).unwrap();
    assert!(loudest(&mut engine, 2, 40) > 0.2);
    engine.load(with(signal::Block::signal("71", "eq"))).unwrap();
    assert!(loudest(&mut engine, 2, 40) > 0.2);
    engine.load(project(Monitoring::On)).unwrap();
    assert!(engine.inserts.is_empty());
    assert!(loudest(&mut engine, 2, 40) > 0.2);
}

/// A chain wider than a pair, as an import brings one: its effects run over
/// its first pair here, and the song is still heard.
#[test]
fn a_wide_chain_s_effects_run_over_its_first_pair() {
    use effect_chains::{EffectChains, OwnedChain, Owner};
    let mut engine = WebEngine::new(RATE).unwrap();
    let blocks = vec![signal::Block::signal("71", "eq"), signal::Block::signal("72", "saturation")];
    let mut chain = signal::Chain::serial("input", blocks);
    (chain.inputs, chain.outputs) = (4, 4);
    let owned = OwnedChain {
        owner: Owner::Track(TrackId(1)),
        chain,
    };
    let mut song = project(Monitoring::On);
    song.effects = EffectChains::from_parts([owned], |_| true);
    assert_eq!(project_graph::width_of(&song, Owner::Track(TrackId(1))), 4);
    engine.load(song).unwrap();
    assert!(loudest(&mut engine, 2, 100) > 0.2);
}
