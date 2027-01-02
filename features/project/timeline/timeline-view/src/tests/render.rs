//! The arrangement and the track panel drawn for a small project built by
//! actions, rendered to HTML with dioxus-ssr: a row for every track, a box
//! for every item, the markers and regions on their lanes, a shown
//! envelope in its own lane, and a folder shut in the timeline hiding what
//! it holds. The gestures are pure functions, tested in
//! `timeline-view-model`.

use crate::{ArrangementView, TrackPanel};
use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use dioxus::prelude::*;
use item::{ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use project::{ProjectAction, ProjectState};
use timeline::{Timeline, TimelineAction};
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
                // Automation shown (hidden by default).
                timeline: Timeline { view: timeline::View { automation: true, ..timeline::View::default() }, .. Timeline::default() },
                play_position: play,
                execute: execute(),
                on_geometry: move |geometry| PUBLISHED.with(|held| *held.borrow_mut() = Some(geometry)),
            }
        }
    }
    render(app);
    // The track panel's rows and the lanes are painted by the canvas: what
    // they show is what's published.
    let geometry = PUBLISHED
        .with(|held| held.borrow().clone())
        .expect("the view published its geometry");
    let rows: Vec<&str> = geometry.of_kind("tcp-row").map(|row| row.text("name")).collect();
    for name in ["Drums", "Kick", "Bass"] {
        assert!(rows.contains(&name), "{name}'s row is in the track panel: {rows:?}");
    }
    // Each item is published with its media's name.
    let names = item_names();
    assert!(names.contains(&"Kick In".to_owned()), "{names:?}");
    assert!(names.contains(&"Bass DI".to_owned()), "{names:?}");
    // (The marker and the region are painted on their bands by the canvas:
    // `bands.rs`'s tests.)
    // The bass's shown volume envelope gets a lane, named.
    assert!(geometry.of_kind("envelope-lane").any(|lane| lane.text("name") == "Volume"));
}

#[test]
fn a_folder_shut_in_the_timeline_hides_its_tracks_and_their_items() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let timeline = Timeline::default()
            .apply(&TimelineAction::FoldTrack {
                track: DRUMS,
                folded: true,
            })
            .expect("folds");
        rsx! {
            ArrangementView {
                project: project(),
                timeline,
                play_position: play,
                execute: execute(),
                on_geometry: move |geometry| PUBLISHED.with(|held| *held.borrow_mut() = Some(geometry)),
            }
        }
    }
    render(app);
    let geometry = PUBLISHED
        .with(|held| held.borrow().clone())
        .expect("the view published its geometry");
    assert!(
        geometry.of_kind("tcp-row").any(|row| row.text("name") == "Drums"),
        "the folder's row"
    );
    let names = item_names();
    assert!(
        !names.contains(&"Kick In".to_owned()),
        "the kick's item is inside the shut folder: {names:?}"
    );
    assert!(names.contains(&"Bass DI".to_owned()), "{names:?}");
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

/// Someone else's presence is the canvas's to draw (`presence` places it):
/// the view puts no element in the window for it.
#[test]
fn someone_elses_presence_puts_no_element_in_the_window() {
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let mut sam = Someone {
            key: "2-2".into(),
            name: "Sam".into(),
            initials: "SA".into(),
            hue: 200,
            ..Someone::default()
        };
        sam.presence.items = vec![ItemId(11)];
        sam.presence.time_selection = Some(timeline::Range { start: 1.0, end: 2.0 });
        sam.pointer = Some((
            timeline::Spot {
                seconds: 2.5,
                track: Some(BASS),
                down: 0.5,
            },
            timeline::Tool::Razor,
        ));
        let people = use_signal(move || vec![sam.clone()]);
        rsx! {
            ArrangementView { project: project(), timeline: Timeline::default(), play_position: play, execute: execute(), people: Some(people.into()) }
        }
    }
    let html = render(app);
    assert!(!html.contains("data-presence"), "no presence element");
    assert!(!html.contains("rgb(82,177,224)"), "nothing in Sam's colour");
}

/// Nothing about other people is drawn outside a page (#1137): no source
/// file of this crate paints a person's colour itself (`hsl(` from a hue);
/// every presence page is handed `person.color` and draws it.
#[test]
fn no_presence_is_drawn_in_code() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // The tests (this one names the call it looks for) are not drawing code.
    let tests = [src.join("tests"), src.join("tests.rs")];
    let mut stack = vec![src];
    let mut drawn_here = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the sources").flatten() {
            let path = entry.path();
            if tests.contains(&path) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source");
                if text
                    .lines()
                    .any(|line| line.contains("hsl(") && !line.trim_start().starts_with("//"))
                {
                    drawn_here.push(path.display().to_string());
                }
            }
        }
    }
    assert_eq!(drawn_here, Vec::<String>::new(), "a person's colour painted in code");
}

thread_local! {
    static PUBLISHED: std::cell::RefCell<Option<std::sync::Arc<tool::Geometry>>> = const { std::cell::RefCell::new(None) };
}

/// The names of the items the last render published.
fn item_names() -> Vec<String> {
    let geometry = PUBLISHED
        .with(|held| held.borrow().clone())
        .expect("the view published its geometry");
    geometry.of_kind("item").map(|item| item.text("name").to_owned()).collect()
}

fn published(look: Option<theme::Look>) -> std::sync::Arc<tool::Geometry> {
    thread_local! {
        static LOOK: std::cell::RefCell<Option<theme::Look>> = const { std::cell::RefCell::new(None) };
    }
    LOOK.with(|held| *held.borrow_mut() = look);
    fn app() -> Element {
        if let Some(look) = LOOK.with(|held| held.borrow().clone()) {
            use_context_provider(|| theme::current::CurrentLook(Signal::new(std::sync::Arc::new(look))));
        }
        let play = use_signal(|| 0.0f32);
        let mut timeline = Timeline::default();
        timeline.presence.items = vec![ItemId(11)];
        timeline.presence.razor = vec![timeline::RazorArea {
            track: KICK,
            range: timeline::Range { start: 1.0, end: 2.0 },
        }];
        rsx! {
            ArrangementView {
                project: project(),
                timeline,
                play_position: play,
                execute: execute(),
                on_geometry: move |geometry| PUBLISHED.with(|held| *held.borrow_mut() = Some(geometry)),
            }
        }
    }
    PUBLISHED.with(|held| *held.borrow_mut() = None);
    render(app);
    PUBLISHED
        .with(|held| held.borrow().clone())
        .expect("the view published its geometry")
}

/// The arrangement publishes what it draws (#1138): its lanes, its items
/// (nested in their lanes, with their fields) and each item page's hit
/// areas as child anchors, this person's selection, razor areas, and time
/// across as an axis.
#[test]
fn the_arrangement_publishes_its_lanes_items_hit_areas_and_selection() {
    let geometry = published(None);
    assert_eq!(geometry.view, "arrangement");
    let bass = geometry.get("item:11").expect("the bass item");
    assert_eq!(bass.parent.as_deref(), Some("lane:3"));
    assert!(bass.flag("selected"));
    assert_eq!((bass.num("start"), bass.num("length")), (2.0, 6.0));
    let x = geometry.to_px(tool::Along::X, "seconds", 2.0).expect("time across");
    assert!((bass.rect.x - x).abs() < 0.01, "at its start: {} and {x}", bass.rect.x);
    let start = geometry.get("item:11@start").expect("its trim-start hit area");
    assert_eq!((start.kind.as_str(), start.parent.as_deref()), ("item@start", Some("item:11")));
    assert!(
        (start.rect.x - (bass.rect.x - 6.0)).abs() < 0.01 && (start.rect.w - 12.0).abs() < 0.01,
        "FTS puts it 6 px either side of the item's left edge: {:?}",
        start.rect
    );
    assert_eq!(geometry.get("selection").map(|s| s.rect), Some(bass.rect), "the selection's bounds");
    assert_eq!(geometry.of_kind("razor").count(), 1);
    assert_eq!(geometry.of_kind("lane").count(), 3);
    // What's under a point, topmost first: the hit area over the item over its lane.
    let under: Vec<&str> = geometry
        .at(tool::Point {
            x: bass.rect.x + 1.0,
            y: start.rect.y + 10.0,
        })
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(under, ["selection", "item:11@start", "item:11", "lane:3"]);
}

