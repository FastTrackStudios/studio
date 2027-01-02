use effect_chains::OwnedChain;
use graph::Connection;
use mixer::Strip;
use project::{Parts, TrackEntry};
use routing::{Send, SendId};
use signal::{BlockKind, PluginFormat, PluginRef};
use track::Track;

use super::*;

const AUDIO_OUT: &[Port] = &[Port::output::<Audio>("out")];
const MIDI_OUT: &[Port] = &[Port::output::<Midi>("out")];
const AUDIO: &[Plays] = &[Plays {
    kind: "audio",
    outputs: AUDIO_OUT,
}];
/// Every media a kind may declare, one kind each.
const EVERY: &[Plays] = &[
    Plays {
        kind: "audio",
        outputs: AUDIO_OUT,
    },
    Plays {
        kind: "midi",
        outputs: MIDI_OUT,
    },
    Plays {
        kind: "cue",
        outputs: &[Port::output::<Dmx>("out")],
    },
    Plays {
        kind: "video",
        outputs: &[Port::output::<Video>("out")],
    },
];

/// The project `parts` make, with an audio item on every track that holds
/// nothing (a track has a player only for a kind it holds).
fn project(mut parts: Parts) -> ProjectState {
    if parts.items.is_empty() {
        parts.items = parts
            .tracks
            .iter()
            .enumerate()
            .map(|(n, entry)| audio_item(n as u64 + 100, entry.track.id.0))
            .collect();
    }
    ProjectState::from(parts)
}

fn audio_item(id: u64, track: u64) -> item::Item {
    item::Item::new(item::ItemId(id), TrackId(track), "audio", 0.0, 1.0)
}

fn midi_item(id: u64, track: u64, role: Option<midi_conventions::Role>) -> item::Item {
    let mut item = item::Item::new(item::ItemId(id), TrackId(track), midi_item::KIND, 0.0, 1.0);
    if let Some(role) = role {
        role.write_into(&mut item.data);
    }
    item
}

fn track(id: u64, parent: Option<u64>) -> TrackEntry {
    TrackEntry::from(Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), format!("track {id}"))
    })
}

/// Block `id` running plug-in `effect` (`clap:eq`, `vst3:Pro-Q`).
fn slot(id: u64, effect: &str) -> Block {
    let (format, plugin) = effect.split_once(':').expect("format:id");
    let format = match format {
        "clap" => PluginFormat::Clap,
        "vst3" => PluginFormat::Vst3,
        other => panic!("no format {other} here"),
    };
    let kind = BlockKind::Plugin(PluginRef {
        format,
        id: plugin.into(),
        name: String::new(),
        version: None,
    });
    Block::new(id.to_string(), kind)
}

/// `owner`'s chain: `blocks` in one plain layer.
fn owned(owner: Chain, blocks: Vec<Block>) -> OwnedChain {
    OwnedChain {
        owner,
        chain: signal::Chain::serial("chain", blocks),
    }
}

/// A block's processor, as text (`clap:eq`).
fn effect_of(block: &Block) -> String {
    block.kind.processor().to_string()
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

/// What feeds `role`: every connection into it (but a fader's, a send's,
/// an effect's or the master's timeline: every one hears it, their own tests).
fn into(description: &Description<Role>, role: Role) -> Vec<Role> {
    let fader = matches!(
        role,
        Role::Fader(_) | Role::PreFx(_) | Role::Send(_) | Role::Master | Role::Effect(_) | Role::LightingOutlet
    );
    description
        .into_node(&role)
        .filter(|connection| !(fader && matches!(connection.input, "timeline" | "declick")))
        .map(|connection| connection.from)
        .collect()
}

/// What a slot's effect takes, by its id: `vst3:` ones can't be put in
/// the graph, `clap:synth…` are instruments, `clap:rig…` signal chains, the
/// rest effects.
fn takes(slot: &Block) -> Option<Takes> {
    let id = effect_of(slot);
    let id = id.as_str();
    if id.starts_with("vst3:") {
        None
    } else if id.starts_with("clap:synth") {
        Some(Takes::Midi)
    } else if id == "clap:learn" {
        Some(Takes::AudioWithMidiTap)
    } else if id.starts_with("clap:rig") {
        Some(Takes::AudioAndMidi)
    } else if id.starts_with("clap:notes") {
        Some(Takes::Notes)
    } else {
        Some(Takes::Audio)
    }
}

/// A gate takes a key; nothing else here does.
fn key_in(slot: &Block) -> bool {
    effect_of(slot).starts_with("clap:gate")
}

/// A trigger puts out MIDI; nothing else here does.
fn midi_out(slot: &Block) -> bool {
    effect_of(slot).starts_with("clap:trigger")
}

fn makes() -> Makes<'static> {
    Makes {
        players: AUDIO,
        effect: &takes,
        midi_out: &midi_out,
        key_in: &key_in,
        live_in: &|_| false,
    }
}

#[test]
fn an_empty_project_is_the_engine_alone() {
    let described = describe(&ProjectState::default(), &makes());
    assert_eq!(described, fixed());
}

#[test]
fn a_track_plays_its_items_through_its_fader_into_the_master() {
    let project = project(Parts {
        tracks: vec![track(1, None)],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(
        &described.nodes()[5..],
        [fader(1), Role::Meter(TrackId(1)), player(1)],
        "a track's fader and its meter, then its players, after the engine's own"
    );
    assert_eq!(into(&described, player(1)), [Role::Transport]);
    assert_eq!(into(&described, fader(1)), [player(1)]);
    assert_eq!(into(&described, Role::Master), [fader(1)]);
}

#[test]
fn a_folder_hears_its_tracks_and_the_master_hears_the_folder() {
    let project = project(Parts {
        tracks: vec![track(1, None), track(2, Some(1)), track(3, Some(1))],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, fader(1)), [player(1), fader(2), fader(3)]);
    assert_eq!(into(&described, Role::Master), [fader(1)]);
}

#[test]
fn a_track_whose_parent_send_is_off_reaches_only_where_its_send_goes() {
    let project = project(Parts {
        tracks: vec![track(1, None), track(2, Some(1)), track(3, None)],
        sends: vec![Send::to_track(SendId(7), TrackId(2), TrackId(3))],
        parent_send_off: vec![TrackId(2)],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    // Only into its send (post-fader), the send into track 3.
    assert_eq!(
        described
            .connections()
            .iter()
            .filter(|c| c.from == fader(2))
            .map(|c| c.to)
            .collect::<Vec<_>>(),
        [Role::Meter(TrackId(2)), Role::Send(SendId(7))]
    );
    assert_eq!(into(&described, fader(1)), [player(1)]);
    assert_eq!(into(&described, fader(3)), [player(3), Role::Send(SendId(7))]);
}

#[test]
fn a_tracks_effects_sit_between_its_players_and_its_fader_in_chain_order() {
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq"), slot(11, "clap:comp")])],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(
        &described.nodes()[5..],
        [
            fader(1),
            Role::Meter(TrackId(1)),
            player(1),
            Role::Effect(Effect::Block(10)),
            Role::Effect(Effect::Block(11))
        ]
    );
    assert_eq!(into(&described, Role::Effect(Effect::Block(10))), [player(1)]);
    assert_eq!(into(&described, Role::Effect(Effect::Block(11))), [Role::Effect(Effect::Block(10))]);
    assert_eq!(into(&described, fader(1)), [Role::Effect(Effect::Block(11))]);
}

/// A pre-FX volume envelope that plays puts a node of its own between the
/// track's sound and its effects (or its fader, with none); bypassed, the
/// node goes and the graph is as it was.
#[test]
fn a_pre_fx_envelope_puts_its_node_before_the_effects() {
    let pre = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.5)],
        ..automation::Envelope::new(automation::EnvelopeId(1), automation::Target::VolumePreFx(TrackId(1)))
    };
    let with = |envelope: automation::Envelope, effects: Vec<signal::Block>| {
        project(Parts {
            tracks: vec![track(1, None)],
            effects: if effects.is_empty() {
                Vec::new()
            } else {
                vec![owned(Chain::Track(TrackId(1)), effects)]
            },
            envelopes: vec![envelope],
            ..Parts::default()
        })
    };
    let described = describe(&with(pre.clone(), vec![slot(10, "clap:eq")]), &makes());
    assert_eq!(into(&described, Role::PreFx(TrackId(1))), [player(1)]);
    assert_eq!(into(&described, Role::Effect(Effect::Block(10))), [Role::PreFx(TrackId(1))]);
    assert!(
        described
            .into_node(&Role::PreFx(TrackId(1)))
            .any(|c| c.from == Role::Transport && c.input == "timeline")
    );
    let no_effects = describe(&with(pre.clone(), Vec::new()), &makes());
    assert_eq!(into(&no_effects, fader(1)), [Role::PreFx(TrackId(1))]);
    let bypassed = describe(
        &with(automation::Envelope { bypassed: true, ..pre }, vec![slot(10, "clap:eq")]),
        &makes(),
    );
    assert!(!bypassed.nodes().contains(&Role::PreFx(TrackId(1))));
    assert_eq!(into(&bypassed, Role::Effect(Effect::Block(10))), [player(1)]);
}

