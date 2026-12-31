//! The rows, with plain values; and every gesture, as the action it asks for.

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use item::{Item, ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoAction, TimeSignature};
use timeline::{Pick, Timeline, TimelineAction, View};
use track::{Track, TrackAction, TrackId};
use transport::TransportAction;

use crate::gesture;
use crate::{Edit, Seconds};

const DRUMS: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const LOOP: ItemId = ItemId(10);
const RISER: ItemId = ItemId(11);
const VOLUME: EnvelopeId = EnvelopeId(20);

fn project() -> ProjectState {
    let volume = Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(4.0, 0.0)],
        visible: true,
        height: Some(60),
        ..Envelope::new(VOLUME, Target::Volume(BASS))
    };
    let hidden = Envelope {
        points: vec![Point::new(0.0, 0.0)],
        ..Envelope::new(EnvelopeId(21), Target::Pan(BASS))
    };
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(DRUMS, "Drums"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        ItemAction::AddItem {
            item: AudioItem::new("media/loops/Drum Loop.wav").item(LOOP, DRUMS, 2.0, 4.0),
        }
        .into(),
        ItemAction::AddItem {
            item: Item {
                muted: true,
                ..Item::new(RISER, BASS, "midi", 8.0, 2.0)
            },
        }
        .into(),
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(30), 1.5, "Drop"),
        }
        .into(),
        MarkerAction::AddRegion {
            region: Region::new(MarkId(31), 0.0, 8.0, "Verse"),
        }
        .into(),
        TempoAction::ReplaceTempoMap {
            bpm: 90.0,
            signature: TimeSignature::new(3, 4),
            points: Vec::new(),
        }
        .into(),
        AutomationAction::AddEnvelope { envelope: volume }.into(),
        AutomationAction::AddEnvelope { envelope: hidden }.into(),
        MixerAction::SetMute {
            id: BASS.into(),
            muted: true,
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).expect("the project builds")
}

#[test]
fn items_are_boxes_with_their_track_times_and_names() {
    let items = crate::items(&project(), None);
    assert_eq!(items.len(), 2);
    let drum_loop = &items[0];
    assert_eq!(&*drum_loop.guid, "10");
    assert_eq!(&*drum_loop.track_guid, "1");
    assert_eq!(drum_loop.position, Seconds(2.0));
    assert_eq!(drum_loop.length.as_seconds(), 4.0);
    assert_eq!(&*drum_loop.name, "Drum Loop");
    assert_eq!(drum_loop.label.as_deref(), Some("Drum Loop"));
    assert_eq!(drum_loop.color, None, "items have no colour yet");
    let riser = &items[1];
    assert_eq!(&*riser.name, "midi");
    assert!(riser.muted);
}

#[test]
fn selection_comes_from_the_timelines_presence() {
    let timeline = Timeline::default()
        .apply(&TimelineAction::SelectItems {
            items: vec![RISER],
            how: Pick::Only,
        })
        .and_then(|timeline| {
            timeline.apply(&TimelineAction::SelectMarks {
                marks: vec![MarkId(31)],
                how: Pick::Only,
            })
        })
        .expect("selects");
    let project = project();
    let selected: Vec<bool> = crate::items(&project, Some(&timeline)).iter().map(|item| item.selected).collect();
    assert_eq!(selected, [false, true]);
    assert!(crate::regions(&project, Some(&timeline))[0].selected);
    assert!(!crate::markers(&project, Some(&timeline))[0].selected);
}

#[test]
fn markers_and_regions_keep_their_old_field_names() {
    let project = project();
    let markers = crate::markers(&project, None);
    assert_eq!(markers[0].name, "Drop");
    assert_eq!(markers[0].position.seconds(), Some(1.5));
    let regions = crate::regions(&project, None);
    assert_eq!(regions[0].name, "Verse");
    assert_eq!(regions[0].time_range.start.seconds(), Some(0.0));
    assert_eq!(regions[0].time_range.end.seconds(), Some(8.0));
}

#[test]
fn shown_envelopes_get_a_lane_under_their_track() {
    let lanes = crate::envelope_lanes(&project(), None);
    assert_eq!(lanes.len(), 1, "only the bass has a shown envelope");
    let bass = &lanes["2"];
    assert_eq!(bass.len(), 1, "the hidden pan envelope has no lane");
    assert_eq!(bass[0].id, VOLUME);
    assert_eq!(bass[0].height, 60.0);
    assert_eq!(bass[0].envelope.name, "Volume");
    assert!(bass[0].automation_items.is_empty());
    // Unity aligns with the lane's 0 dB rule.
    let (at, unity) = bass[0].envelope.points[0];
    assert_eq!(at, 0.0);
    assert!((f64::from(unity) - 0.8).abs() < 1e-6);
    assert_eq!(bass[0].envelope.points[1], (4.0, 0.0));
}

#[test]
fn lane_values_run_over_their_range() {
    assert_eq!(crate::lane_value(&Target::Pan(BASS).address(), -1.0), 0.0);
    assert_eq!(crate::lane_value(&Target::Pan(BASS).address(), 0.0), 0.5);
    assert_eq!(crate::lane_value(&Target::Mute(BASS).address(), 1.0), 1.0);
}

#[test]
fn the_ruler_follows_the_tempo_map() {
    let ruler = crate::ruler(&project());
    assert_eq!(ruler.bpm, 90.0);
    assert_eq!(ruler.beats_per_bar, 3);
    assert_eq!(gesture::bar_seconds(90.0, 3), 2.0);
    assert_eq!(gesture::bar_seconds(120.0, 4), 2.0);
}

#[test]
fn track_rows_are_the_mixers() {
    let strips = mixer_view_model::strips(&project(), None);
    assert_eq!(strips.len(), 2);
    assert!(strips[1].muted);
}

#[test]
fn keys_go_both_ways() {
    assert_eq!(crate::item_of(&crate::item_guid(LOOP)), Some(LOOP));
    assert_eq!(crate::track_of("2"), Some(BASS));
    assert_eq!(crate::track_of("master"), None);
}