/// A theme's own zone is published: the absurd pack's item page declares
/// `@top`, and the geometry has an `item@top` anchor in each item's top
/// half, with no code change (what a smart tool picks by).
#[test]
fn a_themes_own_hit_area_is_published_as_an_anchor() {
    assert_eq!(published(None).of_kind("item@top").count(), 0, "FTS has no such zone");
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs/absurd");
    let absurd = theme::Look::open(&pack, None, Some(&theme::Look::fts())).expect("the test pack reads");
    let geometry = published(Some(absurd));
    let top = geometry.get("item:11@top").expect("the bass item's top zone");
    let bass = geometry.get("item:11").expect("the bass item");
    let edge = geometry.get("item:11@start").unwrap();
    assert_eq!(timeline_view_model::tools::edge_margin(bass, edge), 13.);
    assert_eq!((top.rect.y, top.rect.w), (bass.rect.y, bass.rect.w));
    assert!((top.rect.h - bass.rect.h / 2.0).abs() < 0.5, "its top half");
}

mod automation_items {
    use super::*;
    use automation::AutomationItemId as Id;
    use timeline_view_model::automation_items as items;
    use view_test::{Modifiers, Mounted};

    fn window() -> Mounted {
        let mut fixture = view_fixtures::automation();
        fixture.timeline.view.snap = false;
        fixture.timeline.presence.tracks = vec![view_fixtures::song::BASS];
        fixture.timeline.presence.edit_cursor = 2.;
        fixture.timeline.presence.time_selection = Some(timeline::Range { start: 1., end: 4. });
        for action in items::plan(
            &fixture.project,
            &fixture.timeline.presence,
            timeline::ItemCurve::Capture {
                envelope: EnvelopeId(1),
                points: false,
            },
        )
        .unwrap()
        {
            fixture.project = fixture.project.apply(&ProjectAction::AutomationItems(action)).unwrap();
        }
        Mounted::sized(view_shell::View::Arrangement, fixture, (1120, 860))
    }

    fn menu(view: &mut Mounted) {
        let (x, y, _, _) = view.anchor("envelope:1").unwrap();
        let pps = view.timeline().view.zoom as f32;
        view.hold(Modifiers::empty()).click((x + pps * 2., y + 5.));
        view.settle();
        view.hold(Modifiers::CONTROL | Modifiers::ALT).key("i");
        view.settle();
        view.hold(Modifiers::empty());
    }

    #[test]
    fn a_shape_reaches_only_the_pooled_copy() {
        let mut view = window();
        for label in ["Pooled copy", "Duplicate", "Triangle"] {
            menu(&mut view);
            let button = view.middle("data-curve-choice", label).expect(label);
            view.click(button);
            view.settle();
        }
        let song = view.project();
        let all = &song.automation_items;
        assert_eq!(all.items().len(), 3);
        let values = |id| all.pool(all.item(Id(id)).unwrap().pool).unwrap().points.clone();
        assert_eq!(values(1), values(2));
        assert_ne!(values(1), values(3));
    }

    #[test]
    fn an_item_returns_to_points_from_the_menu() {
        let mut view = window();
        menu(&mut view);
        let button = view.middle("data-curve-choice", "Convert to points").expect("convert");
        view.click(button);
        view.settle();
        assert!(view.project().automation_items.items().is_empty());
    }
}

#[test]
fn a_horizontal_slice_selects_the_dip_without_the_media() {
    use view_test::{Modifiers, Mounted};
    let mut view = Mounted::sized(view_shell::View::Arrangement, view_fixtures::automation(), (1080, 580));
    let (x, y, _, height) = view.anchor("envelope:1").expect("volume");
    let pps = view.timeline().view.zoom as f32;
    let along = |seconds: f32| (x + seconds * pps, y + height * 0.82);
    view.hold(Modifiers::CONTROL | Modifiers::ALT).drag(along(1.5), along(4.5));
    view.settle();
    let presence = view.timeline().presence;
    assert_eq!(presence.envelope_points.as_ref().expect("points").ids.len(), 3);
    assert!(presence.razor.is_empty());
    if let Some(path) = std::env::var_os("SLICE_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
}

/// `fixture`'s arrangement as a desktop window or as a phone draws it.
fn arrangement_picture(fixture: view_fixtures::Fixture, phone: bool) -> headless_window::Picture {
    if !phone {
        let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 580));
        let (width, height, rgba) = view.pixels();
        return headless_window::Picture { width, height, rgba };
    }
    fn app() -> Element {
        let play = use_signal(|| 1.5f32);
        let fixture = use_context::<view_fixtures::Fixture>();
        rsx! {div{style:"width:402px;height:874px;display:flex;position:relative;",
            ArrangementView{project:fixture.project,timeline:fixture.timeline,play_position:play,execute:execute(),
            track_panel_width:0.,toolbar:false,rows_for:crate::tcp::RowsFor::Fingers{arm:false}}
        }}
    }
    let mut phone = headless_window::Headless::new(VirtualDom::new(app).with_root_context(fixture), (402, 874), 0.);
    phone.settle(100.);
    phone.pixels()
}

/// A leveler's points beside the song's own: hollow, and named when picked.
#[test]
fn a_lane_shows_which_points_somebody_else_wrote() {
    let plain = view_fixtures::automation();
    let mut fixture = plain.clone();
    let lane = fixture.project.automation.get(EnvelopeId(1)).expect("volume").clone();
    let level = automation::AutomationAction::WriteAuthored {
        id: lane.id,
        author: automation::Author::Leveler,
        points: lane.points[1..lane.points.len() - 1].to_vec(),
        keep_user_edits: false,
    };
    fixture.project = fixture.project.apply(&level.into()).expect("leveled");
    let written = fixture.project.automation.get(lane.id).expect("volume");
    let last = *written.authors.keys().next_back().expect("the leveler's");
    let mut picked = fixture.clone();
    picked.timeline.presence.envelope_points = Some(automation::PointSet {
        envelope: lane.id,
        ids: vec![last],
    });
    for (name, phone) in [("desktop", false), ("phone", true)] {
        let picked = arrangement_picture(picked.clone(), phone);
        if let Some(folder) = std::env::var_os("AUTHOR_PICTURE") {
            let path = std::path::Path::new(&folder).join(format!("a66-1128-{name}.png"));
            headless_window::write_png(&path, &picked).unwrap();
        }
        let by_hand = arrangement_picture(plain.clone(), phone);
        let leveled = arrangement_picture(fixture.clone(), phone);
        assert!(by_hand.rgba != leveled.rgba, "{name}: the lane says whose they are");
    }
}

#[test]
fn a_pencil_drawn_in_the_arrangement_keeps_the_middle_of_a_ride() {
    use view_test::{Modifiers, Mounted};
    let mut fixture = view_fixtures::automation();
    fixture.timeline.view.snap = false;
    let mut view = Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 680));
    let (x, y, _, height) = view.anchor("envelope:1").unwrap();
    let pps = view.timeline().view.zoom as f32;
    let at = |second: f32, level: f32| (x + second * pps, y + height * (1. - level));
    view.hold(Modifiers::CONTROL)
        .down(at(4.2, 0.75))
        .move_to(at(4.7, 0.42), true)
        .move_to(at(5.1, 0.66), true)
        .move_to(at(5.8, 0.23), true)
        .move_to(at(6.3, 0.36), true)
        .up(at(6.8, 0.78));
    view.settle();
    let song = view.project();
    let env = song.automation.get(EnvelopeId(1)).unwrap();
    assert!(env.value_at(5.8).unwrap() < 0.4);
    assert!(env.value_at(5.1).unwrap() > 0.7);
    if let Some(path) = std::env::var_os("PENCIL_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
}

