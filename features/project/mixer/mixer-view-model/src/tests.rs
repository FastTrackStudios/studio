//! The rows, with plain values; and every gesture, as the action it asks for.

use effect_chains::Owner as Chain;
use mixer::{Input, MixerAction, Monitoring, StripId};
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, Send, SendId};
use timeline::{Pick, Timeline, TimelineAction};
use track::{Track, TrackAction, TrackId};

use crate::gesture::{self, Feel};
use crate::{Edit, fader, input};

mod gang;
mod groups;
mod meters;
mod pointer;
mod sends;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const BASS: TrackId = TrackId(4);

/// A small project, built by actions as the engine builds one: a Drums
/// folder with a kick and a snare, a bass beside it; the kick soloed and
/// pulled down, the bass with a send to the drums and an effect.
fn project() -> ProjectState {
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(DRUMS, "Drums"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(DRUMS),
                ..Track::new(KICK, "Kick")
            },
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(DRUMS),
                ..Track::new(SNARE, "Snare")
            },
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        MixerAction::SetVolume {
            id: KICK.into(),
            gain: 0.5,
        }
        .into(),
        MixerAction::SetSolo { id: KICK, soloed: true }.into(),
        MixerAction::SetMonitoring {
            id: BASS,
            monitoring: Monitoring::Auto,
        }
        .into(),
        MixerAction::SetInput {
            id: BASS,
            input: Some(Input::Audio { channel: 2 }),
            port: None,
        }
        .into(),
        RoutingAction::AddSend {
            send: Send::to_track(SendId(9), BASS, DRUMS),
        }
        .into(),
        RoutingAction::SetParentSend { track: SNARE, on: false }.into(),
        effect_chains::EffectsAction {
            owner: Chain::Track(BASS),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: {
                    let processor = plugin_host::PluginId::parse("clap:com.fasttrackstudio.eq").expect("an id");
                    let mut block = signal::Block::new("5", signal::BlockKind::from_processor(&processor, ""));
                    block.name = "FTS EQ".into();
                    block
                },
                at: None,
            },
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).expect("the project builds")
}

/// Every strip of [`project`], as the mixer shows them.
fn project_strips() -> Vec<crate::Strip> {
    crate::strips(&project(), None)
}

fn strip(guid: &str) -> crate::Strip {
    crate::strips(&project(), None)
        .into_iter()
        .find(|strip| strip.guid == guid)
        .expect("the strip is there")
}

#[test]
fn every_track_has_a_strip_in_order_with_its_values() {
    let strips = crate::strips(&project(), None);
    let names: Vec<&str> = strips.iter().map(|strip| strip.name.as_str()).collect();
    assert_eq!(names, ["Drums", "Kick", "Snare", "Bass"]);
    let indices: Vec<u32> = strips.iter().map(|strip| strip.index).collect();
    assert_eq!(indices, [0, 1, 2, 3]);

    let kick = &strips[1];
    assert_eq!(kick.id, StripId::Track(KICK));
    assert_eq!(kick.guid, "2");
    assert_eq!(kick.volume, 0.5);
    assert!(kick.soloed);
    assert_eq!(kick.parent_guid.as_deref(), Some("1"));
    assert_eq!(kick.depth, 1);

    let bass = &strips[3];
    assert_eq!(bass.input_monitor, Monitoring::Auto);
    assert_eq!(bass.record_input, Some(Input::Audio { channel: 2 }));
    assert_eq!((bass.send_count, bass.fx_count), (1, 1));
    assert_eq!(strips[0].receive_count, 1);
    assert!(!strips[2].parent_send);
    assert!(strips[3].parent_send);
}

#[test]
fn folders_and_their_deltas_are_as_reaper_writes_them() {
    let strips = crate::strips(&project(), None);
    let deltas: Vec<i32> = strips.iter().map(|strip| strip.folder_depth).collect();
    assert_eq!(deltas, [1, 0, -1, 0]);
    let folders: Vec<bool> = strips.iter().map(|strip| strip.is_folder).collect();
    assert_eq!(folders, [true, false, false, false]);
}

