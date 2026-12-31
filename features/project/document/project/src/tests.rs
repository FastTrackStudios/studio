extern crate std;
use std::string::ToString;

use std::{collections::BTreeSet, vec, vec::Vec};

use automation::{EnvelopeId, Target};
use curve::Point;
use effect_chains::old::{EffectId, Slot};
use effect_chains::{BlockId, Owner as Chain};
use item::{Fade, ItemId};
use marker::{MarkId, Marker, Region};
use mixer::Monitoring;
use routing::SendId;
use tempo_map::{TempoPoint, TimeSignature};
use track::TrackAction;

use super::*;

mod macros;

fn track(id: u64) -> Track {
    Track::new(TrackId(id), "t")
}

fn item(id: u64, on: u64) -> Item {
    Item::new(ItemId(id), TrackId(on), "audio", 1.0, 2.0)
}

fn song() -> ProjectState {
    ProjectState::from_parts([track(1), track(2)], [item(10, 1), item(11, 2)])
}

#[test]
fn a_track_action_changes_the_tracks_by_their_rule() {
    let before = song();
    let renamed = before
        .apply(
            &TrackAction::RenameTrack {
                id: TrackId(2),
                name: "Bass".to_string(),
            }
            .into(),
        )
        .unwrap();
    assert_eq!(renamed.tracks.get(TrackId(2)).unwrap().name, "Bass");
    assert!(renamed.items.shares(&before.items));
    assert_eq!(
        song().apply(&TrackAction::RemoveTrack { id: TrackId(9) }.into()),
        Err(ProjectError::Track(TrackError::NoSuchTrack { id: TrackId(9) }))
    );
}

#[test]
fn removing_a_track_removes_its_items() {
    let removed = song().apply(&TrackAction::RemoveTrack { id: TrackId(1) }.into()).unwrap();
    assert_eq!(removed.items.all(), [item(11, 2)]);
}

/// One person took a track out while another cut an item on it anew, both
/// kept: the copy a render or a sync builds is the song without it.
#[test]
fn an_item_whose_track_is_gone_is_left_out_of_what_is_built() {
    let song = song();
    let mut parts = Parts::from(song.clone());
    parts.items.push(item(77, 99));
    parts.compings.push(crate::lanes::OwnedComping {
        owner: crate::lanes::Owner::Item(ItemId(77)),
        comping: comping::Comping::default(),
    });
    let merged = ProjectState::from(parts);
    assert!(merged.items.get(ItemId(77)).is_some(), "it is kept");
    let built = ProjectState::default().apply_all(&merged.building_actions());
    assert_eq!(built.expect("the rest builds").items, song.items);
    assert!(matches!(song.in_place(), Cow::Borrowed(_)));
}

#[test]
fn an_item_action_changes_the_items_by_their_rule() {
    let moved = song()
        .apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(2),
                position: 5.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(moved.items.on(TrackId(2)).count(), 2);
    assert_eq!(
        song().apply(&ItemAction::RemoveItem { id: ItemId(99) }.into()),
        Err(ProjectError::Item(ItemError::NoSuchItem { id: ItemId(99) }))
    );
}

#[test]
fn an_item_is_refused_onto_a_track_that_isnt_there() {
    let refused = Err(ProjectError::Project(ProjectRefusal::NoTrackForItem { track: TrackId(9) }));
    assert_eq!(song().apply(&ItemAction::AddItem { item: item(12, 9) }.into()), refused);
    assert_eq!(
        song().apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(9),
                position: 0.0
            }
            .into()
        ),
        refused
    );
}

#[test]
fn undo_and_redo_change_nothing_by_the_rule() {
    assert_eq!(song().apply(&ProjectAction::History(HistoryAction::Undo)), Ok(song()));
    assert_eq!(ProjectAction::History(HistoryAction::Redo).undo(), Undo::History);
    assert_eq!(
        ProjectAction::from(MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true
        })
        .undo(),
        Undo::Step("Mute track")
    );
}

#[test]
fn a_batch_is_all_or_the_first_refusal() {
    let batch = [
        ProjectAction::from(MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }),
        ItemAction::RemoveItem { id: ItemId(99) }.into(),
        ItemAction::RemoveItem { id: ItemId(98) }.into(),
    ];
    assert_eq!(
        song().apply_all(&batch),
        Err(ProjectError::Item(ItemError::NoSuchItem { id: ItemId(99) }))
    );
    assert!(song().apply_all(&batch[..1]).unwrap().mixer.strip(TrackId(1)).muted);
}

#[test]
fn the_building_actions_build_the_project_again() {
    let mut folder = track(3);
    folder.parent = Some(TrackId(1));
    let mut faded = item(12, 3);
    faded.fade_in = Fade::linear(0.5);
    let project = ProjectState::from_parts([track(1), folder, track(2)], [item(10, 1), item(11, 2), faded]);
    let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
    assert_eq!(built, project);
    assert_eq!(
        project.apply_all(&project.clearing_actions()),
        Ok(ProjectState::default()),
        "and clear it"
    );
}

#[test]
fn the_description_reads_as_json_and_back() {
    let json = r#"{"tracks": [{"id": 1, "name": "Drums"}, {"id": 2, "name": "Kick", "parent": 1, "gain": 0.5}],
                   "items": [{"id": 7, "track": 2, "kind": "audio", "position": 0, "length": 1, "data": {"source": "kick.wav"}}]}"#;
    let project: ProjectState = serde_json::from_str(json).unwrap();
    assert_eq!(project.tracks.len(), 2);
    assert_eq!(project.tracks.get(TrackId(2)).unwrap().parent, Some(TrackId(1)));
    assert_eq!(project.items.all().len(), 1);
    assert_eq!(
        project.mixer.strip(TrackId(2)).gain,
        0.5,
        "a track's strip is read from it, as step 2 wrote it"
    );
    let again: ProjectState = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
    assert_eq!(again, project);
}

#[test]
fn every_action_reads_as_json_and_the_schema_lists_them_all() {
    let parse = |json: &str| serde_json::from_str::<ProjectAction>(json).unwrap();
    assert_eq!(parse(r#"{"action": "undo"}"#), ProjectAction::History(HistoryAction::Undo));
    assert!(matches!(
        parse(r#"{"action": "set_solo", "id": 1, "soloed": true}"#),
        ProjectAction::Mixer(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "rename_track", "id": 1, "name": "x"}"#),
        ProjectAction::Track(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "set_tempo_at", "at": 1, "bpm": 90}"#),
        ProjectAction::Tempo(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "move_marker", "id": 1, "at": 2}"#),
        ProjectAction::Marker(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "set_send_level", "id": 1, "gain": 0.5}"#),
        ProjectAction::Routing(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "set_effect_wet", "id": 1, "wet": 0.5}"#),
        ProjectAction::Fx(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "clear_points", "id": 1}"#),
        ProjectAction::Automation(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "set_fades", "id": 1, "fade_in": 0, "fade_out": 1}"#),
        ProjectAction::Item(_)
    ));
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["add_track", "set_solo", "split_item", "set_item_data", "undo", "redo"] {
        assert!(schema.contains(&std::format!("\"{name}\"")), "{name} is listed");
    }
    let refusal = serde_json::to_value(ProjectError::Project(ProjectRefusal::NothingToUndo)).unwrap();
    assert_eq!(refusal["error"], "nothing_to_undo");
}

/// The old engine's whole-song render ran from 0 to where the last item
/// ends, muted ones included, rounded to the nearest frame
/// (`engine-listen/src/mix_measure.rs:954` and `:326` at `6985ad98f`).
#[test]
fn the_song_ends_where_its_last_item_does_muted_or_not() {
    assert_eq!(
        (ProjectState::default().end(), ProjectState::default().song_frames(48_000)),
        (0.0, 0)
    );
    let mut late = Item::new(ItemId(12), TrackId(1), "audio", 15.0, 1.0);
    late.muted = true;
    let project = ProjectState::from_parts([track(1)], [item(10, 1), late]);
    assert_eq!(project.end(), 16.0);
    assert_eq!(project.song_frames(48_000), 768_000);
    let odd = ProjectState::from_parts([track(1)], [Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.000_01)]);
    assert_eq!(odd.song_frames(48_000), 48_000, "0.48 of a frame rounds down");
    let odd = ProjectState::from_parts([track(1)], [Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.000_011)]);
    assert_eq!(odd.song_frames(48_000), 48_001, "0.528 of a frame rounds up");
}

/// Takes left on lanes that don't play lay minutes after a song of 2:29, and
/// it was exported 7:09 long: nearly five minutes of silence at its end.
#[test]
fn a_take_nothing_plays_does_not_make_the_song_longer() {
    use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
    // On lane 1 a part to 10 s; on lane 2 a take of it to 12 s, and one left
    // at 400 s.
    let on = |id, lane, at, length| Item {
        lane: Some(LaneId(lane)),
        ..Item::new(ItemId(id), TrackId(1), "audio", at, length)
    };
    let end = |areas: &[Area], choice| {
        let comp = Comp {
            id: CompId(1),
            name: "Comp".into(),
            areas: areas.to_vec(),
        };
        let lanes = [Lane::new(LaneId(1), "1"), Lane::new(LaneId(2), "2")];
        let mut parts = Parts::from(ProjectState::from_parts([track(1)], []));
        parts.items = vec![on(1, 1, 0.0, 10.0), on(2, 2, 4.0, 8.0), on(3, 2, 400.0, 29.0)];
        parts.compings.push(crate::lanes::OwnedComping {
            owner: crate::lanes::Owner::Track(TrackId(1)),
            comping: Comping::from_parts(lanes, None, [comp], choice),
        });
        let song = ProjectState::from(parts);
        song.end()
    };
    let area = |start, end, lane| Area::new(start, end, LaneId(lane));
    let comp = Some(Choice::Comp(CompId(1)));

    assert_eq!(end(&[], Some(Choice::Lane(LaneId(1)))), 10.0, "the lane that plays");
    assert_eq!(end(&[], Some(Choice::Lane(LaneId(2)))), 429.0, "and the other, chosen");
    assert_eq!(end(&[], None), 0.0, "nothing is heard");
    assert_eq!(end(&[area(0.0, 6.0, 1), area(6.0, 20.0, 2)], comp), 12.0, "a comp's last take");
    assert_eq!(
        end(&[area(0.0, 6.0, 2), area(6.0, 20.0, 1)], comp),
        10.0,
        "not the longer one under it"
    );
    assert_eq!(
        end(&[area(0.0, 5.0, 2), area(5.0, 7.0, 1)], comp),
        7.0,
        "no further than the comp takes"
    );
    let faded = Area {
        fade_out: 1.0,
        ..area(5.0, 7.0, 1)
    };
    assert_eq!(end(&[faded], comp), 7.5, "half its fade is heard after it");
    assert_eq!(
        end(&[area(0.0, 6.0, 1), area(405.0, 410.0, 2)], comp),
        410.0,
        "what a comp takes there counts"
    );
}

/// Untagged, a project action reads as the first part whose action has its
/// name: two parts with one name would make one of them unreachable.
#[test]
fn every_action_name_is_used_once() {
    let schema = serde_json::to_value(action_schema()).unwrap();
    let mut names = Vec::new();
    collect_names(&schema, &mut names);
    let unique: BTreeSet<&String> = names.iter().collect();
    assert!(names.len() > 70, "every part's actions are listed: {}", names.len());
    assert_eq!(unique.len(), names.len(), "{names:?}");
}

fn collect_names(value: &serde_json::Value, names: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(name) = map.get("properties").and_then(|properties| properties["action"]["const"].as_str()) {
                names.push(name.to_string());
            }
            for (key, inner) in map {
                if key != "properties" {
                    collect_names(inner, names);
                }
            }
        }
        serde_json::Value::Array(values) => values.iter().for_each(|inner| collect_names(inner, names)),
        _ => {}
    }
}

/// Drums (1) holding a kick (3); bass (2). Every part has something in it:
/// a tempo change, a marker and a region, a send from the kick to the bass
/// with the bass's parent send off, strips, an effect on the kick and one
/// on an item, and envelopes on the kick's volume, the send and the effect.
fn full() -> ProjectState {
    let mut kick = track(3);
    kick.parent = Some(TrackId(1));
    let mut parts: Parts = ProjectState::from_parts([track(1), kick, track(2)], [item(10, 1), item(11, 3)]).into();
    parts.tempo = TempoMap::from_points(
        100.0,
        TimeSignature::new(3, 4),
        [TempoPoint {
            signature: Some(TimeSignature::COMMON),
            ..TempoPoint::new(4.0, 120.0)
        }],
    );
    parts.marks = Marks::from_parts(
        [Marker::new(MarkId(1), 0.0, "=START")],
        [Region::new(MarkId(2), 2.0, 6.0, "Verse")],
        ["Sections".into()],
    );
    parts.sends = vec![Send::to_track(SendId(1), TrackId(3), TrackId(2))];
    parts.parent_send_off = vec![TrackId(2)];
    parts.master.gain = 0.8;
    parts.timebase = Timebase::Beats;
    parts.tracks[2].timebase = Some(Timebase::Time);
    parts.tracks[1].strip = Strip {
        gain: 0.5,
        pan: -0.25,
        soloed: true,
        armed: true,
        monitoring: Monitoring::Auto,
        width: 0.5,
        pan_mode: Some(mixer::PanMode::StereoPan),
        pan_law: Some(0.5),
        solo_safe: true,
        parent_offset: 2,
        trim: -6.5,
        ..Strip::default()
    };
    parts.tracks[1].look = Look {
        color: Some(0xFF_00_00),
        icon: Some("kick.png".into()),
        notes: Some("the 47, a foot off the hole".into()),
        hidden_in_arrangement: false,
        hidden_in_mixer: true,
    };
    let kept = |track| script_state::Entry {
        track,
        section: "tuner".into(),
        key: "last".into(),
        value: "440".into(),
    };
    parts.script_state = vec![kept(None), kept(Some(TrackId(3)))].into();
    let scene = clip_grid::Scene {
        id: clip_grid::SceneId(1),
        name: "Verse".into(),
    };
    let on = parts.items[0].track;
    let clip = clip_grid::Clip::new(on, scene.id, ItemId(10));
    parts.clip_grid = vec![clip_grid::Entry::Scene { row: 0, scene }, clip_grid::Entry::Clip(clip)].into();
    parts.mixing = mixer::Settings {
        pan_mode: mixer::PanMode::Classic,
        exclusive_solo: true,
        reference: Some(TrackId(3)),
        ..mixer::Settings::default()
    };
    parts.groups = Groups::default()
        .apply(
            &Tracks::from_tracks([track(1), track(2), track(3)]),
            &GroupAction::CreateGroup {
                id: group::GroupId(1),
                name: "Rhythm".into(),
                linked: None,
            },
        )
        .and_then(|groups| {
            groups.apply(
                &Tracks::from_tracks([track(1), track(2), track(3)]),
                &GroupAction::AddMember {
                    id: group::GroupId(1),
                    track: TrackId(3),
                    role: group::Role::Lead,
                },
            )
        })
        .and_then(|groups| {
            groups.apply(
                &Tracks::from_tracks([track(1), track(2), track(3)]),
                &GroupAction::AssignVca {
                    id: group::GroupId(1),
                    track: TrackId(2),
                    lead: false,
                },
            )
        })
        .unwrap();
    parts.fx = vec![
        ChainSlots {
            chain: Chain::Track(TrackId(3)),
            slots: vec![Slot::new(BlockId(1), EffectId::new("clap:fts.eq"), "EQ")],
        },
        ChainSlots {
            chain: Chain::Item(ItemId(10)),
            slots: vec![Slot::new(BlockId(2), EffectId::new("clap:fts.pitch"), "Pitch")],
        },
    ];
    parts.envelopes = vec![
        Envelope {
            points: vec![Point::new(0.0, 1.0), Point::new(2.0, 0.5)],
            ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(3)))
        },
        Envelope::new(EnvelopeId(2), Target::SendVolume(SendId(1))),
        Envelope::new(
            EnvelopeId(3),
            Target::Parameter {
                slot: BlockId(1),
                index: 0,
            },
        ),
        Envelope::new(EnvelopeId(4), Target::ItemVolume(ItemId(10))),
    ];
    let project: ProjectState = parts.into();
    assert_eq!(project.automation.envelopes().len(), 4);
    let project = project
        .apply(
            &SnapshotAction::TakeSnapshot {
                id: mix_snapshot::SnapshotId(1),
                name: "Rough".into(),
                scope: None,
                only: None,
                parent: None,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(project.snapshots.all().count(), 1);
    project
}

#[test]
fn every_part_builds_again_and_clears() {
    let project = full();
    let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
    assert_eq!(built, project);
    assert_eq!(project.apply_all(&project.clearing_actions()), Ok(ProjectState::default()));
    let json = serde_json::to_string(&project).unwrap();
    assert_eq!(serde_json::from_str::<ProjectState>(&json).unwrap(), project);
}

#[test]
fn removing_a_track_takes_what_hangs_on_it() {
    let without_kick = full().apply(&TrackAction::RemoveTrack { id: TrackId(3) }.into()).unwrap();
    assert!(without_kick.routing.sends().is_empty(), "its send");
    assert_eq!(without_kick.mixer.strips().count(), 0, "its strip");
    assert!(without_kick.effects.chain(Chain::Track(TrackId(3))).is_none(), "its effects");
    let left: Vec<u64> = without_kick.automation.envelopes().iter().map(|envelope| envelope.id.0).collect();
    let about: Vec<_> = without_kick.script_state.all().map(|entry| entry.track).collect();
    assert_eq!(about, [None], "what scripts kept with it");
    assert_eq!(left, [4], "envelopes on it, its send and its effect go; the item's stays");
    let without_item = full().apply(&ItemAction::RemoveItem { id: ItemId(10) }.into()).unwrap();
    assert!(without_item.effects.chain(Chain::Item(ItemId(10))).is_none());
    assert!(without_item.automation.get(EnvelopeId(4)).is_none());
    assert_eq!(
        (full().clip_grid.clips().count(), without_item.clip_grid.clips().count()),
        (1, 0),
        "its clip"
    );
}

#[test]
fn a_copy_is_played_as_the_item_it_is_of() {
    let mut project = full();
    let ride = project.automation.get(EnvelopeId(4)).expect("on the item").clone();
    let points = vec![Point::new(1.0, 0.5)];
    project.automation.put(automation::Envelope { points, ..ride });
    let was = project.items.get(ItemId(10)).expect("in it").clone();
    let copy = Item {
        id: ItemId(77),
        position: was.position + 100.0,
        ..was
    };
    let envelopes = project.automation.envelopes().len();
    project.add_copies([(ItemId(10), copy.clone()), (ItemId(404), copy.clone()), (ItemId(10), copy)]);
    assert!(project.items.get(ItemId(77)).is_some());
    let theirs = |id: u64| {
        let on = |envelope: &&automation::Envelope| envelope.target.holder == parameters::Holder::Item(id);
        project
            .automation
            .envelopes()
            .iter()
            .filter(on)
            .map(|envelope| envelope.points.clone())
            .collect::<Vec<_>>()
    };
    assert!(!theirs(10).is_empty());
    assert_eq!(theirs(77), theirs(10));
    assert_eq!(
        project.automation.envelopes().len(),
        envelopes + theirs(10).len(),
        "one copy: the others weren't of anything, or there"
    );
}

#[test]
fn a_script_keeps_nothing_with_a_track_that_isnt_there() {
    let keep = script_state::ScriptStateAction::SetScriptState {
        track: Some(TrackId(9)),
        section: "tuner".into(),
        key: "last".into(),
        value: "440".into(),
    };
    assert!(full().apply(&keep.into()).is_err());
}

#[test]
fn removing_a_send_or_an_effect_takes_its_envelopes() {
    let no_send = full().apply(&RoutingAction::RemoveSend { id: SendId(1) }.into()).unwrap();
    assert!(no_send.automation.get(EnvelopeId(2)).is_none());
    let no_eq = full().apply(&FxAction::RemoveEffect { id: BlockId(1) }.into()).unwrap();
    assert!(no_eq.automation.get(EnvelopeId(3)).is_none());
}

#[test]
fn an_effect_replaced_by_another_leaves_its_envelopes_and_keeps_the_slots_bypass() {
    let owner = Chain::Track(TrackId(3));
    let bypass = Target::Parameter {
        slot: BlockId(1),
        index: automation::SLOT_BYPASS,
    };
    let pool = automation::Pool {
        id: automation::PoolId(1),
        length: 1.0,
        points: vec![Point::new(0.0, 0.5)],
    };
    let item = automation::AutomationItem::new(automation::AutomationItemId(1), EnvelopeId(3), pool.id, 0.0, 1.0);
    let before = full()
        .apply_all(&[
            AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(5), bypass),
            }
            .into(),
            AutomationItemAction::AddPool { pool }.into(),
            AutomationItemAction::AddAutomationItem { item }.into(),
        ])
        .unwrap();
    let there = |after: &ProjectState| {
        let envelopes: Vec<u64> = after.automation.envelopes().iter().map(|envelope| envelope.id.0).collect();
        (envelopes, after.automation_items.items().len())
    };
    let was = before.effects.chain(owner).unwrap().clone();
    let eq = was.lanes[0].blocks[0].kind.clone();
    let compressor = signal::BlockKind::Signal("comp".into());
    let edit = |action| before.apply(&EffectsAction { owner, action }.into()).unwrap();
    let replaced = |kind: &signal::BlockKind| {
        edit(signal::ChainAction::ReplaceBlock {
            layer: was.lanes[0].name.clone(),
            block: "1".into(),
            kind: kind.clone(),
            name: String::new(),
            state: None,
        })
    };
    assert_eq!(there(&replaced(&eq)), (vec![1, 2, 3, 4, 5], 1), "the same effect again: all of it");
    assert_eq!(there(&replaced(&compressor)), (vec![1, 2, 4, 5], 0));
    // A chain put in whole, as a preset is, with another effect under the number.
    let mut chain = was.clone();
    chain.lanes[0].blocks[0].kind = compressor;
    assert_eq!(there(&edit(signal::ChainAction::ReplaceChain { chain })), (vec![1, 2, 4, 5], 0));
    // And an old slot's edit.
    let old = FxAction::ReplaceEffect {
        id: BlockId(1),
        effect: EffectId::new("fts:comp"),
        name: String::new(),
        state: None,
    };
    assert_eq!(there(&before.apply(&old.into()).unwrap()), (vec![1, 2, 4, 5], 0));
}