#[test]
fn crossing_lanes_moves_or_copies_only_the_chosen_material() {
    use view_test::{Modifiers, Mounted};
    for (label, copy, clips) in [
        ("Copy automation", true, false),
        ("Copy with clips", true, true),
        ("Move automation", false, false),
        ("Move with clips", false, true),
    ] {
        let mut fixture = view_fixtures::automation();
        fixture.timeline.presence.edit_cursor = 10.;
        fixture.project.automation.leave_points = copy;
        let mut view = Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 1100));
        let (x, y, _, h) = view.anchor("envelope:1").unwrap();
        let (_, bottom, _, height) = view.anchor("envelope:2").unwrap();
        let pps = view.timeline().view.zoom as f32;
        let before = view.project().items.all().len();
        view.hold(Modifiers::CONTROL | Modifiers::ALT)
            .drag((x + pps, y + h * 0.8), (x + 5. * pps, bottom + height * 0.6));
        view.settle();

        if let Some(path) = std::env::var_os("SLICE_PICTURE") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
        }
        let (left, top, w, h) = view
            .find("data-slice", label)
            .unwrap_or_else(|| panic!("crossed lanes menu {x} {y} {bottom} {pps}"));
        view.hold(Modifiers::empty()).click((left + w / 2., top + h / 2.));
        view.settle();
        let song = view.project();
        assert!((song.automation.get(EnvelopeId(1)).unwrap().value_at(12.).unwrap() - 0.35).abs() < 0.01);
        assert!((song.automation.get(EnvelopeId(2)).unwrap().value_at(13.).unwrap() - 0.8).abs() < 0.01);
        assert_eq!(song.automation.get(EnvelopeId(1)).unwrap().value_at(3.).unwrap() < 0.5, copy);
        assert_eq!(song.items.all().len() > before, clips);
        assert_eq!(
            song.items.on(view_fixtures::song::BASS).any(|i| i.position <= 3. && i.end() > 3.),
            copy || !clips
        );
    }
}

#[test]
fn making_marks_in_empty_bands() {
    let mut fixture = view_fixtures::song();
    fixture.project.marks = Default::default();
    fixture.timeline.view.snap = false;
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 640));
    let (x, y, _, h) = view.anchor("band:regions").unwrap();
    let at = |offset| (x + offset, y + h / 2.);
    view.drag(at(380.), at(80.));
    view.settle();
    let song = view.project();
    let region = song.marks.regions().first().expect("drawn region");
    assert!((region.length() * view.timeline().view.zoom - 300.).abs() < 1.);
    let (x, y, _, h) = view.anchor("band:markers").unwrap_or((x, y, 0., h));
    let flag = (x + 466., y + h / 2.);
    view.click(flag).click(flag);
    view.settle();
    assert_eq!(view.project().marks.markers().len(), 1);
    if let Some(path) = std::env::var_os("BAND_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
}

#[test]
fn dragging_the_foot_of_selected_rows_changes_both_heights() {
    use view_fixtures::song::{BASS, DRUMS, KICK};
    let mut fixture = view_fixtures::song();
    fixture.timeline.presence.tracks = vec![KICK, BASS];
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 740));
    let row = |view: &view_test::Mounted, id: track::TrackId| view.anchor(&format!("tcp:{}", id.0)).unwrap();
    let (x, y, w, h) = row(&view, KICK);
    view.drag((x + w * 0.55, y + h - 2.), (x + w * 0.55, y + h + 48.));
    view.settle();
    assert!((row(&view, KICK).3 - h - 50.).abs() < 2.);
    assert_eq!(row(&view, KICK).3, row(&view, BASS).3);
    assert_eq!(view.project().tracks.get(DRUMS).unwrap().height, None);
    if let Some(path) = std::env::var_os("HEIGHT_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    let (x, y, w, h) = row(&view, KICK);
    let foot = (x + w * 0.55, y + h - 2.);
    view.click(foot).click(foot);
    view.settle();
    for id in [KICK, BASS] {
        assert_eq!(view.project().tracks.get(id).unwrap().height, None);
    }
}

#[test]
fn a_phone_gives_a_row_made_tall_with_a_mouse_the_height_of_the_others() {
    use view_fixtures::song::{BASS, KICK};
    let mut fixture = view_fixtures::song();
    let tall = |track: &track::Track| track::Track {
        height: (track.id == KICK).then_some(138),
        ..track.clone()
    };
    fixture.project.tracks = track::Tracks::from_tracks(fixture.project.tracks.all().iter().map(tall).collect::<Vec<_>>());
    let view = view_test::Mounted::tracks_alone(fixture, (402, 874));
    let height = |id: track::TrackId| view.anchor(&format!("tcp:{}", id.0)).unwrap().3;
    assert_eq!(height(KICK), height(BASS));
}

#[test]
fn folding_at_this_level_closes_both_folders() {
    use view_fixtures::song::{DRUMS, GUITARS};
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, view_fixtures::song(), (1080, 740));
    let (x, y, w, h) = view.anchor(&format!("tcp:{}@folder", DRUMS.0)).unwrap();
    view.hold(view_test::Modifiers::CONTROL).click((x + w / 2., y + h / 2.));
    view.settle();
    let shown = view.timeline().view;
    assert!(shown.is_folded(DRUMS) && shown.is_folded(GUITARS));
}