#[test]
fn a_kits_folder_finds_hits_and_a_row_with_takes_to_choose_from_has_them() {
    let lane = |track, id, name: &str| {
        ProjectAction::from(project::lanes::LaneAction {
            owner: project::lanes::Owner::Track(track),
            action: comping::CompingAction::AddLane {
                lane: comping::Lane::new(comping::LaneId(id), name),
                at: None,
            },
        })
    };
    let said = |project: &ProjectState| -> Vec<(bool, bool)> {
        let strips = crate::strips(project, None);
        strips.iter().map(|strip| (strip.finds_hits, strip.has_takes)).collect()
    };
    let project = project();
    assert_eq!(said(&project), [(true, false), (false, false), (false, false), (false, false)]);
    let one = project.apply(&lane(BASS, 1, "1")).unwrap();
    assert_eq!(said(&one), said(&project), "one take is no choice");
    let bass = one.apply(&lane(BASS, 2, "2")).unwrap();
    assert_eq!(said(&bass)[3], (false, true));
    let snare = bass.apply_all(&[lane(SNARE, 1, "1"), lane(SNARE, 2, "2")]).unwrap();
    assert_eq!(said(&snare), [(true, true), (false, false), (false, true), (false, true)]);

    // The lane a kit is cut on is no take.
    let lanes = editing::EditLanes {
        source: comping::LaneId(1),
        edit: comping::LaneId(2),
    };
    let snares = editing::GroupTrack {
        lanes: Some(lanes),
        ..editing::GroupTrack::new(SNARE, None)
    };
    let cut = snare
        .apply(
            &editing::EditingAction::AddEditGroup {
                group: editing::EditGroup {
                    tracks: vec![snares],
                    ..editing::EditGroup::new(editing::EditGroupId(1), "Drums", editing::Preset::plain())
                },
            }
            .into(),
        )
        .unwrap();
    assert_eq!(said(&cut)[..3], [(true, false), (false, false), (false, false)]);
}

#[test]
fn a_track_left_out_of_one_panel_is_still_in_the_other() {
    let project = project()
        .apply(&MixerAction::SetShownInMixer { id: SNARE, shown: false }.into())
        .and_then(|project| project.apply(&MixerAction::SetShownInArrangement { id: BASS, shown: false }.into()))
        .expect("allowed");
    let strips = crate::strips(&project, None);
    let names = |shown: &[crate::Strip]| shown.iter().map(|strip| strip.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&strips).len(), 4, "every track keeps its strip: the panels choose");
    let (mixer, depths) = crate::visible_in_mixer(&strips, &[]);
    assert_eq!(names(&mixer), ["Drums", "Kick", "Bass"]);
    assert_eq!(depths, [0, 1, 0]);
    let (arrangement, _) = crate::visible(&strips, &[]);
    assert_eq!(names(&arrangement), ["Drums", "Kick", "Snare"]);
    let (shut, _) = crate::visible(&strips, &[DRUMS]);
    assert_eq!(names(&shut), ["Drums"], "a shut folder and a track left out, both gone");
}

#[test]
fn a_solo_silences_what_isnt_soloed_or_on_its_way() {
    let strips = crate::strips(&project(), None);
    let silenced: Vec<bool> = strips.iter().map(|strip| strip.silenced_by_solo).collect();
    // The kick sounds, through its folder; the snare and the bass don't.
    assert_eq!(silenced, [false, false, true, true]);
}

#[test]
fn selection_comes_from_the_timelines_presence() {
    let timeline = Timeline::default()
        .apply(&TimelineAction::SelectTracks {
            tracks: vec![SNARE],
            how: Pick::Only,
        })
        .expect("selects");
    let strips = crate::strips(&project(), Some(&timeline));
    let selected: Vec<bool> = strips.iter().map(|strip| strip.selected).collect();
    assert_eq!(selected, [false, false, true, false]);
}

#[test]
fn unavailable_values_read_as_none() {
    let kick = strip("2");
    assert_eq!(kick.color, None);
    assert_eq!(kick.automation_mode, automation::Mode::TrimRead);
}

#[test]
fn the_master_strip_is_the_mixers_master() {
    let project = project()
        .apply(
            &MixerAction::SetVolume {
                id: StripId::MASTER,
                gain: 2.0,
            }
            .into(),
        )
        .expect("sets");
    let master = crate::master(&project);
    assert_eq!(master.id, StripId::MASTER);
    assert_eq!(master.guid, "master");
    assert_eq!(master.volume, 2.0);
}

#[test]
fn a_shut_folder_hides_what_it_holds() {
    let strips = crate::strips(&project(), None);
    let (shown, depths) = crate::visible(&strips, &[DRUMS]);
    let names: Vec<&str> = shown.iter().map(|strip| strip.name.as_str()).collect();
    assert_eq!(names, ["Drums", "Bass"]);
    assert_eq!(depths, [0, 0]);
    let (all, depths) = crate::visible(&strips, &[]);
    assert_eq!(all.len(), 4);
    assert_eq!(depths, [0, 1, 1, 0]);
}

