//! The arrangement and the track panel drawn for a small project built by
//! actions, rendered to HTML with dioxus-ssr: a row for every track, a box
//! for every item, the markers and regions on their lanes, a shown
//! envelope in its own lane, and a folder shut in the timeline hiding what
//! it holds. The gestures are pure functions, tested in
//! `timeline-view-model`.

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use dioxus::prelude::*;
use item::{ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use project::{ProjectAction, ProjectState};
use timeline::{Timeline, TimelineAction};
use timeline_view::{ArrangementView, TrackPanel};
use timeline_view_model::{Edit, Refusal, people::Someone};
use track::{Track, TrackAction, TrackId};

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const BASS: TrackId = TrackId(3);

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
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        ItemAction::AddItem {
            item: AudioItem::new("media/Kick In.wav").item(ItemId(10), KICK, 0.0, 4.0),
        }
        .into(),
        ItemAction::AddItem {
            item: AudioItem::new("media/Bass DI.wav").item(ItemId(11), BASS, 2.0, 6.0),
        }
        .into(),
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(20), 4.0, "Chorus hit"),
        }
        .into(),
        MarkerAction::AddRegion {
            region: Region::new(MarkId(21), 0.0, 8.0, "Verse 1"),
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope {
                points: vec![Point::new(0.0, 1.0), Point::new(6.0, 0.25)],
                visible: true,
                ..Envelope::new(EnvelopeId(30), Target::Volume(BASS))
            },
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).expect("the project builds")
}

fn execute() -> Callback<Edit, Result<(), Refusal>> {
    Callback::new(|_: Edit| Ok(()))
}

fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_arrangement_draws_tracks_items_marks_and_envelope_lanes() {
    fn app() -> Element {
        let play = use_signal(|| 1.5f32);
        rsx! {
            ArrangementView {
                project: project(),
                timeline: Timeline::default(),
                play_position: play,
                execute: execute(),
            }
        }
    }
    let html = render(app);
    for name in ["Drums", "Kick", "Bass"] {
        assert!(html.contains(name), "{name}'s row is in the track panel");
    }
    // Each item's box carries its media's name.
    assert!(html.contains("Kick In"));
    assert!(html.contains("Bass DI"));
    assert!(html.contains("Chorus hit"), "the marker is on its lane");
    assert!(html.contains("Verse 1"), "the region is on its lane");
    // The bass's shown volume envelope gets a lane, named in the panel.
    assert!(html.contains("Volume"));
}

#[test]
fn a_folder_shut_in_the_timeline_hides_its_tracks_and_their_items() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let timeline = Timeline::default()
            .apply(&TimelineAction::FoldTrack { track: DRUMS, folded: true })
            .expect("folds");
        rsx! {
            ArrangementView {
                project: project(),
                timeline,
                play_position: play,
                execute: execute(),
            }
        }
    }
    let html = render(app);
    assert!(html.contains("Drums"));
    assert!(!html.contains("Kick In"), "the kick's item is inside the shut folder");
    assert!(html.contains("Bass DI"));
}

#[test]
fn the_track_panel_draws_a_row_per_track() {
    fn app() -> Element {
        rsx! {
            TrackPanel {
                project: project(),
                execute: Callback::new(|_: mixer_view_model::Edit| Ok(())),
            }
        }
    }
    let html = render(app);
    assert!(html.contains("data-testid=\"tcp-panel\""));
    for name in ["Drums", "Kick", "Bass"] {
        assert!(html.contains(name), "{name} has a row");
    }
}

#[test]
fn an_item_someone_else_has_selected_is_outlined_in_their_colour() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let mut sam = Someone { key: "2-2".into(), name: "Sam".into(), initials: "SA".into(), hue: 200, ..Someone::default() };
        sam.presence.items = vec![ItemId(11)];
        let people = use_signal(move || vec![sam.clone()]);
        rsx! {
            ArrangementView {
                project: project(),
                timeline: Timeline::default(),
                play_position: play,
                execute: execute(),
                people: Some(people.into()),
            }
        }
    }
    let html = render(app);
    // The pack's `selection.item` over the bass item, carrying the person:
    // their hue as the page is handed it, hsl(200 70% 60%).
    assert_eq!(html.matches("data-presence=\"item\"").count(), 1, "one selected item, someone else's");
    assert!(html.contains("data-person=\"Sam\""), "named");
    assert!(html.contains("rgb(82,177,224)"), "in their colour");
}