// ── gestures ───────────────────────────────────────────────────────

#[test]
fn clicking_the_ruler_places_the_edit_cursor_at_the_playhead() {
    for (x, seconds) in [(80.0, 2.0), (-5.0, 0.0)] {
        assert_eq!(
            gesture::seek(x, 40.0),
            vec![
                Edit::Timeline(timeline::TimelineAction::SetEditCursor { at: seconds }),
                Edit::Transport(TransportAction::Seek { seconds }),
            ]
        );
    }
}

#[test]
fn clicking_an_item_selects_it_alone_and_an_empty_lane_selects_none() {
    assert_eq!(
        gesture::select_item(Some(LOOP), false),
        Edit::Timeline(TimelineAction::SelectItems {
            items: vec![LOOP],
            how: Pick::Only
        })
    );
    assert_eq!(
        gesture::select_item(Some(LOOP), true),
        Edit::Timeline(TimelineAction::SelectItems {
            items: vec![LOOP],
            how: Pick::Toggle
        })
    );
    let Edit::Timeline(clear) = gesture::select_item(None, false) else {
        panic!("a selection is the timeline's")
    };
    let picked = Timeline::default()
        .apply(&TimelineAction::SelectItems {
            items: vec![LOOP],
            how: Pick::Only,
        })
        .expect("selects");
    assert!(picked.apply(&clear).expect("clears").presence.items.is_empty());
}

#[test]
fn dragging_a_lane_sets_its_height_and_never_below_the_floor() {
    assert_eq!(
        gesture::resize_lane(VOLUME, 80.4),
        Edit::Project(
            AutomationAction::SetLaneHeight {
                id: VOLUME,
                height: Some(80)
            }
            .into()
        )
    );
    assert_eq!(
        gesture::resize_lane(VOLUME, 3.0),
        Edit::Project(
            AutomationAction::SetLaneHeight {
                id: VOLUME,
                height: Some(27)
            }
            .into()
        )
    );
    let Edit::Project(action) = gesture::resize_lane(VOLUME, 120.0) else {
        panic!("a height is the project's")
    };
    let project = project().apply(&action).expect("the automation takes it");
    assert_eq!(project.automation.get(VOLUME).and_then(|envelope| envelope.height), Some(120));
}

#[test]
fn zooming_multiplies_and_stays_in_range() {
    let view = View {
        zoom: 40.0,
        ..View::default()
    };
    assert_eq!(
        gesture::zoom_by(&view, 1.25),
        Edit::Timeline(TimelineAction::SetZoom { zoom: 50.0 })
    );
    let close = View {
        zoom: 3900.0,
        ..View::default()
    };
    assert_eq!(
        gesture::zoom_by(&close, 1.25),
        Edit::Timeline(TimelineAction::SetZoom { zoom: 4000.0 })
    );
    let far = View {
        zoom: 2.1,
        ..View::default()
    };
    assert_eq!(gesture::zoom_by(&far, 0.8), Edit::Timeline(TimelineAction::SetZoom { zoom: 2.0 }));
    assert_eq!(gesture::zoom_reset(), Edit::Timeline(TimelineAction::SetZoom { zoom: 40.0 }));
}

#[test]
fn j_and_k_step_the_track_selection_and_stop_at_the_ends() {
    let tracks = [DRUMS, BASS];
    let select = |track| {
        Some(Edit::Timeline(TimelineAction::SelectTracks {
            tracks: vec![track],
            how: Pick::Only,
        }))
    };
    assert_eq!(gesture::step_track_selection(&tracks, &[], 1), select(DRUMS));
    assert_eq!(gesture::step_track_selection(&tracks, &[DRUMS], 1), select(BASS));
    assert_eq!(gesture::step_track_selection(&tracks, &[BASS], 1), select(BASS));
    assert_eq!(gesture::step_track_selection(&tracks, &[BASS], -1), select(DRUMS));
    assert_eq!(gesture::step_track_selection(&[], &[], 1), None);
}

#[test]
fn transport_keys_are_the_transports_actions() {
    assert_eq!(
        gesture::transport_command("40044", false, 0.0, 2.0),
        Some(Edit::Transport(TransportAction::Play))
    );
    assert_eq!(
        gesture::transport_command("40044", true, 0.0, 2.0),
        Some(Edit::Transport(TransportAction::Stop))
    );
    assert_eq!(
        gesture::transport_command("40161", true, 3.0, 2.0),
        Some(Edit::Transport(TransportAction::Seek { seconds: 0.0 }))
    );
    assert_eq!(
        gesture::transport_command("40837", false, 3.0, 2.0),
        Some(Edit::Timeline(TimelineAction::SetEditCursor { at: 5.0 }))
    );
    assert_eq!(
        gesture::transport_command("40838", false, 1.0, 2.0),
        Some(Edit::Timeline(TimelineAction::SetEditCursor { at: 0.0 }))
    );
    // Play/pause and record: no contract has them yet.
    assert_eq!(gesture::transport_command("40073", false, 0.0, 2.0), None);
    assert_eq!(gesture::transport_command("1013", false, 0.0, 2.0), None);
}

mod pointer {
    use track::TrackId;

    use crate::gesture::{PointerAt, pointer_at};

    /// Two tracks 40 px tall, an envelope lane under the first.
    const ROWS: [(Option<TrackId>, f32, f32); 3] = [(Some(TrackId(1)), 0.0, 40.0), (None, 41.0, 27.0), (Some(TrackId(2)), 69.0, 40.0)];

    #[test]
    fn the_pointer_is_a_time_and_the_track_under_it() {
        assert_eq!(
            pointer_at(80.0, 10.0, 40.0, &ROWS),
            PointerAt {
                seconds: 2.0,
                track: Some(TrackId(1)),
                across: 0.25
            }
        );
        assert_eq!(
            pointer_at(20.0, 100.0, 40.0, &ROWS),
            PointerAt {
                seconds: 0.5,
                track: Some(TrackId(2)),
                across: 0.775
            }
        );
    }

