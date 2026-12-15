use crate::pages::detail::section_hue;
use crate::{PHONE_WIDTH, count_words, page_width, songs_words};

#[test]
fn songs_are_counted_in_words() {
    assert_eq!(songs_words(0), "0 songs");
    assert_eq!(songs_words(1), "1 song");
    assert_eq!(songs_words(12), "12 songs");
    assert_eq!(count_words(1, "rig", "rigs"), "1 rig");
}

#[test]
fn a_chart_is_a_phone_wide_or_the_page_beside_the_sidebar() {
    assert_eq!(page_width(390.0), 390.0, "a phone's chart is the page edge to edge");
    assert!(page_width(PHONE_WIDTH + 1.0) < PHONE_WIDTH);
    assert_eq!(page_width(4000.0), 1000.0, "a sheet of paper: never wider than one reads");
}

#[test]
fn a_sections_colour_is_its_kinds() {
    assert_eq!(section_hue("Verse 1"), section_hue("Verse 2"));
    assert_ne!(section_hue("Verse"), section_hue("Chorus"));
}

#[test]
fn every_tab_of_a_set_has_its_own_icon_and_ignition_is_the_stages() {
    use launcher_model::navigation::{More, Tab, TabSet};
    for set in [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition] {
        for cued in [false, true] {
            let icons: Vec<String> = set.tabs(cued).iter().map(|tab| format!("{:?}", crate::chrome::tab_icon(*tab))).collect();
            let mut distinct = icons.clone();
            distinct.sort();
            distinct.dedup();
            assert_eq!(distinct.len(), icons.len(), "{set:?}: {icons:?}");
        }
    }
    assert_eq!(
        format!("{:?}", crate::chrome::tab_icon(Tab::Ignition)),
        format!("{:?}", crate::chrome::more_icon(More::LightingVisualizer)),
        "the 3D stage's, as More's visualizer has it"
    );
}

#[test]
fn each_sets_main_tab_is_drawn_in_its_colour_and_overview_as_it_is() {
    use launcher_model::navigation::Tab;
    assert_eq!(crate::chrome::lead_class(Tab::Overview), "tab fav");
    assert_eq!(crate::chrome::lead_class(Tab::Session), "tab fav lead blue");
    assert_eq!(crate::chrome::lead_class(Tab::Signal), "tab fav lead green");
    assert_eq!(crate::chrome::lead_class(Tab::Ignition), "tab fav lead orange");
    assert_eq!(crate::chrome::lead_class(Tab::Mixer), "tab fav", "only the main tab");
}

#[test]
fn a_drag_across_the_pill_swipes_a_set_and_a_short_one_doesnt() {
    use crate::chrome::{SWIPE, swipe_by};
    assert_eq!(swipe_by(-SWIPE), 1, "left: the next");
    assert_eq!(swipe_by(SWIPE + 1.0), -1, "right: the one before");
    assert_eq!(swipe_by(-10.0), 0);
}

#[test]
fn ignitions_main_tab_says_where_the_lights_go() {
    use crate::pages::lights::{OUTPUTS, sections};
    use launcher_model::navigation::Tab;
    assert_eq!(sections(Tab::Ignition).first(), Some(&"Output"));
    assert_eq!(OUTPUTS.iter().filter(|(_, works)| *works).map(|(name, _)| *name).collect::<Vec<_>>(), ["Preview only"]);
    for tab in [Tab::Looks, Tab::LightFx, Tab::Rig, Tab::Cues] {
        assert!(!sections(tab).is_empty(), "{tab:?}");
    }
}

#[test]
fn the_lights_feed_is_16_9_across_the_panel() {
    assert_eq!(crate::feed_height(402.0), 226.0, "a phone's 402 pt");
    assert_eq!(crate::feed_height(1280.0), 720.0);
    assert_eq!(crate::FEED_ASPECT, (16, 9));
}

#[test]
fn a_press_on_the_feed_shows_the_visualizers_settings_and_another_hides_them() {
    use crate::pages::lights::{SETTINGS, settings_after_press};
    assert!(settings_after_press(false));
    assert!(!settings_after_press(true));
    let names: Vec<&str> = SETTINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["View", "Quality", "Haze", "Settings"]);
}