#[test]
fn guids_go_both_ways() {
    for id in [StripId::MASTER, StripId::Track(TrackId(42))] {
        assert_eq!(crate::id_of(&crate::guid_of(id)), Some(id));
    }
    assert_eq!(crate::id_of("not a track"), None);
}

#[test]
fn db_labels_read_as_the_strip_prints_them() {
    assert_eq!(crate::db_label(1.0), "0.0");
    assert_eq!(crate::db_label(0.5), "-6.0");
    assert_eq!(crate::db_label(0.0), "-inf");
}

#[test]
fn input_names_count_audio_from_one_and_midi_channels_as_they_are() {
    assert_eq!(input::record_input_name(None), "No input");
    assert_eq!(input::record_input_name(Some(Input::Audio { channel: 0 })), "Input 1");
    assert_eq!(
        input::record_input_name(Some(Input::Midi {
            device: Some(2),
            channel: Some(10)
        })),
        "MIDI 2 ch 10"
    );
    assert_eq!(
        input::record_input_label(Some(Input::Midi {
            device: None,
            channel: None
        })),
        "midi all/all"
    );
    assert_eq!(input::record_input_label(None), "in —");
    let keyboard = |channel| {
        Some(Input::Midi {
            device: Some(mixer::VIRTUAL_KEYBOARD),
            channel,
        })
    };
    assert_eq!(input::record_input_name(keyboard(None)), "Virtual keyboard");
    assert_eq!(input::record_input_name(keyboard(Some(2))), "Virtual keyboard ch 2");
    assert_eq!(input::record_input_label(keyboard(Some(2))), "midi vkb/2");
}

// ── gestures ───────────────────────────────────────────────────────

fn mixer(action: MixerAction) -> Option<Edit> {
    Some(Edit::Project(action.into()))
}

#[test]
fn pressing_mute_sets_the_opposite_of_what_it_shows() {
    let kick = strip("2");
    assert_eq!(
        Some(gesture::toggle_mute(&kick)),
        mixer(MixerAction::SetMute {
            id: KICK.into(),
            muted: true
        })
    );
    let muted = crate::Strip { muted: true, ..kick };
    assert_eq!(
        Some(gesture::toggle_mute(&muted)),
        mixer(MixerAction::SetMute {
            id: KICK.into(),
            muted: false
        })
    );
}

#[test]
fn pressing_solo_unsolos_a_soloed_track_and_the_master_has_none() {
    assert_eq!(
        gesture::toggle_solo(&strip("2")),
        mixer(MixerAction::SetSolo { id: KICK, soloed: false })
    );
    assert_eq!(gesture::toggle_solo(&crate::master(&project())), None);
}

#[test]
fn pressing_arm_phase_and_monitor() {
    let bass = strip("4");
    assert_eq!(
        gesture::toggle_arm(&bass),
        mixer(MixerAction::SetRecordArm { id: BASS, armed: true })
    );
    assert_eq!(
        Some(gesture::toggle_phase(&bass)),
        mixer(MixerAction::SetPolarity {
            id: BASS.into(),
            inverted: true
        })
    );
    // Auto steps round to off.
    assert_eq!(
        gesture::step_monitoring(&bass),
        mixer(MixerAction::SetMonitoring {
            id: BASS,
            monitoring: Monitoring::Off
        })
    );
    assert_eq!(gesture::next_monitoring(Monitoring::Off), Monitoring::On);
    assert_eq!(gesture::next_monitoring(Monitoring::On), Monitoring::Auto);
    assert_eq!(gesture::toggle_arm(&crate::master(&project())), None);
}

