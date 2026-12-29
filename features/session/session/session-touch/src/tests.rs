//! What the pages decide, as plain values.

use std::collections::BTreeSet;
use std::sync::Arc;

use effect_chains::{EffectsAction, Owner};
use item::ItemId;
use marker::{MarkId, Marker, MarkerAction, Region};
use media::{Decoded, MediaId, MediaPeaks};
use mixer::{Levels, MixerAction, StripId};
use mixer_view_model::Edit;
use parameters::{Normalized, ParameterId};
use progress_view_model::song;
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, Send, SendId};
use signal::{AssetRef, ChainAction};
use track::{Track, TrackAction, TrackId};
use transport::TransportAction;

use crate::arrange::{Block, Pinch, flags, in_sight, is_tap, lanes, shape, ticks, zoomed};
use crate::bars::{is_light, landing, names, position};
use crate::effect::{Graph, Shown};
use crate::far::{Far, is_down};
use crate::frame::{FxDepth, Kept, Mode, Page, Slots, beside, standing};
use crate::live::Turned;
use crate::mix::{Goes, buses, dragged, goes, meter, rows, set_gain};
use crate::places::{Spot, left_at, spots};
use crate::play::{back, bars_between, bars_left, forward, loop_press, minutes, now};
use crate::record::armables;
use crate::undo::History;
use crate::upright::columns;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const VOX: TrackId = TrackId(3);
const MONITOR: TrackId = TrackId(4);

fn after(project: ProjectState, actions: impl IntoIterator<Item = ProjectAction>) -> ProjectState {
    actions
        .into_iter()
        .fold(project, |project, action| project.apply(&action).expect("applies"))
}