/// The fixture tester's pad: its corners are pan's and tilt's ends (tilt
/// up at the top), its middle the centre, and a value put back where it
/// was pressed.
#[test]
fn the_pad_maps_its_corners_to_the_ends_and_back() {
    use crate::pages::fixture_test::{PAD, pad_place, pad_point};
    use fixture_test::{PAN_HALF, TILT_HALF};
    assert_eq!(pad_point(0.0, 0.0), (-PAN_HALF, TILT_HALF));
    assert_eq!(pad_point(PAD, PAD), (PAN_HALF, -TILT_HALF));
    assert_eq!(pad_point(PAD / 2.0, PAD / 2.0), (0.0, 0.0));
    assert_eq!(pad_point(-40.0, PAD * 3.0), (-PAN_HALF, -TILT_HALF), "kept on the pad");
    let (pan, tilt) = pad_point(PAD * 0.25, PAD * 0.75);
    let (left, top) = pad_place(pan, tilt);
    assert!((left - 25.0).abs() < 0.01 && (top - 75.0).abs() < 0.01, "{left} {top}");
}

#[test]
fn the_mode_switchs_settings_ride_inside_their_mode() {
    use launcher_model::device_mode::{DeviceMode, Mode};
    let follow = DeviceMode { mode: Mode::Follow, ..DeviceMode::default() };
    let remote = crate::with_setting(follow, "remote", true);
    assert!(remote.control_ableton && remote.mode == Mode::Follow, "Remote Ableton is a setting of Follow");
    let detached = crate::with_setting(DeviceMode::default(), "detached", true);
    assert!(detached.keep_ableton_link && detached.mode == Mode::Full, "Detached is a setting of Full");
    assert_eq!(crate::with_setting(follow, "nonsense", true), follow);
}


/// The phone's foot, laid out.
mod foot {
    use dioxus::prelude::*;

    /// The foot alone, as a phone's page has it, at `at`; `low` the
    /// phone's place for it (the app's `--ln-foot-low` and `--ln-dots-room`,
    /// the page laid out over the home indicator's band), else the
    /// launcher's own.
    #[component]
    fn FootAt(at: launcher_model::navigation::Where, low: Option<u32>) -> Element {
        let place = low.map_or(String::new(), |low| format!("--ln-foot-low: {low}px; --ln-dots-room: {low}px;"));
        rsx! {
            style { {crate::STYLE} }
            style { {crate::APP_STYLE} }
            style { {crate::HOME_STYLE} }
            style { {crate::LAUNCHER_STYLE} }
            div { class: "ln", "data-home": "", "data-home-width": "phone", style: "position:absolute; inset:0; {place}",
                div { class: "ln-main", style: "position:absolute; inset:0;",
                    crate::chrome::Foot { at, phone: true, on_press: move |_| {} }
                }
            }
        }
    }

    /// A box: its left, top, width and height.
    type Rect = (f32, f32, f32, f32);

    /// Where the pill and the dots are, laid out at a phone's size.
    fn foot_at(at: launcher_model::navigation::Where, low: Option<u32>) -> (Rect, Option<Rect>) {
        let vdom = VirtualDom::new_with_props(FootAt, FootAtProps { at, low });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(0.0);
        window.settle(500.0);
        let pill = window.find("[data-home-pill]").expect("the pill");
        (pill, window.find("[data-home-sets]"))
    }

    /// Whether the phone's pill at Home draws a button for `place`.
    fn pill_has(app: launcher_model::navigation::App, place: launcher_model::navigation::Place) -> bool {
        let at = launcher_model::navigation::Where { app, ..launcher_model::navigation::Where::default() };
        let vdom = VirtualDom::new_with_props(FootAt, FootAtProps { at, low: None });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(0.0);
        window.settle(500.0);
        window.find(&format!("[data-home-pill] [data-home-place={}]", place.name())).is_some()
    }

    #[test]
    fn each_apps_pill_draws_its_places_and_no_other() {
        use launcher_model::navigation::{App, PLACES};
        for app in [App::Studio, App::Session, App::Ignition, App::Signal] {
            for place in PLACES {
                assert_eq!(pill_has(app, place), app.has_place(place), "{app:?} / {place:?}");
            }
        }
    }