#[test]
fn choosing_an_input_from_what_the_card_has_open() {
    let names = vec!["Galaxy 32 1".to_owned(), String::new()];
    assert_eq!(
        input::input_choices(&names),
        vec![
            ("No input".to_owned(), None),
            ("Galaxy 32 1".to_owned(), Some(Input::Audio { channel: 0 })),
            ("Input 2".to_owned(), Some(Input::Audio { channel: 1 })),
        ],
        "none first, then each open channel by the card's name, or its number"
    );
    assert_eq!(
        input::input_choices(&[]),
        vec![("No input".to_owned(), None)],
        "no inputs open: only none"
    );
    let five: Vec<String> = (1..=5).map(|n| format!("Card {n}")).collect();
    assert_eq!(
        input::stereo_choices(&five),
        vec![
            ("Input 1/2".to_owned(), Input::Stereo { channel: 0 }),
            ("Input 3/4".to_owned(), Input::Stereo { channel: 2 })
        ],
        "pairs as far as both are open: 5 has none"
    );
    assert_eq!(input::record_input_label(Some(Input::Stereo { channel: 2 })), "in 3/4");
    let bass = strip("4");
    let second = Some(Input::Audio { channel: 1 });
    assert_eq!(
        gesture::choose_input(&bass, second),
        mixer(MixerAction::SetInput {
            id: BASS,
            input: second,
            port: None
        })
    );
    assert_eq!(
        gesture::choose_input(&bass, None),
        mixer(MixerAction::SetInput {
            id: BASS,
            input: None,
            port: None
        })
    );
    assert_eq!(
        gesture::choose_input(&crate::master(&project()), second),
        None,
        "the master doesn't record"
    );
}

#[test]
fn pressing_io_turns_the_parent_send_over() {
    assert_eq!(
        gesture::toggle_parent_send(&strip("3")),
        Some(Edit::Project(RoutingAction::SetParentSend { track: SNARE, on: true }.into()))
    );
}

#[test]
fn dragging_a_fader_up_its_whole_span_takes_it_to_the_top() {
    // From unity, 150 px up is the whole travel: the top, +12 dB.
    let edit = gesture::drag_volume(KICK.into(), 1.0, 300.0, 150.0, false, Feel::DEFAULT);
    let Edit::Project(ProjectAction::Mixer(MixerAction::SetVolume { id, gain })) = edit else {
        panic!("a fader drag sets a volume, not {edit:?}");
    };
    assert_eq!(id, StripId::Track(KICK));
    assert!((gain - fader::gain(1.0)).abs() < 1e-12);
    assert!((gain - 3.981_071_705_534_972).abs() < 1e-9);
}

#[test]
fn dragging_a_fader_down_lowers_it_and_bottoms_out_silent() {
    let down = gesture::drag_gain(1.0, 100.0, 130.0, false, Feel::DEFAULT);
    assert!(down < 1.0 && down > 0.0, "{down}");
    // 30 px down is a fifth of the travel.
    let expected = fader::gain(fader::position(1.0) - 0.2);
    // The drag is measured in f32 pixels, as the pointer reports them.
    assert!((down - expected).abs() < 1e-6);
    assert_eq!(gesture::drag_gain(1.0, 0.0, 1000.0, false, Feel::DEFAULT), 0.0);
}

#[test]
fn a_fine_drag_moves_a_tenth_as_far() {
    let coarse = fader::position(gesture::drag_gain(1.0, 0.0, -15.0, false, Feel::DEFAULT));
    let fine = fader::position(gesture::drag_gain(1.0, 0.0, -150.0, true, Feel::DEFAULT));
    assert!((coarse - fine).abs() < 1e-12);
}

#[test]
fn a_fader_that_hasnt_moved_keeps_its_gain() {
    let gain = gesture::drag_gain(0.5, 40.0, 40.0, false, Feel::DEFAULT);
    assert!((gain - 0.5).abs() < 1e-12);
}

#[test]
fn dragging_the_pan_knob_up_turns_it_right_and_stops_at_the_end() {
    assert_eq!(
        gesture::drag_pan(BASS.into(), 0.0, 100.0, 62.5, false, Feel::DEFAULT),
        Edit::Project(MixerAction::SetPan { id: BASS.into(), pan: 0.5 }.into())
    );
    assert_eq!(gesture::drag_pan_value(0.5, 0.0, -1000.0, false, Feel::DEFAULT), 1.0);
    assert_eq!(gesture::drag_pan_value(0.0, 0.0, 1000.0, false, Feel::DEFAULT), -1.0);
}

#[test]
fn a_set_volume_is_brought_into_range_so_the_contract_takes_it() {
    let project = project();
    for gain in [-1.0, 0.0, 9.0, f64::NAN] {
        let Edit::Project(action) = gesture::set_volume(KICK.into(), gain) else {
            panic!("a volume is the project's")
        };
        project.apply(&action).expect("the mixer takes every gain a gesture makes");
    }
}

#[test]
fn the_fader_taper_goes_both_ways() {
    for position in [0.0, 0.25, 0.5, 0.75, 1.0] {
        assert!((fader::position(fader::gain(position)) - position).abs() < 1e-12);
    }
    assert_eq!(fader::position(-1.0), 0.0);
}