#[test]
fn a_tap_counts_places_as_the_chain_is_shown_with_unloaded_effects_in_it() {
    let unloaded = |id| Block {
        unloaded: true,
        ..slot(id, "clap:comp")
    };
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(
            Chain::Track(TrackId(1)),
            vec![unloaded(10), slot(11, "clap:eq"), unloaded(12), slot(13, "clap:gate"), unloaded(14)],
        )],
        ..Parts::default()
    });
    let heard = |at| {
        let place = TapPlace {
            strip: TapStrip::Track(TrackId(1)),
            at,
        };
        let mut tapped = describe(&project, &makes());
        place_taps(&mut tapped, &project, &makes(), [place]);
        into(&tapped, Role::LiveTap(place))
    };
    let (eq, gate) = (Role::Effect(Effect::Block(11)), Role::Effect(Effect::Block(13)));
    let (ins, outs): (Vec<_>, Vec<_>) = (1..=6).map(|at| (heard(TapAt::FxIn(at)), heard(TapAt::FxOut(at)))).unzip();
    assert_eq!(
        ins,
        [vec![player(1)], vec![player(1)], vec![eq], vec![eq], vec![gate], vec![]],
        "into each of the five, and no sixth"
    );
    assert_eq!(
        outs,
        [vec![player(1)], vec![eq], vec![eq], vec![gate], vec![gate], vec![]],
        "out of each of the five, and no sixth"
    );
}

#[test]
fn an_offline_or_unmakeable_effect_is_passed_by_and_a_bypassed_one_stays() {
    let mut bypassed = slot(10, "clap:eq");
    bypassed.bypass = true;
    let mut offline = slot(11, "clap:comp");
    offline.unloaded = true;
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(
            Chain::Track(TrackId(1)),
            vec![bypassed, offline, slot(12, "vst3:Pro-Q"), slot(13, "clap:gate")],
        )],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(
        into(&described, Role::Effect(Effect::Block(10))),
        [player(1)],
        "bypassed: its node fades to dry"
    );
    assert_eq!(into(&described, Role::Effect(Effect::Block(13))), [Role::Effect(Effect::Block(10))]);
    assert_eq!(into(&described, fader(1)), [Role::Effect(Effect::Block(13))]);
    for gone in [11, 12] {
        assert!(!described.has_node(&Role::Effect(Effect::Block(gone))));
    }
}

#[test]
fn a_child_goes_into_its_folders_effects_and_tracks_into_the_masters() {
    let project = project(Parts {
        tracks: vec![track(1, None), track(2, Some(1))],
        effects: vec![
            owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:bus comp")]),
            owned(Chain::Master, vec![slot(20, "clap:limiter")]),
        ],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, Role::Effect(Effect::Block(10))), [player(1), fader(2)]);
    assert_eq!(into(&described, Role::Effect(Effect::Block(20))), [fader(1)]);
    assert_eq!(into(&described, Role::Master), [Role::Effect(Effect::Block(20))]);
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
    let project = project(Parts {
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
    let before = project(Parts {
        tracks: vec![track(1, None)],
        ..Parts::default()
    });
    let mut louder = before.clone();
    louder.mixer = mixer::Mixer::from_parts(
        Strip::default(),
        [(
            TrackId(1),
            Strip {
                gain: 2.0,
                ..Strip::default()
            },
        )],
        &louder.tracks,
    );
    let a = describe(&before, &makes());
    assert!(a.changes_to(&describe(&louder, &makes())).is_empty());

    let more = project(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    });
    let changes = a.changes_to(&describe(&more, &makes()));
    assert_eq!(changes.add, [fader(2), Role::Meter(TrackId(2)), player(2)]);
    assert!(changes.remove.is_empty() && changes.disconnect.is_empty());
    assert_eq!(
        changes.connect,
        [
            Connection::new(fader(2), "out", Role::Meter(TrackId(2)), "in"),
            Connection::new(Role::Transport, "timeline", fader(2), "timeline"),
            Connection::new(Role::Transport, "timeline", player(2), "timeline"),
            Connection::new(player(2), "out", fader(2), "in"),
            Connection::new(fader(2), "out", Role::Master, "in"),
        ]
    );
}

#[test]
fn moving_a_track_into_a_folder_reroutes_only_its_fader() {
    let flat = project(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    });
    let nested = project(Parts {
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
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq")])],
        ..Parts::default()
    });
    let described = describe(&project, &Makes::players(AUDIO));
    assert_eq!(into(&described, fader(1)), [player(1)]);
}

#[test]
fn a_track_has_a_player_only_for_the_kinds_it_holds() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![midi_item(1, 2, None)],
        ..Parts::default()
    });
    let described = describe(&project, &Makes::players(EVERY));
    let players: Vec<Role> = described
        .nodes()
        .iter()
        .copied()
        .filter(|role| matches!(role, Role::Player { .. }))
        .collect();
    assert_eq!(
        players,
        [Role::Player {
            track: TrackId(2),
            kind: "midi"
        }],
        "track 1 holds nothing"
    );
}

#[test]
fn each_output_goes_where_its_media_goes() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        items: vec![
            audio_item(1, 1),
            midi_item(2, 1, None),
            item::Item::new(item::ItemId(3), TrackId(1), "cue", 0.0, 1.0),
            item::Item::new(item::ItemId(4), TrackId(1), "video", 0.0, 1.0),
        ],
        ..Parts::default()
    });
    let described = describe(&project, &Makes::players(EVERY));
    let of = |kind| Role::Player { track: TrackId(1), kind };
    assert_eq!(into(&described, fader(1)), [of("audio")], "sound into the fader, and only sound");
    assert_eq!(into(&described, Role::MidiOutlet(TrackId(1))), [of("midi")]);
    assert_eq!(into(&described, Role::LightingOutlet), [of("cue")]);
    assert_eq!(into(&described, Role::VideoOutlet(TrackId(1))), [of("video")]);
    for kind in ["audio", "midi", "cue", "video"] {
        assert_eq!(into(&described, of(kind)), [Role::Transport], "{kind} follows the transport");
    }
}

#[test]
fn every_tracks_dmx_merges_into_one_lighting_outlet_and_each_picture_has_its_own() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![
            item::Item::new(item::ItemId(1), TrackId(1), "cue", 0.0, 1.0),
            item::Item::new(item::ItemId(2), TrackId(2), "cue", 0.0, 1.0),
            item::Item::new(item::ItemId(3), TrackId(1), "video", 0.0, 1.0),
            item::Item::new(item::ItemId(4), TrackId(2), "video", 0.0, 1.0),
        ],
        ..Parts::default()
    });
    let described = describe(&project, &Makes::players(EVERY));
    let cue = |track| Role::Player {
        track: TrackId(track),
        kind: "cue",
    };
    let video = |track| Role::Player {
        track: TrackId(track),
        kind: "video",
    };
    assert_eq!(into(&described, Role::LightingOutlet), [cue(1), cue(2)]);
    let timeline: Vec<Role> = described
        .into_node(&Role::LightingOutlet)
        .filter(|connection| connection.input == "timeline")
        .map(|connection| connection.from)
        .collect();
    assert_eq!(timeline, [Role::Transport], "the outlet follows the transport, once (its on-stop)");
    assert_eq!(into(&described, Role::VideoOutlet(TrackId(1))), [video(1)]);
    assert_eq!(into(&described, Role::VideoOutlet(TrackId(2))), [video(2)]);
}

#[test]
fn a_tracks_midi_goes_into_its_first_instrument_and_the_click_only_where_there_is_none() {
    let click = Some(midi_conventions::Role::Click);
    let with_synth = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None), track(3, None)],
        items: vec![midi_item(1, 1, None), midi_item(2, 2, click), midi_item(3, 3, click)],
        effects: vec![owned(
            Chain::Track(TrackId(3)),
            vec![slot(10, "clap:eq"), slot(11, "clap:synth"), slot(12, "clap:synth two")],
        )],
        ..Parts::default()
    });
    let makes = Makes { players: EVERY, ..makes() };
    let described = describe(&with_synth, &makes);
    let midi = |track| Role::Player {
        track: TrackId(track),
        kind: "midi",
    };

    // Ordinary MIDI with nothing to play it: only the track's MIDI outlet hears it.
    assert_eq!(into(&described, Role::MidiOutlet(TrackId(1))), [midi(1)]);
    assert!(!described.has_node(&Role::Click(TrackId(1))));
    assert_eq!(
        into(&described, fader(1)),
        Vec::<Role>::new(),
        "no sound: nothing turns it into sound"
    );

    // The click with no instrument: the click's own sound, into the fader.
    assert_eq!(into(&described, Role::Click(TrackId(2))), [midi(2)]);
    assert_eq!(into(&described, fader(2)), [Role::Click(TrackId(2))]);
    assert!(
        described
            .connections()
            .contains(&Connection::new(midi(2), "out", Role::Click(TrackId(2)), "midi"))
    );

    // An instrument in the chain takes the track's MIDI, the click included.
    assert!(!described.has_node(&Role::Click(TrackId(3))));
    assert!(
        described
            .connections()
            .contains(&Connection::new(midi(3), "out", Role::Effect(Effect::Block(11)), "midi"))
    );
    assert!(
        !described
            .connections()
            .iter()
            .any(|c| c.to == Role::Effect(Effect::Block(12)) && c.input == "midi"),
        "the first only"
    );
    assert_eq!(into(&described, Role::MidiOutlet(TrackId(3))), [midi(3)]);
}

