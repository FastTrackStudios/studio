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
            let icons: Vec<String> = set
                .tabs(cued)
                .iter()
                .map(|tab| format!("{:?}", crate::chrome::tab_icon(*tab)))
                .collect();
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
fn a_page_the_app_has_not_lights_its_sets_main_tab() {
    use launcher_model::navigation::Tab;
    let without = [Tab::SessionFx];
    assert_eq!(crate::chrome::lit(Some(Tab::SessionFx), &without), Some(Tab::Session));
    assert_eq!(crate::chrome::lit(Some(Tab::Mixer), &without), Some(Tab::Mixer));
    assert_eq!(crate::chrome::lit(Some(Tab::SessionFx), &[]), Some(Tab::SessionFx));
    assert_eq!(crate::chrome::lit(None, &without), None);
}

#[test]
fn a_drag_across_the_pill_swipes_a_set_and_a_short_one_doesnt() {
    use crate::chrome::{SWIPE, swipe_by};
    assert_eq!(swipe_by(-SWIPE), 1, "left: the next");
    assert_eq!(swipe_by(SWIPE + 1.0), -1, "right: the one before");
    assert_eq!(swipe_by(-10.0), 0);
}

#[test]
fn the_lights_feed_is_16_9_across_the_panel() {
    assert_eq!(crate::feed_height(402.0), 226.0, "a phone's 402 pt");
    assert_eq!(crate::feed_height(1280.0), 720.0);
    assert_eq!(crate::FEED_ASPECT, (16, 9));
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
    let follow = DeviceMode {
        mode: Mode::Follow,
        ..DeviceMode::default()
    };
    let remote = crate::with_setting(follow, "remote", true);
    assert!(
        remote.control_ableton && remote.mode == Mode::Follow,
        "Remote Ableton is a setting of Follow"
    );
    let detached = crate::with_setting(DeviceMode::default(), "detached", true);
    assert!(
        detached.keep_ableton_link && detached.mode == Mode::Full,
        "Detached is a setting of Full"
    );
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
        let at = launcher_model::navigation::Where {
            app,
            ..launcher_model::navigation::Where::default()
        };
        let vdom = VirtualDom::new_with_props(FootAt, FootAtProps { at, low: None });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(0.0);
        window.settle(500.0);
        window
            .find(&format!("[data-home-pill] [data-home-place={}]", place.name()))
            .is_some()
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
        let opened = |opened: Opened| Where {
            stack: vec![opened],
            tab: Some(Tab::Ignition),
            ..Where::at(Place::Setlists)
        };
        // The launcher's own place (14 over the edge), and a phone's laid
        // out over its home indicator's band (8 over it, the dots in those 8).
        for (low, over) in [(None, 14.0), (Some(8), 8.0)] {
            // A setlist has four sets, so dots; Realtime has Ignition's alone, so none.
            let (with, dots) = foot_at(opened(Opened::Setlist(setlist::SetlistId("sunday".into()))), low);
            let (without, none) = foot_at(opened(Opened::Realtime), low);
            let dots = dots.expect("a setlist's foot has its sets' dots");
            assert!(none.is_none(), "Realtime's foot has no dots");
            assert_eq!(
                (with.1, with.3),
                (without.1, without.3),
                "the pill's top and height: the same with dots and without"
            );
            assert!(
                (874.0 - (with.1 + with.3) - over).abs() < 0.5,
                "the pill ends {over} over the edge: {with:?}"
            );
            assert!(
                dots.1 >= with.1 + with.3,
                "the dots are under the pill, not beside or over it: {dots:?} vs {with:?}"
            );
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
    assert!(
        shows_now_playing(&set.push(Opened::Notes(SetlistId("set".into())))),
        "Notes has no tabs: the bar is all that pauses the song"
    );
    assert!(shows_now_playing(&Where {
        tab: Some(Tab::Teams),
        ..set.clone()
    }));
    for tab in [Tab::Chart, Tab::Lyrics] {
        assert!(
            !shows_now_playing(&Where {
                tab: Some(tab),
                ..set.clone()
            }),
            "{tab:?}: its transport takes the bar's place"
        );
    }
    for tab in [Tab::Session, Tab::Signal, Tab::Ignition] {
        assert!(
            !shows_now_playing(&Where {
                tab: Some(tab),
                ..set.clone()
            }),
            "{tab:?}: another set's page"
        );
    }
}

#[test]
fn now_playing_says_the_time_and_how_far_through() {
    let now = crate::NowPlaying {
        seconds: 65.4,
        length: Some(220.0),
        ..crate::NowPlaying::default()
    };
    assert_eq!(now.clock(), "1:05 / 3:40");
    assert!((now.through() - 65.4 / 220.0).abs() < 1e-9);
    let unknown = crate::NowPlaying {
        seconds: 5.0,
        ..crate::NowPlaying::default()
    };
    assert_eq!((unknown.clock().as_str(), unknown.through()), ("0:05", 0.0));
}

#[cfg(test)]
mod lyrics_fill {
    use dioxus::prelude::*;

    #[component]
    fn Lyrics(form: String, fills: bool) -> Element {
        let song = launcher_model::SongSheet {
            title: "Paper Boats".into(),
            ..launcher_model::SongSheet::default()
        };
        // The app's page: as high as it says, unless the launcher has it fill.
        let page = rsx! { div { "data-home-lyrics": "live", style: "position:relative; width:300px; height:520px; overflow:hidden;",
            div { "data-words": "", style: "position:relative; width:100%; height:100%;" }
        } };
        rsx! {
            style { {crate::STYLE} }
            style { {crate::APP_STYLE} }
            style { {crate::HOME_STYLE} }
            style { {crate::LAUNCHER_STYLE} }
            div { class: "ln", style: "position:absolute; inset:0;",
                div { class: "ln-main", style: "position:absolute; inset:0;",
                    div { class: "content", "data-form": form,
                        crate::pages::detail::SongView { song, page, on_press: move |_| {}, fills }
                    }
                }
            }
        }
    }

    /// The words' height in a window that size.
    fn words(form: &str, size: (u32, u32), fills: bool) -> f32 {
        let vdom = VirtualDom::new_with_props(Lyrics, LyricsProps { form: form.into(), fills });
        let mut window = headless_window::Headless::new(vdom, size, 0.0);
        window.settle(0.0);
        window.settle(500.0);
        window.find("[data-words]").expect("the lyrics").3
    }

    #[test]
    fn under_a_finger_the_lyrics_reach_down_to_the_transport_in_the_app_too() {
        for (form, size) in [("phone", (402, 874)), ("desktop", (820, 1180))] {
            let (kept, filled) = (words(form, size, false), words(form, size, true));
            assert!((kept - 520.0).abs() < 1.0, "{form}: as high as the page says, {kept}");
            let room = f64::from(size.1) - 140.0;
            assert!(
                f64::from(filled) > room - 120.0 && f64::from(filled) <= room,
                "{form}: {filled} of {room}"
            );
        }
    }
}

#[cfg(test)]
mod devices {
    use dioxus::prelude::*;
    use launcher_model::{OnDevice, SessionCard};

    #[component]
    fn List(phone: bool) -> Element {
        let form = if phone { "phone" } else { "desktop" };
        let sessions: Vec<_> = [
            "Paper Boats",
            "Blue Hour",
            "Glass Garden",
            "Overland",
            "Quiet Morning",
            "Harbour Lights",
            "Summer Rain",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, title)| SessionCard {
            path: format!("song-{i}"),
            title: title.into(),
            artist: Some(["Mira Lane", "River Trio", "Northbound"][i % 3].into()),
            length: Some(165.0 + i as f64 * 11.0),
            saved: 100 - i as i64,
            device: (i % 3 != 0).then(|| OnDevice {
                name: if i % 3 == 1 { "Studio Mac" } else { "Laptop" }.into(),
                key: format!("device-{i}"),
                project: i as u64,
                online: i % 3 == 1,
                opening: false,
                open: false,
            }),
            ..Default::default()
        })
        .collect();
        let theme = crate::theme::css(launcher_model::navigation::App::Session);
        rsx! {
            style { {crate::STYLE} }
            style { {crate::APP_STYLE} }
            style { {crate::HOME_STYLE} }
            style { {crate::LAUNCHER_STYLE} }
            style { {crate::SESSIONS_STYLE} }
            style { "{theme}" }
            style { "*, *::before, *::after {{ animation: none !important; transition: none !important; }}" }
            div { class: "ln", style: "position:absolute; inset:0;",
                div { class: "ln-main", style: "position:absolute; inset:0;",
                    div { class: "content", "data-form": form,
                        crate::pages::sessions::SessionsView { sessions, records: vec![], phone, folder: "Songs".to_string(), today: None, on_press: move |_| {} }
                    }
                }
            }
        }
    }

    #[component]
    fn SignedOut(phone: bool) -> Element {
        use_context_provider(|| crate::editing::SignIn(Callback::new(|()| {})));
        let theme = crate::theme::css(launcher_model::navigation::App::Session);
        rsx! {
            style { {crate::STYLE} }
            style { {crate::APP_STYLE} }
            style { {crate::HOME_STYLE} }
            style { {crate::LAUNCHER_STYLE} }
            style { {crate::SESSIONS_STYLE} }
            style { "{theme}" }
            div { class: "ln", style: "position:absolute; inset:0;",
                div { class: "ln-main", style: "position:absolute; inset:0;",
                    div { class: "content", "data-form": if phone { "phone" } else { "desktop" },
                        crate::pages::sessions::SessionsView { sessions: vec![], records: vec![], phone, folder: "Songs".to_string(), today: None, on_press: move |_| {} }
                    }
                }
            }
        }
    }

    #[test]
    fn a_signed_out_list_asks_to_sign_in() {
        for (phone, size) in [(true, (402, 874)), (false, (1100, 720))] {
            let mut window = headless_window::Headless::new(VirtualDom::new_with_props(SignedOut, SignedOutProps { phone }), size, 0.0);
            window.settle(500.0);
            if let Some(folder) = std::env::var_os("SESSION_PICTURES") {
                let name = if phone { "signed-out-phone.png" } else { "signed-out-desktop.png" };
                headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).unwrap();
            }
            assert!(window.middle("[data-sign-in] button").is_some(), "a way to sign in");
        }
    }

    #[test]
    fn collection_controls_are_local_and_remove_only_the_selected_reference() {
        use crate::folders::{Change, Editor, FolderList};
        fn home() -> Element {
            let mut list = use_signal(|| FolderList {
                members: [("song-0".into(), ("Set".into(), "original".into()))].into(),
                ..Default::default()
            });
            use_context_provider(|| Editor {
                list,
                edit: Callback::new(move |change| {
                    let Change::Remove(name, path) = change else {
                        panic!("expected removal")
                    };
                    assert_eq!(name, "Set");
                    assert_eq!(path, std::path::Path::new("original"));
                    list.write().members.clear();
                    Ok(())
                }),
            });
            rsx! { List { phone:false } }
        }
        let mut window = headless_window::Headless::new(VirtualDom::new(home), (1100, 800), 0.);
        window.settle(500.);
        for (i, selector) in ["[data-folder-options=true]", "[data-folder-remove]", "[data-folder-add]"]
            .into_iter()
            .enumerate()
        {
            let point = window.middle(selector).expect(selector);
            let at = 510. + 100. * i as f64;
            window.down(point, at);
            window.up(point, at + 10.);
            window.settle(at + 50.);
        }
        assert!(window.find("[data-folder-remove]").is_none());
        assert!(window.find("[data-folder-paths]").is_some());
        let mut remote = headless_window::Headless::new(VirtualDom::new_with_props(List, ListProps { phone: false }), (1100, 800), 0.);
        remote.settle(500.);
        assert!(remote.find("[data-folder-add]").is_none());
    }

    #[test]
    fn sessions_on_other_devices_are_in_the_same_list() {
        for (phone, size) in [(true, (402, 874)), (false, (1100, 720))] {
            let vdom = VirtualDom::new_with_props(List, ListProps { phone });
            let mut window = headless_window::Headless::new(vdom, size, 0.0);
            window.settle(0.0);
            window.settle(500.0);
            if let Some(folder) = std::env::var_os("SESSION_PICTURES") {
                let name = if phone { "phone.png" } else { "desktop.png" };
                headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).unwrap();
            }
            let icon = window.middle(".ss-device").expect("a computer beside a remote song");
            window.by_finger(phone);
            window.down(icon, 510.0);
            window.up(icon, 520.0);
            window.settle(550.0);
            assert!(
                window.find(".ss-location").is_some(),
                "the icon names the computer without opening the song"
            );
            assert!(window.find("[data-offline=true]").is_some());
        }
    }
}