#[test]
fn a_folder_move_that_closes_a_loop_through_a_send_is_refused() {
    // The kick sends to the bass; with its parent send on, the bass inside
    // the kick would feed itself. (Off, it doesn't feed the kick: allowed.)
    let off = full().apply(
        &TrackAction::MoveTrack {
            id: TrackId(2),
            to: 2,
            parent: Some(TrackId(3)),
        }
        .into(),
    );
    assert!(off.is_ok());
    let on = full()
        .apply(
            &RoutingAction::SetParentSend {
                track: TrackId(2),
                on: true,
            }
            .into(),
        )
        .unwrap();
    let refused = on.apply(
        &TrackAction::MoveTrack {
            id: TrackId(2),
            to: 2,
            parent: Some(TrackId(3)),
        }
        .into(),
    );
    assert_eq!(
        refused,
        Err(ProjectError::Routing(RoutingError::Feedback {
            from: TrackId(3),
            to: TrackId(2)
        }))
    );
}

#[test]
fn each_part_is_changed_by_its_own_rule() {
    let project = full();
    let faster = project.apply(&TempoAction::SetSongTempo { bpm: 90.0 }.into()).unwrap();
    assert_eq!(faster.tempo.bpm, 90.0);
    let moved = project.apply(&MarkerAction::MoveMarker { id: MarkId(1), at: 1.0 }.into()).unwrap();
    assert_eq!(moved.marks.marker(MarkId(1)).unwrap().at, 1.0);
    let louder = project
        .apply(
            &MixerAction::SetVolume {
                id: StripId::MASTER,
                gain: 1.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(louder.mixer.master.gain, 1.0);
    assert_eq!(
        project.apply(
            &MixerAction::SetVolume {
                id: TrackId(9).into(),
                gain: 1.0
            }
            .into()
        ),
        Err(ProjectError::Mixer(MixerError::NoSuchTrack { id: TrackId(9) }))
    );
    assert_eq!(
        project.apply(&TempoAction::SetSongTempo { bpm: 0.0 }.into()),
        Err(ProjectError::Tempo(TempoError::TempoOutOfRange { bpm: 0.0 }))
    );
}

#[test]
fn an_envelope_is_refused_on_a_parameter_that_isnt_there() {
    let target = Target::Parameter {
        slot: BlockId(9),
        index: 0,
    };
    assert_eq!(
        full().apply(
            &AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(9), target.clone())
            }
            .into()
        ),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: target.into() }))
    );
    let pan = Envelope::new(EnvelopeId(9), Target::Pan(TrackId(2)));
    assert!(full().apply(&AutomationAction::AddEnvelope { envelope: pan }.into()).is_ok());
}

// ── lanes, comps and takes ──────────────────────────────────────────────

mod lane_rules {
    extern crate std;
    use std::{string::ToString, vec, vec::Vec};

    use comping::{Area, Choice, CompId, CompingAction as C, Lane, LaneId};
    use item::{Item, ItemAction, ItemId, KindData, KindValue, Take};
    use track::{Track, TrackId};

    use crate::{
        ProjectAction, ProjectError, ProjectRefusal, ProjectState,
        lanes::{LaneAction, Owner, TakesAction},
    };

    fn l(n: u64) -> LaneId {
        LaneId(n)
    }

    fn on(owner: Owner, action: C) -> ProjectAction {
        ProjectAction::Lanes(LaneAction { owner, action })
    }

    const TRACK: Owner = Owner::Track(TrackId(1));

    fn source(name: &str) -> KindData {
        [("source".to_string(), KindValue::Text(name.to_string()))].into_iter().collect()
    }

    /// Track 1 with lanes 1 and 2, an item on each over 0..10 s.
    fn laned() -> ProjectState {
        let mut state = ProjectState::from_parts([Track::new(TrackId(1), "Vox")], []);
        for action in [
            on(
                TRACK,
                C::AddLane {
                    lane: Lane::new(l(1), "1"),
                    at: None,
                },
            ),
            on(
                TRACK,
                C::AddLane {
                    lane: Lane::new(l(2), "2"),
                    at: None,
                },
            ),
        ] {
            state = state.apply(&action).unwrap();
        }
        for (id, lane, name) in [(10, 1, "a.wav"), (11, 2, "b.wav")] {
            let item = Item {
                lane: Some(l(lane)),
                data: source(name),
                ..Item::new(ItemId(id), TrackId(1), "audio", 0.0, 10.0)
            };
            state = state.apply(&ItemAction::AddItem { item }.into()).unwrap();
        }
        state
    }