#[test]
fn a_monitored_midi_input_is_the_tracks_midi_and_an_unmonitored_one_isn_t_in_the_graph() {
    // Armed: monitoring is an armed track's only (the owner's rule).
    let input = |monitoring| Strip {
        input: Some(mixer::Input::Midi {
            device: None,
            channel: None,
        }),
        monitoring,
        armed: true,
        ..Strip::default()
    };
    let with = |id, strip| TrackEntry { strip, ..track(id, None) };
    let live = ProjectState::from(Parts {
        tracks: vec![
            with(1, input(mixer::Monitoring::On)),
            with(2, input(mixer::Monitoring::Off)),
            with(3, input(mixer::Monitoring::Auto)),
            track(4, None),
            with(
                5,
                Strip {
                    armed: false,
                    ..input(mixer::Monitoring::On)
                },
            ),
        ],
        items: vec![midi_item(1, 3, Some(midi_conventions::Role::Click))],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq"), slot(11, "clap:synth")])],
        sends: vec![Send {
            audio: None,
            midi: Some(routing::MidiRoute::default()),
            ..Send::to_track(SendId(20), TrackId(1), TrackId(4))
        }],
        ..Parts::default()
    });
    let makes = Makes { players: EVERY, ..makes() };
    let described = describe(&live, &makes);
    let input = |track| Role::MidiInput(TrackId(track));
    assert!(
        described
            .connections()
            .contains(&Connection::new(Role::Transport, "timeline", input(1), "timeline"))
    );
    assert!(
        described
            .connections()
            .contains(&Connection::new(input(1), "out", Role::Effect(Effect::Block(11)), "midi")),
        "into its instrument"
    );
    assert_eq!(into(&described, Role::MidiOutlet(TrackId(1))), [input(1)]);
    assert_eq!(
        into(&described, Role::MidiOutlet(TrackId(4))),
        [input(1)],
        "and through its MIDI send"
    );
    assert!(!described.has_node(&input(2)), "not monitored: not in the graph");
    assert!(!described.has_node(&input(4)), "its input isn't MIDI");
    assert!(
        !described.has_node(&input(5)),
        "monitored but not armed: never heard, not in the graph"
    );
    assert_eq!(
        into(&described, Role::Click(TrackId(3))),
        [
            Role::Player {
                track: TrackId(3),
                kind: "midi"
            },
            input(3)
        ],
        "the click hears it too"
    );
    assert!(!described.has_node(&Role::ClockOut), "the engine adds the clock out");
}

/// An instrument that tells live notes from its track's (a hosted CLAP:
/// `Makes::live_in`) takes the live input on its `live` input, the track's
/// own items on `midi`; the outlet still hears both.
#[test]
fn live_input_goes_to_an_instruments_own_live_input_when_it_has_one() {
    let strip = Strip {
        input: Some(mixer::Input::Midi {
            device: None,
            channel: None,
        }),
        monitoring: mixer::Monitoring::On,
        armed: true,
        ..Strip::default()
    };
    let project = ProjectState::from(Parts {
        tracks: vec![TrackEntry { strip, ..track(1, None) }],
        items: vec![midi_item(1, 1, None)],
        effects: vec![owned(
            Chain::Track(TrackId(1)),
            vec![slot(10, "clap:learn"), slot(11, "clap:synth")],
        )],
        ..Parts::default()
    });
    let instrument = Role::Effect(Effect::Block(11));
    let input = Role::MidiInput(TrackId(1));
    let telling = Makes {
        players: EVERY,
        live_in: &|_| true,
        ..makes()
    };
    let described = describe(&project, &telling);
    assert!(
        described
            .connections()
            .contains(&Connection::new(input, "out", Role::Effect(Effect::Block(10)), "midi"))
    );
    assert!(
        described.connections().contains(&Connection::new(input, "out", instrument, "live")),
        "live on its own input"
    );
    assert!(!described.connections().contains(&Connection::new(input, "out", instrument, "midi")));
    assert!(
        described
            .connections()
            .contains(&Connection::new(player(1), "out", instrument, "midi"))
            || into(&described, instrument).contains(&Role::Player {
                track: TrackId(1),
                kind: "midi"
            }),
        "the track's items on midi"
    );
    assert!(
        into(&described, Role::MidiOutlet(TrackId(1))).contains(&input),
        "the outlet hears it"
    );

    let not_telling = describe(&project, &Makes { players: EVERY, ..makes() });
    assert!(
        not_telling
            .connections()
            .contains(&Connection::new(input, "out", instrument, "midi")),
        "else with the track's"
    );
}

#[test]
fn an_armed_monitored_audio_input_goes_through_its_tracks_chain_and_fader() {
    let input = |armed, monitoring| Strip {
        armed,
        input: Some(mixer::Input::Audio { channel: 0 }),
        monitoring,
        ..Strip::default()
    };
    let with = |id, strip| TrackEntry { strip, ..track(id, None) };
    let project = ProjectState::from(Parts {
        tracks: vec![
            with(1, input(true, mixer::Monitoring::On)),
            with(2, input(true, mixer::Monitoring::Off)),
            with(3, input(false, mixer::Monitoring::Auto)),
            with(4, input(true, mixer::Monitoring::Auto)),
        ],
        items: vec![audio_item(1, 1)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq")])],
        ..Parts::default()
    });
    let described = describe(&project, &Makes { players: EVERY, ..makes() });
    let input = |track| Role::Input(TrackId(track));
    assert!(
        described
            .connections()
            .contains(&Connection::new(Role::Transport, "timeline", input(1), "timeline"))
    );
    assert_eq!(
        into(&described, Role::Effect(Effect::Block(10))),
        [
            Role::Player {
                track: TrackId(1),
                kind: "audio"
            },
            input(1)
        ],
        "into its chain beside its player"
    );
    assert_eq!(into(&described, fader(4)), [input(4)], "no effects: into its fader");
    assert!(!described.has_node(&input(2)), "monitoring off: not in the graph");
    assert!(!described.has_node(&input(3)), "not armed: not in the graph");
    assert_eq!(described.check(|role| ports(role, MIDI_OUT_PLAYER)), Ok(()));
}

#[test]
fn a_tracks_midi_reaches_the_output_its_strip_names_and_a_track_without_midi_has_none() {
    let out = |id| TrackEntry {
        strip: Strip {
            midi_output: Some(mixer::MidiOutput { device: 0, channel: None }),
            ..Strip::default()
        },
        ..track(id, None)
    };
    let project = ProjectState::from(Parts {
        tracks: vec![out(1), track(2, None), out(3)],
        items: vec![midi_item(1, 1, None), midi_item(2, 2, None), audio_item(3, 3)],
        ..Parts::default()
    });
    let described = describe(&project, &Makes { players: EVERY, ..makes() });
    assert_eq!(into(&described, Role::MidiOutput(TrackId(1))), [Role::MidiOutlet(TrackId(1))]);
    assert!(!described.has_node(&Role::MidiOutput(TrackId(2))), "none named");
    assert!(!described.has_node(&Role::MidiOutput(TrackId(3))), "no MIDI to send");
    assert_eq!(described.check(|role| ports(role, MIDI_OUT_PLAYER)), Ok(()));
}

const MIDI_OUT_PLAYER: &[Port] = &[Port::input::<transport::Timeline>("timeline"), Port::output::<Midi>("out")];

/// The player kinds' ports, and the engine's own, as a graph builder sees
/// them: what `Description::check` is handed.
fn ports(role: &Role, midi_player: &'static [Port]) -> Option<&'static [Port]> {
    use transport::Timeline;
    const TIMELINE_IN: Port = Port::input::<Timeline>("timeline");
    const PHASE: &[Port] = &[
        Port::input::<Audio>("in"),
        Port::input::<Audio>("dry"),
        TIMELINE_IN,
        Port::output::<Audio>("out"),
    ];
    const MASTERED: &[Port] = &[
        Port::input::<Audio>("in"),
        Port::input::<Audio>("dry"),
        Port::output::<Audio>("out"),
    ];
    const PLAYER_AUDIO: &[Port] = &[TIMELINE_IN, Port::output::<Audio>("out")];
    const AUDIO_THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
    const MIDI_THROUGH: &[Port] = &[Port::input::<Midi>("in"), Port::output::<Midi>("out")];
    const CLICK: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];
    const TRANSPORT: &[Port] = &[Port::output::<Timeline>("timeline"), Port::output::<Timeline>("declick")];
    const METRONOME: &[Port] = &[TIMELINE_IN, Port::output::<Audio>("out")];
    const METER: &[Port] = &[Port::input::<Audio>("in")];
    const FADER: &[Port] = &[
        Port::input::<Audio>("in"),
        TIMELINE_IN,
        Port::input::<Timeline>("declick"),
        Port::output::<Audio>("out"),
    ];
    const LIVE: &[Port] = &[TIMELINE_IN, Port::output::<Midi>("out")];
    const CLOCK_OUT: &[Port] = &[TIMELINE_IN];
    const MIDI_IN: &[Port] = &[Port::input::<Midi>("in")];
    Some(match role {
        Role::Transport => TRANSPORT,
        Role::Metronome => METRONOME,
        Role::Outlet | Role::Hardware { .. } => AUDIO_THROUGH,
        Role::Phase(_) => PHASE,
        Role::Effect(_) => FADER,
        Role::Mastered => MASTERED,
        Role::Master | Role::Fader(_) | Role::PreFx(_) | Role::Trim(_) | Role::Send(_) => FADER,
        Role::Player { kind: "midi", .. } => midi_player,
        Role::Player { .. } => PLAYER_AUDIO,
        Role::MidiOutlet(_) => MIDI_THROUGH,
        Role::Click(_) => CLICK,
        Role::Meter(_) | Role::MasterMeter => METER,
        Role::MidiInput(_) => LIVE,
        Role::Input(_) => PLAYER_AUDIO,
        Role::LiveTap(_) => METER,
        Role::ClockOut => CLOCK_OUT,
        Role::MidiOutput(_) => MIDI_IN,
        Role::LightingOutlet | Role::VideoOutlet(_) => return None,
    })
}

#[test]
fn the_described_graph_keeps_the_graphs_rule_and_a_kind_whose_player_lies_is_a_connect_error() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        items: vec![audio_item(1, 1), midi_item(2, 1, Some(midi_conventions::Role::Click))],
        ..Parts::default()
    });
    const KINDS: &[Plays] = &[
        Plays {
            kind: "audio",
            outputs: AUDIO_OUT,
        },
        Plays {
            kind: "midi",
            outputs: MIDI_OUT,
        },
    ];
    let described = describe(&project, &Makes::players(KINDS));
    const HONEST: &[Port] = &[Port::input::<transport::Timeline>("timeline"), Port::output::<Midi>("out")];
    assert_eq!(described.check(|role| ports(role, HONEST)), Ok(()));
    // A MIDI kind whose processor makes sound on `out`: routed as MIDI, refused as sound.
    const LYING: &[Port] = &[Port::input::<transport::Timeline>("timeline"), Port::output::<Audio>("out")];
    assert_eq!(
        described.check(|role| ports(role, LYING)),
        Err(graph::GraphError::Connect(processor::ConnectError::KindMismatch {
            from: "audio",
            to: "midi"
        }))
    );
}