    #[test]
    fn over_an_envelope_lane_the_ruler_or_past_the_last_track_there_is_no_track() {
        assert_eq!(pointer_at(40.0, 50.0, 40.0, &ROWS).track, None, "the envelope lane");
        assert_eq!(pointer_at(40.0, -5.0, 40.0, &ROWS).track, None, "the ruler, above the lanes");
        assert_eq!(pointer_at(40.0, 500.0, 40.0, &ROWS).track, None, "below the last track");
    }

    #[test]
    fn never_before_the_start() {
        assert_eq!(pointer_at(-30.0, 10.0, 40.0, &ROWS).seconds, 0.0);
    }
}

#[test]
fn a_double_click_on_empty_track_panel_space_adds_the_next_track() {
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackAction, TrackId};
    let empty = ProjectState::default();
    assert_eq!(
        crate::gesture::add_track(&empty).edit,
        crate::Edit::Project(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Track 1")
        }))
    );
    let two = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(7), "Bass")], []);
    assert_eq!(
        crate::gesture::add_track(&two).edit,
        crate::Edit::Project(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(8), "Track 3")
        })),
        "after the highest id, named by its place"
    );
    let named = ProjectState::from_parts([Track::new(TrackId(1), "Track 1"), Track::new(TrackId(7), "Track 3")], []);
    assert_eq!(
        crate::gesture::add_track(&named).edit,
        crate::Edit::Project(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(8), "Track 4")
        })),
        "a name another has is passed over"
    );
}

#[test]
fn a_new_track_goes_right_under_the_selected_one_and_into_an_open_folder() {
    use track::{Track, TrackId};
    let track = |id, name: &str, parent: Option<u64>| {
        let mut track = Track::new(TrackId(id), name);
        track.parent = parent.map(TrackId);
        track
    };
    let song = project::ProjectState::from_parts(
        [
            track(1, "Keys", None),
            track(2, "Drums", None),
            track(3, "Kick", Some(2)),
            track(4, "Snare", Some(2)),
            track(5, "Bass", None),
        ],
        [],
    );
    let placed = |folded: &[u64], selected: &[u64]| {
        let ids = |ids: &[u64]| ids.iter().copied().map(TrackId).collect::<Vec<_>>();
        let new = crate::gesture::add_track_under(&song, &ids(folded), &ids(selected));
        assert_eq!(new.id, TrackId(6));
        let after = match new.edit {
            crate::Edit::Project(action) => song.apply(&action),
            crate::Edit::Together(actions) => song.apply_all(&actions),
            other => panic!("{other:?}"),
        };
        let after = after.unwrap();
        let at = after.tracks.index_of(TrackId(6)).unwrap();
        (at, after.tracks.all()[at].parent.map(|folder| folder.0))
    };
    assert_eq!(placed(&[], &[]), (5, None), "nothing selected: at the end");
    assert_eq!(placed(&[], &[1]), (1, None), "right under it");
    assert_eq!(placed(&[], &[3]), (3, Some(2)), "in the folder it's in");
    assert_eq!(placed(&[], &[4]), (4, Some(2)), "the folder's last, too");
    assert_eq!(placed(&[], &[2]), (2, Some(2)), "inside a folder, first");
    assert_eq!(placed(&[2], &[2]), (4, None), "under all that's in a shut one, in sight");
    assert_eq!(placed(&[2], &[3]), (4, None), "a track in a shut folder is that folder");
    assert_eq!(placed(&[], &[3, 1]), (3, Some(2)), "under the lowest of several");
    assert_eq!(placed(&[], &[5]), (5, None));
    assert_eq!(placed(&[], &[99]), (5, None), "a track since removed is none");
}

#[test]
fn a_name_typed_and_entered_renames_the_track() {
    use crate::gesture::{Renaming, Typed, rename_key};
    use project::ProjectAction;
    use track::{TrackAction, TrackId};
    let mut renaming = Renaming {
        track: TrackId(3),
        typed: String::new(),
    };
    for key in ["D", "r", "x", "Backspace", "u", "m", "s", "ArrowLeft"] {
        renaming = match rename_key(&renaming, key, "Track 3") {
            Typed::Still(next) => next,
            Typed::Done(_) => panic!("{key} doesn't finish"),
        };
    }
    assert_eq!(renaming.typed, "Drums");
    assert_eq!(
        rename_key(&renaming, "Enter", "Track 3"),
        Typed::Done(Some(crate::Edit::Project(ProjectAction::Track(TrackAction::RenameTrack {
            id: TrackId(3),
            name: "Drums".into()
        }))))
    );
}

#[test]
fn escape_or_nothing_new_leaves_the_name() {
    use crate::gesture::{Renaming, Typed, rename_key};
    use track::TrackId;
    let typed = |typed: &str| Renaming {
        track: TrackId(1),
        typed: typed.into(),
    };
    assert_eq!(rename_key(&typed("Bass"), "Escape", "Track 1"), Typed::Done(None));
    assert_eq!(rename_key(&typed("  "), "Enter", "Track 1"), Typed::Done(None), "nothing typed");
    assert_eq!(
        rename_key(&typed("Track 1"), "Enter", "Track 1"),
        Typed::Done(None),
        "the same name"
    );
}

#[test]
fn a_track_panel_knob_dragged_up_is_the_mixers_drag() {
    use crate::gesture::{Knob, knob_release};
    use mixer::StripId;
    use mixer_view_model::gesture::{Feel, drag_pan, drag_volume};
    use track::TrackId;
    let strip = StripId::Track(TrackId(2));
    assert_eq!(
        knob_release(Knob::Volume, strip, 1.0, 100.0, 70.0, false),
        drag_volume(strip, 1.0, 100.0, 70.0, false, Feel::DEFAULT).into()
    );
    assert_eq!(
        knob_release(Knob::Pan, strip, 0.0, 100.0, 80.0, true),
        drag_pan(strip, 0.0, 100.0, 80.0, true, Feel::DEFAULT).into()
    );
}

