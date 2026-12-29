//! Each app's navigation as plain values (owner, 2026-12-11): the top-level
//! places and the tabs of its Overview and view are a property of the app,
//! and no app shows another's. Studio, the combined build, keeps everything.

use setlist::SetlistId;

use crate::Press;
use crate::navigation::{App, More, Opened, PLACES, Place, Tab, TabSet, Where};

const APPS: [App; 4] = [App::Studio, App::Session, App::Ignition, App::Signal];

fn names(app: App) -> Vec<&'static str> {
    app.places().iter().map(|place| place.name()).collect()
}

fn on_set(app: App) -> Where {
    Where::at(Place::Setlists)
        .within(app)
        .push(Opened::Setlist(SetlistId("sunday".into())))
}

#[test]
fn each_apps_top_level_tabs_are_its_own() {
    assert_eq!(names(App::Session), ["Home", "Setlists", "Sessions"]);
    assert_eq!(names(App::Ignition), ["Home", "Setlists", "Shows"]);
    assert_eq!(names(App::Signal), ["Home", "Setlists", "Rig"]);
    assert_eq!(
        names(App::Studio),
        ["Home", "Sessions", "Setlists", "Shows", "Rig"],
        "Studio keeps everything"
    );
}

#[test]
fn every_app_has_home_and_setlists_and_only_its_own_besides() {
    for app in APPS {
        assert!(app.has_place(Place::Home) && app.has_place(Place::Setlists), "{app:?}");
        for place in PLACES {
            let own = place.owner().is_none_or(|owner| owner == app || app == App::Studio);
            assert_eq!(app.has_place(place), own, "{app:?} / {place:?}");
        }
    }
}

#[test]
fn the_sidebar_and_the_phones_pill_draw_the_same_list() {
    // Both read `App::places`: a place is never in one and not the other.
    for app in APPS {
        assert_eq!(app.places().first(), Some(&Place::Home), "{app:?}: Home first");
        let mut seen = app.places().to_vec();
        seen.dedup();
        assert_eq!(seen, app.places(), "{app:?}: each once");
    }
}

#[test]
fn no_app_has_another_apps_tabs() {
    let (session, signal, ignition) = (on_set(App::Session), on_set(App::Signal), on_set(App::Ignition));
    // Session: no Signal tab, no Ignition tabs, anywhere in a set.
    assert_eq!(session.sets(), [TabSet::Overview]);
    assert_eq!(session.pill(false), [Tab::Overview, Tab::Teams, Tab::Chart, Tab::Lyrics, Tab::More]);
    assert_eq!(
        session.open_view().pill(false),
        [Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor]
    );
    for tab in [
        Tab::Signal,
        Tab::Switches,
        Tab::Macros,
        Tab::Browser,
        Tab::Ignition,
        Tab::Looks,
        Tab::LightFx,
        Tab::Rig,
    ] {
        assert_eq!(session.show_tab(tab), session, "Session has no {tab:?}");
    }
    // Signal: its Overview, then Signal · Switches · Macros · Browser.
    assert_eq!(signal.pill(false), [Tab::Overview]);
    assert_eq!(
        signal.open_view().pill(false),
        [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser]
    );
    for tab in [
        Tab::Chart,
        Tab::Lyrics,
        Tab::Teams,
        Tab::Session,
        Tab::Mixer,
        Tab::Ignition,
        Tab::Looks,
    ] {
        assert_eq!(signal.show_tab(tab), signal, "Signal has no {tab:?}");
    }
    // Ignition: its Overview, then Ignition · Looks · FX · Rig (+ More).
    assert_eq!(ignition.pill(false), [Tab::Overview, Tab::More]);
    assert_eq!(
        ignition.open_view().pill(false),
        [Tab::Ignition, Tab::Looks, Tab::LightFx, Tab::Rig, Tab::More]
    );
    for tab in [
        Tab::Chart,
        Tab::Lyrics,
        Tab::Teams,
        Tab::Session,
        Tab::Mixer,
        Tab::Signal,
        Tab::Switches,
        Tab::Browser,
    ] {
        assert_eq!(ignition.show_tab(tab), ignition, "Ignition has no {tab:?}");
    }
}