#[test]
fn media_with_nowhere_to_go_has_no_destination() {
    use transport::Timeline;
    assert_eq!(Destination::of(Kind::of::<Audio>()), Some(Destination::Fader));
    assert_eq!(Destination::of(Kind::of::<Midi>()), Some(Destination::Midi));
    assert_eq!(Destination::of(Kind::of::<Dmx>()), Some(Destination::Lighting));
    assert_eq!(Destination::of(Kind::of::<Video>()), Some(Destination::Video));
    assert_eq!(Destination::of(Kind::of::<Timeline>()), None);
}

fn effect(id: u64) -> Role {
    Role::Effect(Effect::Block(id))
}

fn chained(slots: Vec<Block>, items: Vec<item::Item>) -> Description<Role> {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None)],
        items,
        effects: vec![owned(Chain::Track(TrackId(1)), slots)],
        ..Parts::default()
    });
    describe(&project, &Makes { players: EVERY, ..makes() })
}

#[test]
fn an_instrument_heads_its_chain_and_the_effects_after_it_take_its_sound() {
    let described = chained(
        vec![slot(10, "clap:synth"), slot(11, "clap:eq")],
        vec![audio_item(1, 1), midi_item(2, 1, None)],
    );
    let midi = Role::Player {
        track: TrackId(1),
        kind: "midi",
    };
    let audio = Role::Player {
        track: TrackId(1),
        kind: "audio",
    };
    assert!(described.connections().contains(&Connection::new(midi, "out", effect(10), "midi")));
    assert!(
        !described.connections().iter().any(|c| c.to == effect(10) && c.input == "in"),
        "an instrument takes no sound"
    );
    assert_eq!(
        into(&described, effect(11)),
        [audio, effect(10)],
        "the track's sound and the instrument's, summed"
    );
    assert_eq!(into(&described, fader(1)), [effect(11)]);
}

#[test]
fn an_instrument_inside_a_chain_adds_its_sound_after_the_effects_before_it() {
    let described = chained(
        vec![slot(10, "clap:eq"), slot(11, "clap:synth"), slot(12, "clap:comp")],
        vec![audio_item(1, 1), midi_item(2, 1, None)],
    );
    let audio = Role::Player {
        track: TrackId(1),
        kind: "audio",
    };
    assert_eq!(into(&described, effect(10)), [audio]);
    assert_eq!(into(&described, effect(12)), [effect(10), effect(11)]);
    assert_eq!(into(&described, fader(1)), [effect(12)]);

    let alone = chained(vec![slot(10, "clap:synth")], vec![midi_item(2, 1, None)]);
    assert_eq!(into(&alone, fader(1)), [effect(10)], "an instrument alone goes to the fader");
}

#[test]
fn a_signal_chain_takes_the_tracks_sound_and_its_midi() {
    let described = chained(vec![slot(10, "clap:rig")], vec![audio_item(1, 1), midi_item(2, 1, None)]);
    let midi = Role::Player {
        track: TrackId(1),
        kind: "midi",
    };
    let audio = Role::Player {
        track: TrackId(1),
        kind: "audio",
    };
    assert_eq!(into(&described, effect(10)), [audio, midi]);
    assert!(described.connections().contains(&Connection::new(midi, "out", effect(10), "midi")));
    assert!(!described.has_node(&Role::Click(TrackId(1))));
}

#[test]
fn a_folder_headed_by_an_instrument_hears_its_children_after_it() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, Some(1))],
        items: vec![midi_item(1, 1, None), audio_item(2, 2)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:synth")])],
        ..Parts::default()
    });
    let described = describe(&project, &Makes { players: EVERY, ..makes() });
    assert_eq!(
        into(&described, fader(1)),
        [effect(10), fader(2)],
        "the child can't go into an instrument"
    );
}

#[test]
fn a_chain_with_an_instrument_keeps_the_graphs_rule_with_real_ports() {
    use transport::Timeline;
    const TIMELINE_IN: Port = Port::input::<Timeline>("timeline");
    const AUDIO_PLAYER: &[Port] = &[TIMELINE_IN, Port::output::<Audio>("out")];
    const MIDI_PLAYER: &[Port] = &[TIMELINE_IN, Port::output::<Midi>("out")];
    const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
    // An effect's ports, with the `timeline` input every slot has.
    const EFFECT: &[Port] = &[Port::input::<Audio>("in"), TIMELINE_IN, Port::output::<Audio>("out")];
    const INSTRUMENT: &[Port] = &[Port::input::<Midi>("midi"), TIMELINE_IN, Port::output::<Audio>("out")];
    const RIG: &[Port] = &[
        Port::input::<Audio>("in"),
        Port::input::<Midi>("midi"),
        TIMELINE_IN,
        Port::output::<Audio>("out"),
    ];
    const MIDI_THROUGH: &[Port] = &[Port::input::<Midi>("in"), Port::output::<Midi>("out")];
    const TRANSPORT: &[Port] = &[Port::output::<Timeline>("timeline"), Port::output::<Timeline>("declick")];
    const FADER: &[Port] = &[
        Port::input::<Audio>("in"),
        TIMELINE_IN,
        Port::input::<Timeline>("declick"),
        Port::output::<Audio>("out"),
    ];
    const METER: &[Port] = &[Port::input::<Audio>("in")];
    let described = chained(
        vec![
            slot(10, "clap:eq"),
            slot(11, "clap:synth"),
            slot(12, "clap:rig"),
            slot(13, "clap:comp"),
        ],
        vec![audio_item(1, 1), midi_item(2, 1, None)],
    );
    let ports = |role: &Role| -> Option<&'static [Port]> {
        Some(match role {
            Role::Transport => TRANSPORT,
            Role::Metronome => AUDIO_PLAYER,
            Role::Player { kind: "midi", .. } => MIDI_PLAYER,
            Role::Player { .. } => AUDIO_PLAYER,
            Role::Effect(Effect::Block(11)) => INSTRUMENT,
            Role::Effect(Effect::Block(12)) => RIG,
            Role::Effect(_) => EFFECT,
            Role::MidiOutlet(_) => MIDI_THROUGH,
            Role::Master | Role::Fader(_) | Role::PreFx(_) | Role::Trim(_) | Role::Send(_) => FADER,
            Role::Meter(_) | Role::MasterMeter => METER,
            _ => THROUGH,
        })
    };
    assert_eq!(described.check(ports), Ok(()));
    // The same chain if the instrument were taken for an effect: its sound
    // in is a port it doesn't have.
    const WRONG: &[Port] = INSTRUMENT;
    let as_effect = chained(vec![slot(10, "clap:eq"), slot(11, "clap:eq")], vec![audio_item(1, 1)]);
    let wrong = |role: &Role| -> Option<&'static [Port]> { Some(if *role == effect(11) { WRONG } else { ports(role)? }) };
    assert!(matches!(as_effect.check(wrong), Err(graph::GraphError::UnknownPort { port, .. }) if port == "in"));
}