#[test]
fn a_drag_across_the_ruler_selects_that_time_and_a_click_does_not() {
    use crate::gesture::loop_drag;
    use timeline::{Range, TimelineAction};
    assert_eq!(
        loop_drag(240.0, 80.0, 40.0, None)[0],
        crate::Edit::Timeline(TimelineAction::SetTimeSelection {
            range: Some(Range { start: 2.0, end: 6.0 })
        })
    );
    assert!(loop_drag(80.0, 81.0, 40.0, None).is_empty(), "a click seeks instead");
}

#[test]
fn a_scrolled_surface_moves_the_view_and_a_still_one_does_not() {
    use crate::gesture::scrolled;
    use timeline::{TimelineAction, View};
    let view = View {
        zoom: 100.0,
        ..View::default()
    };
    assert_eq!(scrolled(&view, 0.0, 0.0), Vec::new(), "nothing moved");
    assert_eq!(
        scrolled(&view, 250.0, 80.0),
        vec![
            crate::Edit::Timeline(TimelineAction::ScrollTo { at: 2.5 }),
            crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 80.0 })
        ]
    );
}

#[test]
fn the_wheel_scrolls_the_tracks_and_with_shift_the_time() {
    use crate::gesture::{WheelBy, wheel};
    use timeline::{TimelineAction, View};
    let view = View {
        zoom: 48.0,
        top: 10.0,
        ..View::default()
    };
    assert_eq!(
        wheel(&view, WheelBy::Notches(2.0), 600.0, false),
        crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 106.0 })
    );
    assert_eq!(
        wheel(&view, WheelBy::Notches(12.0), 600.0, false),
        crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 586.0 }),
        "a dozen notches are notches"
    );
    assert_eq!(
        wheel(&view, WheelBy::Pixels(12.0), 600.0, false),
        crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 22.0 })
    );
    assert_eq!(
        wheel(&view, WheelBy::Notches(-5.0), 600.0, false),
        crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 0.0 }),
        "never above the top"
    );
    assert_eq!(
        wheel(&view, WheelBy::Pages(1.0), 600.0, false),
        crate::Edit::Timeline(TimelineAction::ScrollTracks { top: 610.0 })
    );
    assert_eq!(
        wheel(&view, WheelBy::Notches(1.0), 600.0, true),
        crate::Edit::Timeline(TimelineAction::ScrollTo { at: 1.0 })
    );
}

#[test]
fn a_track_dragged_onto_another_takes_its_place() {
    use crate::gesture::reorder;
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackAction, TrackId};
    let song = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Kick"),
            Track::new(TrackId(2), "Snare"),
            Track::new(TrackId(3), "Bass"),
        ],
        [],
    );
    let edit = reorder(&song, TrackId(3), Some(TrackId(1))).expect("a move");
    assert_eq!(
        edit,
        crate::Edit::Project(ProjectAction::Track(TrackAction::MoveTrack {
            id: TrackId(3),
            to: 0,
            parent: None
        }))
    );
    let crate::Edit::Project(action) = edit else { unreachable!() };
    let order: Vec<u64> = song.apply(&action).unwrap().tracks.all().iter().map(|t| t.id.0).collect();
    assert_eq!(order, [3, 1, 2], "Bass above Kick");
    assert_eq!(reorder(&song, TrackId(2), Some(TrackId(2))), None, "onto itself");
    assert_eq!(reorder(&song, TrackId(2), None), None, "onto no track");
}

#[test]
fn a_midi_items_box_shows_its_notes_in_seconds() {
    use item::ItemId;
    use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackId};
    let mut midi = MidiItem::new();
    midi.notes
        .insert(NoteId(1), Note::new(TICKS_PER_QUARTER, TICKS_PER_QUARTER / 2, 60, 90));
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], [])
        .apply(&ProjectAction::Item(item::ItemAction::AddItem {
            item: midi.item(ItemId(5), TrackId(1), 0.0, 4.0),
        }))
        .unwrap();
    let previews = crate::note_previews(&song);
    // At 120 BPM a quarter is half a second; it can be engraved: its staff
    // is its notes, its bars the tempo map's (two of 4/4 in 4 s).
    let Some(crate::ItemPreview::Score(score)) = previews.get(&crate::item_guid(ItemId(5))) else {
        panic!("a score preview")
    };
    assert_eq!(
        score.notes,
        vec![crate::NotePreview {
            pitch: 60,
            start: 0.5,
            length: 0.25
        }]
    );
    assert_eq!(score.staff.notes.len(), 1);
    assert_eq!(score.staff.bars.len(), 2);
}

#[test]
fn shift_picks_from_the_anchor_and_a_cmd_press_moves_the_anchor_keeping_what_was_picked() {
    use crate::gesture::{TrackPress, press_track};
    use timeline::{Pick, Timeline, TimelineAction};
    use track::TrackId;
    let shown: Vec<TrackId> = (1..=20).map(TrackId).collect();
    let tracks = |range: std::ops::RangeInclusive<u64>| range.map(TrackId).collect::<Vec<_>>();
    let mut timeline = Timeline::default();
    let mut press = |track: u64, how: TrackPress, anchor: Option<TrackId>| {
        let (edit, anchor) = press_track(TrackId(track), how, anchor, &shown);
        let crate::Edit::Timeline(action) = edit else {
            panic!("a selection: {edit:?}")
        };
        timeline = timeline.apply(&action).expect("a selection is never refused");
        (timeline.presence.tracks.clone(), anchor)
    };
    // 1, then Shift to 6: 1 to 6.
    let (picked, anchor) = press(1, TrackPress::Only, None);
    assert_eq!((picked, anchor), (tracks(1..=1), TrackId(1)));
    let (picked, anchor) = press(6, TrackPress::Range, Some(anchor));
    assert_eq!(
        (picked, anchor),
        (tracks(1..=6), TrackId(1)),
        "the anchor stays where the range began"
    );
    // Cmd on 10: added, and the anchor now.
    let (picked, anchor) = press(10, TrackPress::Toggle, Some(anchor));
    assert_eq!((picked.len(), anchor), (7, TrackId(10)));
    // Shift to 15: 10 to 15 added, 1 to 6 still picked.
    let (mut picked, _) = press(15, TrackPress::Range, Some(anchor));
    picked.sort();
    assert_eq!(picked, [tracks(1..=6), tracks(10..=15)].concat());
    // Upwards too, and Cmd on a picked one takes it out.
    let (edit, _) = press_track(TrackId(3), TrackPress::Range, Some(TrackId(5)), &shown);
    assert_eq!(
        edit,
        TimelineAction::SelectTracks {
            tracks: tracks(3..=5),
            how: Pick::Add
        }
        .into()
    );
    let (edit, anchor) = press_track(TrackId(3), TrackPress::Toggle, Some(TrackId(5)), &shown);
    assert_eq!(
        (edit, anchor),
        (
            TimelineAction::SelectTracks {
                tracks: vec![TrackId(3)],
                how: Pick::Toggle
            }
            .into(),
            TrackId(3)
        )
    );
    // A range with no anchor is a plain press.
    let (edit, anchor) = press_track(TrackId(4), TrackPress::Range, None, &shown);
    assert_eq!((edit, anchor), (crate::gesture::select_track(TrackId(4), false), TrackId(4)));
}

