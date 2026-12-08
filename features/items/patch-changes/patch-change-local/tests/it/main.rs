//! The track's own Signal fx as a patch change mapping.

use effect_chains::{EffectsAction, Owner};
use patch_change::SoundTarget;
use patch_change_local::LocalRig;
use project::ProjectAction;

fn profile() -> signal_performance::Profile {
    signal_performance::worship_bass("/made/up/captures")
}

/// A project whose track 3 holds the profile on its Signal fx, block 12.
fn project() -> project::ProjectState {
    let mut block = signal::Block::signal("12", "signal");
    block.state = Some(serde_json::to_string(&profile()).unwrap());
    let actions: Vec<ProjectAction> = vec![
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(3), "Bass"),
        }
        .into(),
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(track::TrackId(3)),
            action: signal::ChainAction::ReplaceChain {
                chain: signal::Chain::serial("Bass", vec![block]),
            },
        }),
    ];
    let mut state = project::ProjectState::default();
    for action in actions {
        state = state.apply(&action).expect("applies");
    }
    state
}

fn rig() -> LocalRig {
    LocalRig::on_track(&project(), track::TrackId(3)).expect("the track holds a profile")
}

#[test]
fn the_track_with_a_profile_is_a_rig_and_one_without_isnt() {
    let rig = rig();
    assert_eq!(rig.block, 12);
    assert_eq!(rig.profile, profile());
    assert!(LocalRig::on_track(&project(), track::TrackId(4)).is_none());
}

#[test]
fn a_sound_sets_the_fxs_first_parameter_to_its_patchs_place() {
    let resolved = rig().resolve(&profile().stacks[1].patches[0].name).expect("a patch of it");
    assert_eq!(
        resolved.address,
        parameters::Address::new(parameters::Holder::Slot(12), parameters::ParameterId::Number(0))
    );
    assert_eq!(resolved.value, patch_change::place_value(1));
    assert_eq!(resolved.colour, profile().stacks[1].colour);
}

patch_change_conformance::suite!(rig);