#[test]
fn theme_edge_margin_trims_on_the_visible_grid_after_zoom_and_scroll() {
    let mut fixture = view_fixtures::song();
    fixture.project = project();
    fixture.timeline.view.zoom = 100.;
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    view.run(TimelineAction::SetZoom { zoom: 120. }.into()).unwrap();
    view.run(TimelineAction::ScrollTo { at: 1. }.into()).unwrap();
    view.run(TimelineAction::SetGrid { grid: timeline::Grid::Bar }.into()).unwrap();
    view.settle();
    let (x, y, w, h) = view.anchor("item:11@start").unwrap();
    let from = (x + w * 0.5, y + h * 0.7);
    let to = (from.0 + 240., from.1);
    view.move_to(from, false).down(from).move_to(to, true);
    view.settle();
    assert_eq!(view.project().items.get(ItemId(11)).unwrap().position, 2.);
    if let Some(path) = std::env::var_os("EDGE_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    view.up(to);
    view.settle();
    let song = view.project();
    let item = song.items.get(ItemId(11)).unwrap();
    assert_eq!((item.position, item.end()), (4., 8.), "{:?}", view.applied());
    let (new_x, _, _, _) = view.anchor("item:11@start").unwrap();
    assert!((new_x - x - 240.).abs() < 1.);
}

/// A finger down on the selected clip 11, still for `still` ms, then drawn
/// 120 px along: whether the clip moved.
fn drawn_along(edited: bool, still: u64) -> bool {
    let mut fixture = view_fixtures::song();
    fixture.project = project();
    let track = fixture.project.items.get(ItemId(11)).unwrap().track;
    let mut kit = editing::EditGroup::new(editing::EditGroupId(1), "Drums", editing::Preset::plain());
    kit.tracks = vec![editing::GroupTrack {
        lanes: edited.then_some(editing::EditLanes {
            source: comping::LaneId(1),
            edit: comping::LaneId(2),
        }),
        ..editing::GroupTrack::new(track, [])
    }];
    fixture.project.editing = editing::Editing::from_groups([kit]);
    fixture.timeline.view.zoom = 70.;
    fixture.timeline.presence.items = vec![ItemId(11)];
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    let (x, y, w, h) = view.anchor("item:11").unwrap();
    let (x, y) = (x + w / 2., y + h / 2.);
    let was = view.project().items.get(ItemId(11)).unwrap().position;
    view.finger_down(1, (x, y)).wait(still);
    for step in 1..=6 {
        view.finger_moved(1, (x + 20. * step as f32, y));
    }
    view.finger_up(1);
    view.settle();
    view.project().items.get(ItemId(11)).unwrap().position != was
}

/// A scroll begun slowly took the whole kit with it: an edited kit's clips
/// are held only after as long a rest as opens the menu.
#[test]
fn a_slow_scroll_over_an_edited_kit_moves_no_clip() {
    use timeline_view_model::fingers::{HOLD_MS, REST_MS};
    let slow = HOLD_MS as u64 + 60;
    assert!(drawn_along(false, slow), "any other clip is held that soon");
    assert!(!drawn_along(true, slow));
    assert!(drawn_along(true, REST_MS as u64 + 60), "and a kit's is after a rest");
}

#[test]
fn edit_lock_inspector_applies_to_the_selection_in_one_step() {
    let mut fixture = view_fixtures::song();
    fixture.project = project()
        .apply_all(&[
            ItemAction::RenameItem {
                id: ItemId(10),
                name: "Intro".into(),
            }
            .into(),
            ItemAction::SetItemNotes {
                id: ItemId(10),
                notes: "First pass".into(),
            }
            .into(),
            ItemAction::SetItemColor {
                id: ItemId(10),
                color: Some(0x559bea),
            }
            .into(),
            ItemAction::SetItemLock {
                id: ItemId(10),
                locked: true,
            }
            .into(),
        ])
        .unwrap();
    fixture.timeline.view.zoom = 70.;
    fixture.timeline.presence.items = vec![ItemId(10), ItemId(11)];
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    let (x, y, w, h) = view.anchor("item:11").unwrap();
    view.finger_down(1, (x + w / 2., y + h / 2.))
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    view.settle();
    for (field, word) in [
        ("data-clip-properties", "open"),
        ("data-item-lock", "lock"),
        ("data-item-field", "apply"),
    ] {
        let at = view.middle(field, word).unwrap_or_else(|| panic!("{word}"));
        if word == "lock"
            && let Some(path) = std::env::var_os("ITEM_PICTURE")
        {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
        }
        view.click(at);
        view.settle();
    }
    assert!(view.project().items.all().iter().all(|clip| clip.locked));
    assert_eq!(view.project().items.get(ItemId(10)).unwrap().notes, "First pass");
    assert!(view.project().items.get(ItemId(11)).unwrap().notes.is_empty());
}

#[test]
fn track_height_presets_are_offered_only_for_mouse_rows() {
    use view_test::Mounted;
    for phone in [true, false] {
        let mut view = if phone {
            Mounted::tracks_alone(view_fixtures::song(), (402, 874))
        } else {
            Mounted::sized(view_shell::View::Arrangement, view_fixtures::song(), (1280, 850))
        };
        let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", view_fixtures::song::BASS.0)).unwrap();
        view.finger_down(1, (x + w / 2., y + h / 2.))
            .wait(timeline_view_model::fingers::REST_MS + 60)
            .finger_up(1);
        view.settle();
        assert!(view.find("data-track-edit-lock", "toggle").is_some());
        if phone && let Some(path) = std::env::var_os("HEIGHT_PICTURE") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
        }
        for label in ["Short", "Tall", "Reset"] {
            assert_eq!(view.find("data-track-height", label).is_some(), !phone);
        }
    }
}

#[test]
fn edit_lock_phone_track_toggle_and_arrangement() {
    let mut view = view_test::Mounted::tracks_alone(view_fixtures::song(), (402, 874));
    let id = view_fixtures::song::BASS;
    let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", id.0)).unwrap();
    view.finger_down(1, (x + w / 2., y + h / 2.))
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    view.settle();
    let at = view.middle("data-track-edit-lock", "toggle").unwrap();
    view.finger_down(1, at).finger_up(1);
    view.settle();
    assert!(view.project().tracks.get(id).unwrap().edit_locked);
    assert!(!view.project().mixer.strip(id).volume_locked);
    if let Some(dir) = std::env::var_os("PHONE_PICTURES") {
        let dir = std::path::Path::new(&dir);
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(&dir.join("a69-1083-tcp.png"), &headless_window::Picture { width, height, rgba }).unwrap();
        fn app() -> Element {
            let play = use_signal(|| 1.5f32);
            let fixture = use_hook(view_fixtures::song);
            rsx! {div{style:"width:402px;height:874px;display:flex;position:relative;",
                ArrangementView{project:fixture.project,timeline:fixture.timeline,play_position:play,execute:execute(),
                track_panel_width:0.,toolbar:false,rows_for:crate::tcp::RowsFor::Fingers{arm:false}}
            }}
        }
        let mut phone = headless_window::Headless::new(VirtualDom::new(app), (402, 874), 0.);
        phone.settle(100.);
        headless_window::write_png(&dir.join("a69-1083-arrange.png"), &phone.pixels()).unwrap();
    }
}

/// A right click on the shared row outside a control opens the same menu
/// regardless of the pack. The optional external packs are data, not test dependencies.
#[test]
fn row_choices_are_reachable_with_each_installed_look() {
    let check = |look| {
        let geometry = published(Some(look));
        let row = geometry.get("tcp:3").expect("the track menu surface");
        assert_eq!(row.kind, "tcp-row");
        assert!(row.rect.w > 0. && row.rect.h > 0.);
        assert_eq!(row.num("track"), 3.);
    };
    check((*theme::Look::fts()).clone());
    if let Some(folder) = std::env::var_os("TRACK_TEST_THEMES") {
        for (pack, name) in [
            ("ableton", "ableton-dark"),
            ("ableton", "ableton-light"),
            ("protools", "protools-dark"),
            ("protools", "protools-classic"),
        ] {
            let pack = std::path::Path::new(&folder).join(pack);
            check(theme::Look::open(&pack, Some(name), Some(&theme::Look::fts())).unwrap());
        }
    }
}

#[test]
fn row_choices_apply_colour_and_icon_together_without_replacing_notes() {
    use view_fixtures::song::BASS;
    let mut fixture = view_fixtures::song();
    fixture.project = fixture
        .project
        .apply(
            &mixer::MixerAction::SetNotes {
                id: BASS,
                notes: Some("Check the cable".into()),
            }
            .into(),
        )
        .unwrap();
    let mut view = view_test::Mounted::tracks_alone(fixture, (402, 874));
    let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", BASS.0)).unwrap();
    view.finger_down(1, (x + w / 2., y + h / 2.))
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    for (field, value) in [
        ("data-track-choices", "open"),
        ("data-track-details", "open"),
        ("data-row-colour", "559bea"),
        ("data-row-icon", "Keys"),
        ("data-row-notes", "apply"),
    ] {
        view.settle();
        let at = view.middle(field, value).unwrap_or_else(|| panic!("{field} {value}"));
        view.finger_down(1, at).finger_up(1);
    }
    view.settle();
    let look = view.project().mixer.look(BASS);
    assert_eq!(look.notes.as_deref(), Some("Check the cable"));
    assert_eq!(look.color, Some(0x559bea));
    assert_eq!(look.icon.as_deref(), Some("Keys"));
    assert_eq!(view.applied().iter().filter(|edit| matches!(edit, Edit::Together(_))).count(), 1);
}

#[test]
fn row_choices_show_pattern_and_group_on_the_phone() {
    use view_fixtures::song::{BASS, KICK};
    let mut fixture = view_fixtures::song();
    fixture.timeline.presence.tracks = vec![KICK, BASS];
    fixture.timeline.view.track_filter = "*".into();
    let mut view = view_test::Mounted::tracks_alone(fixture, (402, 874));
    let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", BASS.0)).unwrap();
    view.finger_down(1, (x + w / 2., y + h / 2.))
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    view.settle();
    let at = view.middle("data-track-choices", "open").expect("row choices");
    view.finger_down(1, at).finger_up(1);
    view.settle();
    let at = view.middle("data-selection-group", "new").expect("group");
    if let Some(path) = std::env::var_os("ROW_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    view.finger_down(1, at).finger_up(1);
    view.settle();
    assert!(
        view.project()
            .groups
            .all()
            .any(|(_, g)| g.members.contains_key(&BASS) && g.members.contains_key(&KICK))
    );
    let at = view.middle("data-clear-track-filter", "yes").unwrap();
    view.click(at);
    view.settle();
    assert!(view.timeline().view.track_filter.is_empty(), "{at:?} {:?}", view.applied());
}

#[test]
fn folder_keyboard_delete_shows_the_same_confirmation() {
    let id = view_fixtures::song::DRUMS;
    let mut fixture = view_fixtures::song();
    fixture.timeline.presence.tracks = vec![id];
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1152, 720));
    view.run(TimelineAction::ConfirmTrackRemoval { tracks: vec![id] }.into()).unwrap();
    view.settle();
    assert!(view.project().tracks.get(id).is_some());
    assert!(view.middle("data-remove-tracks", "keep").is_some());
    assert!(view.middle("data-remove-tracks", "confirm").is_some());
    assert!(view.timeline().view.confirm_tracks.is_empty());
}