#[test]
fn a_muted_or_unsoloed_tracks_midi_is_muted_with_it_and_its_sound_is_left_to_the_fader() {
    let (audio, midi) = (&EVERY[0], &EVERY[1]);
    let muted = TrackEntry {
        strip: Strip {
            muted: true,
            ..Strip::default()
        },
        ..track(1, None)
    };
    let soloed = TrackEntry {
        strip: Strip {
            soloed: true,
            ..Strip::default()
        },
        ..track(3, None)
    };
    let silent = TrackEntry {
        strip: Strip {
            gain: 0.0,
            ..Strip::default()
        },
        ..track(4, None)
    };
    let project = ProjectState::from(Parts {
        tracks: vec![muted.clone(), track(2, None), soloed],
        ..Parts::default()
    });
    let unsoloed = ProjectState::from(Parts {
        tracks: vec![muted, silent],
        ..Parts::default()
    });
    assert!(muted_with_its_fader(&project, TrackId(1), midi), "muted");
    assert!(muted_with_its_fader(&project, TrackId(2), midi), "not part of what's soloed");
    assert!(!muted_with_its_fader(&project, TrackId(3), midi), "soloed");
    assert!(!muted_with_its_fader(&unsoloed, TrackId(4), midi), "at volume 0, not muted");
    assert!(!muted_with_its_fader(&project, TrackId(1), audio), "sound is the fader's to mute");
    assert!(
        muted_with_its_fader(&project, TrackId(1), &EVERY[2]) && muted_with_its_fader(&project, TrackId(1), &EVERY[3]),
        "DMX and video too"
    );
}

#[test]
fn every_effect_hears_the_timeline_to_play_its_automation() {
    let described = chained(
        vec![slot(10, "clap:eq"), slot(11, "clap:delay"), slot(12, "clap:comp")],
        vec![audio_item(1, 1)],
    );
    let timeline = |role| Connection::new(Role::Transport, "timeline", role, "timeline");
    for id in [10, 11, 12] {
        assert!(described.connections().contains(&timeline(effect(id))), "{id}");
    }
    assert_eq!(into(&described, effect(11)), [effect(10)], "its sound as before");
}

/// A drum trigger on track 1 (its audio), a synth on track 2, and the sends
/// `sends` from 1 to 2.
fn triggered(sends: Vec<Send>) -> Description<Role> {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![audio_item(1, 1)],
        effects: vec![
            owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:trigger")]),
            owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:synth")]),
        ],
        sends,
        ..Parts::default()
    });
    describe(&project, &Makes { players: EVERY, ..makes() })
}

/// Tracks 1 (MIDI) and 2, with `chain` on 1, a synth on 2, and `sends`.
fn shaped_track(chain: Vec<Block>, sends: Vec<Send>) -> Description<Role> {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![midi_item(1, 1, None)],
        effects: vec![
            owned(Chain::Track(TrackId(1)), chain),
            owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:synth")]),
        ],
        sends,
        ..Parts::default()
    });
    describe(&project, &Makes { players: EVERY, ..makes() })
}

#[test]
fn a_tracks_midi_goes_through_its_midi_effects_in_order_on_its_way_to_the_instrument() {
    let notes = Role::Player {
        track: TrackId(1),
        kind: "midi",
    };
    let described = shaped_track(
        // Wherever they sit in the chain: the second is after the synth.
        vec![
            slot(10, "clap:notes one"),
            slot(11, "clap:synth"),
            slot(12, "clap:notes two"),
            slot(13, "clap:eq"),
        ],
        vec![midi_send(1)],
    );
    let midi = |from: Role, output, to: Role, input| described.connections().contains(&Connection::new(from, output, to, input));
    assert!(midi(notes, "out", effect(10), "midi"));
    assert!(midi(effect(10), "midi", effect(12), "midi"));
    assert!(midi(effect(12), "midi", effect(11), "midi"));
    assert!(midi(effect(12), "midi", Role::MidiOutlet(TrackId(1)), "in"));
    assert!(midi(Role::Transport, "timeline", effect(10), "timeline"));
    // What it sends is what they made of it.
    assert!(midi(effect(12), "midi", effect(20), "midi"));
    // Nothing goes round them.
    for to in [effect(11), effect(20), Role::MidiOutlet(TrackId(1))] {
        assert!(!midi(notes, "out", to, "midi") && !midi(notes, "out", to, "in"), "{to:?}");
    }
    // No sound goes through them.
    assert!(midi(effect(11), "out", effect(13), "in"));
}

#[test]
fn midi_sent_to_a_track_goes_through_its_midi_effects_too() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![midi_item(1, 1, None)],
        effects: vec![owned(
            Chain::Track(TrackId(2)),
            vec![slot(20, "clap:notes"), slot(21, "clap:synth")],
        )],
        sends: vec![midi_send(1)],
        ..Parts::default()
    });
    let described = describe(&project, &Makes { players: EVERY, ..makes() });
    let notes = Role::Player {
        track: TrackId(1),
        kind: "midi",
    };
    assert_eq!(into(&described, effect(21)), [effect(20)]);
    assert!(into(&described, effect(20)).contains(&notes));
}

#[test]
fn a_midi_effect_on_the_master_is_left_out() {
    let described = describe(
        &project(Parts {
            tracks: vec![track(1, None)],
            effects: vec![owned(Chain::Master, vec![slot(30, "clap:notes"), slot(31, "clap:eq")])],
            ..Parts::default()
        }),
        &makes(),
    );
    assert!(!described.has_node(&effect(30)));
    assert!(described.has_node(&effect(31)));
}

fn midi_send(id: u64) -> Send {
    Send {
        audio: None,
        midi: Some(routing::MidiRoute::default()),
        ..Send::to_track(SendId(id), TrackId(1), TrackId(2))
    }
}

#[test]
fn an_effects_midi_is_its_tracks_and_a_midi_send_plays_it_on_the_other_tracks_instrument() {
    let into_synth = Connection::new(effect(10), "midi", effect(20), "midi");
    let into_its_outlet = Connection::new(effect(10), "midi", Role::MidiOutlet(TrackId(1)), "in");
    let into_the_others = Connection::new(effect(10), "midi", Role::MidiOutlet(TrackId(2)), "in");

    let alone = triggered(vec![]);
    assert!(alone.connections().contains(&into_its_outlet), "its track's MIDI");
    assert!(!alone.connections().contains(&into_synth), "no send, nowhere else");

    let sent = triggered(vec![midi_send(1)]);
    assert!(sent.connections().contains(&into_synth));
    assert!(sent.connections().contains(&into_the_others));
    assert_eq!(
        into(&sent, effect(10)),
        [Role::Player {
            track: TrackId(1),
            kind: "audio"
        }],
        "its sound as before"
    );

    // A muted send, and one carrying sound only, carry no MIDI.
    let muted = triggered(vec![Send {
        muted: true,
        ..midi_send(1)
    }]);
    assert!(!muted.connections().contains(&into_synth));
    let sound_only = triggered(vec![Send::to_track(SendId(1), TrackId(1), TrackId(2))]);
    assert!(!sound_only.connections().contains(&into_synth));
}

/// Track 1 (audio, an eq), with `sends` from it; track 2 a bus (an eq and a
/// gate) with its own track 3 sending too when `third`.
fn routed(sends: Vec<Send>) -> Description<Role> {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None), track(3, None)],
        items: vec![audio_item(1, 1), audio_item(2, 3)],
        effects: vec![
            owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq")]),
            owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:eq"), slot(21, "clap:gate")]),
        ],
        sends,
        ..Parts::default()
    });
    describe(&project, &makes())
}

fn send(id: u64, from: u64, to: u64) -> Send {
    Send::to_track(SendId(id), TrackId(from), TrackId(to))
}

#[test]
fn a_send_taps_its_track_where_it_says_and_goes_into_the_destinations_entry() {
    let audio = Role::Player {
        track: TrackId(1),
        kind: "audio",
    };
    let at = |tap| routed(vec![Send { tap, ..send(1, 1, 2) }]);
    // Post-fader: the fader's output.
    let post = at(routing::Tap::PostFader);
    assert_eq!(into(&post, Role::Send(SendId(1))), [fader(1)]);
    assert_eq!(into(&post, effect(20)), [Role::Send(SendId(1))], "into the bus's first effect");
    // Pre-fader: what comes out of the chain.
    assert_eq!(into(&at(routing::Tap::PreFader), Role::Send(SendId(1))), [effect(10)]);
    // Pre-FX: what goes into the chain (the track's media).
    assert_eq!(into(&at(routing::Tap::PreFx), Role::Send(SendId(1))), [audio]);
}