#[test]
fn clicking_a_folder_folds_it_and_a_name_selects_it() {
    let strips = crate::strips(&project(), None);
    let timeline = Timeline::default();
    assert_eq!(
        crate::fold(&strips[0], &timeline),
        Some(TimelineAction::FoldTrack {
            track: DRUMS,
            folded: true
        })
    );
    assert_eq!(crate::fold(&strips[1], &timeline), None);
    let folded = timeline
        .apply(&TimelineAction::FoldTrack {
            track: DRUMS,
            folded: true,
        })
        .expect("folds");
    assert_eq!(
        crate::fold(&strips[0], &folded),
        Some(TimelineAction::FoldTrack {
            track: DRUMS,
            folded: false
        })
    );
    assert_eq!(
        crate::select(&strips[2], false),
        Some(TimelineAction::SelectTracks {
            tracks: vec![SNARE],
            how: Pick::Only
        })
    );
    assert_eq!(crate::select(&crate::master(&project()), false), None);
}

#[test]
fn a_chain_lists_its_effects_by_name_and_by_effect() {
    let rows = crate::fx_rows(&project(), Chain::Track(BASS));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].guid, "5");
    assert_eq!(rows[0].name, "FTS EQ");
    assert_eq!(rows[0].plugin_name, "clap:com.fasttrackstudio.eq");
    assert!(rows[0].enabled);
    assert!(crate::fx_rows(&project(), Chain::Track(KICK)).is_empty());
}

#[test]
fn a_chain_with_two_layers_lists_and_counts_the_blocks_of_both() {
    let mut chain = project().effects.chain(Chain::Track(BASS)).expect("its chain").clone();
    let mut parallel = chain.lanes[0].clone();
    parallel.name = "Parallel".into();
    parallel.blocks = vec![signal::Block::new("6", signal::BlockKind::Signal("reverb".into()))];
    chain.lanes.push(parallel);
    let replace = effect_chains::EffectsAction {
        owner: Chain::Track(BASS),
        action: signal::ChainAction::ReplaceChain { chain },
    };
    let project = project().apply(&replace.into()).expect("allowed");
    let rows = crate::fx_rows(&project, Chain::Track(BASS));
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["FTS EQ", "Reverb"]);
    let bass = crate::strips(&project, None)
        .into_iter()
        .find(|strip| strip.name == "Bass")
        .expect("its strip");
    assert_eq!(bass.fx_count, 2);
}

#[test]
fn a_strip_is_its_tracks_colour() {
    use mixer::MixerAction;
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackId};
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Kick")], [])
        .apply(&ProjectAction::Mixer(MixerAction::SetColor {
            id: TrackId(1),
            color: Some(0xB91C1C),
        }))
        .unwrap();
    assert_eq!(crate::strips(&song, None)[0].color, Some(0xB91C1C));
}

mod hit {
    use crate::Strip;
    use crate::hit::{Control, Drag, Entry, Menu, Press, press};
    use mixer::{MixerAction, StripId};
    use track::TrackId;

    fn kick() -> Strip {
        Strip::new(TrackId(2), 1, "Kick")
    }

    fn master() -> Strip {
        Strip {
            id: StripId::MASTER,
            ..kick()
        }
    }

    #[test]
    fn every_hit_area_maps_to_a_gesture() {
        let kick = kick();
        let table: &[(Control, Press)] = &[
            (Control::Fader, Press::Hold(Drag::Volume)),
            (Control::Pan, Press::Hold(Drag::Pan)),
            (Control::Width, Press::Hold(Drag::Width)),
            (Control::Trim, Press::Hold(Drag::Trim)),
            (Control::Mute, Press::Edit(MixerAction::SetMute { id: kick.id, muted: true }.into())),
            (
                Control::Solo,
                Press::Edit(
                    MixerAction::SetSolo {
                        id: TrackId(2),
                        soloed: true,
                    }
                    .into(),
                ),
            ),
            (
                Control::SoloSafe,
                Press::Edit(
                    MixerAction::SetSoloSafe {
                        id: TrackId(2),
                        safe: true,
                    }
                    .into(),
                ),
            ),
            (
                Control::Arm,
                Press::Edit(
                    MixerAction::SetRecordArm {
                        id: TrackId(2),
                        armed: true,
                    }
                    .into(),
                ),
            ),
            (
                Control::Monitor,
                Press::Edit(
                    MixerAction::SetMonitoring {
                        id: TrackId(2),
                        monitoring: mixer::Monitoring::On,
                    }
                    .into(),
                ),
            ),
            (
                Control::Phase,
                Press::Edit(
                    MixerAction::SetPolarity {
                        id: kick.id,
                        inverted: true,
                    }
                    .into(),
                ),
            ),
            (Control::Routing, Press::Open(Menu::Routing)),
            (Control::Fx, Press::Open(Menu::Fx)),
            (Control::Sends, Press::Open(Menu::Sends)),
            (Control::SendLevel, Press::Open(Menu::Sends)),
            (Control::Input, Press::Open(Menu::Input)),
            (Control::Output, Press::Open(Menu::Output)),
            (Control::PanMode, Press::Open(Menu::PanMode)),
            (Control::Automation, Press::Open(Menu::Automation)),
            (Control::Group, Press::Open(Menu::Group)),
            (Control::Icon, Press::Open(Menu::Icon)),
            (Control::Name, Press::Type(Entry::Name)),
            (Control::Notes, Press::Type(Entry::Notes)),
            (Control::Readout, Press::Type(Entry::Volume)),
            (Control::Folder, Press::Nothing),
            (Control::Clip, Press::ClearClips),
        ];
        assert_eq!(table.len(), Control::ALL.len(), "the table names every control");
        for (control, expected) in table {
            assert_eq!(press(*control, &kick), *expected, "@{}", control.name());
            assert_eq!(Control::named(control.name()), Some(*control), "{} reads back", control.name());
        }
    }

