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

/// Someone else, doing a bit of everything: what a second window draws of
/// them, each by its presence page.
fn sam() -> Someone {
    let mut sam = Someone { key: "2-2".into(), name: "Sam Lee".into(), initials: "SL".into(), hue: 200, ..Someone::default() };
    sam.presence.edit_cursor = 3.0;
    sam.presence.time_selection = Some(timeline::Range { start: 1.0, end: 2.0 });
    sam.presence.razor = vec![timeline::RazorArea { track: DRUMS, range: timeline::Range { start: 4.0, end: 5.0 } }];
    sam.presence.items = vec![ItemId(10)];
    sam.presence.tracks = vec![KICK];
    sam.pointer = Some((timeline::Spot { seconds: 2.5, track: Some(BASS), down: 0.5 }, timeline::Tool::Razor));
    sam.gesture = Some(timeline::Gesture::Item { item: ItemId(11), how: timeline::Reshape::Copy, track: DRUMS, start: 6.0, end: 12.0, fade_in: 0.0, fade_out: 0.0 });
    sam
}

#[test]
fn every_kind_of_someone_elses_presence_is_drawn_by_its_page_as_theirs() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let mut ana = Someone { key: "3-3".into(), name: "Ana".into(), initials: "AN".into(), hue: 84, ..Someone::default() };
        ana.gesture = Some(timeline::Gesture::Marquee {
            from: timeline::Spot { seconds: 1.0, track: Some(DRUMS), down: 0.2 },
            to: timeline::Spot { seconds: 3.0, track: Some(BASS), down: 0.8 },
        });
        let people = use_signal(move || vec![sam(), ana.clone()]);
        rsx! {
            ArrangementView { project: project(), timeline: Timeline::default(), play_position: play, execute: execute(), people: Some(people.into()) }
        }
    }
    let html = render(app);
    for kind in ["time", "razor", "cursor", "item", "track", "ghost", "pointer"] {
        assert_eq!(html.matches(&format!("data-presence=\"{kind}\" data-person=\"Sam Lee\"")).count(), 1, "Sam's {kind}");
    }
    assert_eq!(html.matches("data-presence=\"marquee\" data-person=\"Ana\"").count(), 1, "Ana's marquee");
    // Their colours as the pages are handed them: hsl(200 70% 60%) and
    // hsl(84 70% 60%); their initials on what has room for a tag.
    assert!(html.contains("rgb(82,177,224)"), "Sam's colour");
    assert!(html.contains("rgb(167,224,82)"), "Ana's colour");
    assert!(html.contains(">SL<"), "Sam's initials");
    assert!(html.contains("Sam Lee · razor · Bass"), "Sam's pointer says the tool and the track");
    assert!(html.contains("+ Bass DI"), "the copy on its way names the item");
}

#[test]
fn your_own_selection_is_the_same_page_with_no_tag() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let people = use_signal(move || vec![sam()]);
        let mut mine = Timeline::default();
        mine.presence.time_selection = Some(timeline::Range { start: 5.0, end: 6.0 });
        let me = Someone { key: "1-1".into(), name: "Cody".into(), initials: "CO".into(), hue: 0, is_me: true, ..Someone::default() };
        rsx! {
            ArrangementView { project: project(), timeline: mine, play_position: play, execute: execute(), people: Some(people.into()), me }
        }
    }
    let html = render(app);
    // (Someone idle is faded by FTS's `person.active`, once Frame applies a
    // bound opacity: `theme`'s ignored `a_muted_item_and_someone_idle_are_drawn_faded`.)
    assert_eq!(html.matches("data-presence=\"time\" data-person=\"Cody\"").count(), 1, "your own time selection, by the same page");
    assert!(html.contains("data-time-selection=\"5.000-6.000\""), "named as before");
    assert!(!html.contains(">CO<"), "no tag on your own");
}

/// A pack decides how someone else looks: the test pack
/// (`tests/packs/absurd`) draws another person's selected item as a giant
/// orange X with their name shouted over it, and their pointer as a square.
/// The view is the same code.
#[test]
fn a_pack_draws_someone_elses_selection_and_pointer_its_own_way_with_no_code_change() {
    fn app() -> Element {
        let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs/absurd");
        let absurd = theme::Look::open(&pack, None, Some(&theme::Look::fts())).expect("the test pack reads");
        use_context_provider(|| theme::current::CurrentLook(Signal::new(std::sync::Arc::new(absurd))));
        let play = use_signal(|| 0.0f32);
        let people = use_signal(move || vec![sam()]);
        rsx! {
            ArrangementView { project: project(), timeline: Timeline::default(), play_position: play, execute: execute(), people: Some(people.into()) }
        }
    }
    let html = render(app);
    assert!(html.contains("MINE: Sam Lee"), "the pack's shout over Sam's item");
    assert!(html.contains("stroke=\"rgb(255,136,0)\" stroke-width=\"4\""), "the pack's orange X");
    let pointer = html.split("data-presence=\"pointer\"").nth(1).expect("Sam's pointer");
    assert!(pointer.contains("width:40px; height:40px"), "drawn at the pack's size");
    assert!(!pointer.split("</div>").next().unwrap_or("").contains("<path"), "a square, not FTS's arrow");
}

/// Nothing about other people is drawn outside a page (#1137): no source
/// file of this crate paints a person's colour itself (`hsl(` from a hue);
/// every presence page is handed `person.color` and draws it.
#[test]
fn no_presence_is_drawn_in_code() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut drawn_here = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the sources").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source");
                if text.lines().any(|line| line.contains("hsl(") && !line.trim_start().starts_with("//")) {
                    drawn_here.push(path.display().to_string());
                }
            }
        }
    }
    assert_eq!(drawn_here, Vec::<String>::new(), "a person's colour painted in code");
}