#[test]
fn a_bus_sums_its_sends_and_a_pre_fx_tap_takes_what_the_track_receives() {
    let pre_fx_out = Send {
        tap: routing::Tap::PreFx,
        ..routing::Send::to_hardware(SendId(3), TrackId(2))
    };
    let described = routed(vec![send(1, 1, 2), send(2, 3, 2), pre_fx_out]);
    let mut summed = into(&described, effect(20));
    summed.sort();
    // Track 2 has no media: what reaches its chain is what it's sent.
    assert_eq!(summed, [Role::Send(SendId(1)), Role::Send(SendId(2))]);
    let mut tapped = into(&described, Role::Send(SendId(3)));
    tapped.sort();
    assert_eq!(
        tapped,
        [Role::Send(SendId(1)), Role::Send(SendId(2))],
        "the bus's input, sends included"
    );
}

#[test]
fn a_send_into_channels_3_and_4_keys_the_destinations_gate_a_hardware_send_reaches_the_outlet() {
    let keyed = Send {
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        tap: routing::Tap::PreFx,
        ..send(1, 1, 2)
    };
    let described = routed(vec![keyed, routing::Send::to_hardware(SendId(2), TrackId(3))]);
    assert!(
        described
            .connections()
            .contains(&Connection::new(Role::Send(SendId(1)), "out", effect(21), "key"))
    );
    assert!(
        !described
            .connections()
            .iter()
            .any(|c| c.from == Role::Send(SendId(1)) && c.input == "in"),
        "not into the sound"
    );
    assert!(
        described
            .connections()
            .contains(&Connection::new(Role::Send(SendId(2)), "out", Role::Outlet, "in"))
    );
}

#[test]
fn a_send_into_channels_3_and_4_keys_every_effect_marked_to_listen_and_only_those() {
    let keyed = Send {
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        ..send(1, 1, 2)
    };
    let listening = |id, effect| Block {
        key: Some("sidechain".into()),
        ..slot(id, effect)
    };
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![audio_item(1, 1)],
        effects: vec![owned(
            Chain::Track(TrackId(2)),
            vec![
                slot(20, "clap:gate"),
                listening(21, "clap:gate"),
                slot(22, "clap:eq"),
                listening(23, "clap:gate"),
            ],
        )],
        sends: vec![keyed],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    let mut keys: Vec<Role> = described
        .connections()
        .iter()
        .filter(|c| c.from == Role::Send(SendId(1)) && c.input == "key")
        .map(|c| c.to)
        .collect();
    keys.sort();
    assert_eq!(keys, [effect(21), effect(23)], "the marked ones, not the first gate");
    assert_eq!(into(&described, Role::Send(SendId(1))).len(), 1, "tapped once");
}

#[test]
fn a_muted_send_stays_in_the_graph_and_a_midi_only_send_has_no_sound() {
    let muted = routed(vec![Send {
        muted: true,
        ..send(1, 1, 2)
    }]);
    assert_eq!(
        into(&muted, Role::Send(SendId(1))),
        [fader(1)],
        "silenced by its level, not unwired"
    );
    let midi_only = routed(vec![Send {
        audio: None,
        midi: Some(routing::MidiRoute::default()),
        ..send(1, 1, 2)
    }]);
    assert!(
        !midi_only
            .connections()
            .iter()
            .any(|c| c.to == Role::Send(SendId(1)) || c.from == Role::Send(SendId(1)))
    );
}

#[test]
fn every_fader_and_the_master_feed_their_meter() {
    let described = describe(
        &project(Parts {
            tracks: vec![track(1, None), track(2, Some(1))],
            ..Parts::default()
        }),
        &makes(),
    );
    assert_eq!(into(&described, Role::Meter(TrackId(1))), [fader(1)]);
    assert_eq!(into(&described, Role::Meter(TrackId(2))), [fader(2)]);
    assert_eq!(into(&described, Role::MasterMeter), [Role::Master]);
}

#[test]
fn every_fader_send_and_the_master_hear_the_timeline_to_play_their_automation() {
    let described = routed(vec![send(1, 1, 2)]);
    let timeline = |role| Connection::new(Role::Transport, "timeline", role, "timeline");
    for role in [fader(1), fader(2), fader(3), Role::Send(SendId(1)), Role::Master] {
        assert!(described.connections().contains(&timeline(role)), "{role:?}");
    }
}

#[test]
fn a_live_tap_hears_its_place_by_edges_off_the_strips_nodes() {
    // Track 1: its audio, two effects; track 2 sends to it.
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![audio_item(1, 1), audio_item(2, 2)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:eq"), slot(11, "clap:comp")])],
        sends: vec![Send::to_track(SendId(20), TrackId(2), TrackId(1))],
        ..Parts::default()
    });
    let makes = Makes { players: EVERY, ..makes() };
    let plain = describe(&project, &makes);
    let at = |at| TapPlace {
        strip: TapStrip::Track(TrackId(1)),
        at,
    };
    let places = [
        at(TapAt::Input),
        at(TapAt::PreFx),
        at(TapAt::FxIn(2)),
        at(TapAt::FxOut(1)),
        at(TapAt::PostFx),
        at(TapAt::PostFader),
        at(TapAt::FxOut(9)),
        TapPlace {
            strip: TapStrip::Master,
            at: TapAt::PostFader,
        },
    ];
    let mut tapped = plain.clone();
    place_taps(&mut tapped, &project, &makes, places);
    let heard = |place| -> Vec<(Role, &'static str)> {
        tapped
            .connections()
            .iter()
            .filter(|c| c.to == Role::LiveTap(place))
            .map(|c| (c.from, c.output))
            .collect()
    };
    let player = Role::Player {
        track: TrackId(1),
        kind: "audio",
    };
    let (eq, comp) = (Role::Effect(Effect::Block(10)), Role::Effect(Effect::Block(11)));
    assert_eq!(heard(at(TapAt::Input)), [(player, "out")], "its own media alone");
    assert_eq!(
        heard(at(TapAt::PreFx)),
        [(player, "out"), (Role::Send(SendId(20)), "out")],
        "and what's sent to it"
    );
    assert_eq!(heard(at(TapAt::FxIn(2))), [(eq, "out")]);
    assert_eq!(heard(at(TapAt::FxOut(1))), [(eq, "out")]);
    assert_eq!(heard(at(TapAt::PostFx)), [(comp, "out")]);
    assert_eq!(heard(at(TapAt::PostFader)), [(fader(1), "out")]);
    assert_eq!(heard(at(TapAt::FxOut(9))), [], "no ninth effect: in, hearing nothing");
    assert!(tapped.has_node(&Role::LiveTap(at(TapAt::FxOut(9)))));
    assert_eq!(
        heard(TapPlace {
            strip: TapStrip::Master,
            at: TapAt::PostFader
        }),
        [(Role::Master, "out")]
    );
    // Nothing else changes: taking them out again is the plain graph.
    let changes = plain.changes_to(&tapped);
    assert!(changes.remove.is_empty() && changes.disconnect.is_empty(), "{changes:?}");
    assert!(changes.add.iter().all(|role| matches!(role, Role::LiveTap(_))));
    assert!(changes.connect.iter().all(|c| matches!(c.to, Role::LiveTap(_))));
    assert_eq!(tapped.check(|role| ports(role, MIDI_OUT_PLAYER)), Ok(()));
}

/// A chain a slot list can't say (two layers) is one node, run whole by
/// `signal-engine`: between the track's players and its fader, its state
/// the chain. Bypassing the chain keeps its node (it fades to dry).
#[test]
fn a_chain_of_layers_is_one_node_that_runs_it_whole() {
    let mut layered = signal::Chain::serial("chain", vec![slot(10, "clap:eq")]);
    layered.lanes.push(signal::Layer {
        name: "Parallel".into(),
        blocks: vec![slot(11, "clap:comp")],
        ..signal::Layer::default()
    });
    layered.bypass = true;
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![OwnedChain {
            owner: Chain::Track(TrackId(1)),
            chain: layered.clone(),
        }],
        ..Parts::default()
    });
    let whole = Role::Effect(Effect::Chain(Chain::Track(TrackId(1))));
    let described = describe(&project, &makes());
    assert_eq!(into(&described, whole), [player(1)]);
    assert_eq!(into(&described, fader(1)), [whole]);
    for gone in [10, 11] {
        assert!(!described.has_node(&effect(gone)), "never split into its blocks");
    }
    let run = effects::find(&project.effects, Effect::Chain(Chain::Track(TrackId(1)))).expect("its node");
    assert_eq!(effect_of(&run.block), "fts:signal");
    let running: signal::Chain = serde_json::from_str(run.block.state.as_deref().unwrap()).unwrap();
    assert_eq!(
        running,
        signal::Chain { bypass: false, ..layered },
        "the chain, its bypass the node's"
    );
    assert!(!run.on);
    assert_eq!(effects::find(&project.effects, Effect::Block(10)), None, "its blocks aren't nodes");
}