    #[test]
    fn an_item_placed_on_a_track_without_its_lane_lands_on_no_lane() {
        // Track 2 has no lanes: item 10 (lane 1 of track 1) dragged there plays on it.
        let two = laned()
            .apply(
                &track::TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Gtr"),
                }
                .into(),
            )
            .unwrap();
        let moved = two
            .apply(
                &ItemAction::PlaceItem {
                    id: ItemId(10),
                    track: TrackId(2),
                    position: 4.0,
                    copy: None,
                }
                .into(),
            )
            .expect("placed");
        let item = moved.items.get(ItemId(10)).unwrap();
        assert_eq!((item.track, item.position, item.lane), (TrackId(2), 4.0, None));
        // A copy too, the original left on its lane.
        let copied = two
            .apply(
                &ItemAction::PlaceItem {
                    id: ItemId(10),
                    track: TrackId(2),
                    position: 4.0,
                    copy: Some(ItemId(20)),
                }
                .into(),
            )
            .expect("copied");
        assert_eq!(
            copied.items.get(ItemId(20)).map(|item| (item.track, item.lane)),
            Some((TrackId(2), None))
        );
        assert_eq!(copied.items.get(ItemId(10)).map(|item| item.lane), Some(Some(l(1))));
        // On its own track it keeps its lane.
        let along = laned()
            .apply(
                &ItemAction::PlaceItem {
                    id: ItemId(10),
                    track: TrackId(1),
                    position: 12.0,
                    copy: None,
                }
                .into(),
            )
            .expect("placed");
        assert_eq!(along.items.get(ItemId(10)).map(|item| item.lane), Some(Some(l(1))));
    }

    /// One item (10) at 2 s with three takes, lanes 5, 6, 7; take 6 chosen.
    fn with_takes() -> ProjectState {
        let mut state = ProjectState::from_parts(
            [Track::new(TrackId(1), "Gtr")],
            [Item {
                data: source("own.wav"),
                ..Item::new(ItemId(10), TrackId(1), "audio", 2.0, 8.0)
            }],
        );
        let owner = Owner::Item(ItemId(10));
        for lane in [5, 6, 7] {
            state = state
                .apply(&on(
                    owner,
                    C::AddLane {
                        lane: Lane::new(l(lane), std::format!("Take {}", lane - 4)),
                        at: None,
                    },
                ))
                .unwrap();
        }
        for (lane, name) in [(5, "own.wav"), (6, "t2.wav"), (7, "t3.wav")] {
            state = state
                .apply(
                    &ItemAction::SetTake {
                        id: ItemId(10),
                        take: Take::new(l(lane), 0.0, source(name)),
                    }
                    .into(),
                )
                .unwrap();
        }
        state.apply(&on(owner, C::PlayLane { lane: l(6) })).unwrap()
    }

    #[test]
    fn a_lane_action_needs_its_owner() {
        let missing = Owner::Track(TrackId(9));
        assert_eq!(
            laned().apply(&on(
                missing,
                C::AddLane {
                    lane: Lane::new(l(3), "3"),
                    at: None
                }
            )),
            Err(ProjectError::Project(ProjectRefusal::NoSuchOwner { owner: missing }))
        );
        assert_eq!(
            laned().apply(&on(TRACK, C::RemoveLane { id: l(9) })),
            Err(ProjectError::Comping(comping::CompingError::NoSuchLane { id: l(9) }))
        );
    }

    #[test]
    fn an_item_s_lane_must_be_its_track_s() {
        assert_eq!(
            laned().apply(
                &ItemAction::SetItemLane {
                    id: ItemId(10),
                    lane: Some(l(9))
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoSuchLane { owner: TRACK, lane: l(9) }))
        );
        let two = laned()
            .apply(
                &ItemAction::SetItemLane {
                    id: ItemId(10),
                    lane: Some(l(2)),
                }
                .into(),
            )
            .unwrap();
        assert_eq!(two.items.get(ItemId(10)).unwrap().lane, Some(l(2)));
        let other = laned()
            .apply(
                &crate::TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "B"),
                }
                .into(),
            )
            .unwrap();
        assert_eq!(
            other.apply(
                &ItemAction::MoveItem {
                    id: ItemId(10),
                    track: TrackId(2),
                    position: 0.0
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoSuchLane {
                owner: Owner::Track(TrackId(2)),
                lane: l(1)
            })),
            "a lane is its track's"
        );
    }

    #[test]
    fn a_lane_with_items_on_it_is_not_removed() {
        assert_eq!(
            laned().apply(&on(TRACK, C::RemoveLane { id: l(1) })),
            Err(ProjectError::Project(ProjectRefusal::LaneInUse { lane: l(1) }))
        );
        let emptied = laned().apply(&ItemAction::RemoveItem { id: ItemId(10) }.into()).unwrap();
        let removed = emptied.apply(&on(TRACK, C::RemoveLane { id: l(1) })).unwrap();
        assert_eq!(removed.comping(TRACK).lanes().len(), 1);
    }

    #[test]
    fn removing_a_take_lane_takes_its_content() {
        let state = with_takes()
            .apply(&on(Owner::Item(ItemId(10)), C::RemoveLane { id: l(7) }))
            .unwrap();
        let item = state.items.get(ItemId(10)).unwrap();
        assert_eq!(item.takes.iter().map(|take| take.lane).collect::<Vec<_>>(), [l(5), l(6)]);
    }

    #[test]
    fn a_take_kept_without_its_lane_can_still_be_relinked() {
        let id = ItemId(10);
        let mut item = Item::new(id, TrackId(1), "audio", 2.0, 8.0);
        item.takes.push(Take::new(l(5), 1.0, source("take.wav")));
        let state = ProjectState::from_parts([Track::new(TrackId(1), "Gtr")], [item]);
        let take = Take::new(l(5), 1.0, source("/song/take.wav"));
        let saved = state.apply(&ItemAction::SetTake { id, take: take.clone() }.into()).unwrap();
        assert_eq!(saved.items.get(id).unwrap().take(l(5)), Some(&take));
    }

    #[test]
    fn a_take_s_lane_must_be_its_item_s() {
        assert_eq!(
            with_takes().apply(
                &ItemAction::SetTake {
                    id: ItemId(10),
                    take: Take::new(l(1), 0.0, KindData::new())
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoSuchLane {
                owner: Owner::Item(ItemId(10)),
                lane: l(1)
            }))
        );
    }

    #[test]
    fn a_split_item_keeps_its_takes_and_a_removed_one_takes_them() {
        let split = with_takes()
            .apply(
                &ItemAction::SplitItem {
                    id: ItemId(10),
                    at: 5.0,
                    new_id: ItemId(11),
                }
                .into(),
            )
            .unwrap();
        assert_eq!(split.comping(Owner::Item(ItemId(11))), split.comping(Owner::Item(ItemId(10))));
        let removed = with_takes().apply(&ItemAction::RemoveItem { id: ItemId(10) }.into()).unwrap();
        assert!(removed.compings.all().is_empty());
    }

    #[test]
    fn comping_across_a_track_s_lanes_is_stored_and_undoable_like_any_action() {
        let comped = laned()
            .apply_all(&[
                on(
                    TRACK,
                    C::CreateComp {
                        id: CompId(1),
                        name: "C1".to_string(),
                    },
                ),
                on(
                    TRACK,
                    C::AddCompArea {
                        comp: CompId(1),
                        area: Area::new(0.0, 4.0, l(1)),
                    },
                ),
                on(
                    TRACK,
                    C::AddCompArea {
                        comp: CompId(1),
                        area: Area::new(4.0, 10.0, l(2)),
                    },
                ),
            ])
            .unwrap();
        assert_eq!(comped.comping(TRACK).segments().len(), 2);
        assert_eq!(
            ProjectAction::from(LaneAction {
                owner: TRACK,
                action: C::ClearComp { id: CompId(1) }
            })
            .undo(),
            crate::Undo::Step("Remove comp area")
        );
    }

    /// Hearing a lane to compare is no undo step, and a copy of the project
    /// built from its actions hears it too.
    #[test]
    fn a_lane_auditioned_is_no_step_and_is_built_again() {
        let on = |action| ProjectAction::from(LaneAction { owner: TRACK, action });
        let add = |id: u64| {
            on(C::AddLane {
                lane: Lane::new(LaneId(id), ""),
                at: None,
            })
        };
        let hear = on(C::AuditionLane { lane: Some(LaneId(31)) });
        assert_eq!(hear.undo(), crate::Undo::Unstepped);
        let project = ProjectState::from_parts([Track::new(TrackId(1), "Vox")], [])
            .apply_all(&[add(31), add(32), on(C::PlayLane { lane: LaneId(32) }), hear])
            .unwrap();
        assert_eq!(project.comping(TRACK).active(), Some(Choice::Lane(LaneId(31))));
        assert_eq!(ProjectState::default().apply_all(&project.building_actions()), Ok(project));
    }

    /// Explode then implode gives the item back, take for take; the
    /// track's lanes come and go with it.
    #[test]
    fn explode_and_implode_are_each_other_s_inverse() {
        let start = with_takes();
        let exploded = start
            .apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        let on_track = exploded.comping(TRACK);
        assert_eq!(on_track.lanes().iter().map(|lane| lane.id).collect::<Vec<_>>(), [l(5), l(6), l(7)]);
        assert_eq!(on_track.active(), Some(Choice::Lane(l(6))), "the item's choice is the track's");
        let lanes: Vec<(u64, Option<LaneId>, KindValue)> = exploded
            .items
            .all()
            .iter()
            .map(|item| (item.id.0, item.lane, item.data["source"].clone()))
            .collect();
        assert_eq!(
            lanes,
            [
                (10, Some(l(5)), KindValue::Text("own.wav".into())),
                (11, Some(l(6)), KindValue::Text("t2.wav".into())),
                (12, Some(l(7)), KindValue::Text("t3.wav".into()))
            ]
        );
        assert!(exploded.compings.get(Owner::Item(ItemId(10))).is_none());

        let imploded = exploded
            .apply(
                &TakesAction::ImplodeTakes {
                    items: vec![ItemId(10), ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        assert_eq!(imploded.comping(Owner::Item(ItemId(10))), start.comping(Owner::Item(ItemId(10))));
        assert!(imploded.compings.get(TRACK).is_none(), "the track's lanes went back");
        let (before, after) = (start.items.get(ItemId(10)).unwrap(), imploded.items.get(ItemId(10)).unwrap());
        for lane in [5, 6, 7] {
            assert_eq!(before.content(l(lane)), after.content(l(lane)), "take on lane {lane}");
        }
        assert_eq!(imploded.items.all().len(), 1);
        // And the other way: implode three laned items, explode them back.
        let back = imploded
            .apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        assert_eq!(back, exploded);
    }

    /// Imploded, only the lanes nothing else is on go.
    #[test]
    fn imploding_leaves_the_lanes_other_items_are_on() {
        let exploded = with_takes()
            .apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        let later = Item {
            id: ItemId(20),
            position: 60.0,
            takes: Vec::new(),
            ..exploded.items.get(ItemId(11)).unwrap().clone()
        };
        let imploded = exploded
            .apply_all(&[
                ItemAction::AddItem { item: later }.into(),
                TakesAction::ImplodeTakes {
                    items: vec![ItemId(10), ItemId(11), ItemId(12)],
                }
                .into(),
            ])
            .unwrap();
        let left = imploded.comping(TRACK);
        assert_eq!(left.lanes().iter().map(|lane| lane.id).collect::<Vec<_>>(), [l(6)]);
        assert_eq!(left.active(), Some(Choice::Lane(l(6))), "and it goes on playing");
    }

    /// Across lanes, a comp of an item that plays backwards is heard as it was.
    #[test]
    fn exploding_a_backwards_item_keeps_each_part_of_its_comp_where_it_is_heard() {
        let (item, lane) = (ItemId(10), Owner::Item(ItemId(10)));
        let best = Area {
            fade_in: 0.1,
            ..Area::new(1.0, 3.0, l(7))
        };
        let start = with_takes()
            .apply_all(&[
                on(
                    lane,
                    C::CreateComp {
                        id: CompId(3),
                        name: "best".to_string(),
                    },
                ),
                on(
                    lane,
                    C::AddCompArea {
                        comp: CompId(3),
                        area: best,
                    },
                ),
                ItemAction::SetReverse { id: item, reversed: true }.into(),
            ])
            .unwrap();
        let exploded = start
            .apply(
                &TakesAction::ExplodeTakes {
                    item,
                    new_ids: vec![ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        // 1 to 3 s of the content of an item that ends at 10 s.
        let area = exploded.comping(TRACK).comp(CompId(3)).unwrap().areas[0];
        assert_eq!((area.start, area.end, area.fade_in, area.fade_out), (7.0, 9.0, 0.0, 0.1));
    }

    #[test]
    fn explode_turns_a_comp_of_takes_into_a_comp_across_lanes() {
        let comped = with_takes()
            .apply_all(&[
                on(
                    Owner::Item(ItemId(10)),
                    C::CreateComp {
                        id: CompId(3),
                        name: "best".to_string(),
                    },
                ),
                on(
                    Owner::Item(ItemId(10)),
                    C::AddCompArea {
                        comp: CompId(3),
                        area: Area::new(1.0, 3.0, l(7)),
                    },
                ),
            ])
            .unwrap();
        let exploded = comped
            .apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![ItemId(11), ItemId(12)],
                }
                .into(),
            )
            .unwrap();
        let on_track = exploded.comping(TRACK);
        let area = on_track.comp(CompId(3)).unwrap().areas[0];
        assert_eq!(
            (area.start, area.end, area.lane),
            (3.0, 5.0, l(7)),
            "content seconds to the timeline: +2 s"
        );
        assert_eq!(on_track.active(), Some(Choice::Comp(CompId(3))));
    }

    /// The next phrase of a take, exploded after the first: on the same
    /// lanes, and each goes on sounding what it did.
    #[test]
    fn exploding_a_second_item_changes_nothing_heard_of_the_first() {
        let (first, second) = (ItemId(10), ItemId(20));
        let split = with_takes()
            .apply_all(&[
                ItemAction::SplitItem {
                    id: first,
                    at: 5.0,
                    new_id: second,
                }
                .into(),
                on(Owner::Item(second), C::PlayLane { lane: l(7) }),
            ])
            .unwrap();
        let explode = |item, ids: [u64; 2]| {
            TakesAction::ExplodeTakes {
                item,
                new_ids: ids.map(ItemId).to_vec(),
            }
            .into()
        };
        let both = split.apply_all(&[explode(first, [11, 12]), explode(second, [21, 22])]).unwrap();
        let lanes = both.comping(TRACK);
        assert_eq!(lanes.lanes().len(), 3, "the same lanes");
        let areas = &lanes.active_comp().expect("a comp of the two").areas;
        assert_eq!(areas[..], [Area::new(2.0, 5.0, l(6)), Area::new(5.0, 10.0, l(7))]);
        // Over another item on those lanes: lanes of its own.
        let over = split
            .apply_all(&[
                ItemAction::MoveItem {
                    id: second,
                    track: TrackId(1),
                    position: 3.0,
                }
                .into(),
                explode(first, [11, 12]),
                explode(second, [21, 22]),
            ])
            .unwrap();
        assert_eq!(over.comping(TRACK).lanes().len(), 6);
        let playing = over.items.get(ItemId(22)).unwrap().lane.unwrap();
        assert_eq!(over.comping(TRACK).active_comp().unwrap().areas[1].lane, playing);
    }

    /// Two phrases each with a comp of its takes: both comps play on.
    #[test]
    fn exploding_a_second_comp_leaves_the_first_playing() {
        let (first, second) = (ItemId(10), ItemId(20));
        let comp = |item, comp, area: Area| {
            let name = "best".to_string();
            let owner = Owner::Item(item);
            let area = C::AddCompArea { comp, area };
            [on(owner, C::CreateComp { id: comp, name }), on(owner, area)]
        };
        let split = ItemAction::SplitItem {
            id: first,
            at: 5.0,
            new_id: second,
        };
        let explode = |item, ids: [u64; 2]| {
            TakesAction::ExplodeTakes {
                item,
                new_ids: ids.map(ItemId).to_vec(),
            }
            .into()
        };
        let mut steps = vec![split.into()];
        steps.extend(comp(first, CompId(3), Area::new(0.0, 2.0, l(7))));
        // The second's content goes on from the first's: 3 s in.
        steps.extend(comp(second, CompId(3), Area::new(4.0, 6.0, l(5))));
        steps.extend([explode(first, [11, 12]), explode(second, [21, 22])]);
        let lanes = with_takes().apply_all(&steps).unwrap().comping(TRACK);
        let areas = &lanes.active_comp().expect("a comp").areas;
        assert_eq!(areas[..], [Area::new(2.0, 4.0, l(7)), Area::new(6.0, 8.0, l(5))]);
    }

    /// Takes comped across lanes, imploded, are the same comp of its takes.
    #[test]
    fn imploding_a_comp_keeps_what_was_heard() {
        let comp = CompId(4);
        let across = |start, end, lane, fade_in, fade_out| {
            on(
                TRACK,
                C::AddCompArea {
                    comp,
                    area: Area {
                        fade_in,
                        fade_out,
                        ..Area::new(start, end, l(lane))
                    },
                },
            )
        };
        let explode = TakesAction::ExplodeTakes {
            item: ItemId(10),
            new_ids: vec![ItemId(11), ItemId(12)],
        };
        let comped = with_takes()
            .apply_all(&[
                explode.into(),
                on(
                    TRACK,
                    C::CreateComp {
                        id: comp,
                        name: "best".to_string(),
                    },
                ),
                across(2.0, 6.0, 5, 0.0, 0.1),
                across(6.0, 12.0, 7, 0.1, 0.0),
                on(TRACK, C::SetActiveComp { id: Some(comp) }),
            ])
            .unwrap();
        let implode = TakesAction::ImplodeTakes {
            items: vec![ItemId(10), ItemId(11), ItemId(12)],
        };
        let takes = comped.apply(&implode.into()).unwrap().comping(Owner::Item(ItemId(10)));
        let areas = &takes.active_comp().expect("comped still").areas;
        let areas: Vec<_> = areas
            .iter()
            .map(|area| (area.start, area.end, area.lane, area.fade_in, area.fade_out))
            .collect();
        assert_eq!(areas, [(0.0, 4.0, l(5), 0.0, 0.1), (4.0, 8.0, l(7), 0.1, 0.0)]);
    }

    #[test]
    fn explode_and_implode_are_refused_when_they_can_t_be_done() {
        assert_eq!(
            laned().apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![]
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoTakes { item: ItemId(10) }))
        );
        assert_eq!(
            with_takes().apply(
                &TakesAction::ExplodeTakes {
                    item: ItemId(10),
                    new_ids: vec![ItemId(11)]
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::WrongIdCount { expected: 2, got: 1 }))
        );
        let moved = laned()
            .apply(
                &ItemAction::MoveItem {
                    id: ItemId(11),
                    track: TrackId(1),
                    position: 1.0,
                }
                .into(),
            )
            .unwrap();
        assert_eq!(
            moved.apply(
                &TakesAction::ImplodeTakes {
                    items: vec![ItemId(10), ItemId(11)]
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::CantImplode)),
            "not exactly over each other"
        );
        assert_eq!(
            laned().apply(&TakesAction::ImplodeTakes { items: vec![ItemId(10)] }.into()),
            Err(ProjectError::Project(ProjectRefusal::CantImplode))
        );
    }

    #[test]
    fn lanes_and_takes_build_again_clear_and_read_as_json() {
        for state in [laned(), with_takes()] {
            let built = ProjectState::default().apply_all(&state.building_actions()).unwrap();
            assert_eq!(built, state);
            assert_eq!(state.apply_all(&state.clearing_actions()), Ok(ProjectState::default()));
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(serde_json::from_str::<ProjectState>(&json).unwrap(), state);
        }
        let action: ProjectAction =
            serde_json::from_str(r#"{"action": "add_lane", "owner": {"track": 3}, "lane": {"id": 7, "name": "Take 2"}}"#).unwrap();
        assert_eq!(
            action,
            on(
                Owner::Track(TrackId(3)),
                C::AddLane {
                    lane: Lane::new(l(7), "Take 2"),
                    at: None
                }
            )
        );
    }
}

#[test]
fn how_it_records_is_set_by_its_actions_and_rebuilt_with_the_project() {
    let action: ProjectAction = serde_json::from_str(r#"{"action": "set_pre_roll", "measures": 2}"#).unwrap();
    assert!(matches!(action, ProjectAction::Recording(_)));
    assert_eq!(action.undo(), Undo::Step("Pre-roll"));
    let recording = song().apply(&action).unwrap();
    assert_eq!(recording.recording.pre_roll.measures, 2.0);
    let rebuilt = ProjectState::default().apply_all(&recording.building_actions()).unwrap();
    assert_eq!(rebuilt.recording, recording.recording);
    let cleared = recording.apply_all(&recording.clearing_actions()).unwrap();
    assert_eq!(cleared.recording, recording::RecordingSettings::default());
}

/// A recorded take placed by recording on comping's lanes: the new lane
/// and the item on it apply as one step, by the project's rules.
#[test]
fn a_recorded_take_lands_on_a_new_lane_of_its_track() {
    use comping::{Comping, LaneId};
    use lanes::{LaneAction, Owner};
    let take = recording::Take {
        gaps: Default::default(),
        track: TrackId(1),
        media: "Vox.wav".into(),
        pass: 1,
        position: 0.0,
        length: 2.0,
        offset: 0.0,
    };
    let project = song();
    let placed = take.place(
        ItemId(50),
        "audio",
        Default::default(),
        &project
            .compings
            .get(Owner::Track(TrackId(1)))
            .cloned()
            .unwrap_or_else(Comping::default),
        project.items.all(),
        recording::LanePolicy::LowestFree,
        LaneId(1),
    );
    let mut actions: Vec<ProjectAction> = placed
        .lane
        .into_iter()
        .map(|action| {
            ProjectAction::Lanes(LaneAction {
                owner: Owner::Track(TrackId(1)),
                action,
            })
        })
        .collect();
    actions.push(placed.item.into());
    let after = project.apply_all(&actions).expect("the lane, then the item on it");
    assert_eq!(after.items.get(ItemId(50)).and_then(|item| item.lane), Some(LaneId(1)));
    assert!(after.compings.has_lane(Owner::Track(TrackId(1)), LaneId(1)));
}

// ── groups, VCAs, snapshots, looks and the song's end ─────────────────

#[test]
fn a_grouped_gesture_moves_the_followers_and_a_plain_one_doesnt() {
    let project = full();
    let gain = |project: &ProjectState, n| project.mixer.strip(TrackId(n)).gain;
    // Track 3 leads group 1's volume; track 2 is in it only for the VCA.
    let rhythm = project.groups.get(group::GroupId(1)).unwrap().clone();
    let follower = GroupAction::AddMember {
        id: group::GroupId(1),
        track: TrackId(1),
        role: group::Role::Follow,
    };
    let project = project.apply(&follower.into()).unwrap();
    assert!(rhythm.members.contains_key(&TrackId(3)));
    let plain = project
        .apply(
            &MixerAction::SetVolume {
                id: TrackId(3).into(),
                gain: 1.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(gain(&plain, 1), 1.0, "a plain action moves its own strip");
    let grouped = ProjectAction::Grouped {
        grouped: MixerAction::SetVolume {
            id: TrackId(3).into(),
            gain: 1.0,
        },
    };
    let moved = project.apply(&grouped).unwrap();
    assert_eq!(gain(&moved, 3), 1.0);
    assert_eq!(gain(&moved, 1), 2.0, "the follower by the same ratio");
    assert_eq!(grouped.undo(), Undo::Step("Track volume"));
    // Past the fader's end: refused as the plain action is, not brought into
    // range by the group it moves.
    for gain in [5.0, -1.0, f64::NAN] {
        let set = MixerAction::SetVolume {
            id: TrackId(3).into(),
            gain,
        };
        let why = project.apply(&set.clone().into()).expect_err("out of range");
        assert_eq!(
            project
                .apply(&ProjectAction::Grouped { grouped: set })
                .map_err(|why| why.to_string()),
            Err(why.to_string()),
            "{gain}"
        );
    }
    let json = serde_json::to_string(&grouped).unwrap();
    assert_eq!(serde_json::from_str::<ProjectAction>(&json).unwrap(), grouped);
}

#[test]
fn a_snapshot_recall_is_one_action_and_puts_the_mix_back() {
    let project = full();
    let changed = project
        .apply_all(&[
            MixerAction::SetVolume {
                id: TrackId(3).into(),
                gain: 2.0,
            }
            .into(),
            RoutingAction::SetSendLevel { id: SendId(1), gain: 0.25 }.into(),
            FxAction::SetEffectEnabled {
                id: BlockId(1),
                enabled: false,
            }
            .into(),
        ])
        .unwrap();
    let recall: ProjectAction = SnapshotAction::RecallSnapshot {
        scope: None,
        id: mix_snapshot::SnapshotId(1),
        only: None,
    }
    .into();
    let back = changed.apply(&recall).unwrap();
    assert_eq!(back.mixer, project.mixer);
    assert_eq!(back.routing, project.routing);
    assert_eq!(back.effects, project.effects);
    assert_eq!(back.snapshots.head, Some(mix_snapshot::SnapshotId(1)));
    assert_eq!(recall.undo(), Undo::Step("Recall mix snapshot"));
}

#[test]
fn removing_a_track_takes_it_out_of_its_groups() {
    let without = full().apply(&TrackAction::RemoveTrack { id: TrackId(3) }.into()).unwrap();
    assert!(!without.groups.get(group::GroupId(1)).unwrap().members.contains_key(&TrackId(3)));
    assert!(without.mixer.look(TrackId(3)).color.is_none());
}

#[test]
fn group_and_snapshot_refusals_are_the_projects() {
    let refused = full().apply(&GroupAction::DeleteGroup { id: group::GroupId(9) }.into());
    assert_eq!(refused, Err(ProjectError::Group(GroupError::NoSuchGroup { id: group::GroupId(9) })));
    let refused = full().apply(
        &SnapshotAction::DeleteSnapshot {
            id: mix_snapshot::SnapshotId(9),
        }
        .into(),
    );
    assert_eq!(
        refused,
        Err(ProjectError::Snapshot(SnapshotError::NoSuchSnapshot {
            id: mix_snapshot::SnapshotId(9)
        }))
    );
}

/// The reference session `markers-only`: no items, regions to 12 s.
#[test]
fn a_song_of_markers_alone_ends_at_its_last_region() {
    let parts = Parts {
        marks: Marks::from_parts(
            [],
            [
                Region::new(MarkId(1), 0.0, 8.0, "Verse 1"),
                Region::new(MarkId(2), 8.0, 12.0, "Bridge"),
            ],
            [],
        ),
        ..Parts::default()
    };
    let project: ProjectState = parts.into();
    assert_eq!(project.end(), 12.0);
    assert_eq!(project.song_frames(48_000), 576_000);
}

// ── timebase ────────────────────────────────────────────────────────────

/// Item 10 on track 1 (beats, the project's), item 11 on track 2 (time, its track's).
fn timed() -> ProjectState {
    let mut parts: Parts = song().into();
    parts.timebase = Timebase::Beats;
    parts.tracks[1].timebase = Some(Timebase::Time);
    parts.into()
}

#[test]
fn a_tempo_change_moves_a_beats_item_and_not_a_time_one() {
    let project = timed();
    assert_eq!(
        project.items.get(ItemId(10)).unwrap().beats.map(|beats| beats.position),
        Some(2.0),
        "pinned at 1 s at 120"
    );
    assert_eq!(project.items.get(ItemId(11)).unwrap().beats, None);
    let slower = project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    let (beats, time) = (slower.items.get(ItemId(10)).unwrap(), slower.items.get(ItemId(11)).unwrap());
    assert_eq!((beats.position, beats.length, beats.rate), (2.0, 4.0, 0.5));
    assert_eq!((time.position, time.length, time.rate), (1.0, 2.0, 1.0));
    let back = slower.apply(&TempoAction::SetSongTempo { bpm: 120.0 }.into()).unwrap();
    assert_eq!(back, project, "and back again");
}

/// The tempo halved, a beats track's ride stays on the notes it was made
/// for. The item's own ride stretches with its sound. A time track stays.
#[test]
fn a_tempo_change_moves_a_beats_tracks_automation_with_its_items() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let targets = [
        Target::Pan(TrackId(1)),
        Target::Pan(TrackId(2)),
        Target::ItemPan(ItemId(10)),
        Target::MasterPan,
    ];
    let mut project = timed();
    let ids = [901, 902, 903, 904].map(EnvelopeId);
    for (id, target) in ids.into_iter().zip(targets) {
        let envelope = Envelope {
            points: vec![curve::Point::new(1.0, 0.0), curve::Point::new(3.0, 0.5)],
            ..Envelope::new(id, target)
        };
        project = project.apply(&AutomationAction::AddEnvelope { envelope }.into()).unwrap();
    }
    let slower = project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    let times = ids.map(|id| {
        let points = &slower.automation.get(id).unwrap().points;
        [points[0].at, points[1].at]
    });
    assert_eq!(times, [[2.0, 6.0], [1.0, 3.0], [2.0, 6.0], [2.0, 6.0]]);
    // An automation item on one goes with its points.
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, Pool, PoolId};
    let pool = Pool {
        id: PoolId(1),
        length: 1.0,
        points: vec![curve::Point::new(0.0, 0.5)],
    };
    let item = |id: u64, on: EnvelopeId| AutomationItem::new(AutomationItemId(id), on, PoolId(1), 4.0, 1.0);
    let with = project
        .apply_all(&[
            AutomationItemAction::AddPool { pool }.into(),
            AutomationItemAction::AddAutomationItem { item: item(1, ids[0]) }.into(),
            AutomationItemAction::AddAutomationItem { item: item(2, ids[1]) }.into(),
        ])
        .unwrap();
    let slower = with.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    let places: Vec<(f64, f64, f64)> = slower
        .automation_items
        .items()
        .iter()
        .map(|item| (item.at, item.length, item.rate))
        .collect();
    assert_eq!(places, [(8.0, 2.0, 0.5), (4.0, 1.0, 1.0)]);
}

/// A song on beats, with something of every kind that has a place in it at
/// 8 s and later: a tempo change, a marker, a region, a key change, and the
/// volume of a track on beats (1) and of one on time (2).
fn marked() -> ProjectState {
    let volume = |id: u64, track: u64| automation::Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(10.0, 0.5)],
        ..automation::Envelope::new(EnvelopeId(id), Target::Volume(TrackId(track)))
    };
    let key = |at: f64, root: u8| SongKeyAction::SetKeyChange {
        change: song_key::KeyChange {
            at,
            key: song_key::Key::major(root),
        },
    };
    timed()
        .apply_all(&[
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(8.0, 90.0),
            }
            .into(),
            MarkerAction::AddMarker {
                marker: Marker::new(MarkId(1), 8.0, "Chorus"),
            }
            .into(),
            MarkerAction::AddMarker {
                marker: Marker::new(MarkId(2), -1.0, "Count"),
            }
            .into(),
            MarkerAction::AddRegion {
                region: Region::new(MarkId(3), 4.0, 8.0, "Verse"),
            }
            .into(),
            key(0.0, 0).into(),
            key(8.0, 2).into(),
            AutomationAction::AddEnvelope { envelope: volume(1, 1) }.into(),
            AutomationAction::AddEnvelope { envelope: volume(2, 2) }.into(),
        ])
        .unwrap()
}

#[test]
fn a_tempo_change_moves_the_marks_the_keys_the_later_tempo_and_the_rides_of_a_song_on_beats() {
    let project = marked();
    let slower = project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    let points: Vec<_> = slower.tempo.points().iter().map(|point| (point.at, point.bpm)).collect();
    assert_eq!(points, [(16.0, 90.0)], "beat 16");
    let markers: Vec<f64> = slower.marks.markers().iter().map(|marker| marker.at).collect();
    assert_eq!(markers, [-1.0, 16.0], "nothing is on a beat before the first");
    let verse = slower.marks.region(MarkId(3)).unwrap();
    assert_eq!((verse.start, verse.end), (8.0, 16.0));
    let keys: Vec<f64> = slower.key.changes().iter().map(|change| change.at).collect();
    assert_eq!(keys, [0.0, 16.0]);
    let times = |project: &ProjectState, id: u64| -> Vec<f64> {
        let envelope = project.automation.get(EnvelopeId(id)).unwrap();
        envelope.points.iter().map(|point| point.at).collect()
    };
    // Three beats after the change at 90, whatever came before it.
    assert_eq!(times(&slower, 1), [0.0, 18.0]);
    assert_eq!(times(&slower, 2), [0.0, 10.0], "a track on time stays at its times");
    let back = slower.apply(&TempoAction::SetSongTempo { bpm: 120.0 }.into()).unwrap();
    assert_eq!(back, project, "and back again");
}