    #[test]
    fn a_folder_folds_and_a_leaf_doesnt() {
        let folder = Strip { is_folder: true, ..kick() };
        assert_eq!(press(Control::Folder, &folder), Press::Fold);
        assert_eq!(press(Control::Folder, &kick()), Press::Nothing);
    }

    #[test]
    fn the_master_has_no_solo_arm_input_or_name() {
        for control in [
            Control::Solo,
            Control::SoloSafe,
            Control::Arm,
            Control::Monitor,
            Control::Input,
            Control::Name,
            Control::Notes,
            Control::Group,
            Control::Icon,
            Control::Routing,
        ] {
            assert_eq!(press(control, &master()), Press::Nothing, "the master's @{}", control.name());
        }
    }

    #[test]
    fn a_name_no_strip_has_is_none() {
        assert_eq!(Control::named("cowbell"), None);
    }
}

mod strip_gestures {
    use crate::Strip;
    use crate::gesture::{self, Feel};
    use crate::hit::Drag;
    use mixer::{MixerAction, PanMode, StripId};
    use track::TrackId;

    fn kick() -> Strip {
        Strip::new(TrackId(2), 1, "Kick")
    }

    #[test]
    fn set_trim_is_brought_into_range_and_the_master_has_none() {
        assert_eq!(
            gesture::set_trim(&kick(), -40.0),
            Some(
                MixerAction::SetTrim {
                    id: TrackId(2),
                    db: mixer::MIN_TRIM
                }
                .into()
            )
        );
        assert_eq!(
            gesture::set_trim(
                &Strip {
                    id: StripId::MASTER,
                    ..kick()
                },
                3.0
            ),
            None
        );
    }

    #[test]
    fn a_trim_drag_up_raises_it_and_fine_is_ten_times_slower() {
        let feel = Feel::DEFAULT;
        assert_eq!(
            gesture::drag_trim_value(0.0, 100.0, 100.0 - 150.0, false, feel),
            mixer::MAX_TRIM,
            "a whole travel up is the top"
        );
        let fine = gesture::drag_trim_value(0.0, 100.0, 100.0 - 15.0, true, feel);
        assert!((fine - 0.48).abs() < 1e-6, "{fine}");
    }

    #[test]
    fn a_width_drag_and_its_reset() {
        let narrowed = gesture::drag_width_value(1.0, 0.0, 75.0, false, Feel::DEFAULT);
        assert_eq!(narrowed, 0.0, "half a travel down is mono");
        assert_eq!(
            gesture::reset(Drag::Width, &kick()),
            Some(MixerAction::SetWidth { id: kick().id, width: 1.0 }.into())
        );
    }

    #[test]
    fn a_double_click_resets_each_continuous_control() {
        let kick = kick();
        assert_eq!(
            gesture::reset(Drag::Volume, &kick),
            Some(MixerAction::SetVolume { id: kick.id, gain: 1.0 }.into())
        );
        assert_eq!(
            gesture::reset(Drag::Pan, &kick),
            Some(MixerAction::SetPan { id: kick.id, pan: 0.0 }.into())
        );
        assert_eq!(
            gesture::reset(Drag::Trim, &kick),
            Some(MixerAction::SetTrim { id: TrackId(2), db: 0.0 }.into())
        );
    }