/// In a plain chain every loaded block is its own node, run as the block
/// it is (with values by name, an algorithm: the registry's to run), its
/// bypass and wet the node's.
#[test]
fn every_block_of_a_plain_chain_is_its_own_node_as_it_is() {
    let mut eq = Block::signal("11", "eq").algorithm("channel").param("low_cut", 300.0);
    (eq.bypass, eq.wet) = (true, 0.5);
    let project = project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(Chain::Track(TrackId(1)), vec![slot(10, "clap:comp"), eq.clone()])],
        ..Parts::default()
    });
    let described = describe(&project, &makes());
    assert_eq!(into(&described, effect(11)), [effect(10)]);
    assert_eq!(into(&described, fader(1)), [effect(11)]);
    let run = effects::find(&project.effects, Effect::Block(11)).unwrap();
    assert_eq!((&*run.block, run.on, run.wet), (&eq, false, 0.5));
}

/// The plain rule is the slot list's: a chain `effect_chains::slots`
/// reads as slots is plain; one refused for its layers, routing or layer
/// gain isn't (a block's own values and algorithm don't make it so).
#[test]
fn a_chain_that_reads_as_slots_is_plain() {
    let flat = signal::Chain::serial("chain", vec![slot(10, "clap:eq"), slot(11, "vst3:Pro-Q")]);
    let mut numbered = slot(12, "clap:comp");
    numbered.params.insert("3".into(), 0.25);
    let mut layered = flat.clone();
    layered.lanes.push(signal::Layer {
        name: "Parallel".into(),
        ..signal::Layer::default()
    });
    let mut routed = flat.clone();
    routed.lanes[0].to = Some("Bus".into());
    let mut gained = flat.clone();
    gained.lanes[0].gain_db = -3.0;
    let lettered = signal::Chain::serial("chain", vec![Block::new("eq", slot(1, "clap:eq").kind)]);
    for (chain, as_slots) in [
        (flat, true),
        (signal::Chain::serial("chain", vec![numbered]), true),
        (layered, false),
        (routed, false),
        (gained, false),
        (lettered, false),
    ] {
        assert_eq!(effect_chains::slots::slots_of(&chain).is_ok(), as_slots, "{chain:?}");
        assert_eq!(effects::plain(&chain).is_some(), as_slots, "{chain:?}");
        assert_eq!(chain.plain(), effects::plain(&chain));
        assert_eq!(chain.plain(), effect_chains::plain(&chain));
    }
    let named = signal::Chain::serial("chain", vec![Block::signal("13", "gain").param("gain", -6.0)]);
    assert!(
        effect_chains::slots::slots_of(&named).is_err() && effects::plain(&named).is_some(),
        "plain, though no slot holds a name"
    );
}

#[test]
fn midi_learn_receives_a_copy_without_taking_notes_from_the_instrument_or_click() {
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None)],
        items: vec![midi_item(1, 1, None), midi_item(2, 2, Some(midi_conventions::Role::Click))],
        effects: vec![
            owned(
                Chain::Track(TrackId(1)),
                vec![slot(10, "clap:learn"), slot(11, "clap:synth"), slot(12, "clap:learn")],
            ),
            owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:learn")]),
        ],
        ..Parts::default()
    });
    let graph = describe(&project, &Makes { players: EVERY, ..makes() });
    for (track, id) in [(1, 10), (1, 11), (1, 12), (2, 20)] {
        let player = Role::Player {
            track: TrackId(track),
            kind: "midi",
        };
        assert!(
            graph
                .connections()
                .contains(&Connection::new(player, "out", Role::Effect(Effect::Block(id)), "midi"))
        );
    }
    assert!(graph.has_node(&Role::Click(TrackId(2))));
}

/// A key reaches the plug-ins whose sidechain reads the channels it lands
/// on (`sidechain:5-6`, as the import marks them from their pins); a key
/// that names no channels hears any. The Coco mix's Bass folder: a Pro-MB
/// reading 3–4 and one reading 5–6, the vocal folder's key into 5–6.
#[test]
fn a_key_reaches_the_plug_ins_whose_sidechain_reads_its_channels() {
    let into = |start: u32| routing::Channels { start, count: 2 };
    assert!(super::listens("sidechain:5-6", into(4)), "5-6 into 5-6");
    assert!(!super::listens("sidechain:3-4", into(4)), "3-4 doesn't hear 5-6");
    assert!(super::listens("sidechain:3-4", into(2)), "3-4 into 3-4");
    assert!(super::listens("sidechain:3-6", into(4)), "3-6 overlaps 5-6");
    assert!(super::listens("sidechain", into(4)), "no channels named: any");
    assert!(super::listens("Trig", into(2)), "a Signal layer's key: as before");
}

/// A wide chain is as wide as what is sent to its track: a second key on
/// the next free pair (5 and 6 of a track of four) reaches its effects. A
/// chain over a pair stays one, its key its effect's own input.
#[test]
fn a_send_past_a_wide_chains_channels_widens_it() {
    let onto = |start| Send {
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start, count: 2 },
        },
        ..send(1, 1, 2)
    };
    let project = |inputs, start| {
        let mut chain = owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:gate"), slot(21, "clap:gate")]);
        chain.chain.inputs = inputs;
        ProjectState::from(Parts {
            tracks: vec![track(1, None), track(2, None)],
            items: vec![audio_item(1, 1)],
            effects: vec![chain],
            sends: vec![onto(start)],
            ..Parts::default()
        })
    };
    let widths = [(4, 2), (4, 4), (2, 4)].map(|(inputs, start)| super::width_of(&project(inputs, start), Chain::Track(TrackId(2))));
    assert_eq!(widths, [4, 6, 2]);
    let described = describe(&project(4, 4), &makes());
    let has = |from, output, to, input| described.connections().contains(&Connection::new(from, output, to, input));
    assert!(has(Role::Send(SendId(1)), "out", effect(20), "lane3"));
    assert!(has(effect(20), "lane3", effect(21), "lane3"), "and on, to the next");
}

#[test]
fn a_click_on_output_25_never_reaches_the_stereo_outlet() {
    let mut cue = Send::to_hardware(SendId(1), TrackId(1));
    cue.to = routing::Destination::Hardware {
        outputs: routing::Channels { start: 24, count: 1 },
    };
    assert!(!routed(vec![cue]).has_node(&Role::Send(SendId(1))));
}

#[test]
fn monitor_solo_taps_the_strip_without_changing_master_or_offline_graph() {
    use mixer::{MixerAction as M, SoloMode};
    let song = project(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    });
    let original = describe(&song, &makes());
    for (mode, source) in [(SoloMode::Pfl, player(1)), (SoloMode::Afl, fader(1))] {
        let listening = song
            .apply_all(&[
                project::ProjectAction::Mixer(M::SetSoloMode { mode }),
                project::ProjectAction::Mixer(M::SetSolo {
                    id: TrackId(1),
                    soloed: true,
                }),
            ])
            .unwrap();
        assert_eq!(describe(&listening, &makes()), original);
        let live = playback(&listening, &makes());
        assert_eq!(into(&live, Role::Outlet), [source]);
        assert_eq!(into(&live, Role::Master), [fader(1), fader(2)]);
        assert_eq!(into(&live, Role::MasterMeter), [Role::Master]);
    }
}

#[test]
fn return_pairs_tap_the_sampler_or_the_last_wide_slot() {
    SAMPLED.into_iter().for_each(return_pairs_tap);
}

fn return_pairs_tap(instrument: &str) {
    let mut kit = owned(Chain::Track(TrackId(1)), vec![Block::signal("10", instrument)]);
    kit.chain.inputs = 32;
    let mut wide = owned(Chain::Track(TrackId(2)), vec![slot(20, "clap:eq"), slot(21, "clap:eq")]);
    wide.chain.inputs = 4;
    let output = |id, from, start| Send {
        tap: Tap::PreFader,
        audio: Some(routing::Channels { start, count: 2 }),
        ..send(id, from, 3)
    };
    let project = ProjectState::from(Parts {
        tracks: vec![track(1, None), track(2, None), track(3, None)],
        effects: vec![kit, wide],
        sends: vec![
            output(1, 1, 30),
            output(2, 2, 2),
            output(3, 1, 32),
            output(4, 2, 4),
            output(5, 1, 1),
        ],
        ..Parts::default()
    });
    let graph = describe(
        &project,
        &Makes {
            effect: &|b| {
                if sampled(b) { Some(Takes::Midi) } else { takes(b) }
            },
            ..makes()
        },
    );
    for (id, source, name) in [(1, 10, "main16"), (2, 21, "lane2")] {
        let target = Role::Send(SendId(id));
        assert_eq!(into(&graph, target), [effect(source)]);
        assert!(graph.connections().contains(&Connection::new(effect(source), name, target, "in")));
        assert!(into(&graph, fader(3)).contains(&target));
    }
    for id in 3..=5 {
        assert!(into(&graph, Role::Send(SendId(id))).is_empty());
    }
}