/// A tempo change dropped into a song on beats moves what is after it, and
/// nothing before it.
#[test]
fn a_tempo_change_added_to_a_song_on_beats_moves_what_is_after_it() {
    let point = TempoPoint::new(4.0, 60.0);
    let slower = marked().apply(&TempoAction::AddTempoPoint { point }.into()).unwrap();
    let points: Vec<f64> = slower.tempo.points().iter().map(|point| point.at).collect();
    assert_eq!(points, [4.0, 12.0], "eight beats at 60 after it");
    let verse = slower.marks.region(MarkId(3)).unwrap();
    assert_eq!((verse.start, verse.end), (4.0, 12.0));
    let bars = |project: &ProjectState, at: f64| project.tempo.bar_at(time::Seconds(at));
    let chorus = slower.marks.marker(MarkId(1)).unwrap().at;
    assert_eq!(bars(&slower, chorus), bars(&marked(), 8.0));
}

/// A song on time keeps its times, and so does one whose whole map is
/// replaced: the plan that replaces it has placed the rest.
#[test]
fn a_tempo_change_leaves_the_marks_of_a_song_on_time_and_under_a_whole_new_map() {
    let on_time = TimebaseAction::SetProjectTimebase { timebase: Timebase::Time };
    let whole = marked().apply(&on_time.into()).unwrap();
    let slower = whole.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    assert_eq!(
        (&slower.marks, &slower.key, &slower.automation),
        (&whole.marks, &whole.key, &whole.automation)
    );
    assert_eq!(slower.tempo.points(), whole.tempo.points());
    let replaced = TempoAction::ReplaceTempoMap {
        bpm: 60.0,
        signature: TimeSignature::COMMON,
        points: vec![TempoPoint::new(8.0, 90.0)],
    };
    let placed = marked().apply(&replaced.into()).unwrap();
    assert_eq!((&placed.marks, &placed.key), (&marked().marks, &marked().key));
    assert_eq!(placed.tempo.points(), marked().tempo.points());
    assert_eq!(placed.automation, marked().automation);
}

#[test]
fn a_tempo_change_moves_what_an_edit_keeps_with_its_items() {
    use comping::{CompingAction, LaneId};
    use editing::{ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction, Event, EventId, GroupTrack, Preset};
    let (source, edit) = (LaneId(1), LaneId(2));
    let owner = lanes::Owner::Track(TrackId(1));
    let mut actions: Vec<ProjectAction> = [(source, "Source"), (edit, "Edit")]
        .map(|(id, name)| {
            let lane = comping::Lane::new(id, name);
            ProjectAction::Lanes(lanes::LaneAction {
                owner,
                action: CompingAction::AddLane { lane, at: None },
            })
        })
        .to_vec();
    // The recording from 1 s to 3 s, and on the edit lane its second half
    // 20 ms earlier than it was played.
    actions.push(
        ItemAction::SetItemLane {
            id: ItemId(10),
            lane: Some(source),
        }
        .into(),
    );
    let slice = Item {
        lane: Some(edit),
        ..Item::new(ItemId(12), TrackId(1), "audio", 1.98, 1.0)
    };
    actions.push(ItemAction::AddItem { item: slice }.into());
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = vec![GroupTrack {
        lanes: Some(EditLanes { source, edit }),
        ..GroupTrack::new(TrackId(1), [ClassLabel::new("A")])
    }];
    group.events = vec![Event {
        placed: Some(2.0),
        ..Event::new(EventId::new("e1"), ClassLabel::new("A"), 2.02)
    }];
    actions.push(EditingAction::AddEditGroup { group }.into());
    // And a comp of the two: the slice up to 2.5 s, then the recording.
    let id = comping::CompId(1);
    let area = |start, end, lane| CompingAction::AddCompArea {
        comp: id,
        area: comping::Area::new(start, end, lane),
    };
    let comp = [
        CompingAction::CreateComp { id, name: "Best".into() },
        area(1.98, 2.5, edit),
        area(2.5, 3.0, source),
    ];
    actions.extend(comp.map(|action| ProjectAction::Lanes(lanes::LaneAction { owner, action })));
    let project = timed().apply_all(&actions).unwrap();
    let areas = |project: &ProjectState| -> Vec<(f64, f64)> {
        let comping = project.compings.get(owner).unwrap();
        comping.comps()[0].areas.iter().map(|area| (area.start, area.end)).collect()
    };
    let heard = |project: &ProjectState| {
        let event = &project.editing.groups()[0].events[0];
        (event.at, event.placed.unwrap())
    };
    let slower = project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    // Both items play at half speed, from twice as late.
    let (at, placed) = heard(&slower);
    assert!((at - 4.04).abs() < 1e-9 && (placed - 4.0).abs() < 1e-9, "{at}, {placed}");
    let [(from, cut), (on, till)] = areas(&slower)[..] else { panic!() };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(
        near(from, 3.96) && near(cut, 5.0) && cut == on && near(till, 6.0),
        "{:?}",
        areas(&slower)
    );
    let (at, placed) = heard(&slower.apply(&TempoAction::SetSongTempo { bpm: 120.0 }.into()).unwrap());
    assert!((at - 2.02).abs() < 1e-9 && (placed - 2.0).abs() < 1e-9, "{at}, {placed}");
    // One whose items keep their time stays.
    let still = project
        .apply(
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(1),
                timebase: Some(Timebase::Time),
            }
            .into(),
        )
        .unwrap();
    let still = still.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    assert_eq!(heard(&still), (2.02, 2.0));
    assert_eq!(areas(&still), [(1.98, 2.5), (2.5, 3.0)]);
}

/// Before a kit's first cut it has no lanes: its hits go with what plays.
#[test]
fn an_uncut_kits_hits_stay_on_their_recording_through_a_tempo_change() {
    use comping::CompingAction;
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Preset};
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = vec![GroupTrack::new(TrackId(1), [ClassLabel::new("A")])];
    group.events = vec![Event::new(EventId::new("e1"), ClassLabel::new("A"), 2.02)];
    let project = timed().apply(&EditingAction::AddEditGroup { group }.into()).unwrap();
    // On a lane that was recorded into, or a comp of it, as well as on none.
    let lane = comping::LaneId(1);
    let lanes = [
        CompingAction::AddLane {
            lane: comping::Lane::new(lane, "Take 1"),
            at: None,
        },
        CompingAction::PlayLane { lane },
    ];
    let owner = lanes::Owner::Track(TrackId(1));
    let on_a_lane = lanes.map(|action| ProjectAction::Lanes(lanes::LaneAction { owner, action }));
    let on_a_lane = project.apply_all(&on_a_lane).unwrap();
    let put = ItemAction::SetItemLane {
        id: ItemId(10),
        lane: Some(lane),
    };
    let on_a_lane = on_a_lane.apply(&put.into()).unwrap();
    let comp = comping::CompId(1);
    let comped = [
        CompingAction::CreateComp {
            id: comp,
            name: "Comp 1".to_string(),
        },
        CompingAction::AddCompArea {
            comp,
            area: comping::Area::new(1.5, 3.0, lane),
        },
    ];
    let comped = comped.map(|action| ProjectAction::Lanes(lanes::LaneAction { owner, action }));
    let comped = on_a_lane.apply_all(&comped).unwrap();
    for project in [project, on_a_lane, comped] {
        let slower = project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
        let at = slower.editing.groups()[0].events[0].at;
        assert!((at - 4.04).abs() < 1e-9, "{at}");
    }
}

#[test]
fn an_item_moved_on_a_beats_track_is_pinned_where_it_lands() {
    let moved = timed()
        .apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(1),
                position: 3.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(moved.items.get(ItemId(10)).unwrap().beats.map(|beats| beats.position), Some(6.0));
    let to_time = moved
        .apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(2),
                position: 3.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(
        to_time.items.get(ItemId(10)).unwrap().beats,
        None,
        "on a time track it has no beats"
    );
}

#[test]
fn timebase_actions_set_each_level_and_a_removed_track_takes_its_own() {
    let project = song()
        .apply(
            &TimebaseAction::SetProjectTimebase {
                timebase: Timebase::BeatsPosition,
            }
            .into(),
        )
        .unwrap()
        .apply(
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(2),
                timebase: Some(Timebase::Time),
            }
            .into(),
        )
        .unwrap();
    assert_eq!(project.timebases.resolve(None, TrackId(1)), Timebase::BeatsPosition);
    assert_eq!(project.timebases.resolve(None, TrackId(2)), Timebase::Time);
    assert!(project.items.get(ItemId(10)).unwrap().beats.is_some());
    let removed = project.apply(&TrackAction::RemoveTrack { id: TrackId(2) }.into()).unwrap();
    assert_eq!(removed.timebases.track(TrackId(2)), None);
    assert_eq!(
        song().apply(
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(9),
                timebase: None
            }
            .into()
        ),
        Err(ProjectError::Timebase(TimebaseError::NoSuchTrack { track: TrackId(9) }))
    );
    assert_eq!(
        ProjectAction::from(TimebaseAction::SetProjectTimebase { timebase: Timebase::Time }).undo(),
        Undo::Step("Timebase")
    );
}

#[test]
fn a_merged_beats_item_takes_its_seconds_from_its_beats() {
    // Someone moved the item to beat 4 while someone else halved the tempo:
    // the document holds the move's beats and the tempo edit's map.
    let mut parts: Parts = timed().into();
    parts.tempo = TempoMap::constant(60.0, TimeSignature::COMMON);
    parts.items[0].beats = Some(timebase::BeatPlace {
        position: 4.0,
        length: 4.0,
    });
    let merged = ProjectState::from(parts);
    let item = merged.items.get(ItemId(10)).unwrap();
    assert_eq!((item.position, item.length), (4.0, 4.0));
}

/// Moving an envelope onto a parameter that isn't there is refused as
/// adding one there is: the project's rule, not automation's.
#[test]
fn an_envelope_is_retargeted_only_onto_a_parameter_that_is_there() {
    use automation::{AutomationAction, Envelope, Target};
    let with = song()
        .apply(
            &AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1))),
            }
            .into(),
        )
        .unwrap();
    let moved = with
        .apply(
            &AutomationAction::RemapEnvelope {
                id: EnvelopeId(1),
                to: Target::Pan(TrackId(2)).into(),
            }
            .into(),
        )
        .unwrap();
    assert!(moved.automation.on(&Target::Pan(TrackId(2)).address()).is_some());
    let nowhere = Target::Pan(TrackId(9));
    assert_eq!(
        with.apply(
            &AutomationAction::RemapEnvelope {
                id: EnvelopeId(1),
                to: nowhere.clone().into()
            }
            .into()
        ),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: nowhere.into() }))
    );
}

// ── edit groups ─────────────────────────────────────────────────────────

mod edit_groups {
    extern crate std;
    use std::vec;

    use comping::{CompingAction as C, Lane, LaneId};
    use editing::{EditGroup, EditGroupId, EditLanes, EditingAction as E, GroupTrack, Preset};
    use track::{TrackAction, TrackError, TrackId};

    use crate::{
        ProjectAction, ProjectError, ProjectRefusal, ProjectState,
        lanes::{LaneAction, Owner},
    };

    const G: EditGroupId = EditGroupId(1);

    /// Track 1 with lanes 1 and 2, track 2 with none, and a group of both.
    fn grouped() -> ProjectState {
        let tracks = [track::Track::new(TrackId(1), "Kick"), track::Track::new(TrackId(2), "Snare")];
        let mut project = ProjectState::from_parts(tracks, []);
        for lane in [1, 2] {
            project = project
                .apply(&ProjectAction::Lanes(LaneAction {
                    owner: Owner::Track(TrackId(1)),
                    action: C::AddLane {
                        lane: Lane::new(LaneId(lane), ""),
                        at: None,
                    },
                }))
                .unwrap();
        }
        let mut group = EditGroup::new(G, "Drums", Preset::plain());
        group.tracks = vec![GroupTrack::new(TrackId(1), []), GroupTrack::new(TrackId(2), [])];
        project.apply(&E::AddEditGroup { group }.into()).unwrap()
    }

    fn lanes() -> EditLanes {
        EditLanes {
            source: LaneId(1),
            edit: LaneId(2),
        }
    }