#[test]
fn deleting_a_folder_from_its_menu_shows_the_count_before_removing_anything() {
    use view_fixtures::song::{BASS, DRUMS, KICK};
    for keep in [false, true] {
        let mut view = view_test::Mounted::tracks_alone(view_fixtures::song(), (402, 874));
        let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", DRUMS.0)).unwrap();
        view.finger_down(1, (x + w / 2., y + h / 2.))
            .wait(timeline_view_model::fingers::REST_MS + 60)
            .finger_up(1);
        view.settle();
        for action in ["delete", if keep { "keep" } else { "confirm" }] {
            let (x, y, w, h) = view.find("data-remove-tracks", action).expect("delete option");
            assert!(view.project().tracks.get(KICK).is_some());
            if action != "delete" {
                assert!(view.find("data-removal-counts", "4 18").is_some());
            }
            if action == "confirm"
                && let Some(path) = std::env::var_os("DELETE_PICTURE")
            {
                let (width, height, rgba) = view.pixels();
                headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
            }
            assert!(h >= 44. && y + h <= 874.);
            view.finger_down(1, (x + w / 2., y + h / 2.)).finger_up(1);
            view.settle();
        }
        let song = view.project();
        assert!(song.tracks.get(DRUMS).is_none());
        assert_eq!(song.tracks.get(KICK).is_some(), keep);
        assert_eq!(song.items.on(KICK).next().is_some(), keep);
        if keep {
            assert_eq!(song.tracks.get(KICK).unwrap().parent, None);
        }
        assert!(song.items.on(BASS).next().is_some());
    }
}

#[test]
fn the_edges_and_corners_shape_both_lanes() {
    use view_test::{Modifiers, Mounted};
    for (handle, dx, dy) in [
        ("stretch-end", 100., 0.),
        ("tilt-end", 0., 28.),
        ("body", 100., 0.),
        ("capture", 0., 0.),
    ] {
        let mut view = Mounted::sized(view_shell::View::Arrangement, view_fixtures::automation(), (1080, 1100));
        let (x, y, _, h) = view.anchor("envelope:1").unwrap();
        let (_, end, _, height) = view.anchor("envelope:2").unwrap();
        view.hold(Modifiers::CONTROL | Modifiers::ALT)
            .drag((x + 100., y + h * 0.7), (x + 500., end + height * 0.5));
        view.settle();
        if handle == "capture" {
            let (x, y, w, h) = view.find("data-slice", "capture").unwrap();
            view.hold(Modifiers::empty()).click((x + w / 2., y + h / 2.));
            view.settle();
            let song = view.project();
            assert_eq!(song.automation_items.items().len(), 2);
            assert_eq!(song.automation_items.pools().len(), 2);
            continue;
        }
        let (x, y, w, h) = view.find("data-shape-area", handle).expect("area grip");
        if let Some(path) = std::env::var_os("SHAPE_PICTURE") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
        }
        let at = (x + w / 2., y + h / 2.);
        view.hold(Modifiers::empty()).drag(at, (at.0 + dx, at.1 + dy));
        view.settle();
        let song = view.project();
        let volume = song.automation.get(EnvelopeId(1)).unwrap();
        let pan = song.automation.get(EnvelopeId(2)).unwrap();
        if handle == "body" {
            assert!((volume.value_at(4.).unwrap() - 0.35).abs() < 0.001);
            assert!((pan.value_at(5.).unwrap() - 0.8).abs() < 0.001);
        } else if dx > 0. {
            assert!((volume.value_at(3.5).unwrap() - 0.35).abs() < 0.001);
            assert!((pan.value_at(4.75).unwrap() - 0.8).abs() < 0.001);
        } else {
            assert!(volume.value_at(3.).unwrap() < 0.35);
            assert!(pan.value_at(4.).unwrap() < 0.8);
        }
        assert_eq!(pan.value_at(8.), Some(0.));
    }
}

#[test]
fn a_tempo_point_moves_and_offers_ramps_and_taps() {
    use view_test::Modifiers;
    let mut fixture = view_fixtures::golden::tempo_changes();
    fixture.timeline.view.zoom = 60.0;
    let count = fixture.project.tempo.points().len();
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    let (x, y, _, h) = view.anchor("band:tempo").expect("tempo band");
    let at = |seconds: f32| (x + seconds * 60.0 + 10.0, y + h / 2.0);
    view.drag(at(4.0), at(5.0));
    view.settle();
    assert!((view.project().tempo.points()[0].at - 5.0).abs() < 0.02);
    view.hold(Modifiers::CONTROL).click(at(5.0)).hold(Modifiers::empty());
    view.settle();
    if let Some(path) = std::env::var_os("TEMPO_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    assert!(view.middle("data-tap-tempo", "").is_some());
    let remove = view.middle("data-tempo-choice", "Delete tempo point").expect("delete");
    view.click(remove);
    view.settle();
    assert_eq!(view.project().tempo.points().len(), count - 1, "{remove:?} {:?}", view.applied());
    assert_eq!(view.project().tempo.points()[0].at, 8.0);
}

#[test]
fn region_contents_preview_waits_for_confirmation() {
    use view_test::Modifiers;
    let mut fixture = view_fixtures::song();
    let track = track::TrackId(1);
    fixture.project = project::ProjectState::from_parts(
        [track::Track::new(track, "Guitar")],
        [item::Item::new(ItemId(1), track, "audio", 1., 2.)],
    );
    fixture.project.marks = marker::Marks::from_parts(
        [],
        [Region::new(MarkId(1), 0., 4., "Verse"), Region::new(MarkId(2), 4., 8., "Chorus")],
        [],
    );
    fixture.timeline.view.zoom = 80.;
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    let (x, y, _, h) = view.anchor("band:regions").unwrap();
    for (op, action) in [("Delete region and contents", "cancel"), ("Move later", "confirm")] {
        view.hold(Modifiers::CONTROL).click((x + 120., y + h / 2.)).hold(Modifiers::empty());
        view.settle();
        for row in ["open", op, action] {
            let at = view.middle("data-region-contents", row).unwrap_or_else(|| panic!("{row}"));
            assert_eq!(view.project().items.get(ItemId(1)).unwrap().position, 1.);
            if row == "confirm"
                && let Some(path) = std::env::var_os("REGION_PICTURE")
            {
                let (width, height, rgba) = view.pixels();
                headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
            }
            view.click(at);
            view.settle();
        }
    }
    assert_eq!(view.project().items.get(ItemId(1)).unwrap().position, 5.);
    assert_eq!(
        view.applied()
            .iter()
            .filter(|edit| matches!(edit, timeline_view_model::Edit::Together(_)))
            .count(),
        1
    );
}

#[test]
fn a_point_over_media_moves_only_with_shift() {
    use view_test::{Modifiers, Mounted};
    let mut fixture = view_fixtures::automation();
    fixture.timeline.view.snap = false;
    fixture.project.automation = fixture
        .project
        .automation
        .apply(&automation::AutomationAction::SetEnvelopePlacement {
            id: EnvelopeId(1),
            placement: automation::Placement::OverMedia,
        })
        .unwrap();
    let mut view = Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 680));
    let (x, y, w, h) = view.anchor("envelope:1@point:3").expect("point on media");
    let p = (x + w / 2., y + h / 2.);
    let before = view.project().items.clone();
    view.hold(Modifiers::SHIFT).drag(p, (p.0, p.1 + 30.));
    view.settle();
    let song = view.project();
    assert_eq!(song.items, before);
    assert!(song.automation.get(EnvelopeId(1)).unwrap().points[2].value < 0.35);
    if let Some(path) = std::env::var_os("OVERLAY_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    let (x, y, w, h) = view.anchor("envelope:1@point:3").unwrap();
    let p = (x + w / 2., y + h / 2.);
    view.hold(Modifiers::empty()).drag(p, (p.0 + 90., p.1));
    view.settle();
    assert_ne!(view.project().items, before);
}