#[test]
fn a_click_on_a_track_panel_selects_that_track() {
    use timeline::{Pick, TimelineAction};
    use track::TrackId;
    assert_eq!(
        crate::gesture::select_track(TrackId(3), false),
        crate::Edit::Timeline(TimelineAction::SelectTracks {
            tracks: vec![TrackId(3)],
            how: Pick::Only
        })
    );
    assert_eq!(
        crate::gesture::select_track(TrackId(3), true),
        crate::Edit::Timeline(TimelineAction::SelectTracks {
            tracks: vec![TrackId(3)],
            how: Pick::Add
        })
    );
}

#[test]
fn a_file_dropped_on_a_lane_is_an_audio_item_there() {
    use crate::gesture::{PointerAt, media_drop};
    use project::ProjectState;
    use track::{Track, TrackId};
    let song = ProjectState::from_parts([Track::new(TrackId(2), "Bass")], []);
    let crate::Edit::Project(action) = media_drop(
        &song,
        "media/Bass loop.wav",
        16.0,
        PointerAt {
            seconds: 2.0,
            track: Some(TrackId(2)),
            across: 0.5,
        },
    ) else {
        panic!("an item")
    };
    let after = song.apply(&action).unwrap();
    let item = &after.items.all()[0];
    assert_eq!((item.track, item.position, item.length), (TrackId(2), 2.0, 16.0));
    assert_eq!(
        audio_item::AudioItem::from_data(&item.data).map(|audio| audio.source.0),
        Some("media/Bass loop.wav".into())
    );
    let below = PointerAt {
        seconds: 2.0,
        track: None,
        across: 0.5,
    };
    let crate::Edit::Together(actions) = media_drop(&song, "media/Bass loop.wav", 16.0, below) else {
        panic!("a track and an item, one step")
    };
    let after = song.apply_all(&actions).unwrap();
    let made = &after.tracks.all()[1];
    assert_eq!((made.name.as_str(), after.items.all()[0].track), ("Bass loop", made.id));
}

/// A lighting item at 120 bpm (two beats a second) playing one clip, beats
/// 0 to 4, from `position` with `offset` into its content.
fn lighting(position: f64, offset: f64) -> ProjectState {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    let mut lights = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        ..LightingItem::default()
    };
    let clip = Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: "Chorus".into() });
    lights.clips.insert(clip.id, clip);
    let mut item = lights.item(ItemId(1), TrackId(1), position, 4.0);
    item.offset = offset;
    let mut project = ProjectState::from_parts([Track::new(TrackId(1), "Lights")], [item]);
    project.tempo = tempo_map::TempoMap::constant(120.0, TimeSignature::default());
    project
}

fn first_clip(project: &ProjectState) -> lighting_item_preview::LightClip {
    match crate::light_previews(project).into_values().next() {
        Some(crate::ItemPreview::Lights(lights)) => lights.clips[0].clone(),
        other => panic!("a lighting face: {other:?}"),
    }
}

/// The face places a lighting item's clips where playback plays them
/// (`LightingItem::visit`): from the item's start less its offset. Its
/// start trimmed in by 1 s (offset 1), the clip it plays from the top is
/// a second under way at the item's start, not starting there.
#[test]
fn a_lighting_items_face_follows_its_trim() {
    let whole = first_clip(&lighting(0.0, 0.0));
    assert_eq!((whole.start, whole.length), (0.0, 2.0), "4 beats at 120 bpm");
    let trimmed = first_clip(&lighting(1.0, 1.0));
    assert!(
        (trimmed.start + 1.0).abs() < 1e-6 && (trimmed.length - 2.0).abs() < 1e-6,
        "{trimmed:?}"
    );
}

/// A lighting item is called by what it plays, not by its kind.
#[test]
fn a_lighting_item_is_named_by_what_it_plays() {
    let project = lighting(0.0, 0.0);
    assert_eq!(crate::item_name(&project.items.all()[0]), "Chorus");
}

/// A project whose track 1 holds `profile` on its Signal fx, with a patch
/// change item asking for `sound`.
fn rig_with_a_patch_change(profile: &signal_performance::Profile, sound: &str) -> ProjectState {
    let mut block = signal::Block::signal("40", "signal");
    block.state = Some(serde_json::to_string(profile).unwrap());
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Bass"),
        }
        .into(),
        ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(TrackId(1)),
            action: signal::ChainAction::ReplaceChain {
                chain: signal::Chain::serial("Bass", vec![block]),
            },
        }),
        ItemAction::AddItem {
            item: patch_change::PatchChange::of(sound).item(ItemId(7), TrackId(1), 2.0, 4.0),
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).expect("a rig and a patch change")
}

