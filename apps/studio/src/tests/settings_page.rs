//! Settings › Audio's seek pre-roll, drawn headless: the project's setting
//! shown (on for playback, 150 ms), and each switch and wait pressed sends
//! the project's own change for it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dioxus::prelude::*;

use crate::settings::{Section, Settings, View};
use crate::status_icons::{AudioChange, Reading};

/// What the page asked for, in order.
#[derive(Clone)]
struct Asked(Rc<RefCell<Vec<AudioChange>>>);

/// The output and the input that are open.
#[derive(Clone, Copy, Default)]
struct Open(Option<&'static str>, Option<&'static str>);

#[component]
fn Page() -> Element {
    let asked = use_context::<Asked>();
    let open = try_consume_context::<Open>().unwrap_or_default();
    let read = use_callback(move |()| Reading {
        device: "null".into(),
        rate: Some(48_000),
        block: Some(256),
        outputs: ["System default", "Speakers", "Headphones"]
            .map(|name| (name.into(), Some(name) == open.0))
            .to_vec(),
        inputs: ["System default", "Microphone"]
            .map(|name| (name.into(), Some(name) == open.1))
            .to_vec(),
        ..Reading::default()
    });
    let view = View {
        engine: None,
        looks: Default::default(),
        command: Default::default(),
        zooming: timeline_view_model::tools::ZoomingCell::default(),
        pointer_line: Rc::new(Cell::new(false)),
        meter_hz: Rc::new(Cell::new(30)),
    };
    rsx! {
        // Under a title strip, as in its own window.
        div { style: "position:absolute; inset:0; padding-top:42px; display:flex; background:#111214;",
            Settings { read, on_audio: move |change| asked.0.borrow_mut().push(change), section: try_consume_context::<Section>().unwrap_or(Section::Audio), view }
        }
    }
}

fn press(window: &mut headless_window::Headless, selector: &str, at_ms: f64) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    window.down(at, at_ms);
    window.up(at, at_ms + 30.0);
    window.settle(at_ms + 60.0);
}

#[test]
fn the_seek_preroll_is_shown_and_its_switches_and_wait_send_the_projects_changes() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.0);
    window.settle(16.0);
    let _ = window.pixels();
    assert!(
        window.find("[data-settings-toggle=seek-preroll][data-settings-on=true]").is_some(),
        "on for playback"
    );
    assert!(
        window
            .find("[data-settings-toggle=seek-preroll-live][data-settings-on=false]")
            .is_some(),
        "off with live input"
    );
    assert!(
        window
            .find("[data-settings-pick=seek-preroll-ms-150][data-settings-on=true]")
            .is_some(),
        "150 ms, Signal's lead"
    );
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("settings");
    std::fs::create_dir_all(&out).expect("a folder for the picture");
    headless_window::write_png(&out.join("seek-preroll.png"), &window.pixels()).expect("pictured");
    press(&mut window, "[data-settings-toggle=seek-preroll]", 100.0);
    press(&mut window, "[data-settings-toggle=seek-preroll-live]", 200.0);
    press(&mut window, "[data-settings-pick=seek-preroll-ms-300]", 300.0);
    assert_eq!(
        *asked.0.borrow(),
        [
            AudioChange::SeekPrerollPlayback(false),
            AudioChange::SeekPrerollLiveInput(true),
            AudioChange::SeekPrerollLength(300)
        ]
    );
}

#[test]
fn a_focused_settings_switch_accepts_enter_and_space() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.0);
    window.settle(16.0);
    press(&mut window, "[data-settings-toggle=seek-preroll]", 100.0);
    asked.0.borrow_mut().clear();
    window.key("Enter", 200.0);
    window.settle(260.0);
    window.key(" ", 300.0);
    window.settle(360.0);
    // Page supplies a fixed reading, so each press asks for off.
    assert_eq!(
        *asked.0.borrow(),
        [AudioChange::SeekPrerollPlayback(false), AudioChange::SeekPrerollPlayback(false)]
    );
}