#[test]
fn a_point_over_media_or_in_its_own_lane_uses_the_chosen_volume_scale() {
    use view_test::{Modifiers, Mounted};
    let mut view = Mounted::sized(view_shell::View::Arrangement, view_fixtures::automation(), (1080, 780));
    let midpoint = |view: &Mounted| view.project().automation.get(EnvelopeId(1)).unwrap().value_at(2.5).unwrap();
    let initial = midpoint(&view);
    for expected in [curve::Scaling::Fader, curve::Scaling::Amplitude] {
        if view.find("data-volume-scale", "1").is_none() {
            let (x, y, w, h) = view.anchor("envelope:1:head").unwrap();
            view.hold(Modifiers::empty()).click((x + w * 0.45, y + h * 0.5));
            view.settle();
        }
        if let Some(path) = std::env::var_os("VOLUME_SCALE_PICTURE") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
        }
        let (x, y, w, h) = view.find("data-volume-scale", "1").expect("volume interpolation");
        view.hold(Modifiers::empty()).click((x + w / 2., y + h / 2.));
        view.settle();
        assert_eq!(view.project().automation.get(EnvelopeId(1)).unwrap().scaling, expected);
        assert_eq!(midpoint(&view) == initial, expected == curve::Scaling::Amplitude);
    }
}

#[test]
fn selecting_marks_on_the_bands_keeps_the_seek() {
    use view_test::{Modifiers, Mounted};
    let mut view = Mounted::sized(view_shell::View::Arrangement, view_fixtures::song(), (1080, 680));
    let (x, y, _, h) = view.anchor("band:regions").unwrap();
    let first = view.project().marks.regions()[0].id;
    let at = (x + 125., y + h / 2.);
    view.click(at);
    view.settle();
    assert_eq!(view.timeline().presence.marks, [first]);
    assert!((view.timeline().presence.edit_cursor - 125. / view.timeline().view.zoom).abs() < 0.02);
    view.hold(Modifiers::SHIFT).click((x + 150., at.1));
    view.settle();
    assert!(view.timeline().presence.marks.is_empty());
    view.finger_down(1, at)
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    view.settle();
    let (x, y, w, h) = view.find("data-mark-kind", "Sections").expect("choose a section");
    if let Some(path) = std::env::var_os("MARK_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    view.click((x + w / 2., y + h / 2.));
    view.settle();
    let song = view.project();
    let lane = song.marks.region(first).unwrap().lane.unwrap();
    assert_eq!(song.marks.lanes()[lane as usize], "Sections");
}

#[test]
fn ruler_rates_four_rows_in_the_arrangement() {
    use timeline::{RulerMode::*, Rulers};
    let mut fixture = view_fixtures::song();
    fixture.timeline.view.rulers = Rulers::default().primary(Time).toggle(Frames).toggle(Samples);
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, (1280, 720));
    view.settle();
    let (_, y, _, _) = view.anchor(&format!("tcp:{}@volume", view_fixtures::song::BASS.0)).unwrap();
    assert!(y > 80.);
    if let Some(path) = std::env::var_os("RULER_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
}

/// Everything the bands and their menu do to marks, one after another as a
/// person does it, in each look: a flag dropped while the song plays, two
/// sections drawn, named and coloured, the edge between them moved, and one
/// more from the time selection.
#[test]
fn the_bands_make_name_colour_and_trim_marks_in_every_look() {
    use marker::roles::SECTIONS_LANE;
    use timeline_view_model::song_lanes::kinds;
    use view_test::Mounted;
    fn choose(view: &mut Mounted, at: (f32, f32), what: (&str, &str)) {
        view.finger_down(1, at)
            .wait(timeline_view_model::fingers::REST_MS + 60)
            .finger_up(1);
        view.settle();
        let row = view.middle(what.0, what.1).unwrap_or_else(|| panic!("{what:?}"));
        view.click(row);
        view.settle();
    }
    for (name, look) in [("fts", theme::Look::fts()), ("light", view_test::light_look())] {
        let mut fixture = view_fixtures::song();
        fixture.project.marks = Default::default();
        fixture.timeline.view.snap = false;
        let mut view = Mounted::sized(view_shell::View::Arrangement, fixture, (1080, 640));
        view.set_look(look);
        view.settle();
        view.run(timeline_view_model::Edit::Transport(transport::TransportAction::Play))
            .expect("it plays");
        let band = |view: &Mounted, band: &str, offset: f32| {
            let (x, y, _, h) = view.anchor(&format!("band:{band}")).unwrap();
            (x + offset, y + h / 2.)
        };
        let zoom = view.timeline().view.zoom;
        let flag = band(&view, "markers", 600.);
        view.click(flag).click(flag);
        view.settle();
        assert_eq!(view.project().marks.markers().len(), 1, "{name}: a flag while it plays");

        for (from, to) in [(20., 180.), (184., 340.)] {
            let (from, to) = (band(&view, "regions", from), band(&view, "regions", to));
            view.drag(from, to);
            view.settle();
        }
        let ids: Vec<_> = view.project().marks.regions().iter().map(|region| region.id).collect();
        assert_eq!(ids.len(), 2, "{name}: two drawn");
        for (x, typed, colour) in [(100., "V", "559bea"), (260., "C", "e1a753")] {
            let at = band(&view, "regions", x);
            choose(&mut view, at, ("data-mark-kind", "Sections"));
            choose(&mut view, at, ("data-mark-colour", colour));
            choose(&mut view, at, ("data-mark-rename", "open"));
            let field = view.middle("data-mark-name", "yes").expect("the name's field");
            view.click(field).key(typed).key("Enter");
            view.settle();
        }
        let sections = |view: &Mounted| view.project().marks.sections().cloned().collect::<Vec<_>>();
        let made = sections(&view);
        let said: Vec<_> = made.iter().map(|section| (section.name.as_str(), section.color)).collect();
        assert_eq!(said, [("V", Some(0x55_9b_ea)), ("C", Some(0xe1_a7_53))], "{name}");

        // The edge between two that touch moves both.
        view.run(timeline_view_model::Edit::Project(
            MarkerAction::SetRegionBounds {
                id: ids[1],
                start: made[0].end,
                end: made[1].end,
            }
            .into(),
        ))
        .expect("they touch");
        let edge = (made[0].end * zoom) as f32;
        let (from, to) = (band(&view, "regions", edge - 1.), band(&view, "regions", edge + 39.));
        view.drag(from, to);
        view.settle();
        let trimmed = sections(&view);
        assert_eq!(trimmed[0].end, trimmed[1].start, "{name}: one edge");
        assert!(
            (trimmed[0].end - made[0].end - 40. / zoom).abs() < 0.02,
            "{name}: where it was let go"
        );

        let range = timeline::Range {
            start: trimmed[1].end,
            end: trimmed[1].end + 1.,
        };
        let marks = view.project().marks;
        let (id, edit) = kinds::section(&marks, range);
        view.run(edit).expect("a section from the time selection");
        assert_eq!(sections(&view).last().map(|section| section.id), Some(id));
        assert_eq!(marks.region(id), None);

        // Hidden in this window, and so not under a press either.
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let (width, height, rgba) = view.pixels();
            let to = std::path::Path::new(&folder).join(format!("a69-1095-bands-{name}.png"));
            headless_window::write_png(&to, &headless_window::Picture { width, height, rgba }).unwrap();
        }
        let hide = timeline::TimelineAction::ShowMarkLane {
            lane: SECTIONS_LANE,
            shown: false,
        };
        view.run(timeline_view_model::Edit::Timeline(hide)).expect("this window's");
        let at = band(&view, "regions", 100.);
        view.click(at);
        view.settle();
        assert!(view.timeline().presence.marks.is_empty(), "{name}: nothing there to pick");
        assert_eq!(sections(&view).len(), 3, "still the song's");
    }
}

