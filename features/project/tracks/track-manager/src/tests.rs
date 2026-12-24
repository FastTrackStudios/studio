//! The rows with plain values from the golden session, every gesture as
//! the actions it sends, and the table drawn and pressed with no screen.

use std::{cell::RefCell, rc::Rc};

use actions::Action;
use blitz_traits::events::Modifiers;
use dioxus::prelude::*;
use headless_window::Headless;
use mixer::{Input, MixerAction, StripId};
use project::ProjectState;
use timeline::{Pick, TimelineAction};
use timeline_view_model::gesture::TrackPress;
use track::{TrackAction, TrackId};

use super::*;

const GUIDE: TrackId = TrackId(1);
const CLICK: TrackId = TrackId(2);
const SHAKER: TrackId = TrackId(3);
const KICK: TrackId = TrackId(8);
const KICK_IN: TrackId = TrackId(10);

fn golden() -> ProjectState {
    (*golden_session::project()).clone()
}

fn row(rows: &[TrackRow], id: TrackId) -> &TrackRow {
    rows.iter().find(|row| row.id == id).expect("the track has a row")
}

#[test]
fn every_track_of_the_song_is_a_row_in_order_with_its_values() {
    let project = golden();
    let rows = rows(&project, &[]);
    assert_eq!(rows.len(), project.tracks.len());
    assert_eq!(
        rows.iter().map(|row| row.number).collect::<Vec<_>>(),
        (1..=rows.len()).collect::<Vec<_>>()
    );
    let guide = row(&rows, GUIDE);
    assert_eq!(
        (guide.name.as_str(), guide.depth, guide.folder, guide.muted),
        ("Guide", 0, true, true)
    );
    assert_eq!(guide.colour, Some(0xf1_f5_f9));
    let kick_in = row(&rows, KICK_IN);
    assert_eq!((kick_in.name.as_str(), kick_in.depth), ("In", 3), "Drums › Kick › Sum › In");
    assert_eq!(kick_in.input, "In 1");
    assert!(kick_in.items > 0, "the kick's mic has the song's takes on it");
    assert_eq!(row(&rows, KICK).input, "MIDI 31 · ch all");
    assert!(
        rows.iter().all(|row| row.in_arrangement),
        "the song shows every track in the arrangement"
    );
    for row in &rows {
        assert_eq!(
            row.in_mixer,
            !project.mixer.look(row.id).hidden_in_mixer,
            "{}: in the mixer as the song says",
            row.name
        );
    }
    assert!(
        rows.iter().any(|row| !row.in_mixer),
        "the golden song hides its DI tracks from the mixer"
    );
    assert!(rows.iter().any(|row| row.effects > 0), "and has effects on some");
    let items: usize = rows.iter().map(|row| row.items).sum();
    assert_eq!(items, project.items.all().len(), "every item counted on its track");
}

#[test]
fn a_row_says_a_track_left_out_of_a_panel_and_what_is_picked() {
    let project = golden()
        .apply(&MixerAction::SetShownInMixer { id: CLICK, shown: false }.into())
        .expect("allowed");
    let rows = rows(&project, &[CLICK, SHAKER]);
    assert!(!row(&rows, CLICK).in_mixer && row(&rows, CLICK).in_arrangement);
    assert_eq!(
        rows.iter().filter(|row| row.selected).map(|row| row.id).collect::<Vec<_>>(),
        [CLICK, SHAKER]
    );
}

#[test]
fn a_filter_keeps_the_names_that_hold_it_whatever_their_case() {
    let rows = rows(&golden(), &[]);
    let kept = filtered(&rows, "  KICK ");
    assert!(!kept.is_empty() && kept.iter().all(|row| row.name.to_lowercase().contains("kick")));
    assert_eq!(filtered(&rows, "").len(), rows.len(), "no filter keeps every row");
    assert!(filtered(&rows, "no track is called this").is_empty());
}