    #[test]
    fn setting_up_edit_keeps_the_comp_hits_until_the_slices_arrive() {
        use editing::{
            ClassLabel, Event, EventId,
            passes::{Pass, Recording},
        };
        let mut project = grouped();
        let track = TrackId(1);
        let mut group = project.editing.group(G).unwrap().clone();
        let mut event = Event::new(EventId::new("kick"), ClassLabel::new("Kick"), 1.);
        event.take.0 = "recording.wav".into();
        group.events.push(event);
        group.passes.push(Pass {
            ranges: vec![Recording {
                track,
                source: "recording.wav".into(),
                start: 0.,
                end: 2.,
                offset: 0.,
                rate: 1.,
            }],
            complete: true,
            settings: Default::default(),
            waiting: Default::default(),
        });
        project.editing = editing::Editing::from_groups([group]);
        let play = ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(track),
            action: C::PlayLane { lane: lanes().edit },
        });
        let pair = E::SetTrackLanes {
            id: G,
            track,
            lanes: Some(lanes()),
        }
        .into();
        let edited = project.apply_all(&[play.clone(), pair]).unwrap();
        assert_eq!(edited.editing.group(G).unwrap().events.len(), 1);
        let source = ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(track),
            action: C::PlayLane { lane: lanes().source },
        });
        let heard = edited.apply(&source).unwrap();
        assert_eq!(heard.editing, edited.editing);
        assert_eq!(heard.apply(&play).unwrap().editing, edited.editing);
        assert!(project.apply(&play).unwrap().editing.group(G).unwrap().events.is_empty());
    }

    #[test]
    fn a_groups_tracks_must_be_tracks_and_its_lanes_their_lanes() {
        let mut group = EditGroup::new(EditGroupId(2), "Bass", Preset::plain());
        group.tracks = vec![GroupTrack::new(TrackId(9), [])];
        assert_eq!(
            grouped().apply(&E::AddEditGroup { group }.into()),
            Err(ProjectError::Track(TrackError::NoSuchTrack { id: TrackId(9) }))
        );
        let laned = grouped()
            .apply(
                &E::SetTrackLanes {
                    id: G,
                    track: TrackId(1),
                    lanes: Some(lanes()),
                }
                .into(),
            )
            .unwrap();
        assert_eq!(laned.editing.group(G).unwrap().tracks[0].lanes, Some(lanes()));
        assert_eq!(
            grouped().apply(
                &E::SetTrackLanes {
                    id: G,
                    track: TrackId(2),
                    lanes: Some(lanes())
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoSuchLane {
                owner: Owner::Track(TrackId(2)),
                lane: LaneId(1)
            }))
        );
    }

    #[test]
    fn a_removed_track_leaves_its_group_and_a_removed_lane_its_track() {
        let laned = grouped()
            .apply(
                &E::SetTrackLanes {
                    id: G,
                    track: TrackId(1),
                    lanes: Some(lanes()),
                }
                .into(),
            )
            .unwrap();
        let unlaned = laned
            .apply(&ProjectAction::Lanes(LaneAction {
                owner: Owner::Track(TrackId(1)),
                action: C::RemoveLane { id: LaneId(2) },
            }))
            .unwrap();
        assert_eq!(unlaned.editing.group(G).unwrap().tracks[0].lanes, None);
        let removed = laned.apply(&TrackAction::RemoveTrack { id: TrackId(2) }.into()).unwrap();
        let tracks: vec::Vec<TrackId> = removed.editing.group(G).unwrap().tracks.iter().map(|t| t.track).collect();
        assert_eq!(tracks, [TrackId(1)]);
    }

    #[test]
    fn edit_groups_are_built_and_cleared_with_the_project() {
        let project = grouped()
            .apply(
                &E::SetTrackLanes {
                    id: G,
                    track: TrackId(1),
                    lanes: Some(lanes()),
                }
                .into(),
            )
            .unwrap();
        let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
        assert_eq!(built, project);
        let cleared = project.apply_all(&project.clearing_actions()).unwrap();
        assert!(cleared.editing.groups().is_empty());
        // And through its description: made valid against its tracks.
        let parts = crate::Parts::from(project.clone());
        assert_eq!(ProjectState::from(parts), project);
    }

    /// Kick and Snare (tracks 1 and 2) in group G, each with takes "Take 1"
    /// and "Take 2" on lanes of their own ids (the snare's numbered apart),
    /// and an Overhead (3) outside it with the same takes.
    fn kit() -> ProjectState {
        let tracks = [
            track::Track::new(TrackId(1), "Kick"),
            track::Track::new(TrackId(2), "Snare"),
            track::Track::new(TrackId(3), "Overhead"),
        ];
        let mut project = ProjectState::from_parts(tracks, []);
        for (track, first) in [(1, 1), (2, 11), (3, 21)] {
            for take in 0..2 {
                let lane = Lane::new(LaneId(first + take), alloc::format!("Take {}", take + 1));
                let action = LaneAction {
                    owner: Owner::Track(TrackId(track)),
                    action: C::AddLane { lane, at: None },
                };
                project = project.apply(&ProjectAction::Lanes(action)).unwrap();
            }
        }
        let mut group = EditGroup::new(G, "Drums", Preset::plain());
        group.tracks = vec![GroupTrack::new(TrackId(1), []), GroupTrack::new(TrackId(2), [])];
        project.apply(&E::AddEditGroup { group }.into()).unwrap()
    }

    fn done(project: &ProjectState, actions: &[LaneAction]) -> ProjectState {
        let actions: vec::Vec<ProjectAction> = actions.iter().cloned().map(ProjectAction::Lanes).collect();
        project.apply_all(&actions).unwrap()
    }

    /// The kit with what each mic recorded: `(id, track, lane, start, end,
    /// pass)`.
    fn recorded(items: &[(u64, u64, u64, f64, f64, Option<u64>)]) -> ProjectState {
        let mut project = kit();
        for &(id, track, lane, start, end, pass) in items {
            let mut item = item::Item::new(item::ItemId(id), TrackId(track), "audio", start, end - start);
            item.lane = Some(LaneId(lane));
            if let Some(pass) = pass {
                recording::PassId(item::ItemId(pass)).stamp(&mut item);
            }
            project = project.apply(&item::ItemAction::AddItem { item }.into()).unwrap();
        }
        project
    }

    fn punch(from: f64, to: f64, lane: u64) -> [C; 3] {
        use comping::{Area, CompId};
        [
            C::CreateComp {
                id: CompId(1),
                name: "Punch".into(),
            },
            C::SetActiveComp { id: Some(CompId(1)) },
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(from, to, LaneId(lane)),
            },
        ]
    }

    /// `(start, end, lane)` of the comp the snare plays.
    fn on_the_snare(project: &ProjectState) -> vec::Vec<(f64, f64, u64)> {
        let snare = project.comping(Owner::Track(TrackId(2)));
        let comp = snare.active_comp().map(|comp| comp.areas.clone()).unwrap_or_default();
        comp.iter().map(|area| (area.start, area.end, area.lane.0)).collect()
    }

    #[test]
    fn a_pass_is_found_on_another_mic_by_its_id_whatever_its_lane_is_called() {
        // The snare's lanes are the other way round, and one is renamed.
        let mut kit = recorded(&[
            (1, 1, 1, 0.0, 4.0, Some(1)),
            (2, 1, 2, 0.0, 4.0, Some(2)),
            (3, 2, 12, 0.0, 4.0, Some(1)),
            (4, 2, 11, 0.0, 4.0, Some(2)),
        ]);
        let rename = LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: C::RenameLane {
                id: LaneId(11),
                name: "The good one".into(),
            },
        };
        kit = done(&kit, &[rename]);
        let comped = done(&kit, &kit.comped_across_group(TrackId(1), &punch(1.0, 3.0, 2)).unwrap());
        assert_eq!(on_the_snare(&comped), [(1.0, 3.0, 11)]);
    }

    #[test]
    fn a_lane_used_again_is_another_pass_there() {
        // Pass 5 went on the kick's first lane again, and on the snare's second.
        let kit = recorded(&[
            (1, 1, 1, 0.0, 4.0, Some(1)),
            (2, 2, 11, 0.0, 4.0, Some(1)),
            (5, 1, 1, 4.0, 8.0, Some(5)),
            (6, 2, 12, 4.0, 8.0, Some(5)),
            (7, 2, 11, 4.0, 8.0, Some(9)),
        ]);
        let comped = |from, to| {
            let actions = kit.comped_across_group(TrackId(1), &punch(from, to, 1)).unwrap();
            on_the_snare(&done(&kit, &actions))
        };
        assert_eq!(comped(5.0, 7.0), [(5.0, 7.0, 12)], "not the pass its own first lane has there");
        assert_eq!(comped(2.0, 6.0), [(2.0, 4.0, 11), (4.0, 6.0, 12)], "each pass from where it is");
    }

    #[test]
    fn a_mic_that_recorded_nothing_of_a_take_keeps_what_it_plays() {
        let kit = recorded(&[(1, 1, 1, 0.0, 4.0, None), (2, 1, 2, 0.0, 4.0, None), (3, 2, 11, 0.0, 4.0, None)]);
        let comped = done(&kit, &kit.comped_across_group(TrackId(1), &punch(1.0, 3.0, 2)).unwrap());
        assert_eq!(
            comped.comping(Owner::Track(TrackId(2))),
            kit.comping(Owner::Track(TrackId(2))),
            "its second lane is empty there"
        );
        // By name for an older recording, and for one of each.
        for (own, theirs) in [(None, None), (Some(1), None), (None, Some(1))] {
            let kit = recorded(&[(1, 1, 1, 0.0, 4.0, own), (3, 2, 11, 0.0, 4.0, theirs)]);
            let comped = done(&kit, &kit.comped_across_group(TrackId(1), &punch(1.0, 3.0, 1)).unwrap());
            assert_eq!(on_the_snare(&comped), [(1.0, 3.0, 11)]);
        }
    }

    #[test]
    fn a_media_edit_link_punches_the_matching_take_on_the_other_track() {
        use comping::{Area, CompId};
        use group::{Group, GroupId, Groups, Member, Role};
        let mut pair = kit();
        pair.editing = Default::default();
        let mut group = Group::new("Amp and DI");
        group.members.insert(TrackId(1), Member::new(Role::Both));
        group.members.insert(TrackId(2), Member::new(Role::Both));
        pair.groups = Groups::from_parts([(GroupId(1), group)], true, &pair.tracks);
        let swipe = [
            C::CreateComp {
                id: CompId(1),
                name: "Punch".into(),
            },
            C::SetActiveComp { id: Some(CompId(1)) },
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(1.0, 3.0, LaneId(2)),
            },
        ];
        let result = done(&pair, &pair.comped_across_group(TrackId(1), &swipe).unwrap());
        let di = result.comping(Owner::Track(TrackId(2)));
        assert_eq!(di.comps()[0].areas, [Area::new(1.0, 3.0, LaneId(12))]);
        pair.groups.ganging = false;
        assert_eq!(pair.comped_across_group(TrackId(1), &swipe).unwrap().len(), swipe.len());
    }

    #[test]
    fn a_swipe_on_one_track_of_a_group_comps_every_track_of_it_from_the_same_take() {
        use comping::{Area, Choice, CompId};
        let kit = kit();
        let swipe = [
            C::CreateComp {
                id: CompId(1),
                name: "Comp".into(),
            },
            C::SetActiveComp { id: Some(CompId(1)) },
            C::AddCompArea {
                comp: CompId(1),
                area: Area {
                    fade_in: 0.01,
                    fade_out: 0.02,
                    ..Area::new(1.0, 3.0, LaneId(2))
                },
            },
        ];
        let comped = done(&kit, &kit.comped_across_group(TrackId(1), &swipe).unwrap());
        let snare = comped.comping(Owner::Track(TrackId(2)));
        let Some(Choice::Comp(id)) = snare.active() else {
            panic!("the snare plays its comp: {:?}", snare.active())
        };
        let comp = snare.comp(id).unwrap();
        assert_eq!(comp.name, "Comp");
        let area = Area {
            fade_in: 0.01,
            fade_out: 0.02,
            ..Area::new(1.0, 3.0, LaneId(12))
        };
        assert_eq!(comp.areas, [area], "the same times and fades, from its own Take 2");
        assert!(
            comped.comping(Owner::Track(TrackId(3))).comps().is_empty(),
            "the overhead isn't in the group"
        );
        // An edge moved on the snare: the kick's area moves with it.
        let moved = comped
            .comped_across_group(
                TrackId(2),
                &[C::MoveCompAreaEdge {
                    comp: id,
                    index: 0,
                    edge: comping::Edge::End,
                    to: 2.5,
                }],
            )
            .unwrap();
        let moved = done(&comped, &moved);
        let kick = moved.comping(Owner::Track(TrackId(1)));
        assert_eq!(kick.comp(CompId(1)).unwrap().areas[0].end, 2.5);
        assert_eq!(kick.comp(CompId(1)).unwrap().areas[0].lane, LaneId(2));
    }

    /// The kit with a comp "Comp" on the kick (1) and the snare (2) of these
    /// areas, each `(start, end, take)`; the snare plays its Take 2.
    fn comped(kick: &[(f64, f64, u64)], snare: &[(f64, f64, u64)]) -> ProjectState {
        use comping::{Area, CompId};
        let mut actions = vec::Vec::new();
        for (track, comp, first, areas) in [(1, CompId(1), 0, kick), (2, CompId(5), 10, snare)] {
            let on = |action| LaneAction {
                owner: Owner::Track(TrackId(track)),
                action,
            };
            actions.push(on(C::CreateComp {
                id: comp,
                name: "Comp".into(),
            }));
            actions.extend(areas.iter().map(|(start, end, take)| {
                on(C::AddCompArea {
                    comp,
                    area: Area::new(*start, *end, LaneId(first + take)),
                })
            }));
        }
        actions.push(LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: C::PlayLane { lane: LaneId(12) },
        });
        done(&kit(), &actions)
    }

    /// `action` on the kick's comp, across the group: the snare's areas after
    /// it, each `(start, end, take)`, and what it plays.
    fn snare_after(kit: &ProjectState, action: C) -> (vec::Vec<(f64, f64, u64)>, Option<comping::Choice>) {
        let after = done(kit, &kit.comped_across_group(TrackId(1), &[action]).unwrap());
        let snare = after.comping(Owner::Track(TrackId(2)));
        (
            snare
                .comp(comping::CompId(5))
                .unwrap()
                .areas
                .iter()
                .map(|area| (area.start, area.end, area.lane.0 - 10))
                .collect(),
            snare.active(),
        )
    }

    /// Only what's swiped is the group's: the pieces a swipe leaves of an old
    /// area on the first track are no gesture, and what another track had
    /// there and elsewhere stays its own.
    #[test]
    fn a_swipe_is_only_itself_on_a_track_comped_otherwise() {
        use comping::{Area, Choice, CompId};
        let swipe = |start, end, take| C::AddCompArea {
            comp: CompId(1),
            area: Area::new(start, end, LaneId(take)),
        };
        let kit = comped(&[(0.0, 10.0, 1), (20.0, 24.0, 2)], &[(0.0, 10.0, 2), (20.0, 22.0, 1)]);
        let (areas, plays) = snare_after(&kit, swipe(4.0, 6.0, 1));
        assert_eq!(areas, [(0.0, 4.0, 2), (4.0, 6.0, 1), (6.0, 10.0, 2), (20.0, 22.0, 1)]);
        assert_eq!(
            plays,
            Some(Choice::Lane(LaneId(12))),
            "the gesture chose nothing: it plays what it played"
        );
        // The kick swiped as it already is: the snare comes along all the same.
        let (areas, _) = snare_after(&kit, swipe(0.0, 10.0, 1));
        assert_eq!(areas, [(0.0, 10.0, 1), (20.0, 22.0, 1)]);
        // Only chosen: nothing else is touched.
        let (areas, plays) = snare_after(&kit, C::SetActiveComp { id: Some(CompId(1)) });
        assert_eq!(
            (areas, plays),
            (vec![(0.0, 10.0, 2), (20.0, 22.0, 1)], Some(Choice::Comp(CompId(5))))
        );
    }

    /// Every other gesture on an area, on a track with the same areas and on
    /// one whose areas differ there.
    #[test]
    fn an_areas_gestures_find_the_other_tracks_area_by_its_times() {
        use comping::{CompId, Edge};
        let comp = CompId(1);
        let same = comped(&[(0.0, 2.0, 1), (2.0, 4.0, 2)], &[(0.0, 2.0, 1), (2.0, 4.0, 2)]);
        let apart = comped(&[(0.0, 2.0, 1), (2.0, 4.0, 2)], &[(1.0, 3.0, 1), (3.0, 6.0, 2)]);
        let swap = || C::SwapCompArea {
            comp,
            index: 1,
            back: false,
        };
        assert_eq!(snare_after(&same, swap()).0, [(0.0, 2.0, 1), (2.0, 4.0, 1)]);
        assert_eq!(
            snare_after(&apart, swap()).0,
            [(1.0, 2.0, 1), (2.0, 4.0, 1), (4.0, 6.0, 2)],
            "that stretch from that take"
        );
        let remove = || C::RemoveCompArea { comp, index: 1 };
        assert_eq!(snare_after(&same, remove()).0, [(0.0, 2.0, 1)]);
        assert_eq!(snare_after(&apart, remove()).0, [(1.0, 2.0, 1), (4.0, 6.0, 2)], "that stretch out");
        let edge = || C::MoveCompAreaEdge {
            comp,
            index: 0,
            edge: Edge::End,
            to: 1.5,
        };
        assert_eq!(snare_after(&same, edge()).0, [(0.0, 1.5, 1), (1.5, 4.0, 2)]);
        assert_eq!(
            snare_after(&apart, edge()).0,
            [(1.0, 3.0, 1), (3.0, 6.0, 2)],
            "it has no edge there"
        );
        let split = || C::SplitCompArea { comp, index: 1, at: 2.5 };
        assert_eq!(snare_after(&same, split()).0, [(0.0, 2.0, 1), (2.0, 2.5, 2), (2.5, 4.0, 2)]);
        assert_eq!(
            snare_after(&apart, split()).0,
            [(1.0, 2.5, 1), (2.5, 3.0, 1), (3.0, 6.0, 2)],
            "cut at the same time"
        );
        assert_eq!(snare_after(&same, C::ClearComp { id: comp }).0, []);
        assert_eq!(
            snare_after(
                &apart,
                C::CompWholeLane {
                    comp,
                    lane: LaneId(2),
                    start: 0.0,
                    end: 8.0
                }
            )
            .0,
            [(0.0, 8.0, 2)]
        );
        // Cut and joined again across the group: back as it was.
        let cut = done(&same, &same.comped_across_group(TrackId(1), &[split()]).unwrap());
        assert_eq!(
            snare_after(&cut, C::JoinCompAreas { comp, index: 1 }).0,
            [(0.0, 2.0, 1), (2.0, 4.0, 2)]
        );
        let faded = done(
            &same,
            &same
                .comped_across_group(
                    TrackId(1),
                    &[C::SetCompAreaFades {
                        comp,
                        index: 1,
                        fade_in: 0.1,
                        fade_out: 0.2,
                    }],
                )
                .unwrap(),
        );
        let snare = faded.comping(Owner::Track(TrackId(2)));
        let area = snare.comp(CompId(5)).unwrap().areas[1];
        assert_eq!((area.fade_in, area.fade_out), (0.1, 0.2));
    }

    /// A track of the group with no comp of the name gets the whole comp, and
    /// plays it only when the track the gesture is on plays it.
    #[test]
    fn a_track_new_to_the_comp_gets_all_of_it_and_plays_it_if_the_first_does() {
        use comping::{Area, Choice, CompId};
        let on = |action| LaneAction {
            owner: Owner::Track(TrackId(1)),
            action,
        };
        let comp = CompId(1);
        let playing = done(
            &kit(),
            &[
                on(C::CreateComp {
                    id: comp,
                    name: "Comp".into(),
                }),
                on(C::AddCompArea {
                    comp,
                    area: Area {
                        fade_out: 0.1,
                        ..Area::new(0.0, 2.0, LaneId(1))
                    },
                }),
                on(C::AddCompArea {
                    comp,
                    area: Area {
                        fade_in: 0.1,
                        ..Area::new(2.0, 4.0, LaneId(2))
                    },
                }),
            ],
        );
        let idle = done(&playing, &[on(C::PlayLane { lane: LaneId(1) })]);
        for (kit, plays) in [(playing, Some(Choice::Comp(CompId(1)))), (idle, None)] {
            let split = done(
                &kit,
                &kit.comped_across_group(TrackId(1), &[C::SplitCompArea { comp, index: 1, at: 3.0 }])
                    .unwrap(),
            );
            let theirs = split.comping(Owner::Track(TrackId(2)));
            let areas = [
                Area {
                    fade_out: 0.1,
                    ..Area::new(0.0, 2.0, LaneId(11))
                },
                Area {
                    fade_in: 0.1,
                    ..Area::new(2.0, 3.0, LaneId(12))
                },
                Area::new(3.0, 4.0, LaneId(12)),
            ];
            assert_eq!(theirs.comp(CompId(1)).unwrap().areas, areas);
            assert_eq!(theirs.active(), plays);
        }
    }

    /// The snare has no Take 2 (it is named something else): the gesture
    /// leaves it as it plays, and where a later one takes from a take it has,
    /// it follows, playing what it played wherever it can't.
    #[test]
    fn a_track_of_the_group_without_the_take_keeps_what_it_plays_there_and_one_outside_a_group_comps_alone() {
        use comping::{Area, Choice, CompId};
        let mut kit = kit();
        let rename = LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: C::RenameLane {
                id: LaneId(12),
                name: "Spare".into(),
            },
        };
        kit = kit.apply(&ProjectAction::Lanes(rename)).unwrap();
        let swipe = [
            C::CreateComp {
                id: CompId(1),
                name: "Comp".into(),
            },
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(0.0, 1.0, LaneId(2)),
            },
        ];
        let swiped = done(&kit, &kit.comped_across_group(TrackId(1), &swipe).unwrap());
        let snare = |project: &ProjectState| project.comping(Owner::Track(TrackId(2)));
        assert_eq!(snare(&swiped), snare(&kit), "left alone");
        let plays = LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: C::PlayLane { lane: LaneId(12) },
        };
        let swiped = done(&swiped, &[plays]);
        let more = [C::AddCompArea {
            comp: CompId(1),
            area: Area::new(1.0, 3.0, LaneId(1)),
        }];
        let more = done(&swiped, &swiped.comped_across_group(TrackId(1), &more).unwrap());
        let snare = snare(&more);
        let comp = snare.comps().iter().find(|comp| comp.name == "Comp").expect("the snare's");
        assert_eq!(comp.areas, [Area::new(0.0, 1.0, LaneId(12)), Area::new(1.0, 3.0, LaneId(11))]);
        assert_eq!(snare.active(), Some(Choice::Comp(comp.id)));
        let alone = [
            C::CreateComp {
                id: CompId(1),
                name: "Comp".into(),
            },
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(0.0, 1.0, LaneId(22)),
            },
        ];
        let actions = kit.comped_across_group(TrackId(3), &alone).unwrap();
        assert!(actions.iter().all(|action| action.owner == Owner::Track(TrackId(3))), "{actions:?}");
    }
}

mod lighting {
    extern crate std;
    use std::{string::String, vec};

    use fixture::{Attribute, ChannelMap, Fixture, FixtureAction as F, FixtureType};
    use patch::{DmxAddress, Group, PatchAction as P, PatchError};
    use show::{Cue, CueId, CueList, CueListId, Json, ShowAction as S};

    use crate::{Parts, ProjectError, ProjectState};

    fn par(chan: u32) -> Fixture {
        Fixture {
            chan,
            fixture_type: "Par".into(),
            mode: "7ch".into(),
            name: String::new(),
        }
    }

    /// A par type; pars 1 at 1.1 and 2 at 1.4 (a conflict, forced) in group
    /// "Front"; a show with list 1 holding cues 1 and 2 (both numbered 1).
    fn lit() -> ProjectState {
        let par_type = FixtureType::new("Par", "7ch", ChannelMap::new(7, vec![(0, Attribute::Dimmer)]));
        let mut list = CueList::new(CueListId(1), "Song");
        list.wrap = true;
        list.triggers = vec![Json("{}".into())];
        let numbered = |id| Cue {
            number: Some(1.0),
            ..Cue::new(CueId(id), "look")
        };
        let mut actions: vec::Vec<crate::ProjectAction> = vec![
            F::AddType { fixture_type: par_type }.into(),
            P::SetVenue { venue: "norco".into() }.into(),
        ];
        for (chan, start) in [(1, 1), (2, 4)] {
            actions.push(
                P::AddFixture {
                    fixture: par(chan),
                    address: Some(DmxAddress {
                        universe: 1,
                        start_channel: start,
                    }),
                    force: true,
                }
                .into(),
            );
        }
        actions.push(
            P::SetGel {
                chan: 2,
                gel: "R02".into(),
            }
            .into(),
        );
        actions.push(
            P::AddFixtureGroup {
                group: Group {
                    name: "Front".into(),
                    chans: vec![2, 1],
                },
            }
            .into(),
        );
        actions.push(S::RenameShow { name: "Tour".into() }.into());
        actions.extend(crate::list_building_actions(&CueList {
            cues: vec![numbered(1), numbered(2)],
            ..list
        }));
        ProjectState::default().apply_all(&actions).unwrap()
    }

    #[test]
    fn a_fixture_type_in_use_stays() {
        let project = lit();
        assert_eq!(
            project.apply(&F::RemoveType { name: "par".into() }.into()),
            Err(ProjectError::Patch(PatchError::TypeInUse {
                name: "Par".into(),
                chan: 1
            }))
        );
        let unpatched = project
            .apply_all(&[P::RemoveFixture { chan: 1 }.into(), P::RemoveFixture { chan: 2 }.into()])
            .unwrap();
        assert!(unpatched.apply(&F::RemoveType { name: "par".into() }.into()).is_ok());
        assert!(unpatched.patch.groups()[0].chans.is_empty(), "a removed fixture leaves its group");
    }

    #[test]
    fn lighting_is_built_and_cleared_with_the_project() {
        let project = lit();
        assert_eq!(project.patch.conflicts(&project.fixtures).len(), 1);
        let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
        assert_eq!(built, project);
        let cleared = project.apply_all(&project.clearing_actions()).unwrap();
        assert_eq!((cleared.fixtures, cleared.patch, cleared.show), Default::default());
        let parts = Parts::from(project.clone());
        assert_eq!(ProjectState::from(parts), project);
    }

    #[test]
    fn a_description_is_kept_as_each_contract_keeps_it() {
        let mut parts = Parts::from(lit());
        let mut again = parts.show.lists[0].clone();
        again.name = "again".into();
        parts.show.lists.push(again);
        let project = ProjectState::from(parts);
        assert_eq!(project.show.lists.len(), 1, "the second list 1 is left out");
        assert_eq!(project, lit());
    }
}

mod the_rest {
    use item::{Item, ItemAction, ItemId};
    use marker::{MarkId, TrackMarkAction as T, TrackMarker};
    use render_ahead::LiveTrackAction;
    use song_key::{Key, KeyChange, SongKeyAction as K};
    use track::{Track, TrackAction, TrackError, TrackId};
    use vocal_leveling::{LeveledItem, LevelerAction as L, Stages};

    use crate::{CompHoldsAction, Parts, ProjectError, ProjectState};

    /// Drums (1) and Bass (2), an item on each; a marker on Bass, Bass
    /// leveled and live, comp holds on Drums, the song in C.
    fn song() -> ProjectState {
        let project = ProjectState::from_parts(
            [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
            [
                Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0),
                Item::new(ItemId(2), TrackId(2), "audio", 0.0, 1.0),
            ],
        );
        project
            .apply_all(&[
                T::AddTrackMarker {
                    track: TrackId(2),
                    marker: TrackMarker {
                        id: MarkId(1),
                        at: 1.0,
                        name: "in".into(),
                    },
                }
                .into(),
                L::SetLeveledItem {
                    track: TrackId(2),
                    leveled: LeveledItem {
                        item: ItemId(2),
                        origin: 0.0,
                        curves: Stages::default(),
                        bypass: Stages::default(),
                    },
                }
                .into(),
                LiveTrackAction::SetTrackRenderLive {
                    track: TrackId(2),
                    live: true,
                }
                .into(),
                CompHoldsAction {
                    group: TrackId(1),
                    action: comping::CompHoldAction::SetMainTake {
                        take: Some(comping::Take("1".into())),
                    },
                }
                .into(),
                K::SetKeyChange {
                    change: KeyChange {
                        at: 0.0,
                        key: Key {
                            root: 0,
                            minor: false,
                            sharps: false,
                        },
                    },
                }
                .into(),
            ])
            .unwrap()
    }