/// A patch change item is drawn as its patch: the patch's name, its
/// stack's colour; renamed, the item says the new name; a sound the rig
/// hasn't is shown as asked, in no colour of its own.
#[test]
fn a_patch_change_is_drawn_as_its_patch_and_follows_a_rename() {
    let mut profile = signal_performance::worship_bass("/made/up/captures");
    let stack = profile.stacks[1].clone();
    let id = signal_performance::patch_id(&stack.id.0, &stack.patches[0].id.0);
    let mut memo = crate::ItemsMemo::default();
    let rows = memo.items(&rig_with_a_patch_change(&profile, &id), None);
    assert_eq!(&*rows[0].name, stack.patches[0].name.as_str());
    assert_eq!(rows[0].color, u32::from_str_radix(stack.colour.trim_start_matches('#'), 16).ok());
    profile.stacks[1].patches[0].name = "Renamed Patch".into();
    let rows = memo.items(&rig_with_a_patch_change(&profile, &id), None);
    assert_eq!(&*rows[0].name, "Renamed Patch", "named again when the patch is renamed");
    let rows = crate::items(&rig_with_a_patch_change(&profile, "No Such Sound"), None);
    assert_eq!((&*rows[0].name, rows[0].color), ("No Such Sound", None));
}

/// On a track whose rig knows only program numbers, a patch change is in the
/// colour the track gives the program of that name.
#[test]
fn a_patch_change_is_in_the_colour_of_the_program_its_track_names() {
    let project = rig_with_a_patch_change(&signal_performance::worship_bass("/made/up/captures"), "Pedalboard Verse");
    let mut memo = crate::ItemsMemo::default();
    assert_eq!(memo.items(&project, None)[0].color, None);
    let map = note_map::NoteMap {
        programs: vec![note_map::ProgramName {
            name: "Pedalboard Verse".into(),
            colour: Some([0x12, 0x34, 0x56]),
            ..note_map::ProgramName::default()
        }],
        ..note_map::NoteMap::default()
    };
    let owner = note_map::MapOwner::Track(TrackId(1));
    let named = project.apply(&note_map::NoteMapAction::SetNoteNames { owner, map }.into()).unwrap();
    assert_eq!(memo.items(&named, None)[0].color, Some(0x0012_3456));
}

/// An automation item on a shown envelope reaches its lane (automation 06,
/// drawn by the lane's existing item art): where it is, whether it's
/// pooled, and its curve as it plays.
#[test]
fn an_automation_item_is_drawn_on_its_envelopes_lane() {
    use automation::{
        AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, Envelope, EnvelopeId, Pool, PoolId, Target,
    };
    let project = project::ProjectState::default()
        .apply_all(&[
            track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Vox"),
            }
            .into(),
            AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: vec![curve::Point::new(0.0, 0.0)],
                    visible: true,
                    ..Envelope::new(EnvelopeId(1), Target::Pan(track::TrackId(1)))
                },
            }
            .into(),
            AutomationItemAction::AddPool {
                pool: Pool {
                    id: PoolId(4),
                    length: 1.0,
                    points: vec![curve::Point::new(0.0, -1.0), curve::Point::new(1.0, 1.0)],
                },
            }
            .into(),
            AutomationItemAction::AddAutomationItem {
                item: AutomationItem::new(AutomationItemId(1), EnvelopeId(1), PoolId(4), 2.0, 2.0),
            }
            .into(),
        ])
        .expect("a pan envelope with an item");
    let pan = |at: f64, lane: f64| crate::envelope::on_curve(&project, EnvelopeId(1), at, lane, 60.0);
    assert!(pan(1.0, 0.5), "the envelope's own line is taken hold of");
    assert!(!pan(2.5, 0.5), "not the one an item plays over");
    let lanes = crate::envelope_lanes(&project, None);
    let lane = &lanes.values().next().expect("the track's lanes")[0];
    let [item] = lane.automation_items.as_slice() else {
        panic!("one item: {:?}", lane.automation_items)
    };
    assert_eq!(
        (item.start, item.length, item.pooled, item.name.as_str()),
        (2.0, 2.0, false, "Pool 4 ↻")
    );
    assert_eq!(item.points.first().map(|p| p.0), Some(2.0));
    assert_eq!(item.points.last().map(|p| p.0), Some(4.0));
    assert!(item.points.len() >= 4, "two loops of the ramp: {:?}", item.points);
}

/// The line of one lane, drawn: `(seconds, height)`.
fn drawn(project: &ProjectState) -> Vec<(f32, f32)> {
    let lanes = crate::envelope_lanes(project, None);
    lanes.values().next().expect("a lane")[0].envelope.curve.clone()
}

/// How high `line` is at `at`: its straight pieces.
fn height_at(line: &[(f32, f32)], at: f32) -> f32 {
    let next = line.iter().position(|piece| piece.0 > at).expect("a piece after it");
    let ((from, low), (to, high)) = (line[next - 1], line[next]);
    low + (high - low) * (at - from) / (to - from)
}

/// Half gain (−6 dB) is halfway between the bottom and unity. Levels
/// above unity keep their own room, right up to the maximum.
#[test]
fn a_volume_lane_is_drawn_as_it_is_heard_between_its_points() {
    let line = drawn(&project());
    assert!((height_at(&line, 2.) - 0.4).abs() < 0.001);
    assert!((height_at(&line, 3.96) - 0.008).abs() < 0.001);
    for target in [Target::Volume(BASS), Target::MasterVolume, Target::SendVolume(routing::SendId(3))] {
        let address = target.address();
        for gain in [0., 0.25, 0.5, 0.75, 1., 2., automation::MAX_GAIN] {
            let height = crate::lane_value(&address, gain);
            assert!((crate::value_at_lane(&address, height) - gain).abs() < 1e-8);
        }
    }
}