    #[test]
    fn dual_pan_places_each_side_in_range() {
        assert_eq!(
            gesture::set_dual_pan(kick().id, -2.0, 0.5),
            MixerAction::SetDualPan {
                id: kick().id,
                left: -1.0,
                right: 0.5
            }
            .into()
        );
    }

    #[test]
    fn the_pan_mode_steps_round_reapers_menu() {
        let mut mode = None;
        let mut seen = Vec::new();
        for _ in 0..5 {
            mode = gesture::next_pan_mode(mode);
            seen.push(mode);
        }
        assert_eq!(
            seen,
            [
                Some(PanMode::Balance),
                Some(PanMode::Classic),
                Some(PanMode::StereoPan),
                Some(PanMode::DualPan),
                None
            ]
        );
    }

    #[test]
    fn colour_and_icon_are_a_tracks() {
        assert_eq!(
            gesture::set_color(&kick(), Some(0xff_12_34_56)),
            Some(
                MixerAction::SetColor {
                    id: TrackId(2),
                    color: Some(0x12_34_56)
                }
                .into()
            )
        );
        assert_eq!(
            gesture::set_icon(&kick(), Some(" ".into())),
            Some(
                MixerAction::SetIcon {
                    id: TrackId(2),
                    icon: None
                }
                .into()
            )
        );
        assert_eq!(
            gesture::set_icon(
                &Strip {
                    id: StripId::MASTER,
                    ..kick()
                },
                Some("k".into())
            ),
            None
        );
    }
}

mod typed_entry {
    use crate::Strip;
    use crate::entry::{self, Typed};
    use crate::hit::Entry;
    use mixer::{MixerAction, StripId};
    use track::{TrackAction, TrackId};

    fn db(gain: f64) -> f64 {
        20.0 * gain.log10()
    }

    #[test]
    fn typed_entry_parses_levels() {
        let unity = 1.0;
        let table: &[(&str, f64)] = &[
            ("-6", -6.0),
            ("-6.5dB", -6.5),
            (" -6.5 db ", -6.5),
            ("0", 0.0),
            ("+3", 3.0),
            ("--3", -3.0),
            ("+0", 0.0),
        ];
        for (text, want) in table {
            let gain = entry::level(text, unity).unwrap_or_else(|why| panic!("{text}: {why}"));
            assert!((db(gain) - want).abs() < 1e-9, "{text}: {}", db(gain));
        }
        assert_eq!(entry::level("-inf", unity), Ok(0.0));
        let from_minus_6 = entry::level("+3", 10f64.powf(-6.0 / 20.0)).expect("a move");
        assert!((db(from_minus_6) + 3.0).abs() < 1e-9, "relative to where it is");
    }

    #[test]
    fn typed_entry_refuses_what_isnt_a_level() {
        assert_eq!(entry::level("", 1.0), Err(Typed::Empty));
        assert_eq!(entry::level("loud", 1.0), Err(Typed::NotANumber));
        assert_eq!(entry::level("+inf", 1.0), Err(Typed::NotANumber));
        assert_eq!(entry::level("+24", 1.0), Err(Typed::OutOfRange), "past +12 dB");
    }

    /// What a field starts with reads back as the value it shows.
    #[test]
    fn typed_entry_starts_with_what_it_reads_back() {
        let mut strip = super::project_strips().remove(0);
        for (volume, pan, trim) in [(1.0, 0.0, 0.0), (0.5, -0.3, -4.5), (2.0, 0.75, 6.0), (0.0, 1.0, -12.0)] {
            (strip.volume, strip.pan, strip.trim) = (volume, pan, trim);
            let level = entry::level(&entry::shown(Entry::Volume, &strip), strip.volume).expect("its own level");
            assert!(
                (level - volume).abs() < 0.01 * volume.max(1e-3) || (volume == 0.0 && level == 0.0),
                "{volume}: {level}"
            );
            assert_eq!(entry::pan(&entry::shown(Entry::Pan, &strip)), Ok(pan), "{pan}");
            assert_eq!(entry::trim(&entry::shown(Entry::Trim, &strip), strip.trim), Ok(trim), "{trim}");
        }
        assert_eq!(
            (entry::shown(Entry::Pan, &strip), entry::shown(Entry::Volume, &strip)),
            ("100R".to_owned(), "-inf".to_owned())
        );
    }