    #[test]
    fn what_hangs_on_a_track_goes_with_it_and_a_missing_one_is_refused() {
        let gone = song().apply(&TrackAction::RemoveTrack { id: TrackId(2) }.into()).unwrap();
        assert!(gone.track_marks.is_empty() && gone.levelers.tracks().count() == 0 && gone.live_tracks.tracks().count() == 0);
        let unleveled = song().apply(&ItemAction::RemoveItem { id: ItemId(2) }.into()).unwrap();
        assert!(
            unleveled.levelers.leveler(TrackId(2)).unwrap().items.is_empty(),
            "a removed item leaves its leveler"
        );
        let along = song()
            .apply_all(&[ItemAction::MoveItem {
                id: ItemId(2),
                track: TrackId(2),
                position: 5.0,
            }
            .into()])
            .unwrap();
        assert!(
            !along.levelers.leveler(TrackId(2)).unwrap().items.is_empty(),
            "moved along its track, still leveled"
        );
        let across = song()
            .apply_all(&[ItemAction::MoveItem {
                id: ItemId(2),
                track: TrackId(1),
                position: 5.0,
            }
            .into()])
            .unwrap();
        assert!(
            across.levelers.leveler(TrackId(2)).unwrap().items.is_empty(),
            "moved to another track, it leaves its leveler"
        );
        assert_eq!(
            song().apply(
                &LiveTrackAction::SetTrackRenderLive {
                    track: TrackId(9),
                    live: true
                }
                .into()
            ),
            Err(ProjectError::Track(TrackError::NoSuchTrack { id: TrackId(9) }))
        );
    }

    #[test]
    fn a_change_of_key_pitches_the_pitched_tracks_items_in_the_same_step() {
        let moved = song().apply(&K::ChangeSongKey { root: 2, sharps: false }.into()).unwrap();
        assert_eq!(moved.key.key().map(|key| key.root), Some(2));
        assert_eq!(moved.items.get(ItemId(2)).unwrap().pitch, 2.0, "the bass is pitched");
        assert_eq!(moved.items.get(ItemId(1)).unwrap().pitch, 0.0, "the drums are left alone");
    }

    #[test]
    fn the_rest_is_built_and_cleared_with_the_project() {
        let project = song();
        let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
        assert_eq!(built, project);
        let cleared = project.apply_all(&project.clearing_actions()).unwrap();
        assert!(cleared.track_marks.is_empty() && cleared.comp_holds.is_empty() && cleared.key.changes().is_empty());
        assert_eq!(ProjectState::from(Parts::from(project.clone())), project);
    }
}

mod take_envelopes {
    extern crate std;
    use std::vec;

    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use comping::LaneId;
    use curve::Point;
    use item::{Item, ItemAction, ItemId, Take};
    use track::{Track, TrackId};

    use crate::{ProjectError, ProjectRefusal, ProjectState};

    /// A kick item with two takes, on lanes 5 and 6.
    fn kick() -> ProjectState {
        let mut item = Item::new(ItemId(10), TrackId(1), "audio", 0.0, 4.0);
        item.takes = vec![
            Take::new(LaneId(5), 0.0, Default::default()),
            Take::new(LaneId(6), 0.0, Default::default()),
        ];
        ProjectState::from_parts([Track::new(TrackId(1), "Kick In")], [item])
    }

    #[test]
    fn a_take_has_a_volume_envelope_of_its_own_while_it_is_there() {
        let mut envelope = Envelope::new(
            EnvelopeId(1),
            Target::TakeVolume {
                item: ItemId(10),
                lane: LaneId(6),
            },
        );
        envelope.points = vec![Point::new(0.0, 0.5), Point::new(1.0, 1.0)];
        let leveled = kick()
            .apply(
                &AutomationAction::AddEnvelope {
                    envelope: envelope.clone(),
                }
                .into(),
            )
            .unwrap();
        // Kept as added, its points numbered from 1.
        envelope.point_ids = vec![automation::PointId(1), automation::PointId(2)];
        assert_eq!(leveled.automation.get(EnvelopeId(1)), Some(&envelope));
        let nowhere = Target::TakeVolume {
            item: ItemId(10),
            lane: LaneId(9),
        };
        assert_eq!(
            kick().apply(
                &AutomationAction::AddEnvelope {
                    envelope: Envelope::new(EnvelopeId(2), nowhere.clone())
                }
                .into()
            ),
            Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: nowhere.address() }))
        );
        let gone = leveled.apply(&ItemAction::RemoveItem { id: ItemId(10) }.into()).unwrap();
        assert!(
            gone.automation.get(EnvelopeId(1)).is_none(),
            "the take's envelope goes with its item"
        );
    }
}

mod effects_as_chains {
    extern crate std;
    use std::vec;

    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use effect_chains::BlockId;
    use effect_chains::old::{ChainSlots, EffectId, FxAction, Slot};
    use effect_chains::slots::flat_view;
    use effect_chains::{EffectsAction, EffectsError, Owner};
    use signal::{ChainAction as C, Layer, MAIN};
    use track::{Track, TrackAction, TrackId};

    use crate::{Parts, ProjectError, ProjectState};

    const T1: Owner = Owner::Track(TrackId(1));

    fn slot(n: u64) -> Slot {
        Slot::new(BlockId(n), EffectId::new("fts:eq"), "EQ")
    }

    /// A vocal with an EQ (7), as a description written with slots has it.
    fn vocal() -> ProjectState {
        let mut parts = Parts::from(ProjectState::from_parts([Track::new(TrackId(1), "Vocal")], []));
        parts.effects = vec![];
        parts.fx = vec![ChainSlots {
            chain: T1,
            slots: vec![slot(7)],
        }];
        ProjectState::from(parts)
    }

    #[test]
    fn a_description_written_with_slots_reads_as_chains_and_is_written_as_chains_only() {
        let project = vocal();
        assert_eq!(project.effects.block(7).map(|(owner, layer, _)| (owner, layer)), Some((T1, MAIN)));
        assert_eq!(
            flat_view(&project.effects).slot(BlockId(7)).map(|(owner, _)| owner),
            Some(T1),
            "seen as slots"
        );
        let parts = Parts::from(project.clone());
        assert_eq!(parts.effects.len(), 1, "written as chains");
        let json = serde_json::to_value(&parts).unwrap();
        assert!(json.get("fx").is_none(), "and only as chains: {json}");
        assert_eq!(ProjectState::from(parts), project);
    }

    #[test]
    fn a_description_saved_with_slots_only_opens_to_its_chains() {
        // A description as one written before chains kept it: no
        // `effects`, its slots under `fx`.
        let mut json = serde_json::to_value(Parts::from(ProjectState::from_parts([Track::new(TrackId(1), "Vocal")], []))).unwrap();
        json.as_object_mut().unwrap().remove("effects");
        json["fx"] = serde_json::json!([{"chain": {"track": 1}, "slots": [
            {"id": 7, "effect": "fts:eq", "name": "EQ", "params": [{"index": 2, "value": 0.25}]},
            {"id": 8, "effect": "clap:com.x.verb", "name": "Verb", "enabled": false, "wet": 0.5}
        ]}]);
        let opened = ProjectState::from(serde_json::from_value::<Parts>(json).expect("the old form reads"));
        let chain = opened.effects.chain(T1).expect("its chain");
        let blocks: std::vec::Vec<(&str, bool, f64)> = chain.lanes[0].blocks.iter().map(|b| (b.id.as_str(), b.bypass, b.wet)).collect();
        assert_eq!(blocks, [("7", false, 1.0), ("8", true, 0.5)]);
        assert_eq!(chain.lanes[0].blocks[0].params.get("2"), Some(&0.25));
        assert_eq!(
            opened,
            vocal()
                .apply(
                    &FxAction::AddEffect {
                        chain: T1,
                        slot: Slot {
                            enabled: false,
                            wet: 0.5,
                            ..Slot::new(BlockId(8), EffectId::new("clap:com.x.verb"), "Verb")
                        },
                        at: None
                    }
                    .into()
                )
                .unwrap()
                .apply(
                    &FxAction::SetParameter {
                        id: BlockId(7),
                        index: 2,
                        value: 0.25
                    }
                    .into()
                )
                .unwrap()
        );
    }

    #[test]
    fn an_old_slot_action_is_refused_as_before_and_runs_as_its_chain_change() {
        let bypassed = vocal()
            .apply(
                &FxAction::SetEffectEnabled {
                    id: BlockId(7),
                    enabled: false,
                }
                .into(),
            )
            .unwrap();
        assert!(bypassed.effects.block(7).unwrap().2.bypass);
        assert!(
            !flat_view(&bypassed.effects).slot(BlockId(7)).unwrap().1.enabled,
            "and seen as slots"
        );
        assert_eq!(
            vocal().apply(&FxAction::RemoveEffect { id: BlockId(9) }.into()),
            Err(ProjectError::Effects(EffectsError::NoSuchBlock { block: "9".into() }))
        );
        let by_chain = vocal()
            .apply(
                &EffectsAction {
                    owner: T1,
                    action: C::BypassBlock {
                        layer: MAIN.into(),
                        block: "7".into(),
                        bypass: true,
                    },
                }
                .into(),
            )
            .unwrap();
        assert_eq!(by_chain, bypassed, "the same edit either way");
    }

    #[test]
    fn a_layered_chain_is_the_projects_but_not_in_the_slot_view() {
        let layered = vocal()
            .apply(
                &EffectsAction {
                    owner: T1,
                    action: C::AddLayer {
                        layer: Layer {
                            name: "Parallel".into(),
                            ..Layer::default()
                        },
                        at: None,
                    },
                }
                .into(),
            )
            .unwrap();
        assert!(flat_view(&layered.effects).slot(BlockId(7)).is_none(), "slots can't hold layers");
        assert_eq!(layered.effects.chain(T1).map(|chain| chain.lanes.len()), Some(2));
        assert_eq!(
            layered.apply(
                &FxAction::AddEffect {
                    chain: Owner::Master,
                    slot: slot(7),
                    at: None
                }
                .into()
            ),
            Err(ProjectError::Effects(EffectsError::BlockExists { block: "7".into() })),
            "ids are the project's, layered chains included"
        );
        let envelope = Envelope::new(
            EnvelopeId(1),
            Target::Parameter {
                slot: BlockId(7),
                index: 3,
            },
        );
        assert!(
            layered.apply(&AutomationAction::AddEnvelope { envelope }.into()).is_ok(),
            "a block's parameter is a target"
        );
    }

    #[test]
    fn effects_are_built_cleared_and_go_with_their_track() {
        let project = vocal()
            .apply(
                &EffectsAction {
                    owner: Owner::Master,
                    action: C::AddBlock {
                        layer: MAIN.into(),
                        block: signal::Block::new("8", signal::BlockKind::Signal("gain".into())),
                        at: None,
                    },
                }
                .into(),
            )
            .unwrap();
        let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
        assert_eq!(built.effects, project.effects);
        let cleared = project.apply_all(&project.clearing_actions()).unwrap();
        assert!(cleared.effects.chains().is_empty());
        let gone = project.apply(&TrackAction::RemoveTrack { id: TrackId(1) }.into()).unwrap();
        assert_eq!(gone.effects.chain(T1), None);
        assert!(gone.effects.chain(Owner::Master).is_some());
    }
}

/// A batch as an import runs it: tracks, items on a beats track, edits,
/// a tempo change and edits that move nothing. Item edits pin only the
/// items they name and the rest pin none, so pinning every item again
/// afterwards (a track edit does) must move nothing; one at a time
/// (`apply`, each on a copy) builds the same project as the batch.
#[test]
fn a_batch_pins_what_one_action_at_a_time_pins() {
    use timebase::{Timebase, TimebaseAction};
    let mut batch: Vec<ProjectAction> = vec![
        TrackAction::AddTrack { track: track(1) }.into(),
        TrackAction::AddTrack { track: track(2) }.into(),
        TimebaseAction::SetTrackTimebase {
            track: TrackId(2),
            timebase: Some(Timebase::Beats),
        }
        .into(),
    ];
    for n in 0..40 {
        batch.push(
            ItemAction::AddItem {
                item: Item::new(ItemId(100 + n), TrackId(1 + n % 2), "audio", f64::from(n as u32) * 0.5, 0.4),
            }
            .into(),
        );
    }
    batch.extend([
        ProjectAction::from(ItemAction::MoveItem {
            id: ItemId(103),
            track: TrackId(2),
            position: 9.0,
        }),
        ItemAction::SplitItem {
            id: ItemId(105),
            at: 2.7,
            new_id: ItemId(200),
        }
        .into(),
        ItemAction::TrimItem {
            id: ItemId(107),
            start: 3.55,
            end: 3.8,
        }
        .into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint::new(4.0, 140.0),
        }
        .into(),
        ItemAction::MoveItem {
            id: ItemId(110),
            track: TrackId(2),
            position: 6.25,
        }
        .into(),
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }
        .into(),
        ItemAction::RemoveItem { id: ItemId(111) }.into(),
    ]);
    let batch_built = ProjectState::default().apply_all(&batch).expect("the batch");
    let one_at_a_time = batch
        .iter()
        .try_fold(ProjectState::default(), |project, action| project.apply(action))
        .expect("each action");
    assert_eq!(batch_built, one_at_a_time);
    let beats = batch_built
        .items
        .all()
        .iter()
        .filter(|item| item.track == TrackId(2) && item.beats.is_some())
        .count();
    assert!(beats > 10, "a beats track's items have beats: {beats}");
    let renamed = batch_built
        .apply(
            &TrackAction::RenameTrack {
                id: TrackId(1),
                name: "again".into(),
            }
            .into(),
        )
        .expect("a rename");
    assert_eq!(renamed.items, batch_built.items, "every item was pinned already");
}

/// An edit that moves no item leaves every item as it was, and a refused
/// item edit in a batch leaves the project it started from as it was.
#[test]
fn an_edit_that_moves_nothing_leaves_the_items_and_a_refusal_leaves_the_start() {
    let start = song();
    let muted = start
        .apply(
            &MixerAction::SetMute {
                id: TrackId(1).into(),
                muted: true,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(muted.items, start.items);
    let batch = [
        ProjectAction::from(ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 4.0,
        }),
        ItemAction::RemoveItem { id: ItemId(99) }.into(),
    ];
    assert!(start.apply_all(&batch).is_err());
    assert_eq!(
        start.items.get(ItemId(10)).map(|item| (item.track, item.position)),
        Some((TrackId(1), 1.0)),
        "the start is untouched"
    );
}

/// In place, as `apply` does it: an item edit and a refused one (the
/// project then exactly as it was, whatever the refusal had changed),
/// and an action of another kind.
#[test]
fn apply_mut_does_what_apply_does_and_a_refusal_changes_nothing() {
    let refused: Vec<ProjectAction> = vec![
        ItemAction::AddItem { item: item(10, 1) }.into(),
        ItemAction::AddItem { item: item(12, 9) }.into(),
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(9),
            position: 2.0,
        }
        .into(),
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: f64::NAN,
        }
        .into(),
        ItemAction::TrimItem {
            id: ItemId(10),
            start: 2.5,
            end: 2.0,
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 1.5,
            fade_out: 1.5,
        }
        .into(),
        ItemAction::SplitItem {
            id: ItemId(10),
            at: 9.0,
            new_id: ItemId(20),
        }
        .into(),
        ItemAction::SplitItem {
            id: ItemId(10),
            at: 2.0,
            new_id: ItemId(11),
        }
        .into(),
        ItemAction::RemoveItem { id: ItemId(99) }.into(),
        MixerAction::SetMute {
            id: TrackId(9).into(),
            muted: true,
        }
        .into(),
    ];
    for action in &refused {
        let mut project = song();
        let why = project.apply_mut(action).expect_err("refused");
        assert_eq!(song().apply(action), Err(why), "{action:?}: refused as apply refuses it");
        assert_eq!(project, song(), "{action:?}: the project is as it was");
    }
    let done: Vec<ProjectAction> = vec![
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 4.0,
        }
        .into(),
        ItemAction::SplitItem {
            id: ItemId(11),
            at: 2.0,
            new_id: ItemId(30),
        }
        .into(),
        ItemAction::AddItem { item: item(5, 2) }.into(),
        ItemAction::RemoveItem { id: ItemId(10) }.into(),
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }
        .into(),
    ];
    let mut project = song();
    let mut expected = song();
    for action in &done {
        project.apply_mut(action).expect("done");
        expected = expected.apply(action).expect("done");
        assert_eq!(project, expected, "{action:?}");
    }
}

/// A run of removals goes through the list once: the same project, or the
/// same refusal, as one at a time.
#[test]
fn a_run_of_removals_is_each_of_them() {
    let one_by_one = full()
        .apply(&ItemAction::RemoveItem { id: ItemId(10) }.into())
        .and_then(|p| p.apply(&ItemAction::RemoveItem { id: ItemId(11) }.into()))
        .unwrap();
    let run = [ItemId(10), ItemId(11)].map(|id| ProjectAction::from(ItemAction::RemoveItem { id }));
    assert_eq!(full().apply_all(&run).unwrap(), one_by_one);
    let twice = [ItemId(10), ItemId(10)].map(|id| ProjectAction::from(ItemAction::RemoveItem { id }));
    assert_eq!(full().apply_all(&twice), Err(item::ItemError::NoSuchItem { id: ItemId(10) }.into()));
}

/// An item's envelopes count from its start: cut there, each part keeps the
/// ride that was under its sound.
mod rides {
    use automation::{AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, EnvelopeTime, Pool, PoolId, Target};
    use comping::LaneId;
    use curve::Point;
    use item::{Item, ItemAction, ItemId, Take};
    use std::{vec, vec::Vec};
    use tempo_map::{TempoAction, TempoPoint};
    use track::{Track, TrackId};

    use super::*;