/// A step is drawn as one: level to the next point, then there.
#[test]
fn a_stepped_lane_is_drawn_in_steps() {
    let pan = Envelope {
        points: vec![
            Point {
                shape: curve::Shape::Square,
                ..Point::new(1.0, -1.0)
            },
            Point::new(3.0, 1.0),
        ],
        visible: true,
        ..Envelope::new(EnvelopeId(1), Target::Pan(BASS))
    };
    let song = ProjectState::from_parts([Track::new(BASS, "Bass")], [])
        .apply(&AutomationAction::AddEnvelope { envelope: pan }.into())
        .expect("a pan");
    assert_eq!(drawn(&song), [(1.0, 0.0), (3.0, 0.0), (3.0, 1.0)]);
}

/// A send's envelope lies under the track it leaves, named by where it
/// goes; a bypassed one says so.
#[test]
fn a_sends_envelope_has_a_lane_under_its_track() {
    use routing::{Channels, Destination, RoutingAction, Send, SendId};
    let to = Destination::Track {
        track: DRUMS,
        channels: Channels::STEREO,
    };
    let song = ProjectState::from_parts([Track::new(DRUMS, "Verb"), Track::new(BASS, "Bass")], [])
        .apply_all(&[
            RoutingAction::AddSend {
                send: Send::new(SendId(5), BASS, to),
            }
            .into(),
            AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: vec![Point::new(0.0, 1.0)],
                    visible: true,
                    bypassed: true,
                    ..Envelope::new(EnvelopeId(1), Target::SendVolume(SendId(5)))
                },
            }
            .into(),
        ])
        .expect("a send with a ride");
    let lanes = crate::envelope_lanes(&song, None);
    let lane = &lanes["2"][0];
    assert_eq!(lane.envelope.name, "Verb / Volume");
    assert!(lane.bypassed && !lane.armed);
}

/// Trim uses the gain lane scale too. +3 dB there and back.
#[test]
fn a_trim_lane_reaches_over_unity() {
    let trim = parameters::Address {
        holder: parameters::Holder::Track(BASS.0),
        parameter: parameters::ParameterId::Name(parameters::strip::TRIM_VOLUME.into()),
    };
    let up = 10_f64.powf(3.0 / 20.0);
    let height = crate::lane_value(&trim, up);
    assert!(height < 1.0 && height > crate::lane_value(&trim, 1.0));
    assert!((crate::value_at_lane(&trim, height) - up).abs() < 1e-3);
}

/// A lane is worked out once: a fader leaves them all as they were, and a
/// drag on one is that one's alone.
#[test]
fn the_lanes_are_kept_until_what_they_show_changes() {
    let song = project();
    let mut memo = crate::LanesMemo::default();
    let (lanes, made) = memo.lanes(&song, None);
    assert_eq!(lanes, crate::envelope_lanes(&song, None));
    let quieter = song
        .apply(
            &MixerAction::SetMute {
                id: DRUMS.into(),
                muted: true,
            }
            .into(),
        )
        .expect("a mute");
    assert_eq!(memo.lanes(&quieter, None).1, made, "a mute draws no lane again");
    let edit = crate::envelope::add_point(&song, VOLUME, 2.0, 1.0).expect("a point");
    let draft = crate::envelope::draft(&song, VOLUME, &edit, 1.0).expect("drafted");
    assert_eq!(memo.lanes(&song, Some(&draft)), (crate::envelope_lanes(&song, Some(&draft)), made));
    let Edit::Project(add) = edit else { panic!("one action") };
    let (lanes, again) = memo.lanes(&song.apply(&add).expect("added"), None);
    assert_eq!((lanes["2"][0].envelope.points.len(), again), (3, made + 1));
}

#[test]
fn mute_draws_steps_even_for_linear_points() {
    let mute = Envelope {
        points: vec![Point::new(1.0, 0.0), Point::new(3.0, 1.0)],
        visible: true,
        ..Envelope::new(EnvelopeId(1), Target::Mute(BASS))
    };
    assert_eq!(crate::drawn_curve(&project(), &mute), [(1.0, 0.0), (3.0, 0.0), (3.0, 1.0)]);
}

#[test]
fn master_automation_has_its_own_lane() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let mut env = Envelope::new(EnvelopeId(99), Target::MasterVolume);
    env.visible = true;
    let song = project::ProjectState::default()
        .apply(&AutomationAction::AddEnvelope { envelope: env }.into())
        .unwrap();
    assert_eq!(crate::envelope_lanes(&song, None)["master"][0].id, EnvelopeId(99));
}

mod item_curves {
    use super::*;
    use crate::automation_items::{self as items, Grip};
    use automation::{AutomationItemAction as A, AutomationItemId as Id, PoolId};
    use timeline::{ItemCurve, ItemWave, Presence, Range};
    fn step(song: &ProjectState, edits: Vec<A>) -> ProjectState {
        song.apply_all(&edits.into_iter().map(ProjectAction::AutomationItems).collect::<Vec<_>>())
            .expect("one change")
    }

    fn made() -> ProjectState {
        let song = project();
        let presence = Presence {
            time_selection: Some(Range { start: 1., end: 3. }),
            ..Default::default()
        };
        step(
            &song,
            items::plan(
                &song,
                &presence,
                ItemCurve::Capture {
                    envelope: VOLUME,
                    points: false,
                },
            )
            .unwrap(),
        )
    }

    #[test]
    fn an_area_becomes_an_item_and_returns_to_lane_points() {
        let song = step(
            &made(),
            vec![A::SetPoolPoints {
                pool: PoolId(1),
                points: vec![Point::new(0., 0.75), Point::new(1., 0.9), Point::new(2., 0.25)],
            }],
        );
        let (_, edit) = items::choices(&song, Id(1), 2.)
            .into_iter()
            .find(|(name, _)| *name == "Convert to points")
            .expect("convert the captured part back");
        let Edit::Together(actions) = edit else { panic!("one undo") };
        let after = song.apply_all(&actions).unwrap();
        assert!(after.automation_items.items().is_empty());
        let env = song.automation.get(VOLUME).unwrap();
        for n in 0..=400 {
            let at = f64::from(n) / 100.;
            let before = song.automation_items.value_at(env, at).unwrap();
            let now = after.automation.get(VOLUME).unwrap().value_at(at).unwrap();
            assert!((before - now).abs() < 1e-8);
        }
    }