/// A verse and a chorus, 16 s each at 120 in 4/4 (8 bars), and four tracks,
/// the kick in the drums, the vocal sent to a monitor.
fn a_song() -> ProjectState {
    let region = |id, start, end, name: &str| Region {
        lane: Some(1),
        ..Region::new(MarkId(id), start, end, name)
    };
    let kick = Track {
        parent: Some(DRUMS),
        ..Track::new(KICK, "Kick")
    };
    after(
        ProjectState::default(),
        [
            MarkerAction::AddRegion {
                region: region(1, 0.0, 16.0, "Verse"),
            }
            .into(),
            MarkerAction::AddRegion {
                region: region(2, 16.0, 32.0, "Chorus"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(DRUMS, "Drums"),
            }
            .into(),
            TrackAction::AddTrack { track: kick }.into(),
            TrackAction::AddTrack {
                track: Track::new(VOX, "Vox"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(MONITOR, "Vox mon"),
            }
            .into(),
            RoutingAction::AddSend {
                send: Send::to_track(SendId(7), VOX, MONITOR),
            }
            .into(),
        ],
    )
}

#[test]
fn letters_on_a_light_section_are_dark() {
    for light in ["#facc15", "#ffffff", "#7fe0c0"] {
        assert!(is_light(light), "{light}");
    }
    for dark in ["#2f9e6e", "#2f6fee", "#9b59e0", "#4f7fa8", "#ef4444", "no colour"] {
        assert!(!is_light(dark), "{dark}");
    }
}

#[test]
fn the_section_now_and_the_bars_left_in_it() {
    let project = a_song();
    let song = song(&project);
    assert_eq!(song.sections.len(), 2);
    assert_eq!(now(&song, 17.0).name, "Chorus");
    assert_eq!(bars_between(&project.tempo, 0.0, 16.0), 8);
    assert_eq!(bars_left(&project.tempo, &song, 0.0), 8);
    assert_eq!(bars_left(&project.tempo, &song, 15.0), 1, "in the last bar: this one");
    assert_eq!(minutes(72.9), "1:12");
}

#[test]
fn back_is_this_sections_start_then_the_one_befores() {
    let song = song(&a_song());
    assert_eq!(back(&song, 20.0), 16.0);
    assert_eq!(back(&song, 16.5), 0.0, "just in: the one before");
    assert_eq!(back(&song, 0.0), 0.0);
    assert_eq!((forward(&song, 3.0), forward(&song, 20.0)), (Some(16.0), None));
}

#[test]
fn the_loop_button_loops_this_section_and_stops() {
    let song = song(&a_song());
    assert_eq!(
        loop_press(&song, 17.0, false),
        [
            TransportAction::SetLoopRange { start: 16.0, end: 32.0 },
            TransportAction::SetLooping { on: true }
        ]
    );
    assert_eq!(loop_press(&song, 17.0, true), [TransportAction::SetLooping { on: false }]);
}

#[test]
fn the_foot_has_only_the_pages_there_are() {
    let names = |slots: &Slots, mode| slots.foot(mode, false).iter().map(|page| page.name()).collect::<Vec<_>>();
    let none = Slots::default();
    assert_eq!(names(&none, Mode::Mix), ["Play", "TCP", "Arrange", "Mix", "FX"]);
    assert_eq!(names(&none, Mode::Live), ["Play", "Songs", "Mix", "FX"]);
    let page = || Some(dioxus::prelude::VNode::empty());
    let all = Slots {
        review: page(),
        chart: page(),
        lyrics: page(),
        ..none.clone()
    };
    assert_eq!(names(&all, Mode::Mix), ["Play", "TCP", "Arrange", "Mix", "FX", "Review"]);
    assert_eq!(names(&all, Mode::Live), ["Play", "Songs", "Chart", "Lyrics", "Mix", "FX"]);
    // Recording is offered where something records.
    assert_eq!(none.modes(false), [Mode::Mix, Mode::Live]);
    assert_eq!(none.modes(true), Mode::ALL);
    assert_eq!(none.foot(Mode::Record, true), [Page::Play, Page::Tracks, Page::Takes]);
}

#[test]
fn what_a_device_remembers_is_read_as_it_was_written() {
    for mode in Mode::ALL {
        for (transport, progress) in [(true, true), (true, false), (false, true), (false, false)] {
            let kept = Kept { mode, transport, progress };
            assert_eq!(Kept::read(&kept.written()), kept);
        }
    }
    assert_eq!(Kept::read("Edit"), Kept::default(), "a mode of a later app");
    assert_eq!(Kept::read(""), Kept::default(), "cut off as it was written");
}

#[test]
fn back_from_an_effect_is_the_macro_it_was_opened_from() {
    let effect = |from: Option<&str>| FxDepth::Effect {
        block: effect_chains::BlockId(7),
        from: from.map(str::to_owned),
    };
    let punch = FxDepth::Macro("Punch".to_owned());
    assert_eq!(effect(Some("Punch")).out(), Some(punch.clone()));
    assert_eq!(effect(None).out(), Some(FxDepth::All));
    assert_eq!(punch.out(), Some(FxDepth::All));
    assert_eq!(FxDepth::All.out(), None);
}

#[test]
fn the_effects_shown_are_a_strips_that_is_there() {
    let song = a_song();
    let kick = StripId::Track(KICK);
    assert_eq!(standing(&song, Some(kick)), Some(kick));
    assert_eq!(standing(&song, Some(StripId::MASTER)), Some(StripId::MASTER));
    let first = Some(StripId::Track(DRUMS));
    assert_eq!(standing(&song, Some(StripId::Track(TrackId(99)))), first);
    assert_eq!(standing(&song, None), first);
    assert_eq!(standing(&ProjectState::default(), Some(kick)), None);
    // Round and round, the master between the last and the first.
    assert_eq!(beside(&song, StripId::Track(DRUMS), 1), kick);
    assert_eq!(beside(&song, StripId::Track(DRUMS), -1), StripId::MASTER);
    assert_eq!(beside(&song, StripId::MASTER, 1), StripId::Track(DRUMS));
}

#[test]
fn a_finger_let_go_along_the_song_lands_on_a_bar() {
    let project = a_song();
    let song = song(&project);
    let at = |through| landing(&song, &project.tempo, through);
    // 32 s, a bar every 2 s.
    assert_eq!((song.start, song.length()), (0.0, 32.0));
    assert_eq!(at(0.27), Some(8.0));
    assert_eq!(at(0.29), Some(10.0));
    assert_eq!((at(-1.0), at(2.0)), (Some(0.0), Some(30.0)), "never its end");
    assert_eq!(position(&project.tempo, 8.5), "5.2.00");
    assert_eq!(position(&project.tempo, 8.75), "5.2.50");
}

#[test]
fn the_sections_names_are_all_whole_or_all_short() {
    let part = |id, start, end, name: &str| Region::new(MarkId(id), start, end, name);
    let named = |parts: [Region; 3], room| {
        let add = |region| MarkerAction::AddRegion { region }.into();
        let mut project = ProjectState::default();
        for region in parts {
            project = project.apply(&add(region)).expect("it's added");
        }
        names(&song(&project), room)
    };
    let even = || {
        [
            part(1, 0.0, 10.0, "Verse 1"),
            part(2, 10.0, 20.0, "Chorus"),
            part(3, 20.0, 30.0, "Bridge"),
        ]
    };
    assert_eq!(named(even(), 380.0), ["Verse 1", "Chorus", "Bridge"]);
    assert_eq!(named(even(), 150.0), ["VS 1", "CH", "BR"]);
    // One that has no room makes them all short; one with none at all is bare.
    let brief = [
        part(1, 0.0, 2.0, "Intro"),
        part(2, 2.0, 16.0, "Chorus"),
        part(3, 16.0, 30.0, "Your turn"),
    ];
    assert_eq!(named(brief, 380.0), ["IN", "CH", "Your turn"]);
    let sliver = [part(1, 0.0, 0.5, "Intro"), part(2, 0.5, 16.0, "Chorus"), part(3, 16.0, 30.0, "")];
    assert_eq!(named(sliver, 380.0), ["", "CH", ""]);
}

#[test]
fn an_open_groups_tracks_stand_beside_it() {
    let song = a_song();
    let names = |open: &[TrackId]| {
        let open = open.iter().copied().collect();
        let columns = columns(&song, &open, None).into_iter();
        columns.map(|column| (column.row.name, column.depth)).collect::<Vec<_>>()
    };
    let of = |name: &str, depth| (name.to_owned(), depth);
    assert_eq!(names(&[]), [of("Drums", 0), of("Vox", 0), of("Vox mon", 0)]);
    assert_eq!(names(&[DRUMS])[..2], [of("Drums", 0), of("Kick", 1)]);
}

#[test]
fn groups_first_their_tracks_behind() {
    let project = a_song();
    let names = |group| rows(&project, group, None).into_iter().map(|row| row.name).collect::<Vec<_>>();
    assert_eq!(names(None), ["Drums", "Vox", "Vox mon"]);
    assert_eq!(names(Some(DRUMS)), ["Kick"]);
    assert!(rows(&project, None, None)[0].folder);
}

#[test]
fn a_monitors_mix_sets_its_sends_and_makes_one_where_theres_none() {
    let project = a_song();
    assert_eq!(buses(&project), [(MONITOR, "Vox mon".to_owned())]);
    let into = rows(&project, None, Some(MONITOR));
    assert_eq!(
        into.iter().map(|row| (row.name.as_str(), row.gain)).collect::<Vec<_>>(),
        [("Drums", 0.0), ("Vox", 1.0)],
        "the monitor itself left out"
    );
    assert_eq!(
        set_gain(&project, &into[1], Some(MONITOR), 0.5),
        RoutingAction::SetSendLevel { id: SendId(7), gain: 0.5 }.into()
    );
    let Edit::Project(made) = set_gain(&project, &into[0], Some(MONITOR), 0.5) else {
        panic!("the project's")
    };
    let project = after(project, [made]);
    assert_eq!(rows(&project, None, Some(MONITOR))[0].gain, 0.5);
    assert_eq!(project.mixer.strip(DRUMS).gain, 1.0, "its own fader left alone");
}

#[test]
fn a_fader_goes_as_far_as_the_finger_and_stops_at_its_ends() {
    assert_eq!(dragged(0.5, 50.0, 200.0), 0.75);
    assert_eq!((dragged(0.5, 500.0, 200.0), dragged(0.5, -500.0, 200.0)), (1.0, 0.0));
    let of = |hold| {
        meter(&Levels {
            hold_left: hold,
            ..Levels::default()
        })
    };
    assert_eq!((of(0.0), of(1.0)), (0.0, 1.0));
    assert!((of(0.1) - 2.0 / 3.0).abs() < 1e-6);
}

#[test]
fn a_shut_group_is_one_lane_with_what_is_in_it() {
    let mut item = item::Item::new(item::ItemId(1), KICK, "audio", 2.0, 4.0);
    item.color = Some(0x20_40_60);
    let project = after(a_song(), [item::ItemAction::AddItem { item }.into()]);
    let open = lanes(&project, &BTreeSet::new());
    assert_eq!(
        open.iter().map(|lane| (lane.name.as_str(), lane.blocks.len())).collect::<Vec<_>>(),
        [("Drums", 0), ("Kick", 1), ("Vox", 0), ("Vox mon", 0)]
    );
    let shut = lanes(&project, &BTreeSet::from([DRUMS]));
    assert_eq!(
        shut.iter().map(|lane| (lane.name.as_str(), lane.blocks.len())).collect::<Vec<_>>(),
        [("Drums", 1), ("Vox", 0), ("Vox mon", 0)]
    );
    assert_eq!(shut[0].blocks[0].colour, "#204060", "the item's own, at its edge");
    assert_eq!(
        shut[0].ground.as_deref(),
        Some(rows(&project, None, None)[0].colour.as_str()),
        "on the group's"
    );
    assert!(open.iter().chain(&shut[1..]).all(|lane| lane.ground.is_none()));
}

#[test]
fn only_what_is_in_sight_is_drawn_and_specks_as_one() {
    let block = |start, length| Block {
        start,
        length,
        colour: String::new(),
        muted: false,
        waves: Vec::new(),
    };
    let blocks = [block(0.0, 1.0), block(10.0, 0.1), block(10.1, 0.1), block(50.0, 1.0)];
    assert_eq!(in_sight(&blocks, 5.0, 40.0, 10.0).len(), 1);
    assert_eq!(in_sight(&blocks, 5.0, 40.0, 100.0).len(), 2);
}

#[test]
fn bar_lines_thin_out_as_the_song_shrinks() {
    let project = a_song();
    let bars = |zoom| ticks(&project, 0.0, 16.0, zoom).into_iter().map(|(bar, _)| bar).collect::<Vec<_>>();
    assert_eq!(bars(40.0), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(bars(10.0), [1, 5]);
    assert_eq!(zoomed(10.0, 0.01, 4.0), 4.0, "never smaller than the whole song");
}

#[test]
fn what_is_between_two_fingers_stays_between_them() {
    // At 10 px a second, scrolled to 100: 30 s is under the middle of a phone.
    let pinch = Pinch::begin(80.0, 200.0, 100.0, 10.0);
    let (zoom, left) = pinch.to(160.0, 200.0, 1.0);
    assert_eq!((zoom, (left + 200.0) / zoom), (20.0, 30.0));
    let (zoom, left) = pinch.to(160.0, 120.0, 1.0);
    assert_eq!((left + 120.0) / zoom, 30.0, "and goes where they go");
    assert_eq!(pinch.to(1.0, 200.0, 4.0), (4.0, 0.0), "the whole song at least");
}

#[test]
fn a_press_that_stops_the_lanes_goes_nowhere() {
    assert!(!is_tap(1_000.0, 950.0));
    assert!(is_tap(1_000.0, 700.0));
    assert!(is_tap(0.0, f64::NEG_INFINITY), "never moved");
}

#[test]
fn a_marker_has_the_room_before_the_next() {
    let add = |id, at| {
        ProjectAction::from(MarkerAction::AddMarker {
            marker: Marker::new(MarkId(id), at, "Fill"),
        })
    };
    let project = after(ProjectState::default(), [add(1, 20.0), add(2, 10.0), add(3, 21.0)]);
    let seen = |from, to| {
        flags(&project, from, to, 10.0)
            .into_iter()
            .map(|(mark, room)| (mark.at, room))
            .collect::<Vec<_>>()
    };
    assert_eq!(seen(0.0, 20.5), [(10.0, 98.0), (20.0, 30.0)], "one a thumb still finds");
    assert_eq!(seen(20.5, 30.0), [(21.0, 220.0)]);
}

#[test]
fn every_track_but_a_group_can_be_armed() {
    let project = after(a_song(), [MixerAction::SetRecordArm { id: VOX, armed: true }.into()]);
    let armed: Vec<_> = armables(&project).into_iter().map(|row| (row.name, row.armed)).collect();
    assert_eq!(
        armed,
        [("Kick".to_owned(), false), ("Vox".to_owned(), true), ("Vox mon".to_owned(), false)]
    );
    let _ = StripId::Track(VOX);
}

#[test]
fn a_drag_is_one_step_back_and_again() {
    let mut project = a_song();
    let mut history = History::default();
    let make = |project: &mut ProjectState, history: &mut History, action: ProjectAction| {
        history.did(project, &action);
        *project = project.apply(&action).expect("applies");
    };
    make(
        &mut project,
        &mut history,
        MixerAction::SetMute {
            id: StripId::Track(VOX),
            muted: true,
        }
        .into(),
    );
    history.hold(true);
    // A send made by the drag, then moved.
    make(
        &mut project,
        &mut history,
        RoutingAction::AddSend {
            send: Send::to_track(SendId(8), DRUMS, MONITOR),
        }
        .into(),
    );
    for gain in [0.2, 0.4, 0.6] {
        make(
            &mut project,
            &mut history,
            RoutingAction::SetSendLevel { id: SendId(8), gain }.into(),
        );
    }
    history.hold(false);
    let dragged = project.clone();
    project = after(project, history.step(true));
    assert!(project.routing.send(SendId(8)).is_none(), "one step takes the send away");
    assert!(project.mixer.strip(VOX).muted, "and nothing before it");
    project = after(project, history.step(false));
    assert_eq!(project, dragged);
    history.step(true);
    let _ = after(project, history.step(true));
    assert!(history.step(true).is_empty());
}

#[test]
fn a_shut_groups_waveform_is_the_loudest_of_its_recordings_each_where_it_plays() {
    let recorded = |loud: f32| {
        let mono = (0..48_000 * 4).map(|n| if n % 2 == 0 { loud } else { -loud }).collect();
        Arc::new(MediaPeaks::of(&Decoded::new(48_000, 48_000, vec![mono])))
    };
    let known = |media: &MediaId| match media.0.as_str() {
        "quiet.wav" => Some(recorded(0.25)),
        "loud.wav" => Some(recorded(0.5)),
        _ => None,
    };
    let add = |id, track, name: &str, at, gain| {
        let audio = audio_item::AudioItem {
            gain,
            ..audio_item::AudioItem::new(name)
        };
        let item = audio.item(ItemId(id), track, at, 4.0);
        item::ItemAction::AddItem { item }.into()
    };
    let project = after(
        a_song(),
        [
            add(1, DRUMS, "quiet.wav", 0.0, 1.0),
            add(2, KICK, "loud.wav", 2.0, 1.0),
            add(3, KICK, "gone.wav", 0.0, 1.0),
        ],
    );
    let shut = lanes(&project, &BTreeSet::from([DRUMS]));
    let drawn = in_sight(&shut[0].blocks, 0.0, 10.0, 1.0);
    assert_eq!((drawn.len(), drawn[0].waves.len()), (1, 3), "one block of three recordings");
    let loudest = shape(&drawn[0], 0.0, 1.0, 6, known);
    let near = |found: f32, wanted: f32| (found - wanted).abs() < 0.01;
    for (found, wanted) in loudest.iter().zip([0.25, 0.25, 0.5, 0.5, 0.5, 0.5]) {
        assert!(near(*found, wanted), "{loudest:?}");
    }
    assert!(
        shape(&drawn[0], 0.0, 1.0, 6, |_| None).is_empty(),
        "nothing known: no line that says silence"
    );
}

/// A loop is drawn as it sounds: its recording again and again, not once
/// with silence after it.
#[test]
fn a_looped_recording_is_drawn_the_whole_way_along() {
    let one = (0..48_000).map(|n| if n % 2 == 0 { 0.5 } else { -0.5 }).collect();
    let peaks = Arc::new(MediaPeaks::of(&Decoded::new(48_000, 48_000, vec![one])));
    let drawn_as = |looped| {
        let mut item = audio_item::AudioItem::new("beat.wav").item(ItemId(1), KICK, 0.0, 4.0);
        item.loop_source = looped;
        let project = after(a_song(), [item::ItemAction::AddItem { item }.into()]);
        let shut = lanes(&project, &BTreeSet::from([DRUMS]));
        let drawn = in_sight(&shut[0].blocks, 0.0, 10.0, 1.0);
        shape(&drawn[0], 0.0, 1.0, 4, |_| Some(peaks.clone()))
    };
    let heard = |loudest: Vec<f32>| loudest.into_iter().map(|loud| loud > 0.45).collect::<Vec<_>>();
    assert_eq!(heard(drawn_as(false)), [true, false, false, false], "it ends after its second");
    assert_eq!(heard(drawn_as(true)), [true; 4]);
}

#[test]
fn only_a_line_thats_down_takes_no_press() {
    let far = |cut, heard| Far {
        cut,
        heard,
        ..Far::default()
    };
    assert!(is_down(Some(&far(true, false))));
    assert!(!is_down(Some(&far(false, false))), "its sound is late, or it's just joined");
    assert!(!is_down(Some(&far(false, true))));
    assert!(!is_down(None), "this device's own song");
}

#[test]
fn a_finger_scrolling_the_mixer_moves_no_fader() {
    assert_eq!(goes(4.0, -6.0), Goes::Nowhere, "a tap's tremble");
    assert_eq!(goes(-24.0, 5.0), Goes::Along);
    assert_eq!(goes(3.0, 40.0), Goes::Elsewhere);
    assert_eq!(goes(20.0, 16.0), Goes::Elsewhere, "a thumb's scroll is never quite upright");
}

#[test]
fn a_marker_is_left_named_and_taken_back() {
    let song = a_song();
    let mark = left_at(&song.marks, 5.0);
    assert_eq!(mark.id, MarkId(3), "after the regions' numbers too");
    let mut history = History::default();
    let mut made = song.clone();
    let steps = [
        MarkerAction::AddMarker { marker: mark.clone() },
        MarkerAction::RenameMarker {
            id: mark.id,
            name: "Too loud".into(),
        },
        MarkerAction::RemoveMarker { id: mark.id },
    ];
    let mut seen = vec![made.clone()];
    for step in steps {
        let step = ProjectAction::from(step);
        history.did(&made, &step);
        made = after(made, [step]);
        seen.push(made.clone());
    }
    let named: Vec<_> = seen[2].marks.markers().iter().map(|mark| mark.name.as_str()).collect();
    assert_eq!(named, ["Too loud"]);
    for before in seen.iter().rev().skip(1) {
        made = after(made, history.step(true));
        assert_eq!(made.marks, before.marks);
    }
}

#[test]
fn places_are_the_sections_and_markers_as_they_come() {
    let song_with = after(
        a_song(),
        [MarkerAction::AddMarker {
            marker: marker::Marker::new(MarkId(9), 16.0, "Drop"),
        }
        .into()],
    );
    let named: Vec<String> = spots(&song(&song_with), &song_with.marks)
        .into_iter()
        .map(|spot| match spot {
            Spot::Section(n) => format!("section {n}"),
            Spot::Mark(mark) => mark.name,
        })
        .collect();
    assert_eq!(named, ["section 0", "section 1", "Drop"]);
}

#[test]
fn a_strips_pan_and_an_effects_controls_are_taken_back() {
    let song = a_song();
    let (id, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:comp").expect("offered");
    let Edit::Project(add) = add else { panic!("one action") };
    let song = after(song, [add]);
    let shown = |song: &ProjectState| Shown::of(song, id, |_| comp::parameters()).expect("there");
    let mut history = History::default();
    let mut made = song.clone();
    let steps = [
        vec![shown(&song).set("threshold", -20.5), shown(&song).set("threshold", -31.0)],
        vec![
            shown(&song).set("ratio", 6.0),
            shown(&song).set("threshold", -12.0),
            shown(&song).set("ratio", 8.0),
        ],
        vec![
            MixerAction::SetPan {
                id: StripId::Track(VOX),
                pan: -0.5,
            }
            .into(),
        ],
    ];
    let mut seen = vec![made.clone()];
    for step in steps {
        history.hold(true);
        for action in step {
            history.did(&made, &action);
            made = after(made, [action]);
        }
        history.hold(false);
        seen.push(made.clone());
    }
    let back = shown(&made).reset("ratio").expect("it was moved");
    history.did(&made, &back);
    made = after(made, [back]);
    assert_eq!(shown(&made).value("ratio", 0.0), 4.0, "where it starts");
    assert_eq!(shown(&made).reset("ratio"), None, "and there's nothing to put back");
    for before in seen.iter().rev() {
        made = after(made, history.step(true));
        assert_eq!(&made, before);
    }
}

/// An effect's own face turns several controls in one edit, and chooses its
/// file: each hand's work is one step back.
#[test]
fn what_an_effects_own_face_does_is_taken_back() {
    let song = a_song();
    let (id, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:comp").expect("offered");
    let Edit::Project(add) = add else { panic!("one action") };
    let song = after(song, [add]);
    let block = |song: &ProjectState| song.effects.block(id.0).expect("there").2.clone();
    let (layer, of) = (Shown::of(&song, id, |_| comp::parameters()).expect("there").layer, block(&song).id);
    let edit = |changes: &[(&str, f64)]| ChainAction::EditBlock {
        layer: layer.clone(),
        block: of.clone(),
        changes: changes.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect(),
        editor: None,
    };
    let steps = [
        vec![edit(&[("threshold", -20.5)]), edit(&[("threshold", -31.0)])],
        vec![edit(&[("threshold", -12.0), ("ratio", 6.0)]), edit(&[("mix", 40.0)])],
        vec![ChainAction::SetBlockAsset {
            layer: layer.clone(),
            block: of.clone(),
            asset: Some(AssetRef::path("a room.wav")),
        }],
        vec![ChainAction::SetBlockState {
            layer: layer.clone(),
            block: of.clone(),
            state: Some("another".into()),
        }],
    ];
    let mut history = History::default();
    let mut seen = vec![song.clone()];
    let mut made = song;
    for step in steps {
        history.hold(true);
        for action in step {
            let action = ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(VOX),
                action,
            });
            history.did(&made, &action);
            made = after(made, [action]);
        }
        history.hold(false);
        seen.push(made.clone());
    }
    assert!(block(&made).params.is_empty(), "another state lets go of what was set");
    for before in seen[..seen.len() - 1].iter().rev() {
        made = after(made, history.step(true));
        assert_eq!(&made, before);
    }
    for then in &seen[1..] {
        made = after(made, history.step(false));
        assert_eq!(&made, then);
    }
}

/// An older song has an effect's values under numbers: a row shows what
/// plays, and puts back to where it starts, not to what the song had.
#[test]
fn an_older_songs_effect_shows_what_plays() {
    let song = a_song();
    let (id, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:comp").expect("offered");
    let Edit::Project(add) = add else { panic!("one action") };
    let song = after(song, [add]);
    let shown = |song: &ProjectState| Shown::of(song, id, |_| comp::parameters()).expect("there");
    let list = comp::parameters();
    let ratio = list
        .iter()
        .position(|has| has.id == ParameterId::name("ratio"))
        .expect("it has one");
    let older = after(song.clone(), [shown(&song).set(&ratio.to_string(), 0.5)]);
    let plays = list[ratio].plain(Normalized::new(0.5));
    assert_ne!(plays, list[ratio].default);
    assert_eq!(shown(&older).value("ratio", 0.0), plays);
    let back = shown(&older).reset("ratio").expect("it isn't where it starts");
    let back = after(older, [back]);
    assert_eq!(shown(&back).value("ratio", 0.0), list[ratio].default);
    assert_eq!(shown(&back).reset("ratio"), None);
}

/// A reverb's decay and pre-delay and a delay's time are each kept three or
/// two ways, and one of them plays: that one has its row, the others none.
#[test]
fn a_time_has_the_row_that_is_heard() {
    let song = a_song();
    let of = |id: &str, parameters: fn() -> Vec<parameters::Parameter>, set: &[(&str, f64)]| {
        let (block, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), id).expect("offered");
        let Edit::Project(add) = add else { panic!("one action") };
        let song = after(song.clone(), [add]);
        let shown = |song: &ProjectState| Shown::of(song, block, |_| parameters()).expect("there");
        let set: Vec<_> = set.iter().map(|(key, value)| shown(&song).set(key, *value)).collect();
        shown(&after(song, set)).keys(None)
    };
    let times = |(first, others): (Vec<String>, Vec<String>), of: &[&str]| -> Vec<String> {
        let all = first.into_iter().chain(others);
        all.filter(|key| of.contains(&key.as_str())).collect()
    };
    let reverb = |set: &[(&str, f64)]| {
        use reverb::id::{DECAY, DECAY_NOTE, DECAY_TIME, PREDELAY, PREDELAY_NOTE};
        let all = [DECAY, DECAY_TIME, DECAY_NOTE, PREDELAY, PREDELAY_NOTE];
        times(of("fts:reverb", reverb::parameters, set), &all)
    };
    assert_eq!(reverb(&[]), ["decay", "predelay"]);
    assert_eq!(reverb(&[("decay_mode", 1.0)]), ["decay_time", "predelay"], "in seconds");
    assert_eq!(
        reverb(&[("77", 0.5)]),
        ["decay_time", "predelay"],
        "an older song's, under its place"
    );
    assert_eq!(
        reverb(&[("decay_mode", 2.0), ("pre_sync", 1.0)]),
        ["decay_div", reverb::id::PREDELAY_NOTE]
    );

    let delay = |set: &[(&str, f64)]| times(of("fts:delay", delay::parameters, set), &["time_l", "time_r", "div_l", "div_r"]);
    assert_eq!(delay(&[("time_sync", 0.0)]), ["time_l", "time_r"], "in ms");
    assert_eq!(delay(&[("time_sync", 1.0)]), ["div_l", "div_r"], "as notes");
}

#[test]
fn a_compressor_shows_what_is_reached_for_first() {
    let song = a_song();
    let (id, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:comp").expect("offered");
    let Edit::Project(add) = add else { panic!("one action") };
    let shown = Shown::of(&after(song, [add]), id, |_| comp::parameters()).expect("there");
    let (first, others) = shown.keys(None);
    assert_eq!(first[..4], ["threshold", "ratio", "attack", "release"]);
    assert_eq!(first.len(), 10, "each is one of its controls");
    assert!(others.iter().all(|key| !key.starts_with("mb_")), "it has one band");
    assert!(
        shown.colour().is_some() && shown.colour_of("mb_ratio_1").is_none(),
        "one colour, its kind's"
    );
}

#[test]
fn an_eqs_dots_are_where_its_bands_are() {
    let song = a_song();
    let (id, add) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:eq").expect("offered");
    let Edit::Project(add) = add else { panic!("one action") };
    let song = after(song, [add]);
    let shown = |song: &ProjectState| Shown::of(song, id, |_| eq::parameters()).expect("there");
    assert_eq!(shown(&song).bands().iter().map(|band| band.n).collect::<Vec<_>>(), [1, 2]);
    let (n, add) = shown(&song).new_band().expect("room for one");
    let song = after(song, add);
    let band = shown(&song).bands()[2];
    assert_eq!((n, band.n, band.hz, band.gain), (3, 3, 1_000.0, Some(0.0)));
    let graph = Graph { width: 378.0, room: 15.0 };
    let (x, y) = (graph.x(band.hz), graph.y(0.0));
    assert_eq!(graph.at(&shown(&song).bands(), x + 20.0, y - 20.0), Some(band), "a thumb is wide");
    assert_eq!(graph.at(&shown(&song).bands(), x, y - 60.0), None);
    assert!((graph.hz(x) - 1_000.0).abs() < 1e-6 && graph.db(y).abs() < 1e-9);
    let (first, others) = shown(&song).keys(Some(3));
    assert_eq!(first, ["freq_3", "gain_3", "q_3", "type_3", "output_gain", "model"]);
    assert!(others.contains(&"dynrange_3".to_owned()) && !others.contains(&"dynrange_2".to_owned()));
    let colour = |song: &ProjectState, key| shown(song).colour_of(key);
    assert_eq!(colour(&song, "gain_3"), colour(&song, "q_3"), "a band has one colour");
    let higher = after(song.clone(), [shown(&song).set("freq_3", 8_000.0)]);
    assert_ne!(colour(&song, "gain_3"), colour(&higher, "gain_3"), "its frequency's");
    assert_eq!(colour(&song, "output_gain"), None);
    let neve = shown(&after(song.clone(), [shown(&song).set("model", 2.0)]));
    assert!(
        neve.keys(None)
            .0
            .iter()
            .all(|key| key.starts_with("neve_") || key == "output_gain" || key == "model")
    );
}

#[test]
fn effects_off_together_are_each_as_they_were() {
    let song = a_song();
    let (_, eq) = mixer_view_model::inserts::add(&song, Owner::Track(VOX), "fts:eq").expect("offered");
    let Edit::Project(eq) = eq else { panic!("one action") };
    let strip = StripId::Track(VOX);
    let shown = |song: &ProjectState| {
        let shown = crate::strip::whole(song, strip).expect("there");
        (shown.effects_on, shown.effects.iter().map(|row| row.enabled).collect::<Vec<_>>())
    };
    let song = after(song, [eq]);
    assert_eq!(shown(&song), (true, vec![true]));
    let off = after(song, [crate::strip::effects_on(strip, false)]);
    assert_eq!(shown(&off), (false, vec![true]));
    assert_eq!(shown(&after(off, [crate::strip::effects_on(strip, true)])), (true, vec![true]));
}

#[test]
fn a_compressors_figure_is_the_deepest_just_now_and_its_picture_keeps_every_peak() {
    let mut by = vec![0.0; 480];
    // Long ago, a moment ago, and none since.
    (by[100], by[470]) = (-12.0, -3.26);
    let mut came = vec![-60.0; 480];
    came[241] = -2.0;
    let feeds = vec![("gain_reduction_trace".to_owned(), by.clone()), ("input_trace".to_owned(), came)];
    assert_eq!(crate::live::glow(&feeds), 0.0, "an old peak no longer lights the tile");
    assert_eq!(crate::live::glow(&[("gain_reduction_trace".into(), vec![0.0, -6.0])]), 0.5);
    assert_eq!(crate::live::glow(&[]), 0.0);
    let turned = Turned::of(&feeds).expect("it turns down");
    assert_eq!(turned.says(), "-3.3 dB");
    assert!(turned.by.len() <= 160 && turned.by.contains(&-12.0), "one point wide, and drawn");
    assert!(turned.came.contains(&-2.0));
    by[470] = -0.01;
    let rested = Turned::of(&[("gain_reduction_trace".to_owned(), by)]).expect("it plays");
    assert_eq!(rested.says(), "0.0 dB");
    assert!(rested.came.is_empty(), "what comes in isn't said by all");
    assert_eq!(
        Turned::of(&[("input".to_owned(), vec![-9.0, -9.0])]),
        None,
        "an effect that doesn't"
    );
}

/// The first turn of a macro brings its effect in: one drag, one step.
#[test]
fn a_macros_first_turn_is_taken_back_whole() {
    let song = a_song();
    let sets = macro_sets::Sets::factory();
    let owner = Owner::Track(KICK);
    let page = |song: &ProjectState| sets.page(&macro_sets::Place::of(song, owner).expect("there"));
    let first = page(&song);
    let punch = first.cell("Punch").expect("a kick's");
    assert!(punch.adds.is_some());
    let mut history = History::default();
    let mut made = song.clone();
    history.hold(true);
    for to in [0.2, 0.4, 0.7] {
        let actions = page(&made)
            .cell("Punch")
            .expect("it stays")
            .turned(&made, owner, Normalized::new(to));
        for action in actions {
            history.did(&made, &action);
            made = after(made, [action]);
        }
    }
    history.hold(false);
    let turned = made.clone();
    made = after(made, history.step(true));
    assert_eq!(made.effects, song.effects, "nothing of it is left");
    assert!(history.step(true).is_empty(), "it was one step");
    made = after(made, history.step(false));
    assert_eq!(made.effects, turned.effects, "and it can be had again");
}

#[test]
fn the_strips_to_go_to_are_the_last_ones_the_buses_and_the_folders() {
    let song = a_song();
    let named = |used: &[StripId], shown| -> Vec<(&str, Vec<(String, usize)>)> {
        let all = crate::strips::to_go_to(&song, used, Some(shown));
        let named = |strips: Vec<crate::strips::To>| strips.into_iter().map(|to| (to.name, to.deep)).collect();
        all.into_iter().map(|(of, strips)| (of, named(strips))).collect()
    };
    let is = |names: &[(&str, usize)]| names.iter().map(|(name, deep)| ((*name).to_owned(), *deep)).collect::<Vec<_>>();
    let buses = ("Buses", is(&[("Master", 0), ("Vox mon", 0)]));
    let tracks = ("Tracks", is(&[("Drums", 0), ("Kick", 1), ("Vox", 0)]));
    assert_eq!(named(&[], VOX.into()), [buses.clone(), tracks.clone()]);
    // Not the one that shows, nor one that's gone.
    let used = [VOX.into(), StripId::MASTER, TrackId(99).into(), KICK.into()];
    let last = ("Last used", is(&[("Master", 0), ("Kick", 0)]));
    assert_eq!(named(&used, VOX.into()), [last, buses, tracks]);
}

#[test]
fn a_strip_worked_on_is_one_of_the_last_five() {
    let mut place = crate::FxPlace::default();
    for n in [1, 2, 3, 2, 4, 5, 6, 7, 8] {
        place = place.chosen(TrackId(n).into());
    }
    let used: Vec<StripId> = [8, 7, 6, 5, 4, 2].map(|n| TrackId(n).into()).into();
    assert_eq!(place.used, used, "the last five and the one shown");
}