#[test]
fn inputs_read_as_a_person_says_them() {
    assert_eq!(input_words(None, None), "—");
    assert_eq!(input_words(Some(Input::Audio { channel: 2 }), None), "In 3");
    assert_eq!(input_words(Some(Input::Stereo { channel: 0 }), None), "In 1/2");
    assert_eq!(
        input_words(
            Some(Input::Midi {
                device: None,
                channel: None
            }),
            None
        ),
        "MIDI all"
    );
    assert_eq!(
        input_words(
            Some(Input::Midi {
                device: Some(2),
                channel: Some(10)
            }),
            None
        ),
        "MIDI 2 · ch 10"
    );
    let keys = mixer::MidiPort::new("in:Keystation 61", "Keystation 61");
    assert_eq!(
        input_words(
            Some(Input::Midi {
                device: Some(0),
                channel: None
            }),
            Some(&keys)
        ),
        "Keystation 61 · ch all",
        "the port it keeps"
    );
}

#[test]
fn a_switch_in_a_row_not_picked_switches_that_track_alone() {
    let rows = rows(&golden(), &[CLICK, SHAKER]);
    assert_eq!(
        switch(&rows, Switch::Mute, GUIDE),
        vec![Action::from(MixerAction::SetMute {
            id: StripId::Track(GUIDE),
            muted: false
        })]
    );
    assert_eq!(
        switch(&rows, Switch::Arrangement, KICK),
        vec![Action::from(MixerAction::SetShownInArrangement { id: KICK, shown: false })]
    );
    assert!(switch(&rows, Switch::Solo, TrackId(9999)).is_empty(), "no such track: nothing");
}

#[test]
fn a_switch_in_a_picked_row_switches_every_picked_track_its_way_as_one_gesture() {
    // The guide is muted, the click and the shaker aren't: muting the
    // click mutes the three picked, the guide already so left alone.
    let rows = rows(&golden(), &[GUIDE, CLICK, SHAKER]);
    let sent = switch(&rows, Switch::Mute, CLICK);
    assert_eq!(
        sent,
        vec![
            Action::from(MixerAction::SetMute {
                id: StripId::Track(CLICK),
                muted: true
            }),
            MixerAction::SetMute {
                id: StripId::Track(SHAKER),
                muted: true
            }
            .into()
        ]
    );
    // From the guide's row, unmuting: only the guide was muted.
    assert_eq!(
        switch(&rows, Switch::Mute, GUIDE),
        vec![Action::from(MixerAction::SetMute {
            id: StripId::Track(GUIDE),
            muted: false
        })]
    );
    let armed = switch(&rows, Switch::Arm, SHAKER);
    assert_eq!(armed.len(), 3, "each picked track armed");
    let applied = golden()
        .apply_all(&armed.iter().filter_map(Action::project).collect::<Vec<_>>())
        .expect("every action applies");
    assert!([GUIDE, CLICK, SHAKER].iter().all(|id| applied.mixer.strip(*id).armed));
}

#[test]
fn a_press_picks_as_the_track_panel_does() {
    let shown = [GUIDE, CLICK, SHAKER, TrackId(4)];
    let (only, anchor) = press(CLICK, TrackPress::Only, None, &shown);
    assert_eq!(
        only,
        Action::from(TimelineAction::SelectTracks {
            tracks: vec![CLICK],
            how: Pick::Only
        })
    );
    let (range, kept) = press(TrackId(4), TrackPress::Range, Some(anchor), &shown);
    assert_eq!(
        range,
        Action::from(TimelineAction::SelectTracks {
            tracks: vec![CLICK, SHAKER, TrackId(4)],
            how: Pick::Add
        })
    );
    assert_eq!(kept, CLICK, "a range keeps its anchor");
    let (toggled, _) = press(GUIDE, TrackPress::Toggle, Some(CLICK), &shown);
    assert_eq!(
        toggled,
        Action::from(TimelineAction::SelectTracks {
            tracks: vec![GUIDE],
            how: Pick::Toggle
        })
    );
}