    /// 8 s at 2 s, its volume, its pan in beats (the tempo changing under
    /// it), and one of its takes' volume.
    fn ridden() -> ProjectState {
        let id = ItemId(10);
        let envelope = |n: u64, target: Target, points: &[(f64, f64)]| automation::Envelope {
            points: points.iter().map(|(at, value)| Point::new(*at, *value)).collect(),
            ..automation::Envelope::new(EnvelopeId(n), target)
        };
        let lane = lanes::Owner::Item(id);
        let mut actions: Vec<ProjectAction> = vec![
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(2.5, 90.0),
            }
            .into(),
            ProjectAction::Lanes(lanes::LaneAction {
                owner: lane,
                action: comping::CompingAction::AddLane {
                    lane: comping::Lane::new(LaneId(3), "1"),
                    at: None,
                },
            }),
        ];
        let rides = [
            envelope(1, Target::ItemVolume(id), &[(0.0, 0.0), (8.0, 1.0)]),
            automation::Envelope {
                time: EnvelopeTime::Beats,
                ..envelope(2, Target::ItemPan(id), &[(0.0, -1.0), (4.0, 0.0), (12.0, 1.0)])
            },
            envelope(3, Target::TakeVolume { item: id, lane: LaneId(3) }, &[(2.0, 1.0), (6.0, 0.5)]),
        ];
        actions.extend(rides.map(|envelope| AutomationAction::AddEnvelope { envelope }.into()));
        let item = Item {
            takes: vec![Take::new(LaneId(3), 0.0, item::KindData::new())],
            ..Item::new(id, TrackId(1), "audio", 2.0, 8.0)
        };
        ProjectState::from_parts([Track::new(TrackId(1), "Vox")], [item])
            .apply_all(&actions)
            .unwrap()
    }

    /// Every ride of `id` as heard at `t` in the song.
    fn heard(project: &ProjectState, id: u64, t: f64) -> Vec<f64> {
        let id = ItemId(id);
        let into = t - project.items.get(id).unwrap().position;
        [
            Target::ItemVolume(id),
            Target::ItemPan(id),
            Target::TakeVolume { item: id, lane: LaneId(3) },
        ]
        .iter()
        .map(|target| {
            let envelope = project.automation.on(&target.address()).unwrap_or_else(|| panic!("no {target:?}"));
            let points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
            curve::value_at(&points, into).unwrap()
        })
        .collect()
    }

    fn alike(now: &ProjectState, id: u64, before: &ProjectState, at: &[f64]) {
        for t in at {
            for (is, was) in heard(now, id, *t).into_iter().zip(heard(before, 10, *t)) {
                assert!((is - was).abs() < 1e-9, "item {id} at {t}: {is}, was {was}");
            }
        }
    }

    #[test]
    fn both_halves_of_a_split_keep_the_rides_under_them() {
        let before = ridden();
        let split = ItemAction::SplitItem {
            id: ItemId(10),
            at: 5.5,
            new_id: ItemId(11),
        };
        let after = before.apply(&split.into()).unwrap();
        alike(&after, 10, &before, &[2.0, 3.0, 4.4, 5.5]);
        alike(&after, 11, &before, &[5.5, 6.0, 7.3, 10.0]);
    }

    #[test]
    fn a_trim_leaves_the_rides_where_they_were_and_pulled_back_out_they_are_all_there() {
        let before = ridden();
        let trim = |state: &ProjectState, start: f64, end: f64| {
            state.apply(
                &ItemAction::TrimItem {
                    id: ItemId(10),
                    start,
                    end,
                }
                .into(),
            )
        };
        // Its end alone moves nothing.
        assert_eq!(trim(&before, 2.0, 7.0).unwrap().automation, before.automation);
        let inside = trim(&before, 4.5, 9.0).unwrap();
        alike(&inside, 10, &before, &[4.5, 5.0, 8.2, 9.0]);
        alike(&trim(&inside, 2.0, 10.0).unwrap(), 10, &before, &[2.0, 2.2, 3.7, 10.0]);
    }

    /// Every ride is heard over `now` where it was over `was`, both from
    /// their starts, `by` times as late.
    fn stretched(now: &ProjectState, was: &ProjectState, by: f64) {
        let starts = |project: &ProjectState| project.items.get(ItemId(10)).unwrap().position;
        for into in [0.0, 1.0, 2.4, 3.5, 8.0] {
            let is = heard(now, 10, starts(now) + into * by);
            for (is, was) in is.into_iter().zip(heard(was, 10, starts(was) + into)) {
                assert!((is - was).abs() < 1e-9, "at {into}: {is}, was {was}");
            }
        }
    }

    #[test]
    fn an_item_played_at_another_rate_takes_its_rides_with_it() {
        let pool = Pool {
            id: PoolId(1),
            length: 1.0,
            points: vec![Point::new(0.0, 1.0), Point::new(1.0, 0.2)],
        };
        let before = ridden()
            .apply_all(&[
                AutomationItemAction::AddPool { pool }.into(),
                AutomationItemAction::AddAutomationItem {
                    item: AutomationItem::new(AutomationItemId(1), EnvelopeId(1), PoolId(1), 2.0, 1.0),
                }
                .into(),
            ])
            .unwrap();
        let id = ItemId(10);
        let slower = before.apply(&ItemAction::SetRate { id, rate: 0.5 }.into()).unwrap();
        assert_eq!(slower.items.get(id).unwrap().length, 16.0);
        stretched(&slower, &before, 2.0);
        let placed = slower.automation_items.items()[0];
        assert_eq!((placed.at, placed.length, placed.rate), (4.0, 2.0, 0.5));
    }

    /// An item on beats is stretched by the tempo, and its rides with it,
    /// once: those in beats follow the tempo by themselves.
    #[test]
    fn an_item_the_tempo_stretches_takes_its_rides_with_it() {
        let id = ItemId(10);
        let before = ridden()
            .apply_all(&[
                TempoAction::RemoveTempoPoint { index: 0 }.into(),
                TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats }.into(),
            ])
            .unwrap();
        let slower = before.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
        assert_eq!(slower.items.get(id).unwrap().length, 16.0);
        stretched(&slower, &before, 2.0);
        let back = slower.apply(&TempoAction::SetSongTempo { bpm: 120.0 }.into()).unwrap();
        assert_eq!(back, before, "and back again");
        // On its beat only, it is as long as it was, and so are they.
        let position = TimebaseAction::SetProjectTimebase {
            timebase: Timebase::BeatsPosition,
        };
        let before = before.apply(&position.into()).unwrap();
        let moved = before.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
        let volume = |project: &ProjectState| project.automation.get(EnvelopeId(1)).unwrap().points.clone();
        assert_eq!(volume(&moved), volume(&before));
    }

    #[test]
    fn automation_items_on_a_ride_go_with_it() {
        let pool = Pool {
            id: PoolId(1),
            length: 1.0,
            points: vec![Point::new(0.0, 1.0), Point::new(1.0, 0.2)],
        };
        let before = ridden()
            .apply_all(&[
                AutomationItemAction::AddPool { pool }.into(),
                AutomationItemAction::AddAutomationItem {
                    item: AutomationItem::new(AutomationItemId(1), EnvelopeId(1), PoolId(1), 4.0, 1.0),
                }
                .into(),
            ])
            .unwrap();
        let id = ItemId(10);
        let trimmed = before.apply(&ItemAction::TrimItem { id, start: 4.0, end: 10.0 }.into()).unwrap();
        alike(&trimmed, 10, &before, &[4.0, 6.1, 6.9, 8.0]);
        assert_eq!(trimmed.automation_items.items()[0].at, 2.0);
        let split = ItemAction::SplitItem {
            id,
            at: 6.5,
            new_id: ItemId(11),
        };
        alike(&before.apply(&split.into()).unwrap(), 11, &before, &[6.5, 6.9, 7.5]);
    }
}

/// Notes from 1 to 9 s, a beat a beat, in a song at 120 that goes to 60 at 5 s.
fn notes_through_a_slower_part() -> ProjectState {
    let mut notes = item(10, 1);
    (notes.length, notes.ruler) = (8.0, timebase::Ruler::Project);
    ProjectState::from_parts([track(1), track(2)], [])
        .apply_all(&[
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(0.0, 120.0),
            }
            .into(),
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(5.0, 60.0),
            }
            .into(),
            TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats }.into(),
            ItemAction::AddItem { item: notes }.into(),
        ])
        .unwrap()
}

/// The beat of its content that plays at `at` seconds, from whichever item is there.
fn beat_heard(project: &ProjectState, at: f64) -> f64 {
    let item = project
        .items
        .all()
        .iter()
        .find(|item| (item.position..item.end()).contains(&at))
        .expect("an item there");
    let placed = item.placed(project.timebases.resolve(item.timebase, item.track));
    placed
        .content_beats_at(&project.tempo, time::Seconds(at))
        .expect("counted in beats")
        .0
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn notes_cut_after_a_tempo_change_play_on_as_they_did() {
    let whole = notes_through_a_slower_part();
    let split = |project: &ProjectState, at, new_id| {
        let split = ItemAction::SplitItem {
            id: ItemId(10),
            at,
            new_id: ItemId(new_id),
        };
        project.apply(&split.into()).unwrap()
    };
    let cut = split(&split(&whole, 7.0, 20), 3.0, 21);
    for at in [1.5, 3.5, 4.5, 6.5, 7.5, 8.5] {
        assert!(same(beat_heard(&cut, at), beat_heard(&whole, at)), "at {at}");
    }

    let trim = |project: &ProjectState, start| {
        project.apply(
            &ItemAction::TrimItem {
                id: ItemId(10),
                start,
                end: 9.0,
            }
            .into(),
        )
    };
    let trimmed = trim(&whole, 6.0).unwrap();
    assert!(same(beat_heard(&trimmed, 8.0), beat_heard(&whole, 8.0)));
    // Pulled out again it's all there, and no further than it goes.
    let back = trim(&trimmed, 1.0).unwrap();
    assert!(same(beat_heard(&back, 2.0), beat_heard(&whole, 2.0)));
    assert!(same(back.items.get(ItemId(10)).unwrap().offset, 0.0));
    let too_far = trim(&trimmed, 0.5);
    assert_eq!(too_far, Err(ProjectError::Item(ItemError::BeforeItsContent { id: ItemId(10) })));
}

/// The other way: a slow part first, whose beats are more seconds than the
/// offset is where the piece starts.
#[test]
fn notes_cut_in_a_faster_part_are_pulled_out_again() {
    let whole = notes_through_a_slower_part()
        .apply_all(&[
            TempoAction::SetTempoAt { at: 0.0, bpm: 60.0 }.into(),
            TempoAction::SetTempoAt { at: 10.0, bpm: 120.0 }.into(),
        ])
        .unwrap();
    let item = whole.items.get(ItemId(10)).unwrap().clone();
    let trim = |project: &ProjectState, start| {
        let trim = ItemAction::TrimItem {
            id: item.id,
            start,
            end: item.end(),
        };
        project.apply(&trim.into()).unwrap()
    };
    let near_its_end = item.end() - 0.25;
    let trimmed = trim(&whole, item.end() - 0.5);
    assert!(same(beat_heard(&trimmed, near_its_end), beat_heard(&whole, near_its_end)));
    let back = trim(&trimmed, item.position);
    assert!(same(beat_heard(&back, near_its_end), beat_heard(&whole, near_its_end)));
}

#[test]
fn cut_notes_keep_their_place_through_a_tempo_change_and_a_move() {
    let split = ItemAction::SplitItem {
        id: ItemId(10),
        at: 7.0,
        new_id: ItemId(20),
    };
    let cut = notes_through_a_slower_part().apply(&split.into()).unwrap();
    let first_beat = beat_heard(&cut, 7.0);
    let start = |project: &ProjectState, id: u64| project.items.get(ItemId(id)).unwrap().position;

    // The song made slower: the piece still starts with the same note.
    let slower = TempoAction::SetTempoAt { at: 5.0, bpm: 45.0 };
    let slower = cut.apply(&slower.into()).unwrap();
    assert!(start(&slower, 20) > 7.1);
    assert!(same(beat_heard(&slower, start(&slower, 20)), first_beat));

    // Moved to the part at 120, and copied there.
    let moved = ItemAction::MoveItem {
        id: ItemId(20),
        track: TrackId(2),
        position: 0.25,
    };
    let moved = cut.apply(&moved.into()).unwrap();
    assert!(same(beat_heard(&moved, 0.25), first_beat));
    let copied = ItemAction::PlaceItem {
        id: ItemId(20),
        track: TrackId(2),
        position: 0.25,
        copy: Some(ItemId(21)),
    };
    let copied = cut.apply(&copied.into()).unwrap();
    assert!(same(beat_heard(&copied, 0.25), first_beat));
    // And back again it's what it was.
    let back = ItemAction::MoveItem {
        id: ItemId(20),
        track: TrackId(1),
        position: 7.0,
    };
    let (back, was) = (moved.apply(&back.into()).unwrap(), &cut);
    assert!(same(
        back.items.get(ItemId(20)).unwrap().offset,
        was.items.get(ItemId(20)).unwrap().offset
    ));
}

/// A MIDI item's own takes: what a comp plays of them goes on through a cut
/// and a slower song, as its notes do.
#[test]
fn a_comp_of_an_items_own_takes_stays_on_its_notes() {
    use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
    let mut project = notes_through_a_slower_part();
    let area = Area::new(6.0, 7.0, LaneId(1));
    let comp = Comp {
        areas: vec![area],
        ..Comp::new(CompId(1), "Comp")
    };
    let takes = Comping::from_parts([Lane::new(LaneId(1), "1")], None, [comp], Some(Choice::Comp(CompId(1))));
    project.compings.set(Owner::Item(ItemId(10)), takes);
    let heard = |project: &ProjectState, id: u64| {
        let item = project.items.get(ItemId(id)).unwrap();
        let area = project.compings.get(Owner::Item(ItemId(id))).unwrap().comps()[0].areas[0];
        (item.timeline_time(area.start), item.timeline_time(area.end))
    };
    assert_eq!(heard(&project, 10), (7.0, 8.0));
    let split = ItemAction::SplitItem {
        id: ItemId(10),
        at: 6.5,
        new_id: ItemId(20),
    };
    let cut = project.apply(&split.into()).unwrap();
    let (start, end) = heard(&cut, 20);
    assert!(same(start, 7.0) && same(end, 8.0), "{start} to {end}");
}

#[test]
fn an_items_edge_goes_out_as_far_as_its_notes_do() {
    let whole = notes_through_a_slower_part();
    let trim = ItemAction::TrimItem {
        id: ItemId(10),
        start: 7.0,
        end: 9.0,
    };
    let cut = whole.apply(&trim.into()).unwrap();
    let (before, _) = cut.in_beats().room(cut.items.get(ItemId(10)).unwrap());
    assert!(same(before, 6.0), "{before}");
}

/// At one tempo a cut is the seconds it was cut at, to the last bit.
#[test]
fn notes_cut_where_the_tempo_stays_are_cut_by_the_second() {
    let mut notes = item(10, 1);
    (notes.length, notes.ruler) = (8.0, timebase::Ruler::Project);
    let split = ItemAction::SplitItem {
        id: ItemId(10),
        at: 3.5,
        new_id: ItemId(20),
    };
    let cut = ProjectState::from_parts([track(1)], [])
        .apply_all(&[
            TempoAction::SetSongTempo { bpm: 100.0 }.into(),
            ItemAction::AddItem { item: notes }.into(),
            split.into(),
        ])
        .unwrap();
    assert_eq!(cut.items.get(ItemId(20)).unwrap().offset, 2.5);
}

/// The chart as written in the chart editor, without a text: it isn't left
/// out where a project is built from another.
#[test]
fn a_chart_written_in_the_editor_is_built_and_cleared() {
    let mut project = ProjectState::default();
    project.chart.document = Some(Default::default());
    assert_eq!(ProjectState::default().apply_all(&project.building_actions()), Ok(project.clone()));
    assert_eq!(project.apply_all(&project.clearing_actions()), Ok(ProjectState::default()));
}

#[test]
fn editing_the_end_of_a_ramp_keeps_the_point_at_the_requested_time() {
    let start = TempoPoint {
        shape: tempo_map::TempoShape::Linear,
        ..TempoPoint::new(0.0, 120.0)
    };
    let project = timed()
        .apply_all(&[
            TempoAction::AddTempoPoint { point: start }.into(),
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(4.0, 120.0),
            }
            .into(),
        ])
        .unwrap();
    let edited = project.apply(&TempoAction::SetPointTempo { index: 1, bpm: 80.0 }.into()).unwrap();
    assert_eq!(edited.tempo.points()[1].at, 4.0);
}

#[test]
fn dragging_tempo_up_and_back_preserves_long_fades() {
    let project = timed()
        .apply(
            &ItemAction::SetFades {
                id: ItemId(10),
                fade_in: 0.75,
                fade_out: 0.75,
            }
            .into(),
        )
        .unwrap();
    let back = project
        .apply_all(&[
            TempoAction::SetSongTempo { bpm: 240.0 }.into(),
            TempoAction::SetSongTempo { bpm: 120.0 }.into(),
        ])
        .unwrap();
    assert_eq!(back.items.get(ItemId(10)), project.items.get(ItemId(10)));
}

#[test]
fn snapshot_rides_recall_detaches_a_shared_pool_and_leaves_unselected_automation() {
    use automation::{AutomationAction, AutomationItem, AutomationItemAction as Edit, AutomationItemId, Envelope, Pool, PoolId};
    use mix_snapshot::{Category, SnapshotAction as S, SnapshotId};
    let pool = Pool {
        id: PoolId(1),
        length: 1.,
        points: vec![Point::new(0., 0.25)],
    };
    let mut state = song().apply(&Edit::AddPool { pool: pool.clone() }.into()).unwrap();
    for n in [1, 2] {
        state = state
            .apply_all(&[
                AutomationAction::AddEnvelope {
                    envelope: Envelope::new(EnvelopeId(n), Target::Pan(TrackId(n))),
                }
                .into(),
                Edit::AddAutomationItem {
                    item: AutomationItem::new(AutomationItemId(n), EnvelopeId(n), pool.id, 0., 1.),
                }
                .into(),
            ])
            .unwrap();
    }
    let id = SnapshotId(1);
    let saved = state
        .apply(
            &S::TakeSnapshot {
                id,
                name: "Drums".into(),
                only: None,
                scope: None,
                parent: None,
            }
            .into(),
        )
        .unwrap();
    let changed = saved
        .apply(
            &Edit::SetPoolPoints {
                pool: pool.id,
                points: vec![Point::new(0., 0.8)],
            }
            .into(),
        )
        .unwrap();
    let recall = S::RecallSnapshot {
        id,
        scope: Some([TrackId(1)].into()),
        only: Some([Category::Automation].into()),
    };
    let back = changed.apply(&recall.into()).unwrap();
    let heard = |n| {
        back.automation_items
            .pool(back.automation_items.item(AutomationItemId(n)).unwrap().pool)
            .unwrap()
            .points[0]
            .clone()
    };
    assert_eq!(heard(1), pool.points[0]);
    assert_eq!(heard(2), Point::new(0., 0.8));
    let compare = ProjectAction::from(S::CompareSnapshot { id });
    let a = changed.apply(&compare).unwrap();
    assert_eq!(a.automation_items, state.automation_items);
    assert_eq!(a.apply(&compare).unwrap().automation_items, changed.automation_items);
}

/// At a snapshot: till a fader, a ride or a new track says otherwise, and
/// again once it's gone back to.
#[test]
fn a_mix_is_at_its_snapshot_till_anything_of_it_is_changed() {
    use automation::{AutomationAction, Envelope};
    use mix_snapshot::{SnapshotAction as S, SnapshotId};
    let id = SnapshotId(1);
    let take = S::TakeSnapshot {
        id,
        name: "Before".into(),
        only: None,
        scope: None,
        parent: None,
    };
    let ride = AutomationAction::AddEnvelope {
        envelope: Envelope::new(EnvelopeId(1), Target::Pan(TrackId(1))),
    };
    assert_eq!(song().at_snapshot(), None, "none kept");
    let kept = song().apply(&ride.into()).unwrap().apply(&take.into()).unwrap();
    assert_eq!(kept.at_snapshot(), Some((id, true)));
    let point = AutomationAction::AddPoint {
        id: EnvelopeId(1),
        point: Point::new(0., 0.25),
    };
    let quieter = MixerAction::SetVolume {
        id: TrackId(1).into(),
        gain: 0.3,
    };
    for change in [ProjectAction::from(point), quieter.into()] {
        let changed = kept.apply(&change).unwrap();
        assert_eq!(changed.at_snapshot(), Some((id, false)), "{change:?}");
        let recall = S::RecallSnapshot {
            id,
            scope: None,
            only: None,
        };
        assert_eq!(changed.apply(&recall.into()).unwrap().at_snapshot(), Some((id, true)));
    }
    let add = TrackAction::AddTrack {
        track: Track::new(TrackId(99), "Since"),
    };
    assert_eq!(kept.apply(&add.into()).unwrap().at_snapshot(), Some((id, false)));
}