    #[test]
    fn typed_entry_parses_pans() {
        for (text, want) in [
            ("C", 0.0),
            ("c", 0.0),
            ("0", 0.0),
            ("30L", -0.3),
            ("30 R", 0.3),
            ("100r", 1.0),
            ("-50", -0.5),
        ] {
            assert_eq!(entry::pan(text), Ok(want), "{text}");
        }
        assert_eq!(entry::pan("120L"), Err(Typed::OutOfRange));
        assert_eq!(entry::pan("-30L"), Err(Typed::OutOfRange));
        assert_eq!(entry::pan("left"), Err(Typed::NotANumber));
    }

    #[test]
    fn typed_entry_parses_trims() {
        assert_eq!(entry::trim("-6", 3.0), Ok(-6.0));
        assert_eq!(entry::trim("+3", 3.0), Ok(6.0));
        assert_eq!(entry::trim("--3", 3.0), Ok(0.0));
        assert_eq!(entry::trim("30", 0.0), Err(Typed::OutOfRange));
    }

    #[test]
    fn typed_entry_is_the_action_the_control_has() {
        let kick = Strip::new(TrackId(2), 1, "Kick");
        assert_eq!(
            entry::typed(Entry::Trim, &kick, "-4"),
            Ok(MixerAction::SetTrim { id: TrackId(2), db: -4.0 }.into())
        );
        assert_eq!(
            entry::typed(Entry::Pan, &kick, "C"),
            Ok(MixerAction::SetPan { id: kick.id, pan: 0.0 }.into())
        );
        assert_eq!(
            entry::typed(Entry::Name, &kick, " Kick In "),
            Ok(TrackAction::RenameTrack {
                id: TrackId(2),
                name: "Kick In".into()
            }
            .into())
        );
        assert_eq!(
            entry::typed(Entry::Notes, &kick, ""),
            Ok(MixerAction::SetNotes {
                id: TrackId(2),
                notes: None
            }
            .into())
        );
        let master = Strip {
            id: StripId::MASTER,
            ..kick
        };
        assert_eq!(entry::typed(Entry::Trim, &master, "-4"), Err(Typed::NotOnTheMaster));
        assert_eq!(entry::typed(Entry::Name, &master, "x"), Err(Typed::NotOnTheMaster));
    }
}

/// A track's MIDI device goes by its name, and says so when it isn't on
/// this computer: a track with a number alone too.
#[test]
fn a_strip_names_its_midi_device_and_says_when_it_isn_t_there() {
    let port = |name: &str| mixer::MidiPort::new(format!("in:{name}"), name);
    let set = |device, port| {
        MixerAction::SetInput {
            id: BASS,
            input: Some(Input::Midi {
                device: Some(device),
                channel: Some(10),
            }),
            port,
        }
        .into()
    };
    let shown = |actions: &[project::ProjectAction], listed: Option<&mixer::ListedPorts>| {
        let mut strips = crate::strips(&project().apply_all(actions).unwrap(), None);
        input::mark_missing(&mut strips, listed);
        input::input_text(strips.iter().find(|strip| strip.name == "Bass").unwrap())
    };
    let both = mixer::ListedPorts {
        inputs: vec![port("Launchpad"), port("Keystation 61")],
        outputs: vec![port("Synth")],
    };
    let alone = mixer::ListedPorts {
        inputs: vec![port("Launchpad")],
        outputs: Vec::new(),
    };
    let keys = [set(0, Some(port("Keystation 61")))];
    assert_eq!(
        shown(&keys, Some(&both)),
        "Keystation 61 ch 10",
        "listed second, picked when it was first"
    );
    assert_eq!(shown(&keys, Some(&alone)), "Missing: Keystation 61 ch 10");
    assert_eq!(shown(&keys, None), "Keystation 61 ch 10", "nobody knows the ports: nothing said");
    assert_eq!(shown(&[set(1, None)], Some(&both)), "MIDI 1 ch 10");
    assert_eq!(shown(&[set(1, None)], Some(&alone)), "Missing: MIDI 1 ch 10");
    let out = |port| {
        MixerAction::SetMidiOutput {
            id: BASS,
            output: Some(mixer::MidiOutput { device: 0, channel: None }),
            port,
        }
        .into()
    };
    assert_eq!(shown(&[out(Some(port("Synth")))], Some(&both)), "Input 3", "there: no word");
    assert_eq!(shown(&[out(Some(port("Synth")))], Some(&alone)), "Missing out: Synth · Input 3");
    assert_eq!(shown(&[out(None)], Some(&alone)), "Missing out: MIDI 0 · Input 3");
}
