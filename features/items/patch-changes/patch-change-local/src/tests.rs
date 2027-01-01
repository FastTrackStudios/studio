//! The track's own Signal fx as a patch change mapping.

use crate::LocalRig;
use effect_chains::{EffectsAction, Owner};
use item::Item;
use midi_item::{Body, Message, MidiItem};
use patch_change::{PatchChange, SoundTarget};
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

/// Track 4 has no Signal fx: its programs are named, as a plug-in's or
/// hardware's are.
fn programs() -> project::ProjectState {
    let map = note_map::NoteMap {
        name: "Pedalboard".into(),
        programs: vec![
            note_map::ProgramName {
                name: "Verse".into(),
                program: 3,
                ..note_map::ProgramName::default()
            },
            note_map::ProgramName {
                name: "Chorus".into(),
                program: 40,
                bank: Some(2 * 128 + 5),
                channel: Some(9),
                ..note_map::ProgramName::default()
            },
        ],
        ..note_map::NoteMap::default()
    };
    let actions: Vec<ProjectAction> = vec![
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(4), "Guitar"),
        }
        .into(),
        note_map::NoteMapAction::SetNoteNames {
            owner: note_map::MapOwner::Track(track::TrackId(4)),
            map,
        }
        .into(),
    ];
    project().apply_all(&actions).expect("a track with named programs")
}

fn asking(track: u64, sound: &str) -> Item {
    PatchChange::of(sound).item(item::ItemId(7), track::TrackId(track), 2.0, 4.0)
}

#[test]
fn a_sound_the_track_names_a_program_for_is_that_program_change_its_bank_first() {
    let project = programs();
    let sent = |sound: &str| -> Option<Vec<(u8, Message)>> {
        let item = crate::as_program(&project, &asking(4, sound))?;
        assert_eq!((item.position, item.length, item.track), (2.0, 4.0, track::TrackId(4)));
        let content = MidiItem::of(&item).expect("MIDI");
        let events = content.events.values().map(|event| match event.body {
            Body::Channel { channel, message, .. } => (channel, message),
            _ => panic!("only channel messages"),
        });
        Some(events.collect())
    };
    let controller = |controller, value| (9, Message::Controller { controller, value });
    assert_eq!(sent("Verse"), Some(vec![(0, Message::Program { program: 3 })]));
    assert_eq!(
        sent("Chorus"),
        Some(vec![controller(0, 2), controller(32, 5), (9, Message::Program { program: 40 })])
    );
    assert_eq!(sent("Bridge"), None, "a sound it has no program for sends nothing");
}

#[test]
fn a_sound_the_tracks_own_rig_has_isnt_sent_as_a_program_too() {
    let sound = profile().stacks[1].patches[0].name.clone();
    let map = note_map::NoteMap {
        programs: ["Tuner", &sound]
            .into_iter()
            .map(|name| note_map::ProgramName {
                name: name.into(),
                ..note_map::ProgramName::default()
            })
            .collect(),
        ..note_map::NoteMap::default()
    };
    let owner = note_map::MapOwner::Track(track::TrackId(3));
    let project = project()
        .apply(&note_map::NoteMapAction::SetNoteNames { owner, map }.into())
        .unwrap();
    assert!(crate::as_program(&project, &asking(3, &sound)).is_none());
    assert!(crate::as_program(&project, &asking(3, "Tuner")).is_some(), "one it hasn't is");
}

#[test]
fn values_turn_the_knob_of_their_name_from_each_items_start() {
    let setting = |id: u64, position: f64, values: &[(&str, f64)]| {
        let mut change = PatchChange::of("Verse");
        change.values = values.iter().map(|(name, value)| ((*name).into(), *value)).collect();
        change.item(item::ItemId(id), track::TrackId(4), position, 1.0)
    };
    let items = [
        setting(1, 6.0, &[("Drive", 1.5)]),
        setting(2, 4.0, &[("Tone", 0.2)]),
        setting(3, 2.0, &[("Drive", 0.7), ("Tone", 0.9)]),
    ];
    let at = |knob: &str| -> Vec<(f64, f64)> {
        crate::knob_points(&items, knob, 0.25)
            .iter()
            .map(|point| (point.at, point.value))
            .collect()
    };
    assert_eq!(at("Drive"), [(0.0, 0.25), (2.0, 0.7), (6.0, 1.0)]);
    assert_eq!(at("Tone"), [(0.0, 0.25), (2.0, 0.9), (4.0, 0.2)]);
    assert!(at("Air").is_empty());
}