    #[test]
    fn converting_to_points_is_unavailable_on_a_muted_or_overlapping_item() {
        let id = Id(1);
        for action in [
            A::SetAutomationItemMuted { id, muted: true },
            A::DuplicateAutomationItem {
                id,
                at: 2.,
                new_id: Id(2),
                new_pool: None,
            },
        ] {
            let song = step(&made(), vec![action]);
            assert!(
                !items::choices(&song, id, 1.5)
                    .iter()
                    .any(|(label, _)| *label == "Convert to points")
            );
        }
    }

    #[test]
    fn capture_keeps_the_source_and_gives_pool_points_local_times() {
        let song = made();
        assert_eq!(song.automation, project().automation);
        let pool = song.automation_items.pool(PoolId(1)).unwrap();
        assert_eq!(pool.points, [Point::new(0., 0.75), Point::new(2., 0.25)]);
        let env = song.automation.get(VOLUME).unwrap();
        let picked = Presence {
            envelope_points: Some(automation::PointSet {
                envelope: VOLUME,
                ids: env.point_ids.clone(),
            }),
            ..Default::default()
        };
        let from_points = items::plan(
            &song,
            &picked,
            ItemCurve::Capture {
                envelope: VOLUME,
                points: true,
            },
        )
        .unwrap();
        let second = step(&song, from_points);
        assert_eq!(second.automation_items.pool(PoolId(2)).unwrap().points, env.points);
        assert!(
            items::plan(
                &song,
                &Presence::default(),
                ItemCurve::Capture {
                    envelope: VOLUME,
                    points: true
                }
            )
            .is_none()
        );
    }

    #[test]
    fn drag_is_snapped_and_left_trim_keeps_the_same_sound() {
        let song = made();
        let snap = crate::snapping::Snapping {
            step: Some(0.5),
            swing: false,
            relative: false,
        };
        let drag = |grip, from, to| items::drag(&song, Id(1), grip, from, to, 0.4, snap).unwrap();
        let Edit::Project(move_it) = drag(Grip::Move, 1.5, 1.99) else {
            panic!()
        };
        assert_eq!(song.apply(&move_it).unwrap().automation_items.items()[0].at, 1.5);
        let Edit::Project(trim) = drag(Grip::Left, 1., 1.48) else {
            panic!()
        };
        let after = song.apply(&trim).unwrap();
        let env = song.automation.get(VOLUME).unwrap();
        assert_eq!(after.automation_items.value_at(env, 2.), song.automation_items.value_at(env, 2.));
        let Edit::Together(stretch) = drag(Grip::Stretch, 3., 5.01) else {
            panic!()
        };
        let slow = song.apply_all(&stretch).unwrap();
        assert_eq!(slow.automation_items.items()[0].rate, 0.5);
        assert_eq!(slow.automation_items.value_at(env, 3.), Some(0.5));
        let Edit::Project(trim) = drag(Grip::Right, 3., 2.4) else {
            panic!()
        };
        assert_eq!(song.apply(&trim).unwrap().automation_items.items()[0].length, 1.5);
    }

    #[test]
    fn split_glue_and_pool_changes_leave_unrelated_instances_alone() {
        let song = made();
        let id = Id(1);
        let both = step(&song, vec![A::SplitAutomationItem { id, at: 2., new_id: Id(2) }]);
        let glued = step(&both, items::plan(&both, &Presence::default(), ItemCurve::Glue { id }).unwrap());
        assert_eq!(glued.automation_items.items().len(), 1);
        let env = song.automation.get(VOLUME).unwrap();
        for time in [0.75, 1., 1.5, 2., 2.75, 3.25] {
            assert_eq!(
                glued.automation_items.value_at(env, time),
                song.automation_items.value_at(env, time)
            );
        }
        let copy = step(
            &song,
            vec![A::DuplicateAutomationItem {
                id,
                at: 3.,
                new_id: Id(2),
                new_pool: None,
            }],
        );
        let Edit::Project(change) = items::point(&copy, id, None, 2., 0.2).unwrap() else {
            panic!()
        };
        let updated = copy.apply(&change).unwrap();
        assert_eq!(updated.automation_items.value_at(env, 4.), Some(0.25));
        let detached = step(
            &copy,
            vec![A::Unpool {
                id: Id(2),
                new_pool: PoolId(2),
            }],
        )
        .apply(&change)
        .unwrap();
        assert_eq!(detached.automation_items.value_at(env, 4.), Some(0.5));
    }

    #[test]
    fn note_generators_use_the_song_tempo() {
        let song = made();
        for wave in [ItemWave::Sine, ItemWave::Square, ItemWave::Triangle, ItemWave::Saw, ItemWave::Ramp] {
            let changed = step(
                &song,
                items::plan(
                    &song,
                    &Presence::default(),
                    ItemCurve::Shape {
                        id: Id(1),
                        wave,
                        denominator: 8,
                    },
                )
                .unwrap(),
            );
            let pool = changed.automation_items.pool(PoolId(1)).unwrap();
            assert!((pool.length - 1. / 3.).abs() < 1e-9);
            assert!(changed.automation_items.items()[0].loops);
            assert!(!pool.points.is_empty());
        }
    }
}

#[test]
fn moved_items_reuse_the_gain_read_for_the_row() {
    let track = track::TrackId(1);
    let id = item::ItemId(1);
    let mut audio = audio_item::AudioItem::new("kit.wav");
    audio.gain = 0.5;
    let mut song = project::ProjectState::from_parts([track::Track::new(track, "Kit")], [audio.item(id, track, 0., 1.)]);
    let mut memo = crate::ItemsMemo::default();
    memo.items(&song, None);
    let reads = memo.next;
    song.items.update_one(id, |old| {
        Some(item::Item {
            position: 1.,
            ..old.clone()
        })
    });
    memo.items(&song, None);
    assert_eq!(memo.next, reads);
    assert_eq!(memo.gain_db(id), crate::drag::gain::of(song.items.get(id).unwrap()));
    assert!(memo.gain_db(id).is_some());
}