/// The multi-tool in the window, on the volume lane from 1 to 4 seconds.
mod multi_tool {
    use super::*;
    use view_test::{At, Mounted};

    fn fixture() -> view_fixtures::Fixture {
        let mut fixture = view_fixtures::automation();
        fixture.timeline.presence.time_selection = Some(timeline::Range { start: 1., end: 4. });
        fixture
    }

    /// The zone second from the top of the box: scale.
    fn scale(view: &Mounted) -> At {
        let (x, y, _, height) = view.anchor("envelope:1").expect("the volume lane");
        let pps = view.timeline().view.zoom as f32;
        (x + pps * 2.5, y + height * 0.255)
    }

    fn points(view: &Mounted) -> Vec<Point> {
        view.project().automation.get(EnvelopeId(1)).expect("volume").points.clone()
    }

    fn picture(name: &str, picture: impl FnOnce() -> headless_window::Picture) {
        if let Some(dir) = std::env::var_os("PHONE_PICTURES") {
            headless_window::write_png(&std::path::Path::new(&dir).join(name), &picture()).expect("written");
        }
    }

    #[test]
    fn a_zone_dragged_writes_one_edit_and_escape_writes_none() {
        let mut view = Mounted::multi_tool(view_shell::View::Arrangement, fixture(), (1080, 580));
        let before = points(&view);
        let from = scale(&view);
        let to = (from.0, from.1 + 14.);
        view.move_to(from, false).down(from).move_to(to, true);
        view.settle();
        assert_eq!(points(&view), before, "nothing written on the way");
        picture("a69-1138-desktop.png", || {
            let (width, height, rgba) = view.pixels();
            headless_window::Picture { width, height, rgba }
        });
        view.key("Escape").up(to);
        view.settle();
        assert_eq!(points(&view), before, "given up");

        view.applied();
        view.drag(from, to);
        view.settle();
        assert_ne!(points(&view), before);
        let written = view.applied().iter().filter(|edit| !matches!(edit, Edit::Timeline(_))).count();
        assert_eq!(written, 1, "one undo step");
    }

    #[test]
    fn on_a_phone_the_zones_are_over_the_lane() {
        #[component]
        fn Phone(on: bool) -> Element {
            let play = use_signal(|| 0f32);
            let fixture = use_hook(fixture);
            rsx! {div{style:"width:402px;height:874px;display:flex;position:relative;",
                ArrangementView{project:fixture.project,timeline:fixture.timeline,play_position:play,execute:execute(),
                track_panel_width:0.,toolbar:false,multi_tool:on,rows_for:crate::tcp::RowsFor::Fingers{arm:false}}
            }}
        }
        let drawn = |on: bool| {
            let mut phone = headless_window::Headless::new(VirtualDom::new_with_props(Phone, PhoneProps { on }), (402, 874), 0.);
            phone.settle(100.);
            // Drawn once, the canvas knows its size; the zones follow.
            phone.pixels();
            phone.settle(200.);
            phone.pixels()
        };
        let on = drawn(true);
        assert_ne!(on.rgba, drawn(false).rgba);
        picture("a69-1138-phone.png", || on);
    }
}

/// The song's overview over the lanes, and what's dragged in drawn where it
/// would land.
mod around_the_lanes {
    use super::*;
    use timeline_view_model::dropping::{Dropping, Held, Offered};
    use view_shell::View;
    use view_test::Mounted;

    fn mounted(size: (u32, u32)) -> Mounted {
        Mounted::sized(View::Arrangement, view_fixtures::song(), size)
    }

    fn picture(view: &mut Mounted, name: &str) {
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a69-1096-{name}.png"));
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(&to, &headless_window::Picture { width, height, rgba }).expect("written");
        }
    }

    #[test]
    fn the_overview_shows_the_stretch_on_show_and_moves_it() {
        for (name, size) in [("overview-desktop", (1280, 720)), ("overview-phone", (402, 874))] {
            let mut view = mounted(size);
            assert!(view.find("data-arrangement-overview", "").is_none(), "off until it's asked for");
            view.run(TimelineAction::ShowOverview { on: true }.into()).expect("shown");
            someone_looks(&mut view);
            view.settle();
            let theirs = view.find("data-overview-other", "Sam").expect("where Sam looks");
            assert!(theirs.2 > 3.0, "eight seconds of it: {theirs:?}");
            assert!(in_their_colour(&mut view, theirs) > 40, "drawn");
            let (x, y, wide, tall) = view.find("data-arrangement-overview", "").expect("over the lanes");
            let before = view.timeline().view;
            // A click near the end looks there; the song's edit cursor and
            // playhead stay.
            view.click((x + wide * 0.8, y + tall / 2.0));
            view.settle();
            let after = view.timeline().view;
            assert!(after.scroll > before.scroll, "{} then {}", before.scroll, after.scroll);
            assert!((after.zoom / before.zoom - 1.0).abs() < 1e-6, "as near as it was");
            let shown = view.find("data-overview-shown", "").expect("its stretch");
            assert!(
                (shown.0 + shown.2 / 2.0 - (x + wide * 0.8)).abs() < 3.0,
                "{shown:?} about the click"
            );
            // The bench asks who is here after each edit: Sam again.
            someone_looks(&mut view);
            view.settle();
            let theirs = view.find("data-overview-other", "Sam").expect("there again");
            let seen = in_their_colour(&mut view, theirs);
            picture(&mut view, name);
            assert!(seen > 40, "drawn: {seen} pixels of {theirs:?}");
        }
    }

    /// Sam, eight seconds of the song on show.
    fn someone_looks(view: &mut Mounted) {
        view.with_bench(|bench| {
            let mut people = bench.people;
            people.set(vec![Someone {
                key: "9-1".into(),
                name: "Sam".into(),
                initials: "SA".into(),
                hue: 200,
                looking: Some(timeline::Range { start: 4.0, end: 12.0 }),
                ..Someone::default()
            }]);
        });
    }

    /// How many pixels in `at` are the blue of hue 200.
    fn in_their_colour(view: &mut Mounted, (x, y, w, h): (f32, f32, f32, f32)) -> usize {
        let (width, _, rgba) = view.pixels();
        let blue = |x: usize, y: usize| {
            let at = (y * width as usize + x) * 4;
            rgba[at + 2] > rgba[at].saturating_add(60)
        };
        (y as usize..(y + h) as usize)
            .flat_map(|y| (x as usize..(x + w) as usize).map(move |x| (x, y)))
            .filter(|(x, y)| blue(*x, *y))
            .count()
    }

    #[test]
    fn a_file_dragged_in_is_drawn_where_it_would_land() {
        let mut view = mounted((1280, 720));
        let bass = view_fixtures::song::BASS;
        let on = view.at(4.0, bass);
        let dragged = |name: &str, plays, at: (f32, f32)| Dropping {
            held: Held::Files {
                files: vec![Offered {
                    name: name.to_owned(),
                    seconds: Some(4.0),
                    plays,
                }],
                apart: false,
            },
            at: (f64::from(at.0), f64::from(at.1)),
        };
        let mut show = |view: &mut Mounted, now: Option<Dropping>| {
            view.with_bench(|bench| {
                let mut dropping = bench.dropping;
                dropping.set(now);
            });
        };
        show(&mut view, Some(dragged("Loop.wav", true, on)));
        let landing = view.find("data-drop-landing", "track").expect("on the track");
        assert!((landing.0 - on.0).abs() < 60.0, "{landing:?} near {on:?}, on the grid");
        picture(&mut view, "drop-track");
        show(&mut view, Some(dragged("Notes.txt", false, on)));
        assert!(view.find("data-drop-refused", "").is_some(), "and says why not");
        picture(&mut view, "drop-refused");
        // Under the last track, in a window that shows it.
        let mut view = mounted((1280, 1600));
        let foot = (view.at(4.0, bass).0, 1540.0);
        show(&mut view, Some(dragged("Loop.wav", true, foot)));
        assert!(view.find("data-drop-landing", "new").is_some(), "a track of its own");
        picture(&mut view, "drop-new");
        show(&mut view, None);
        assert!(view.find("data-drop-preview", "").is_none(), "let go: gone");
    }

    #[test]
    fn a_template_dragged_from_its_browser_is_drawn_below_the_last_track() {
        let mut view = mounted((1280, 720));
        let from = view.middle("data-template", "Vocals").expect("offered");
        let to = view.at(4.0, view_fixtures::song::BASS);
        view.down(from).move_to((from.0 + 4.0, from.1), true);
        assert!(view.find("data-drop-preview", "").is_none(), "a press, not a drag yet");
        view.move_to(to, true);
        assert!(view.find("data-drop-landing", "new").is_some());
        view.up(to);
        assert!(view.find("data-drop-preview", "").is_none());
    }
}