#[test]
fn phase_edges_span_the_whole_group_and_plain_songs_pay_for_no_new_nodes() {
    let flat = chained(
        vec![slot(10, "clap:eq"), slot(11, "clap:comp"), slot(12, "clap:gain")],
        vec![audio_item(1, 1)],
    );
    let grouped = chained(
        vec![
            slot(10, "clap:eq").phase(signal::Phase::Tone),
            slot(11, "clap:comp").phase(signal::Phase::Tone),
            slot(12, "clap:gain"),
        ],
        vec![audio_item(1, 1)],
    );
    assert!(!flat.nodes().iter().any(|node| matches!(node, Role::Phase(_))));
    assert_eq!(grouped.nodes().len(), flat.nodes().len() + 1);
    let mix = Role::Phase(super::PhaseRun {
        last: 11,
        phase: signal::Phase::Tone,
    });
    let sources = |name: &str| {
        grouped
            .into_node(&mix)
            .filter(|edge| edge.input == name)
            .map(|edge| edge.from)
            .collect::<Vec<_>>()
    };
    assert_eq!(sources("in"), [effect(11)]);
    assert_eq!(sources("dry"), into(&flat, effect(10)));
    assert_eq!(into(&grouped, effect(12)), [mix]);
}

#[test]
fn phase_trim_and_module_bypass_keep_the_hosted_slot() {
    let mut block = slot(10, "clap:eq").phase(signal::Phase::Tone);
    block.module = Some("strip".into());
    let mut chain = signal::Chain::serial("mix", vec![block]);
    chain.lanes[0].modules.push(signal::Module {
        id: "strip".into(),
        name: "Strip".into(),
        bypass: false,
    });
    chain.lanes[0].trims.push(signal::PhaseTrim {
        phase: signal::Phase::Tone,
        gain_db: 3.,
    });
    chain.lanes[0].bypass_phases.push(signal::Phase::Tone);
    for bypass in [false, true] {
        chain.lanes[0].modules[0].bypass = bypass;
        let nodes = effects::of(&chain, Chain::Master);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].0, Effect::Block(10));
        assert_eq!(nodes[0].1.on, !bypass);
    }
}

#[test]
fn monitoring_a_pre_fader_cue_leaves_the_export_graph_unchanged() {
    use mixer::{MixerAction as M, SoloMode};
    let song = project(Parts {
        tracks: vec![track(1, None), track(2, None)],
        sends: vec![Send {
            tap: Tap::PreFader,
            ..send(7, 1, 2).beside()
        }],
        parent_send_off: vec![TrackId(2)],
        ..Parts::default()
    });
    let offline = describe(&song, &makes());
    assert_eq!(into(&offline, Role::Master), [fader(1)]);
    assert_eq!(into(&offline, Role::Send(SendId(7))), [player(1)]);
    assert!(into(&offline, fader(2)).contains(&Role::Send(SendId(7))));
    for mode in [SoloMode::Pfl, SoloMode::Afl] {
        let listening = song
            .apply_all(&[M::SetSoloMode { mode }.into(), M::SoloOnly { id: TrackId(2) }.into()])
            .unwrap();
        assert_eq!(describe(&listening, &makes()), offline);
        let device = playback(&listening, &makes());
        assert_eq!(into(&device, Role::Master), [fader(1)]);
        if mode == SoloMode::Afl {
            assert_eq!(into(&device, Role::Outlet), [fader(2)]);
        }
    }
}

#[test]
fn item_inserts_leave_an_unprocessed_graph_identical() {
    let project = project(Parts {
        tracks: vec![track(1, None), track(2, Some(1))],
        ..Parts::default()
    });
    let players = ItemPlayers::new(&project);
    assert!(players.is_empty());
    assert_eq!(players.describe(&project, &makes(), false), describe(&project, &makes()));
    assert_eq!(players.describe(&project, &makes(), true), playback(&project, &makes()));
}

/// The click (track 1) for the players' ears on outputs 3 and 4, a band
/// (track 2), and the click's send `gain` loud.
fn with_ears() -> ProjectState {
    use routing::RoutingAction as R;
    let mut cue = Send::to_hardware(SendId(1), TrackId(1));
    let theirs = routing::Channels { start: 2, count: 2 };
    cue.to = routing::Destination::Hardware { outputs: theirs };
    project(Parts {
        tracks: vec![track(1, None), track(2, None)],
        ..Parts::default()
    })
    .apply_all(
        &[
            R::SetOutputAudience {
                outputs: theirs,
                audience: routing::Audience::Ears,
            },
            R::AddSend { send: cue },
            R::SetParentSend {
                track: TrackId(1),
                on: false,
            },
            R::SetEarsOnly {
                track: TrackId(1),
                on: true,
            },
        ]
        .map(project::ProjectAction::from),
    )
    .unwrap()
}

#[test]
fn the_players_click_and_the_metronome_are_in_their_outputs_and_never_the_houses() {
    let song = with_ears();
    let live = playback(&song, &makes());
    let theirs = Role::Hardware {
        start: 2,
        count: 2,
        gain_bits: 1f32.to_bits(),
        assignment: 0,
    };
    let mut heard = into(&live, theirs);
    heard.sort();
    assert_eq!(heard, [Role::Metronome, Role::Send(SendId(1))]);
    assert_eq!(into(&live, Role::Outlet), [Role::Master]);
    assert_eq!(into(&live, Role::Master), [fader(2)]);
    assert_eq!(leak(&song, &live), None);
    // Printed, the house's mix has neither.
    let printed = describe(&song, &makes());
    assert_eq!((into(&printed, Role::Outlet), leak(&song, &printed)), (vec![Role::Master], None));
}

#[test]
fn a_solo_listened_to_in_the_house_leaves_the_players_click_out() {
    use mixer::{MixerAction as M, SoloMode};
    for mode in [SoloMode::Pfl, SoloMode::Afl] {
        let soloed = [1, 2].map(|track| {
            project::ProjectAction::Mixer(M::SetSolo {
                id: TrackId(track),
                soloed: true,
            })
        });
        let song = with_ears()
            .apply_all(&[&[project::ProjectAction::Mixer(M::SetSoloMode { mode })], &soloed[..]].concat())
            .unwrap();
        let live = playback(&song, &makes());
        assert_eq!(leak(&song, &live), None);
        let from = if mode == SoloMode::Afl { fader(2) } else { player(2) };
        assert_eq!(into(&live, Role::Outlet), [from]);
    }
}

#[test]
fn a_way_to_the_house_made_in_the_graph_is_found() {
    let song = with_ears();
    let mut live = playback(&song, &makes());
    live.connect_ordered(fader(1), "out", fader(2), "in");
    assert_eq!(leak(&song, &live), Some(fader(1)));
}

/// A track into a master with its own EQ, and `section` in the mastering one.
fn with_section(section: Vec<Block>) -> ProjectState {
    project(Parts {
        tracks: vec![track(1, None)],
        effects: vec![owned(Chain::Master, vec![slot(20, "clap:eq")]), owned(Chain::Mastering, section)],
        ..Parts::default()
    })
}

#[test]
fn a_mastering_section_is_in_no_mix_that_does_not_ask_for_it() {
    let song = with_section(vec![slot(30, "clap:limiter")]);
    let mix = describe(&song, &makes());
    assert!(!mix.has_node(&Role::Effect(Effect::Block(30))));
    for how in [Mastering::Printed, Mastering::Compared] {
        let mut without = describe(&with_section(Vec::new()), &makes());
        let before = without.clone();
        place_mastering(&mut without, &with_section(Vec::new()), &makes(), how);
        assert_eq!(without, before, "nothing in it: the mix as it is");
    }
}

#[test]
fn printed_the_mix_goes_out_through_the_section_alone() {
    let song = with_section(vec![slot(30, "clap:eq"), slot(31, "clap:limiter")]);
    let mut described = describe(&song, &makes());
    place_mastering(&mut described, &song, &makes(), Mastering::Printed);
    let effect = |id| Role::Effect(Effect::Block(id));
    assert_eq!(into(&described, effect(30)), [Role::Master], "after the master's fader");
    assert_eq!(into(&described, effect(31)), [effect(30)]);
    assert_eq!(
        into(&described, Role::Outlet),
        [Role::Metronome, effect(31)],
        "the click isn't mastered"
    );
    assert!(!described.has_node(&Role::Mastered));
    assert_eq!(into(&described, Role::Master), [effect(20)], "the mix's own master is as it was");
}

#[test]
fn compared_the_mix_and_the_mastered_mix_meet_where_it_goes_out() {
    let song = with_section(vec![slot(30, "clap:limiter")]);
    let mut described = describe(&song, &makes());
    place_mastering(&mut described, &song, &makes(), Mastering::Compared);
    let at = |port: &str| -> Vec<Role> {
        let wires = described.connections().iter();
        wires
            .filter(|c| c.to == Role::Mastered && c.input == port)
            .map(|c| c.from)
            .collect()
    };
    assert_eq!(at("in"), [Role::Effect(Effect::Block(30))]);
    assert_eq!(at("dry"), [Role::Master]);
    assert_eq!(
        into(&described, Role::Outlet),
        [Role::Metronome, Role::Mastered],
        "the click isn't mastered"
    );
}