    #[test]
    fn the_pill_sits_where_it_would_with_no_dots() {
        use launcher_model::navigation::{Opened, Place, Tab, Where};
        let opened = |opened: Opened| Where { stack: vec![opened], tab: Some(Tab::Ignition), ..Where::at(Place::Setlists) };
        // The launcher's own place (14 over the edge), and a phone's laid
        // out over its home indicator's band (8 over it, the dots in those 8).
        for (low, over) in [(None, 14.0), (Some(8), 8.0)] {
            // A setlist has four sets, so dots; Realtime has Ignition's alone, so none.
            let (with, dots) = foot_at(opened(Opened::Setlist(setlist::SetlistId("sunday".into()))), low);
            let (without, none) = foot_at(opened(Opened::Realtime), low);
            let dots = dots.expect("a setlist's foot has its sets' dots");
            assert!(none.is_none(), "Realtime's foot has no dots");
            assert_eq!((with.1, with.3), (without.1, without.3), "the pill's top and height: the same with dots and without");
            assert!((874.0 - (with.1 + with.3) - over).abs() < 0.5, "the pill ends {over} over the edge: {with:?}");
            assert!(dots.1 >= with.1 + with.3, "the dots are under the pill, not beside or over it: {dots:?} vs {with:?}");
            assert!(dots.1 + dots.3 <= 874.5, "the dots are on the screen: {dots:?}");
        }
    }
}

#[test]
fn now_playing_shows_at_a_phone_s_places_and_the_overview_tabs_but_chart_and_lyrics() {
    use crate::shows_now_playing;
    use launcher_model::navigation::{Opened, Place, Tab, Where};
    use setlist::SetlistId;
    let set = Where::at(Place::Setlists).push(Opened::Setlist(SetlistId("set".into())));
    assert!(shows_now_playing(&Where::at(Place::Home)));
    assert!(shows_now_playing(&set), "the setlist's first tab: Overview");
    assert!(shows_now_playing(&Where { tab: Some(Tab::Teams), ..set.clone() }));
    for tab in [Tab::Chart, Tab::Lyrics] {
        assert!(!shows_now_playing(&Where { tab: Some(tab), ..set.clone() }), "{tab:?}: its transport takes the bar's place");
    }
    for tab in [Tab::Session, Tab::Signal, Tab::Ignition] {
        assert!(!shows_now_playing(&Where { tab: Some(tab), ..set.clone() }), "{tab:?}: another set's page");
    }
}

#[test]
fn now_playing_says_the_time_and_how_far_through() {
    let now = crate::NowPlaying { seconds: 65.4, length: Some(220.0), ..crate::NowPlaying::default() };
    assert_eq!(now.clock(), "1:05 / 3:40");
    assert!((now.through() - 65.4 / 220.0).abs() < 1e-9);
    let unknown = crate::NowPlaying { seconds: 5.0, ..crate::NowPlaying::default() };
    assert_eq!((unknown.clock().as_str(), unknown.through()), ("0:05", 0.0));
}

/// The action pads, pressed as a finger would, on a busk run here.
mod pads {
    use std::cell::Cell;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use launcher_model::busk::Busk;

    /// Where the window's busk is handed to the test.
    #[derive(Clone)]
    struct Out(Rc<Cell<Option<Signal<Busk>>>>);

    impl PartialEq for Out {
        fn eq(&self, other: &Out) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    /// The pads alone, over a busk handed out.
    #[component]
    fn Pads(out: Out) -> Element {
        let busk = use_signal(Busk::default);
        use_context_provider(|| crate::BuskShared(busk));
        use_hook(|| out.0.set(Some(busk)));
        rsx! {
            crate::pages::live::ActionBlock { desk: launcher_model::desk::PhoneDesk::default(), on_light: move |_| {} }
        }
    }

    /// A pad pressed while its busk was read (the read held over the
    /// press's write) panicked, and a panic in a touch aborts the phone's
    /// app: TestFlight build 1796886401's crash, on a GROOVE press.
    #[test]
    fn a_pad_press_writes_the_busk_it_reads() {
        let out = Out(Rc::new(Cell::new(None)));
        let vdom = VirtualDom::new_with_props(Pads, PadsProps { out: out.clone() });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(0.0);
        let busk = out.0.get().expect("mounted");
        let pad = window.middle("[data-live-pad=GROOVE]").expect("the GROOVE pad");
        window.down(pad, 10.0);
        window.settle(20.0);
        assert!(window.in_runtime(|| busk.peek().groove.is_some()), "the press held the groove");
        window.up(pad, 30.0);
        window.settle(40.0);
        assert!(window.in_runtime(|| busk.peek().groove.is_none()), "letting go let it go");
    }
}