/// Two people on one item: the second is told whose it is.
#[test]
fn an_item_in_someones_hand_stays_and_says_whose_it_is() {
    use view_shell::View;
    use view_test::Mounted;
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (1280, 720));
    let song = view.project();
    let bass = view_fixtures::song::BASS;
    let item = song.items.get(view_fixtures::song::BASS_INTRO).expect("an item").clone();
    view.with_bench(|bench| {
        let mut people = bench.people;
        people.set(vec![Someone {
            key: "9-1".into(),
            name: "Sam".into(),
            initials: "SA".into(),
            hue: 200,
            gesture: Some(timeline::Gesture::Item {
                item: item.id,
                how: timeline::Reshape::Move,
                track: bass,
                start: item.position + 4.0,
                end: item.end() + 4.0,
                fade_in: 0.0,
                fade_out: 0.0,
            }),
            ..Someone::default()
        }]);
    });
    let from = view.at(item.position + item.length / 2.0, bass);
    view.drag(from, (from.0 + 120.0, from.1));
    assert_eq!(
        view.project().items.get(item.id).map(|now| now.position),
        Some(item.position),
        "theirs"
    );
    assert_eq!(view.gesture(), None);
    let said = view.with_bench(|bench| bench.said.peek().clone());
    assert_eq!(said.as_deref(), Some("Sam is moving this item."));
    if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
        let to = std::path::Path::new(&folder).join("a69-1101-holder.png");
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(&to, &headless_window::Picture { width, height, rgba }).expect("written");
    }
}

/// Keys: its part, the audio of it under it, and a cue.
fn mixed_keys() -> view_fixtures::Fixture {
    use view_fixtures::song::KEYS;
    let mut fixture = view_fixtures::band();
    let item = |id, kind: &str, start, length| ItemAction::AddItem {
        item: item::Item::new(ItemId(id), KEYS, kind, start, length),
    };
    fixture.project = fixture
        .project
        .apply_all(&[item(9_001, "audio", 0., 8.).into(), item(9_002, "lighting", 2., 4.).into()])
        .unwrap();
    fixture
}

#[test]
fn a_lane_for_each_type_from_the_track_menu_and_a_press_takes_the_type_under_it() {
    use view_fixtures::song::{KEYS, KEYS_MIDI};
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, mixed_keys(), (1280, 1100));
    let place = |view: &view_test::Mounted, id: ItemId| view.anchor(&format!("item:{}", id.0)).unwrap_or_else(|| panic!("{id:?}"));
    let (audio, cue) = (ItemId(9_001), ItemId(9_002));
    let row = |view: &view_test::Mounted| view.anchor(&format!("tcp:{}", KEYS.0)).unwrap();
    assert_eq!(place(&view, audio).1, place(&view, KEYS_MIDI).1, "one lane: over each other");
    let before = row(&view).3;
    let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", KEYS.0)).unwrap();
    view.finger_down(1, (x + w / 2., y + h / 2.))
        .wait(timeline_view_model::fingers::REST_MS + 60)
        .finger_up(1);
    view.settle();
    let at = view.middle("data-track-lanes", "kinds").expect("offered: it holds three types");
    view.click(at);
    view.settle();
    assert_eq!(view.timeline().view.kinds_split, [(KEYS, true)]);
    assert!(row(&view).3 > before * 1.5, "taller, for each to be read");
    let (top, middle, foot) = (place(&view, audio), place(&view, KEYS_MIDI), place(&view, cue));
    assert!(
        top.1 + top.3 <= middle.1 && middle.1 + middle.3 <= foot.1,
        "{top:?} {middle:?} {foot:?}"
    );
    for (id, (x, y, _, h)) in [(audio, top), (KEYS_MIDI, middle), (cue, foot)] {
        view.click((x + 30., y + h / 2.));
        view.settle();
        assert_eq!(view.timeline().presence.items, [id]);
    }
    if let Some(path) = std::env::var_os("KINDS_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
}

#[test]
fn a_track_said_to_be_mixed_has_a_lane_for_each_type_on_the_phone() {
    use view_fixtures::song::KEYS;
    let mut view = view_test::Mounted::tracks_alone(mixed_keys(), (402, 874));
    let press = |view: &mut view_test::Mounted| {
        let (x, y, w, h) = view.anchor(&format!("tcp:{}@volume", KEYS.0)).unwrap();
        view.finger_down(1, (x + w / 2., y + h / 2.))
            .wait(timeline_view_model::fingers::REST_MS + 60)
            .finger_up(1);
        view.settle();
    };
    let picture = |view: &mut view_test::Mounted, name: &str| {
        if let Some(dir) = std::env::var_os("PHONE_PICTURES") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(
                &std::path::Path::new(&dir).join(name),
                &headless_window::Picture { width, height, rgba },
            )
            .unwrap();
        }
    };
    press(&mut view);
    for (field, value) in [
        ("data-track-choices", "open"),
        ("data-track-details", "open"),
        ("data-row-kind", "mixed"),
        ("data-row-notes", "apply"),
    ] {
        let at = view.middle(field, value).unwrap_or_else(|| panic!("{field} {value}"));
        if value == "apply" {
            picture(&mut view, "a63-1075-type.png");
        }
        view.finger_down(1, at).finger_up(1);
        view.settle();
    }
    assert_eq!(view.project().tracks.get(KEYS).unwrap().kind, Some(track::TrackKind::Mixed));
    picture(&mut view, "a63-1075-kinds-tcp.png");
    if let Some(dir) = std::env::var_os("PHONE_PICTURES") {
        fn app() -> Element {
            let play = use_signal(|| 1.5f32);
            let fixture = use_hook(|| {
                let mut fixture = mixed_keys();
                fixture.timeline.view.kinds_split = vec![(view_fixtures::song::KEYS, true)];
                fixture.timeline.view.top = 260.;
                fixture.timeline.view.zoom = 40.;
                fixture
            });
            rsx! {div{style:"width:402px;height:874px;display:flex;position:relative;",
                ArrangementView{project:fixture.project,timeline:fixture.timeline,play_position:play,execute:execute(),
                track_panel_width:0.,toolbar:false,rows_for:crate::tcp::RowsFor::Fingers{arm:false}}
            }}
        }
        let mut phone = headless_window::Headless::new(VirtualDom::new(app), (402, 874), 0.);
        phone.settle(100.);
        headless_window::write_png(&std::path::Path::new(&dir).join("a63-1075-kinds-phone.png"), &phone.pixels()).unwrap();
    }
}