#[test]
fn recording_settings_draw_the_current_depth_and_change_the_songs_timing() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page)
        .with_root_context(asked.clone())
        .with_root_context(Section::Recording);
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.);
    window.settle(16.);
    let _ = window.pixels();
    assert!(window.find("[data-settings-pick=depth-32][data-settings-on=true]").is_some());
    assert_eq!(crate::settings::default_pick("depth"), 32);
    assert!(window.find("[data-settings-pick=monitor_ms-10][data-settings-on=true]").is_some());
    headless_window::write_png(
        &std::path::Path::new(crate::tests::target_tmpdir()).join("a66-budget.png"),
        &window.pixels(),
    )
    .unwrap();
    press(&mut window, "[data-settings-toggle=count-in]", 100.);
    press(&mut window, "[data-settings-pick=post-bars-4]", 200.);
    assert_eq!(
        &*asked.0.borrow(),
        &[AudioChange::Roll(true, true), AudioChange::Count(true), AudioChange::Bars(false, 4)]
    );
}

#[test]
fn settings_reach_the_arrangement_new_tracks_and_render_setup() {
    use super::common::{Room, Window, engine};
    use project::Project as _;
    use serde_json::json;
    use track::{Track, TrackId};
    let engine = engine();
    let song = project::ProjectState::from_parts(
        [Track::new(TrackId(1), "Keys")],
        [item::Item::new(item::ItemId(1), TrackId(1), "audio", 1., 2.)],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    for change in [
        json!({"recording":{"monitor":1}}),
        json!({"editing":{"ripple":2,"snap":false,"item_open":1,"fade_ms":5}}),
        json!({"export_defaults":{"rate":44100,"sample":0,"mono":true,"dither":true,"level":1,"pattern":"Mix","folder":"Exports"}}),
    ] {
        crate::settings::serve(&engine, &change).unwrap();
    }
    assert!(crate::settings::serve(&engine, &json!({"recording":{"pattern":"../take"}})).is_err());
    let mut room = Room::new(engine, 0);
    let user = room.join(1, "Engineer");
    room.pump();
    let mut window = Window::open(user.clone(), Some(room.hub.clone()));
    let view = user.borrow().timeline().view.clone();
    assert!(!view.snap);
    assert_eq!(view.ripple, timeline::Ripple::All);
    assert_eq!(view.fades.split_ms, 5);
    window.does(|screen| screen.open_editor(timeline_view_model::tools::Opens::Item(item::ItemId(1))));
    assert_eq!(user.borrow().timeline().presence.items, [item::ItemId(1)]);
    let new = timeline_view_model::gesture::add_track(&user.borrow().project());
    window.does(|screen| screen.run_new_track(new));
    let state = user.borrow().project();
    assert_eq!(state.mixer.strip(TrackId(1)).monitoring, mixer::Monitoring::Off);
    assert_eq!(state.mixer.strip(TrackId(2)).monitoring, mixer::Monitoring::Auto);
    // One put in under the selected track, too.
    window.does(|screen| {
        screen.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::SelectTracks {
            tracks: vec![TrackId(1)],
            how: timeline::Pick::Only,
        }));
        screen.run_named("command.insert_track");
    });
    let state = user.borrow().project();
    let order: Vec<_> = state.tracks.all().iter().map(|track| track.id.0).collect();
    assert_eq!(order, [1, 3, 2], "right under the selected one");
    assert_eq!(state.mixer.strip(TrackId(3)).monitoring, mixer::Monitoring::Auto);
    let setup = crate::render_window::defaults(&window.screen);
    assert_eq!((&*setup.folder, &*setup.pattern), ("Exports", "Mix"));
    let request = setup.request(&[]);
    assert_eq!(request.format.sample_rate, 44100);
    assert_eq!(request.format.channels, render::Channels::Mono);
    assert_eq!(request.format.sample, render::Sample::Int16);
    assert!(request.dither);
    assert_eq!(setup.level, render_view::setup::Level::Streaming);
}

#[test]
fn settings_pages_share_the_first_group_and_control_column() {
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("settings");
    std::fs::create_dir_all(&out).unwrap();
    for width in [800, 550] {
        let mut first = None;
        let mut column = None;
        for (page, field) in [
            (Section::Audio, None),
            (Section::Editing, Some("ripple")),
            (Section::Export, Some("aiff")),
            (Section::Recording, Some("depth")),
            (Section::General, Some("minutes")),
        ] {
            let vdom = VirtualDom::new(Page)
                .with_root_context(Asked(Rc::default()))
                .with_root_context(page);
            let mut window = headless_window::Headless::new(vdom, (width, 1500), 0.);
            window.settle(16.);
            window.settle(80.);
            headless_window::write_png(&out.join(format!("{width}-{page:?}.png")), &window.pixels()).unwrap();
            let (x, y, _, _) = window.find("[data-settings-group]").unwrap();
            assert_eq!(*first.get_or_insert((x, y)), (x, y), "{page:?} at {width}");
            if let Some(field) = field {
                let (x, _, _, _) = window.find(&format!("[data-settings-segments={field}]")).unwrap();
                assert_eq!(*column.get_or_insert(x), x, "{page:?} at {width}");
            }
        }
    }
}