#[test]
fn a_rename_is_trimmed_and_nothing_when_it_changes_nothing() {
    let project = golden();
    assert_eq!(
        rename(&project, CLICK, "  Clicks "),
        Some(
            TrackAction::RenameTrack {
                id: CLICK,
                name: "Clicks".into()
            }
            .into()
        )
    );
    assert_eq!(rename(&project, CLICK, "Click"), None, "its own name");
    assert_eq!(rename(&project, CLICK, "   "), None, "no name");
    assert_eq!(rename(&project, TrackId(9999), "Gone"), None);
}

/// What the table sent, every call.
#[derive(Clone, Default)]
struct Sent(Rc<RefCell<Vec<Vec<Action>>>>);

impl PartialEq for Sent {
    fn eq(&self, other: &Sent) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Props, Clone, PartialEq)]
struct BenchProps {
    selected: Vec<TrackId>,
    sent: Sent,
}

#[allow(non_snake_case)]
fn Bench(props: BenchProps) -> Element {
    let sent = props.sent.clone();
    // The panel fills what the dock gives it: here, the window.
    rsx! {
        div { style: "width:1100px; height:700px; display:flex;",
            TrackManager {
                project: golden(),
                selected: props.selected.clone(),
                execute: move |actions: Vec<Action>| sent.0.borrow_mut().push(actions),
            }
        }
    }
}

fn mounted(selected: Vec<TrackId>) -> (Headless, Sent) {
    let sent = Sent::default();
    let vdom = VirtualDom::new_with_props(
        Bench,
        BenchProps {
            selected,
            sent: sent.clone(),
        },
    );
    let mut window = Headless::new(vdom, (1100, 700), 0.0);
    window.settle(0.0);
    (window, sent)
}

#[test]
fn the_table_draws_the_songs_tracks_and_a_switch_sends_its_action() {
    let (mut window, sent) = mounted(vec![]);
    let tree = window.tree().snapshot();
    assert!(
        tree.contains("Track Manager") && tree.contains(&format!("{} tracks", golden().tracks.len())),
        "{tree}"
    );
    assert!(window.find("[data-track-row=\"1\"]").is_some(), "the guide's row");
    assert!(tree.contains("Shaker"), "names drawn");
    let mute = window
        .middle("[data-track-row=\"3\"] [data-switch=mute]")
        .expect("the shaker's mute");
    window.down(mute, 10.0);
    window.up(mute, 20.0);
    assert_eq!(
        *sent.0.borrow(),
        vec![vec![Action::from(MixerAction::SetMute {
            id: StripId::Track(SHAKER),
            muted: true
        })]]
    );
}

#[test]
fn a_press_on_a_row_picks_it_and_shift_picks_the_range() {
    let (mut window, sent) = mounted(vec![]);
    let click = window.middle("[data-track-name=\"2\"]").expect("the click's name");
    window.down(click, 10.0);
    window.up(click, 20.0);
    let count = window.middle("[data-track-name=\"4\"]").expect("the count's name");
    window.hold(Modifiers::SHIFT);
    window.down(count, 600.0);
    window.up(count, 610.0);
    window.hold(Modifiers::empty());
    assert_eq!(
        *sent.0.borrow(),
        vec![
            vec![Action::from(TimelineAction::SelectTracks {
                tracks: vec![CLICK],
                how: Pick::Only
            })],
            vec![Action::from(TimelineAction::SelectTracks {
                tracks: vec![CLICK, SHAKER, TrackId(4)],
                how: Pick::Add
            })],
        ]
    );
}

#[test]
fn a_switch_in_a_picked_row_is_one_call_for_every_picked_track() {
    let (mut window, sent) = mounted(vec![CLICK, SHAKER]);
    let solo = window
        .middle("[data-track-row=\"2\"] [data-switch=solo]")
        .expect("the click's solo");
    window.down(solo, 10.0);
    window.up(solo, 20.0);
    assert_eq!(
        *sent.0.borrow(),
        vec![vec![
            Action::from(MixerAction::SetSolo { id: CLICK, soloed: true }),
            MixerAction::SetSolo { id: SHAKER, soloed: true }.into()
        ]]
    );
}