#[test]
fn studio_keeps_every_tab() {
    let studio = on_set(App::Studio);
    assert_eq!(studio.sets(), [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition]);
    for tab in [Tab::Chart, Tab::Mixer, Tab::Switches, Tab::Looks] {
        assert_eq!(studio.show_tab(tab).tab(), Some(tab), "{tab:?}");
    }
}

#[test]
fn a_move_keeps_the_app() {
    // The bug this replaces: every move rebuilt Where from its default, so after the
    // first press an app showed Studio's places again.
    for app in APPS {
        let at = on_set(app);
        assert_eq!(at.app, app);
        for next in [
            at.show_place(Place::Home),
            at.show_org(None),
            at.pop(),
            at.pop().pop(),
            at.push(Opened::Notes(SetlistId("sunday".into()))),
            at.with_drawer(true).push(Opened::Session("/a".into())),
            at.show_place(Place::Setlists)
                .show_place(Place::Home)
                .push(Opened::Setlist(SetlistId("x".into()))),
        ] {
            assert_eq!(next.app, app, "{app:?}");
        }
    }
}

#[test]
fn a_place_the_app_hasnt_isnt_shown() {
    let home = |app| Where { app, ..Where::default() };
    for (app, foreign) in [
        (App::Session, [Place::Rig, Place::LightShows]),
        (App::Signal, [Place::Sessions, Place::LightShows]),
        (App::Ignition, [Place::Sessions, Place::Rig]),
    ] {
        for place in foreign {
            assert_eq!(home(app).show_place(place), home(app), "{app:?} has no {place:?}");
            assert_eq!(
                Where::at(place).within(app).place,
                Place::Home,
                "{app:?}: a link to {place:?} is Home"
            );
        }
    }
    assert_eq!(home(App::Studio).show_place(Place::Rig).place, Place::Rig);
}

#[test]
fn deep_links_work_in_every_app_and_say_where_the_other_lives() {
    for app in [App::Session, App::Signal, App::Ignition] {
        let set = Where::at(Place::Setlists)
            .push(Opened::Setlist(SetlistId("sunday".into())))
            .within(app);
        assert_eq!(
            (set.place, set.app, set.top()),
            (Place::Setlists, app, Some(&Opened::Setlist(SetlistId("sunday".into())))),
            "/setlists/<id> on {app:?}"
        );
        assert_eq!(Where::at(Place::Home).within(app).place, Place::Home, "/home on {app:?}");
    }
    assert_eq!(Place::Rig.owner(), Some(App::Signal));
    assert_eq!(Place::LightShows.owner(), Some(App::Ignition));
    assert_eq!(Place::Sessions.owner(), Some(App::Session));
    assert_eq!((Place::Home.owner(), Place::Setlists.owner()), (None, None));
}

#[test]
fn realtime_and_foreign_tabs_are_dropped_outside_the_lights() {
    let realtime = Where::at(Place::Home).push(Opened::Realtime);
    assert_eq!(realtime.clone().within(App::Ignition).top(), Some(&Opened::Realtime));
    assert_eq!(realtime.clone().within(App::Studio).top(), Some(&Opened::Realtime));
    for app in [App::Session, App::Signal] {
        assert_eq!(realtime.clone().within(app).top(), None, "{app:?} has no lights to busk");
    }
    // A tab asked for that the app hasn't: the first.
    let signal_tab = Where {
        tab: Some(Tab::Switches),
        ..on_set(App::Studio)
    };
    assert_eq!(signal_tab.clone().within(App::Session).tab(), Some(Tab::Overview));
    assert_eq!(signal_tab.within(App::Signal).tab(), Some(Tab::Switches));
}