#[test]
fn a_device_list_opens_under_its_field_as_wide_as_it_and_a_row_is_picked() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.);
    window.settle(16.);
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("settings");
    std::fs::create_dir_all(&out).unwrap();
    let mut now = 100.;
    for (field, row) in [("output", "Headphones"), ("input", "Microphone")] {
        // On its words, on its chevron and by its key: the same place.
        for way in ["words", "chevron", "Enter"] {
            let face = format!("[data-settings-device={field}]");
            let (x, y, w, h) = window.find(&face).unwrap();
            let middle = window.middle(&face).unwrap();
            let at = match way {
                "words" => (x + 14., middle.1),
                _ => (x + w - 14., middle.1),
            };
            window.down(at, now);
            window.settle(now + 10.);
            assert!(window.find("[data-menu]").is_none(), "{field}: nothing on the press");
            if way == "Enter" {
                // Let go beside it, still in the window (past the window's
                // edge a held pointer keeps what it pressed): nothing opens.
                let beside = (x + w + 20., at.1);
                assert!(beside.0 < 900., "{field}: in the window");
                window.move_to(beside, true, now + 20.);
                window.up(beside, now + 30.);
                window.settle(now + 40.);
                assert!(window.find("[data-menu]").is_none(), "{field}: let go beside it");
                // Opened and shut again, the field has the keys back.
                press(&mut window, &face, now + 50.);
                assert!(window.find("[data-menu]").is_some(), "{field}: open");
                now += 110.;
                window.key("Escape", now + 10.);
                window.settle(now + 40.);
                assert!(window.find("[data-menu]").is_none(), "{field}: shut again");
                window.key("Enter", now + 50.);
            } else {
                window.up(at, now + 30.);
            }
            window.settle(now + 80.);
            headless_window::write_png(&out.join(format!("{field}-{way}.png")), &window.pixels()).unwrap();
            let (left, top, wide, _) = window.find("[data-menu]").unwrap_or_else(|| panic!("{field}: its list, by {way}"));
            assert!(
                (left - x).abs() < 1. && (top - (y + h)).abs() < 3. && (wide - w).abs() < 1.,
                "{field} by {way}: the list at {left},{top}, {wide} wide; the field at {x},{y}, {w} by {h}"
            );
            if way == "Enter" {
                press(&mut window, &format!("[data-menu-item={row}]"), now + 100.);
            } else {
                window.key("Escape", now + 100.);
                window.settle(now + 130.);
            }
            assert!(window.find("[data-menu]").is_none(), "{field}: shut");
            now += 300.;
        }
    }
    assert_eq!(
        *asked.0.borrow(),
        [AudioChange::Output("Headphones".into()), AudioChange::Input("Microphone".into())]
    );
}

#[test]
fn a_sample_rate_is_picked_from_its_list() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.);
    window.settle(16.);
    press(&mut window, "[data-settings-rate-list]", 100.);
    press(&mut window, "[data-settings-pick=rate-44100]", 200.);
    assert!(window.find("[data-settings-pick=rate-44100]").is_none(), "shut");
    assert_eq!(*asked.0.borrow(), [AudioChange::Rate(44_100)]);
}

/// Each field says the device that's open, as its list names it: nothing is
/// guessed from what was chosen (the interface may be off).
#[test]
fn a_device_field_says_the_one_that_is_open() {
    for (open, said) in [
        (Open(Some("System default"), Some("Microphone")), ["System default", "Microphone"]),
        (Open(Some("Headphones"), Some("System default")), ["Headphones", "System default"]),
        (Open(None, None), ["None", "None"]),
    ] {
        let vdom = VirtualDom::new(Page)
            .with_root_context(Asked(Rc::default()))
            .with_root_context(open);
        let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.);
        window.settle(16.);
        let tree = window.tree();
        let fields = ["output", "input"].map(|field| {
            let words = format!("[data-settings-device={field}] span");
            let at = headless_window::find_matching(&tree, &words, None).expect("its field");
            tree.elements[at].text.clone()
        });
        assert_eq!(fields, said);
    }
}