/// The rides on a send made since go on with it, those kept come back, and a
/// kept send put back under another number has its own.
#[test]
fn going_back_leaves_the_rides_of_what_is_newer() {
    use automation::{AutomationAction, Envelope};
    use mix_snapshot::{SnapshotAction as S, SnapshotId};
    let ride = |id, target, value| -> ProjectAction {
        let mut envelope = Envelope::new(EnvelopeId(id), target);
        envelope.points = vec![Point::new(0., value)];
        AutomationAction::AddEnvelope { envelope }.into()
    };
    let level = |send| Target::SendVolume(SendId(send));
    let send = |id, to| -> ProjectAction {
        let send = Send::to_track(SendId(id), TrackId(1), TrackId(to)).beside();
        RoutingAction::AddSend { send }.into()
    };
    let song = ProjectState::from_parts([track(1), track(2), track(3)], []);
    let take = S::TakeSnapshot {
        id: SnapshotId(1),
        name: "Mix 1".into(),
        scope: None,
        only: None,
        parent: None,
    };
    let kept = song
        .apply_all(&[
            send(1, 2),
            ride(1, level(1), 0.5),
            ride(2, Target::Pan(TrackId(1)), 0.25),
            take.into(),
        ])
        .unwrap();
    let since = kept
        .apply_all(&[
            RoutingAction::RemoveSend { id: SendId(1) }.into(),
            AutomationAction::RemoveEnvelope { id: EnvelopeId(2) }.into(),
            send(1, 3),
            ride(1, level(1), 0.75),
            ride(3, Target::Volume(TrackId(1)), 0.1),
        ])
        .unwrap();
    let recall = S::RecallSnapshot {
        id: SnapshotId(1),
        scope: None,
        only: None,
    };
    let back = since.apply(&recall.into()).unwrap();
    let sends: Vec<_> = back.routing.sends().iter().map(|send| (send.id.0, send.to_track_id())).collect();
    assert_eq!(sends, [(1, Some(TrackId(3))), (2, Some(TrackId(2)))]);
    let value = |target| back.automation.on(&target).map(|envelope| envelope.points[0].value);
    assert_eq!(value(level(1).into()), Some(0.75), "the newer send's");
    assert_eq!(value(level(2).into()), Some(0.5), "the kept one's, under its new number");
    assert_eq!(value(Target::Pan(TrackId(1)).into()), Some(0.25));
    assert_eq!(
        value(Target::Volume(TrackId(1)).into()),
        None,
        "a ride made since on a strip that was there"
    );
}

#[test]
fn adding_slice_envelopes_matches_individual_edits_and_the_first_refusal() {
    let project = ProjectState::from_parts((1..=32).map(track), []);
    let add = |id, owner| {
        ProjectAction::Automation(AutomationAction::AddEnvelope {
            envelope: Envelope::new(EnvelopeId(id), Target::Volume(TrackId(owner))),
        })
    };
    let mut actions: Vec<_> = (1..=32).rev().map(|id| add(id, id)).collect();
    let check = |project: &ProjectState, actions: &[ProjectAction]| {
        let individual = actions.iter().try_fold(project.clone(), |state, action| state.apply(action));
        assert_eq!(project.apply_all(actions), individual);
    };
    check(&project, &actions);
    let locked = project
        .apply(
            &MixerAction::SetVolumeLocked {
                id: TrackId(7).into(),
                locked: true,
                level: None,
            }
            .into(),
        )
        .unwrap();
    check(&locked, &actions);
    for last in [add(32, 1), add(33, 32), add(33, 40)] {
        actions.push(last);
        check(&project, &actions);
        check(&locked, &actions);
        actions.pop();
    }
}

#[test]
fn cuts_between_removals_keep_rides_and_refuse_in_order() {
    let project = ProjectState::from_parts([track(1)], (1..=64).map(|id| Item::new(ItemId(id), TrackId(1), "audio", 0., 5.)));
    let project = project
        .apply_all(
            &(1..=64)
                .map(|id| {
                    AutomationAction::AddEnvelope {
                        envelope: Envelope::new(EnvelopeId(id), Target::ItemVolume(ItemId(id))),
                    }
                    .into()
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let mut actions = Vec::new();
    for id in (1..=64).step_by(2) {
        actions.push(ItemAction::RemoveItem { id: ItemId(id) }.into());
        let id = ItemId(id + 1);
        actions.push(ItemAction::TrimItem { id, start: 1., end: 4. }.into());
        actions.push(
            ItemAction::SetFades {
                id,
                fade_in: 0.1,
                fade_out: 0.2,
            }
            .into(),
        );
    }
    let expected = |actions: &[ProjectAction]| actions.iter().try_fold(project.clone(), |state, action| state.apply(action));
    let cut = project.apply_all(&actions).unwrap();
    assert_eq!(Ok(cut), expected(&actions));
    for next in [
        ItemAction::TrimItem {
            id: ItemId(1),
            start: 1.,
            end: 2.,
        },
        ItemAction::RemoveItem { id: ItemId(1) },
        ItemAction::AddItem {
            item: Item::new(ItemId(1), TrackId(1), "audio", 4., 2.),
        },
    ] {
        actions.push(next.into());
        assert_eq!(project.apply_all(&actions), expected(&actions));
        actions.pop();
    }
}

/// What a hand is written on as the song plays: the volumes and pans, a
/// plug-in's parameters and the knobs of our own effects. A width, a mute, a
/// switch and a locked fader are only set, and an effect in a chain with two
/// layers plays no curve at all.
#[test]
fn a_hand_is_written_on_faders_pans_and_knobs_only() {
    use parameters::{Address, Holder, Parameter, ParameterId, Unit, strip};
    let add = |block| -> ProjectAction {
        EffectsAction {
            owner: Chain::Track(TrackId(1)),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        }
        .into()
    };
    let hosted = signal::BlockKind::Plugin(signal::PluginRef {
        format: signal::PluginFormat::Clap,
        id: "com.example.gain".into(),
        name: "Gain".into(),
        version: None,
    });
    let blocks = [
        signal::Block::signal("7", "comp"),
        signal::Block::new("8", hosted),
        signal::Block::signal("9", "drum-trigger"),
    ];
    let song = full().apply_all(&blocks.map(add)).unwrap();
    let set = Some(Unwritten::SetOnly);
    for holder in [Holder::Track(1), Holder::Send(1), Holder::Master] {
        for (name, why) in [(strip::VOLUME, None), (strip::PAN, None), (strip::MUTE, set), (strip::WIDTH, set)] {
            assert_eq!(song.unwritten(&Address::new(holder, name), None), why, "{holder:?} {name}");
        }
    }
    let locked = song
        .apply(
            &MixerAction::SetVolumeLocked {
                id: mixer::StripId::Track(TrackId(1)),
                locked: true,
                level: None,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(
        locked.unwritten(&Address::new(Holder::Track(1), strip::VOLUME), None),
        Some(Unwritten::Locked)
    );

    let threshold = Parameter::new("threshold", "Threshold", Unit::Decibels, -60.0, 0.0, 0.0);
    let lookahead = Parameter::new("lookahead", "Lookahead", Unit::Milliseconds, 0.0, 20.0, 0.0);
    let list = Parameter::choice("mode", "Mode", &["Clean", "Punch"]);
    let listen = Parameter::toggle("listen", "Listen", false);
    let on = |song: &ProjectState, slot, parameter: &Parameter| {
        song.unwritten(&Address::new(Holder::Slot(slot), parameter.id.clone()), Some(parameter))
    };
    assert_eq!(on(&song, 7, &threshold), None);
    for parameter in [&lookahead, &list, &listen] {
        assert_eq!(on(&song, 7, parameter), set, "{}", parameter.name);
    }
    assert_eq!(on(&song, 9, &threshold), set, "an instrument");
    let unknown = |song: &ProjectState, slot, id| song.unwritten(&Address::new(Holder::Slot(slot), ParameterId::Number(id)), None);
    assert_eq!(unknown(&song, 7, 0), set, "no parameter of ours");
    assert_eq!(unknown(&song, 8, 0), None, "a plug-in's own");
    assert_eq!(unknown(&song, 8, automation::SLOT_BYPASS), set);
    assert_eq!(unknown(&song, 99, 0), set, "an effect that isn't there");

    // A macro with no running targets leaves the individual inserts active.
    let knob = EffectsAction {
        owner: Chain::Track(TrackId(1)),
        action: signal::ChainAction::AddMacro { name: "Drive".into() },
    };
    let song = song.apply(&knob.into()).unwrap();
    assert_eq!(on(&song, 7, &threshold), None);
    let with_another_layer = EffectsAction {
        owner: Chain::Track(TrackId(1)),
        action: signal::ChainAction::AddLayer {
            layer: signal::Layer {
                name: "Parallel".into(),
                ..Default::default()
            },
            at: None,
        },
    };
    let song = song.apply(&with_another_layer.into()).unwrap();
    assert_eq!(on(&song, 7, &threshold), Some(Unwritten::InChain));
    assert_eq!(unknown(&song, 8, 0), Some(Unwritten::InChain));
}

/// A comment is where the music it's about is.
#[test]
fn a_comment_follows_the_beat_when_the_song_does_and_the_clock_when_it_doesnt() {
    use comment::{Comment, CommentAction, Moment, Writer};
    let said = Comment::new(Writer::person(1, "Ana"), 1, Moment::at(4.0), "Snare gets lost").through(Moment::at(6.0));
    let commented = |timebase| {
        ProjectState::default()
            .apply_all(&[
                TimebaseAction::SetProjectTimebase { timebase }.into(),
                CommentAction::AddComment { comment: said.clone() }.into(),
            ])
            .unwrap()
    };
    let place = |project: &ProjectState| {
        let comment = &project.comments.all()[0];
        let until = comment.until.unwrap();
        [comment.at.seconds, comment.at.beat.unwrap(), until.seconds, until.beat.unwrap()]
    };
    let slower = |project: &ProjectState| project.apply(&TempoAction::SetSongTempo { bpm: 60.0 }.into()).unwrap();
    let (on_beats, on_the_clock) = (commented(Timebase::Beats), commented(Timebase::Time));
    assert_eq!(place(&on_beats), [4.0, 8.0, 6.0, 12.0]);
    assert_eq!(place(&slower(&on_beats)), [8.0, 8.0, 12.0, 12.0]);
    assert_eq!(place(&slower(&on_the_clock)), [4.0, 4.0, 6.0, 6.0]);
    // Read from a document, as the tempo there says; and built again.
    for project in [on_beats, on_the_clock] {
        assert_eq!(ProjectState::from(Parts::from(project.clone())), project);
        assert_eq!(ProjectState::default().apply_all(&project.building_actions()), Ok(project.clone()));
        assert!(project.apply_all(&project.clearing_actions()).unwrap().comments.is_empty());
    }
    // Of a track that isn't there, it's refused.
    let nobodys = CommentAction::AddComment {
        comment: said.about(Some(TrackId(9))),
    };
    assert_eq!(
        ProjectState::default().apply(&nobodys.into()),
        Err(ProjectError::Track(TrackError::NoSuchTrack { id: TrackId(9) }))
    );
}

#[test]
fn a_snapshot_reserves_the_numbers_of_tracks_and_sends_removed_since() {
    let song = full();
    let last = song.tracks.all().iter().map(|track| track.id).max().unwrap();
    assert!(song.snapshots.get(mix_snapshot::SnapshotId(1)).unwrap().strips.contains_key(&last));
    let without = song.apply(&TrackAction::RemoveTrack { id: last }.into()).unwrap();
    assert_ne!(without.next_track(), last);
    assert_ne!(without.next_send(), SendId(1));
}

#[test]
fn recalling_only_automation_follows_remade_sends_and_keeps_new_ones() {
    use automation::{AutomationAction, Envelope};
    use mix_snapshot::{Category, SnapshotAction as S, SnapshotId};
    let send = |id| {
        RoutingAction::AddSend {
            send: Send::to_track(SendId(id), TrackId(1), TrackId(2)).beside(),
        }
        .into()
    };
    let ride = |id, value| {
        let mut envelope = Envelope::new(EnvelopeId(id), Target::SendVolume(SendId(id)));
        envelope.points = vec![Point::new(0., value)];
        AutomationAction::AddEnvelope { envelope }.into()
    };
    let id = SnapshotId(1);
    let only = Some([Category::Automation].into());
    let take = |only| {
        S::TakeSnapshot {
            id,
            name: "First".into(),
            scope: None,
            only,
            parent: None,
        }
        .into()
    };
    let recall = S::RecallSnapshot {
        id,
        scope: None,
        only: only.clone(),
    }
    .into();
    let remade = song()
        .apply_all(&[
            send(1),
            ride(1, 0.25),
            take(None),
            RoutingAction::RemoveSend { id: SendId(1) }.into(),
            send(2),
            ride(2, 0.8),
            recall,
        ])
        .unwrap();
    let value = |song: &ProjectState| song.automation.on(&Target::SendVolume(SendId(2)).into()).unwrap().value_at(0.);
    assert_eq!(value(&remade), Some(0.25));
    let added = song()
        .apply_all(&[
            take(only),
            send(2),
            ride(2, 0.8),
            S::RecallSnapshot {
                id,
                scope: None,
                only: None,
            }
            .into(),
        ])
        .unwrap();
    assert_eq!(value(&added), Some(0.8));
}

mod over;

#[test]
fn edit_lock_covers_both_sides_of_moves_and_batched_removal() {
    let id = TrackId(1);
    let lock = |locked| ProjectAction::from(TrackAction::SetTrackEditLock { id, locked });
    let locked = song().apply(&lock(true)).unwrap();
    let remove = |n| ProjectAction::from(ItemAction::RemoveItem { id: ItemId(n) });
    let change = |n| {
        ProjectAction::from(ItemAction::TrimItem {
            id: ItemId(n),
            start: 1.,
            end: 2.,
        })
    };
    for action in [
        TrackAction::RemoveTrack { id }.into(),
        ItemAction::AddItem { item: item(12, 1) }.into(),
        ItemAction::MoveItem {
            id: ItemId(11),
            track: id,
            position: 4.,
        }
        .into(),
        ItemAction::PlaceItem {
            id: ItemId(11),
            track: id,
            position: 4.,
            copy: Some(ItemId(20)),
        }
        .into(),
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 4.,
        }
        .into(),
        ItemAction::SetItemNotes {
            id: ItemId(10),
            notes: "New".into(),
        }
        .into(),
        change(10),
        remove(10),
    ] {
        assert!(locked.apply(&action).unwrap_err().to_string().contains("locked"));
        assert!(locked.apply_all(&[change(11), action.clone()]).is_err());
        assert!(locked.apply_all(&[remove(11), action]).is_err());
    }
    assert_eq!(locked.items.all().len(), 2);
    let changed = locked
        .apply_all(&[
            TrackAction::RenameTrack { id, name: "Lead".into() }.into(),
            TrackAction::MoveTrack { id, to: 1, parent: None }.into(),
            mixer::MixerAction::SetVolume { id: id.into(), gain: 0.5 }.into(),
        ])
        .unwrap();
    assert!(!changed.mixer.strip(id).volume_locked);
    assert_eq!(changed.mixer.strip(id).gain, 0.5);
    assert_eq!(ProjectState::default().apply_all(&changed.building_actions()).unwrap(), changed);
    assert!(changed.apply_all(&changed.clearing_actions()).unwrap().tracks.all().is_empty());
    assert!(changed.apply_all(&[lock(false), remove(10)]).is_ok());
}

/// A knob's envelope is on its place in the chain: it goes where the knob
/// goes, keeps through a new name, and leaves with it.
#[test]
fn a_macro_knob_s_envelope_stays_with_its_knob() {
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use effect_chains::EffectsAction;
    use parameters::{Address, Holder, names};
    use track::{Track, TrackId};
    let on_1 = |action| EffectsAction {
        owner: Chain::Track(TrackId(1)),
        action,
    };
    let add = |name: &str| on_1(signal::ChainAction::AddMacro { name: name.into() });
    let knob = |n: u8| Address::new(Holder::Track(1), names::macro_knob(n));
    let song = ProjectState::default()
        .apply_all(&[
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Bass"),
            }
            .into(),
            add("Drive").into(),
            add("Air").into(),
            AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: vec![Point::new(0.0, 0.5)],
                    ..Envelope::new(EnvelopeId(1), knob(2))
                },
            }
            .into(),
        ])
        .unwrap();
    let on = |song: &ProjectState| song.automation.get(EnvelopeId(1)).map(|envelope| envelope.target.clone());
    let then = |song: &ProjectState, action| song.apply(&on_1(action).into()).unwrap();
    let moved = then(&song, signal::ChainAction::MoveMacro { name: "Air".into(), to: 0 });
    assert_eq!(on(&moved), Some(knob(1)));
    let gone = |song: &ProjectState, name: &str| then(song, signal::ChainAction::RemoveMacro { name: name.into() });
    assert_eq!(on(&gone(&song, "Drive")), Some(knob(1)), "the one before it taken out");
    assert_eq!(on(&gone(&song, "Air")), None);
    let renamed = then(
        &song,
        signal::ChainAction::RenameMacro {
            name: "Air".into(),
            to: "Sky".into(),
        },
    );
    assert_eq!(on(&renamed), Some(knob(2)));
}

/// Modulation written as automation plays the same as the slot summed it,
/// leaves the rest of the lane as it was, and is off afterwards.
#[test]
fn modulation_is_baked_into_its_envelope_and_switched_off() {
    use automation::{AutomationAction, AutomationError, Envelope};
    use effect_chains::EffectsAction;
    use parameter_modulation::{Listen, Rate, Route, Source};
    use parameters::{Address, Holder, ParameterId};
    use track::{Track, TrackId};
    let on_1 = |action| {
        ProjectAction::from(EffectsAction {
            owner: Chain::Track(TrackId(1)),
            action,
        })
    };
    let swing = |source| {
        on_1(signal::ChainAction::SetModulation {
            layer: signal::MAIN.into(),
            block: "7".into(),
            route: Route {
                id: 1,
                source,
                parameter: "cutoff".into(),
                depth: 0.2,
                bipolar: true,
                enabled: true,
            },
        })
    };
    let wave = Source::Wave {
        wave: curve::Wave::Sine,
        rate: Rate::Quarters(1.0),
        phase: 0.0,
    };
    let cutoff = Address::new(Holder::Slot(7), ParameterId::name("cutoff"));
    let song = ProjectState::default()
        .apply_all(&[
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Bass"),
            }
            .into(),
            on_1(signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: signal::Block::signal("7", "eq"),
                at: None,
            }),
        ])
        .unwrap();
    let bake = |around| {
        ProjectAction::from(AutomationAction::BakeModulation {
            address: cutoff.clone(),
            from: 1.0,
            to: 3.0,
            around,
        })
    };
    let refused = |song: &ProjectState, around, why: AutomationError| {
        assert_eq!(song.apply(&bake(around)).unwrap_err(), ProjectError::from(why));
    };
    refused(&song, Some(0.5), AutomationError::NotModulated);
    let swung = song.apply(&swing(wave.clone())).unwrap();
    refused(&swung, None, AutomationError::NeedsItsValue);
    let follower = Source::Follower {
        of: Listen::Key,
        attack: 0.0,
        release: 0.1,
    };
    refused(&song.apply(&swing(follower)).unwrap(), Some(0.5), AutomationError::FollowsASound);

    // Over a ramp from 0.3 to 0.7 in four seconds.
    let ramp = [Point::new(0.0, 0.3), Point::new(4.0, 0.7)];
    let ridden = swung
        .apply(
            &AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: ramp.to_vec(),
                    ..Envelope::new(EnvelopeId(1), cutoff.clone())
                },
            }
            .into(),
        )
        .unwrap();
    let baked = ridden.apply(&bake(None)).unwrap();
    let envelope = baked.automation.on(&cutoff).unwrap();
    assert!(envelope.points.len() < 400, "thinned: {}", envelope.points.len());
    for n in 0..400 {
        let at = f64::from(n) / 100.0 + 0.003;
        let base = curve::value_at(&ramp, at).unwrap();
        // Two beats a second at the default 120.
        let swing = if (1.0..3.0).contains(&at) {
            0.2 * (std::f64::consts::TAU * 2.0 * at).sin()
        } else {
            0.0
        };
        let plays = envelope.value_at(at).unwrap();
        assert!((plays - base - swing).abs() < 0.005, "at {at}: {plays}, not {}", base + swing);
    }
    let (_, _, block) = baked.effects.block(7).unwrap();
    assert!(!block.modulation[0].enabled, "off: its envelope plays it now");
    // With no envelope, around what it's set to, which it's at outside.
    let alone = swung.apply(&bake(Some(0.5))).unwrap();
    let envelope = alone.automation.on(&cutoff).unwrap();
    assert_eq!((envelope.value_at(0.5), envelope.value_at(3.5)), (Some(0.5), Some(0.5)));
    assert!((envelope.value_at(1.125).unwrap() - 0.7).abs() < 0.005, "a quarter of a beat in");
}