#[test]
fn the_names_a_link_or_launch_says() {
    assert_eq!(Place::named("Rig"), Some(Place::Rig));
    assert_eq!(Place::named("signal"), Some(Place::Rig), "the old name");
    assert_eq!(Place::named("SHOWS"), Some(Place::LightShows));
    assert_eq!(Place::named("sessions"), Some(Place::Sessions));
    assert_eq!(Place::named("mars"), None);
}

/// Ignition is its view alone (owner, 2026-12-15): whatever a launch, a
/// link or a press asks, it shows a set (or Realtime) on its lighting tabs.
#[test]
fn ignition_is_its_lighting_view_and_nothing_in_front_of_it() {
    let sunday = Opened::Setlist(SetlistId("sunday".into()));
    let ignition = |at: Where| at.within(App::Ignition);
    // Nothing remembered: Realtime, an empty show, on the live page.
    for nothing in [Where::default(), Where::at(Place::Setlists), Where::at(Place::LightShows)] {
        let at = ignition(nothing);
        assert_eq!((at.top(), at.tab()), (Some(&Opened::Realtime), Some(Tab::Ignition)));
    }
    // A set opened (the last one, `--setlist`, a link): its live page, never its Overview.
    let set = ignition(Where::at(Place::Setlists).push(sunday.clone()));
    assert_eq!((set.top(), set.tab(), set.stack.len()), (Some(&sunday), Some(Tab::Ignition), 1));
    assert_eq!(
        ignition(Where {
            tab: Some(Tab::Overview),
            ..set.clone()
        })
        .tab(),
        Some(Tab::Ignition)
    );
    assert_eq!(
        ignition(Where {
            tab: Some(Tab::Chart),
            ..set.clone()
        })
        .tab(),
        Some(Tab::Ignition),
        "Session's tabs aren't Ignition's"
    );
    // Its own tabs as asked, More's lighting pages too.
    for tab in [Tab::Looks, Tab::LightFx, Tab::Rig, Tab::Cues, Tab::LightColours] {
        assert_eq!(set.show_tab(tab).within(App::Ignition).tab(), Some(tab), "{tab:?}");
    }
    // Back goes to the live page and stops there; no place is shown over it.
    let looks = set.show_tab(Tab::Looks).within(App::Ignition);
    let back = looks.pop().within(App::Ignition);
    assert_eq!((back.top(), back.tab()), (set.top(), set.tab()));
    assert_eq!(set.pop().within(App::Ignition), set, "back on the live page: still there");
    assert_eq!(set.show_place(Place::Home), set);
    // Another set chosen from inside the view replaces the one open.
    let monday = Opened::Setlist(SetlistId("monday".into()));
    assert_eq!(ignition(set.push(monday.clone())).stack, [monday]);
    // Every other app keeps its Home and Overview (their own threads change theirs).
    for app in [App::Studio, App::Session, App::Signal] {
        assert!(!app.is_its_view_alone());
        assert_eq!(Where::default().within(app).top(), None, "{app:?} opens on Home");
    }
}

#[test]
fn a_thumbs_session_leads_to_the_rest_of_its_app() {
    let beside = |app| on_set(app).open_view().beside_session();
    assert_eq!(
        beside(App::Session),
        [
            ("Lighting visualizer", Press::More(More::LightingVisualizer)),
            ("Notes", Press::More(More::Notes)),
        ],
        "its own pages are in its foot"
    );
    let all = beside(App::Studio);
    assert!(all.contains(&("Signal", Press::Tab(TabSet::Signal.main()))), "{all:?}");
    assert!(all.contains(&("Ignition", Press::Tab(TabSet::Ignition.main()))), "{all:?}");
    let own = [Press::More(More::Session), Press::More(More::Mixer), Press::Tab(Tab::Overview)];
    assert!(!all.iter().any(|(_, to)| own.contains(to)), "{all:?}");
}
