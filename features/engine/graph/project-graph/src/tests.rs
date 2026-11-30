use fx_chain::{ChainSlots, EffectId};
use graph::Connection;
use mixer::Strip;
use project::{Parts, TrackEntry};
use routing::{Send, SendId};
use track::Track;

use super::*;

const AUDIO: &[&str] = &["audio"];

fn track(id: u64, parent: Option<u64>) -> TrackEntry {
    TrackEntry::from(Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), format!("track {id}"))
    })
}

fn slot(id: u64, effect: &str) -> Slot {
    Slot::new(SlotId(id), EffectId::new(effect), effect)
}

fn fader(id: u64) -> Role {
    Role::Fader(TrackId(id))
}

fn player(id: u64) -> Role {
    Role::Player {
        track: TrackId(id),
        kind: "audio",
    }
}

fn into(description: &Description<Role>, role: Role) -> Vec<Role> {
    description.into_node(&role).map(|connection| connection.from).collect()
}

/// Every effect can be made, except `vst3:` ones.
fn makes() -> Makes<'static> {
    Makes {
        players: AUDIO,
        effect: &|slot: &Slot| !slot.effect.0.starts_with("vst3:"),
    }
}

#[test]
fn an_empty_project_is_the_engine_alone() {
    let described = describe(&ProjectState::default(), &makes());
    assert_eq!(described, fixed());
}

#[test]
fn a_track_plays_its_items_through_its_fader_into_the_master() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(
        &described.nodes()[4..],
        [fader(1), player(1)],
        "a track's fader, then its players, after the engine's own"
    );
    assert_eq!(into(&described, player(1)), [Role::Transport]);
    assert_eq!(into(&described, fader(1)), [player(1)]);
    assert_eq!(into(&described, Role::Master), [fader(1)]);
}

#[test]
fn a_folder_hears_its_tracks_and_the_master_hears_the_folder() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, Some(1)), track(3, Some(1))],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, fader(1)), [player(1), fader(2), fader(3)]);
    assert_eq!(into(&described, Role::Master), [fader(1)]);
}

#[test]
fn a_track_whose_parent_send_is_off_goes_nowhere_and_its_send_isnt_played_yet() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, Some(1)), track(3, None)],
        sends: vec![Send::to_track(SendId(7), TrackId(2), TrackId(3))],
        parent_send_off: vec![TrackId(2)],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(described.connections().iter().filter(|c| c.from == fader(2)).count(), 0);
    assert_eq!(into(&described, fader(1)), [player(1)]);
    assert_eq!(into(&described, fader(3)), [player(3)], "sends aren't played yet");
}

#[test]
fn a_tracks_effects_sit_between_its_players_and_its_fader_in_chain_order() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        fx: vec![ChainSlots {
            chain: Chain::Track(TrackId(1)),
            slots: vec![slot(10, "clap:eq"), slot(11, "clap:comp")],
        }],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(
        &described.nodes()[4..],
        [fader(1), player(1), Role::Effect(SlotId(10)), Role::Effect(SlotId(11))]
    );
    assert_eq!(into(&described, Role::Effect(SlotId(10))), [player(1)]);
    assert_eq!(into(&described, Role::Effect(SlotId(11))), [Role::Effect(SlotId(10))]);
    assert_eq!(into(&described, fader(1)), [Role::Effect(SlotId(11))]);
}

#[test]
fn a_bypassed_offline_or_unmakeable_effect_is_passed_by() {
    let bypassed = Slot {
        enabled: false,
        ..slot(10, "clap:eq")
    };
    let offline = Slot {
        offline: true,
        ..slot(11, "clap:comp")
    };
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        fx: vec![ChainSlots {
            chain: Chain::Track(TrackId(1)),
            slots: vec![bypassed, offline, slot(12, "vst3:Pro-Q"), slot(13, "clap:gate")],
        }],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, Role::Effect(SlotId(13))), [player(1)]);
    assert_eq!(into(&described, fader(1)), [Role::Effect(SlotId(13))]);
    for gone in [10, 11, 12] {
        assert!(!described.has_node(&Role::Effect(SlotId(gone))));
    }
}

#[test]
fn a_child_goes_into_its_folders_effects_and_tracks_into_the_masters() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, Some(1))],
        fx: vec![
            ChainSlots {
                chain: Chain::Track(TrackId(1)),
                slots: vec![slot(10, "clap:bus comp")],
            },
            ChainSlots {
                chain: Chain::Master,
                slots: vec![slot(20, "clap:limiter")],
            },
        ],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, Role::Effect(SlotId(10))), [player(1), fader(2)]);
    assert_eq!(into(&described, Role::Effect(SlotId(20))), [fader(1)]);
    assert_eq!(into(&described, Role::Master), [Role::Effect(SlotId(20))]);
}

#[test]
fn a_soloed_track_with_no_way_out_is_put_to_the_master() {
    let soloed = TrackEntry {
        strip: Strip {
            soloed: true,
            ..Strip::default()
        },
        ..track(2, Some(1))
    };
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), soloed],
        parent_send_off: vec![TrackId(2)],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    // The folder is the soloed track's way to the master, so it plays on.
    assert_eq!(
        into(&described, Role::Master),
        [fader(1), fader(2)],
        "soloed and nowhere to go: straight to the master"
    );
    assert!(into(&described, fader(1)).iter().all(|from| *from != fader(2)));
}

#[test]
fn a_mix_change_is_no_change_to_the_graph_and_a_new_track_adds_only_its_own() {
    let before = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        ..Parts::default()
    });
    let mut louder = before.clone();
    louder.mixer = mixer::Mixer::from_parts(
        Strip::default(),
        [(TrackId(1), Strip { gain: 2.0, ..Strip::default() })],
        &louder.tracks,
    );
    let a = describe(&before, &makes());
    assert!(a.changes_to(&describe(&louder, &makes())).is_empty());

    let more = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    });
    let changes = a.changes_to(&describe(&more, &makes()));
    assert_eq!(changes.add, [fader(2), player(2)]);
    assert!(changes.remove.is_empty() && changes.disconnect.is_empty());
    assert_eq!(
        changes.connect,
        [
            Connection::new(Role::Transport, "timeline", player(2), "timeline"),
            Connection::new(player(2), "out", fader(2), "in"),
            Connection::new(fader(2), "out", Role::Master, "in"),
        ]
    );
}

#[test]
fn moving_a_track_into_a_folder_reroutes_only_its_fader() {
    let flat = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    });
    let nested = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, Some(1))],
        ..Parts::default()
    });
    let changes = describe(&flat, &makes()).changes_to(&describe(&nested, &makes()));
    assert_eq!(changes.disconnect, [Connection::new(fader(2), "out", Role::Master, "in")]);
    assert_eq!(changes.connect, [Connection::new(fader(2), "out", fader(1), "in")]);
    assert!(changes.add.is_empty() && changes.remove.is_empty());
}

#[test]
fn with_no_effects_made_the_chain_is_passed_by() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        fx: vec![ChainSlots {
            chain: Chain::Track(TrackId(1)),
            slots: vec![slot(10, "clap:eq")],
        }],
        ..Parts::default()
    });
    let described = describe(&project, &Makes::players(AUDIO));
    assert_eq!(into(&described, fader(1)), [player(1)]);
}