mod phone_library {
    use crate::{InLauncher, LauncherPage, LibraryBody, OtherList, OtherSessions, PhoneHome};
    use dioxus::prelude::*;
    use launcher_model::{
        Does, Launcher, OnDevice, Press, RunningOrder, SessionCard,
        navigation::{App, Opened, Place, Tab, Where},
    };
    use setlist::SetlistId;

    #[component]
    fn Screen(song: bool) -> Element {
        let library = use_context::<PhoneHome>();
        let launcher = use_context::<InLauncher>();
        if !song || (library.visible)() {
            return rsx! { div { class:"st", style:"position:absolute;inset:0;", crate::LibraryTools {} LibraryBody {} } };
        }
        let title = launcher.order.read().as_ref().unwrap().id.0.clone();
        rsx! {button{"data-song":"{title}", onclick:move |_|launcher.press.call(Press::Back),"Back"}}
    }

    fn root() -> Element {
        let home = use_signal(|| Launcher {
            sessions: vec![SessionCard {
                title: "Local".into(),
                path: "local".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut at = use_signal(|| Where::at(Place::Sessions).within(App::Session));
        let mut order = use_signal(|| None);
        let session = use_signal(|| None);
        let song = use_signal(|| None);
        let width = use_signal(|| 402.);
        let list = use_memo(|| OtherList {
            rows: vec![SessionCard {
                title: "Remote".into(),
                path: "remote".into(),
                device: Some(OnDevice {
                    name: "Computer".into(),
                    key: "desk".into(),
                    project: 42,
                    online: true,
                    open: false,
                    opening: false,
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut open = move |name: &str| {
            let id = SetlistId(name.into());
            order.set(Some(RunningOrder::of_one(id.clone(), name.into(), name.into())));
            at.set(
                Where::at(Place::Sessions)
                    .within(App::Session)
                    .push(Opened::Setlist(id))
                    .show_tab(Tab::Session),
            );
        };
        use_context_provider(|| OtherSessions {
            list,
            create_here: true,
            set: "remote",
            settings: Callback::new(|()| VNode::empty()),
            open: Callback::new(move |device: OnDevice| {
                assert_eq!(device.project, 42);
                open("remote");
            }),
            leave: Callback::new(|()| -> () { panic!() }),
            pause: Callback::new(|()| -> () { panic!() }),
            copy: Callback::new(|_| -> () { panic!() }),
            new: Callback::new(|_| -> () { panic!() }),
        });
        rsx! {
            div {style:"position:absolute; inset:0;",
            LauncherPage { home,at,order,session,song,width,touch:true,
                start:rsx!{Screen {song:false}},page:rsx!{Screen {song:true}},
                on_does:move |does|if let Does::Open(path)=does {open(&path);}
            }}
        }
    }

    #[test]
    fn back_keeps_the_song_and_allows_opening_another_computers_song() {
        let mut window = headless_window::Headless::new(VirtualDom::new(root), (402, 874), 0.);
        window.by_finger(true);
        let mut t = 0.;
        for selector in [
            "[data-home-session=Local]",
            "[data-song=local]",
            "[data-home-session=Remote]",
            "[data-song=remote]",
        ] {
            t += 400.;
            window.settle(t);
            let point = window
                .middle(selector)
                .unwrap_or_else(|| panic!("missing {selector}\n{}", window.tree().snapshot()));
            window.down(point, t + 10.);
            window.up(point, t + 20.);
            window.settle(t + 100.);
        }
        window.settle(t + 400.);
        assert!(window.find("[data-home-session=Local]").is_some());
    }
}
