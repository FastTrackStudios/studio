use setlist::{
    Availability, Date, Details, Entry, EntryId, ItemKind, Kind, NotHere, Piece, Resolved, Setlist, SetlistId, Setlists, TimeOfDay,
    Transition,
};
use song::SongId;

use crate::navigation::{More, Opened, Place, Tab, Where};
use crate::{
    Does, Launcher, MAX_RECENT, Press, Recent, Recents, RowKind, SongSheet, date_of, day_words, days_of, key_place, length_words,
    next_free_name, press, running_order, section_colour, section_short, session_cards, setlist_cards, tempo_and_length, weekday,
    when_words,
};

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn set(id: &str, name: &str, kind: Kind, date: Option<(u16, u8, u8)>, songs: usize) -> Setlist {
    Setlist {
        id: SetlistId(id.into()),
        name: name.into(),
        details: Details {
            kind,
            date: date.map(|(year, month, day)| Date { year, month, day }),
            ..Details::default()
        },
        entries: (0..songs)
            .map(|n| entry(n as u64 + 1, Piece::song(SongId(format!("s{n}")), "Song")))
            .collect(),
    }
}

#[test]
fn a_new_project_is_untitled_then_untitled_2_and_on() {
    assert_eq!(next_free_name(None, |_| false), "Untitled");
    assert_eq!(next_free_name(None, |name| name == "Untitled"), "Untitled 2");
    assert_eq!(
        next_free_name(None, |name| ["Untitled", "Untitled 2", "Untitled 3"].contains(&name)),
        "Untitled 4"
    );
    // A gap is filled: "Untitled 2" deleted is the next one again.
    assert_eq!(
        next_free_name(None, |name| ["Untitled", "Untitled 3"].contains(&name)),
        "Untitled 2"
    );
}

#[test]
fn a_new_project_asked_for_by_name_takes_it_or_a_number_after_it() {
    assert_eq!(next_free_name(Some("Sleigh Ride"), |_| false), "Sleigh Ride");
    assert_eq!(next_free_name(Some(" Sleigh Ride "), |name| name == "Sleigh Ride"), "Sleigh Ride 2");
    assert_eq!(next_free_name(Some("  "), |_| false), "Untitled", "a blank name is no name");
}

#[test]
fn a_project_opened_again_moves_to_the_top_once_and_the_oldest_fall_off() {
    let recents = Recents::default().note("/a", "A", 1).note("/b", "B", 2).note("/a", "A", 3);
    let paths: Vec<&str> = recents.list().iter().map(|recent| recent.path.as_str()).collect();
    assert_eq!(paths, ["/a", "/b"]);
    assert_eq!(recents.list()[0].at, 3);
    let many = (0..MAX_RECENT + 5).fold(Recents::default(), |recents, n| recents.note(&format!("/{n}"), "x", n as i64));
    assert_eq!(many.list().len(), MAX_RECENT);
    assert_eq!(many.list()[0].path, format!("/{}", MAX_RECENT + 4));
}

#[test]
fn recent_projects_of_one_name_say_the_folder_theyre_in() {
    let paths = ["/songs/shore/Mix", "/songs/shore/Album", "/songs/the river/Album"];
    let recents = paths.iter().fold(Recents::default(), |recents, path| recents.note(path, "Mix", 1));
    let called = |path: &str| if path == paths[0] { "shore".to_owned() } else { "Album".to_owned() };
    let recents = recents.titled(called);
    let titles: Vec<&str> = recents.list().iter().map(|recent| recent.title.as_str()).collect();
    assert_eq!(titles, ["the river · Album", "shore · Album", "shore"]);
}

#[test]
fn recents_read_back_what_they_wrote_and_a_broken_file_is_an_empty_list() {
    let recents = Recents::default().note("/songs/Untitled", "Untitled", 7);
    assert_eq!(Recents::parse(&recents.text()), recents);
    assert_eq!(Recents::parse("{ not json"), Recents::default());
    assert_eq!(Recents::parse(""), Recents::default());
}

#[test]
fn a_recent_project_gone_from_the_disk_is_not_offered() {
    let recents = Recents::default().note("/gone", "Gone", 1).note("/here", "Here", 2);
    let left: Vec<String> = recents
        .still_here(|path| path == "/here")
        .list()
        .iter()
        .map(|recent| recent.title.clone())
        .collect();
    assert_eq!(left, ["Here"]);
}

#[test]
fn setlists_with_a_date_come_first_by_date_then_by_name_and_templates_last() {
    let setlists = Setlists::from_parts(
        [
            set("t", "A template", Kind::Template, None, 0),
            set("z", "Zed", Kind::Show, None, 1),
            set("late", "Late", Kind::Service, Some((2026, 12, 20)), 3),
            set("a", "alpha", Kind::Rehearsal, None, 2),
            set("soon", "Soon", Kind::Service, Some((2026, 12, 13)), 5),
        ],
        [],
    );
    let cards = setlist_cards(&setlists);
    let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["Soon", "Late", "alpha", "Zed", "A template"]);
    assert_eq!(cards[0].detail, "2026-12-13 · Service");
    assert_eq!(cards[0].songs, 5);
    assert_eq!(cards[2].detail, "Rehearsal");
}

fn resolved() -> Resolved {
    let mut sunday = set("sunday", "Sunday", Kind::Service, Some((2026, 12, 13)), 0);
    sunday.details.venue = "Chapel".into();
    sunday.details.call = Some(TimeOfDay { hour: 18, minute: 15 });
    sunday.details.notes = " Bring the capo. ".into();
    sunday.entries = vec![
        entry(1, Piece::Section { name: "Opener".into() }),
        entry(2, Piece::song(SongId("one".into()), "One")),
        entry(
            3,
            Piece::Item {
                item: ItemKind::Prayer,
                title: "Prayer".into(),
                length: None,
            },
        ),
        entry(
            4,
            Piece::Song {
                song: SongId("gone".into()),
                title: "Gone".into(),
                artist: Some("Paper Boats".into()),
                arrangement: None,
                key: None,
                tempo: Some(72.0),
                part: None,
                plan: setlist::SongPlan::default(),
            },
        ),
    ];
    let here = Availability::Here {
        folder: "/songs/one".into(),
        chart: None,
        length: Some(200.0),
        key: Some(song_key::Key::minor(9)),
    };
    Resolved {
        setlist: sunday,
        availability: vec![
            Availability::NotASong,
            here,
            Availability::NotASong,
            Availability::NotHere(NotHere::NoSession),
        ],
    }
}

/// The library: song one is by Harbor Lights; Gone's entry names its own.
fn library() -> song::Library {
    let one = song::Song {
        artist: Some("Harbor Lights".into()),
        ..song::Song::titled("One")
    };
    song::Library::default()
        .apply(&song::LibraryAction::PutSong { song: one, folder: None })
        .expect("a song")
}

#[test]
fn the_running_order_numbers_songs_and_says_which_are_here() {
    let order = running_order(&resolved(), &library());
    assert_eq!(order.name, "Sunday");
    assert_eq!(order.venue, "Chapel · Call 18:15");
    assert_eq!(order.notes, "Bring the capo.");
    let what: Vec<RowKind> = order.rows.iter().map(|row| row.what.clone()).collect();
    assert_eq!(
        what,
        [
            RowKind::Section,
            RowKind::Song {
                number: 1,
                artist: Some("Harbor Lights".into()),
                key: Some("Am".into()),
                tempo: None,
                length: Some(200.0),
                folder: Some("/songs/one".into()),
            },
            RowKind::Item {
                kind: "Prayer".into(),
                length: None,
            },
            RowKind::Song {
                number: 2,
                artist: Some("Paper Boats".into()),
                key: None,
                tempo: Some(72.0),
                length: None,
                folder: None,
            },
        ]
    );
    assert_eq!(order.songs().len(), 2);
    assert_eq!(order.facts.kind, "Service");
    assert_eq!(order.facts.place, "Chapel");
    assert_eq!(order.facts.call.as_deref(), Some("18:15"));
}

fn home() -> Launcher {
    Launcher {
        recent: vec![Recent {
            path: "/songs/A".into(),
            title: "A".into(),
            at: 1,
        }],
        setlists: setlist_cards(&Setlists::from_parts([set("sunday", "Sunday", Kind::Service, None, 2)], [])),
        sessions: session_cards([("/songs/B".into(), "B".into(), 5), ("/songs/A".into(), "A".into(), 9)]),
        songs_folder: "/songs".into(),
        setlists_folder: "/setlists".into(),
        ..Launcher::default()
    }
}

fn sunday() -> SetlistId {
    SetlistId("sunday".into())
}

fn on_sunday() -> Where {
    Where::at(Place::Setlists).push(Opened::Setlist(sunday()))
}

#[test]
fn sessions_are_listed_the_latest_saved_first() {
    let titles: Vec<String> = home().sessions.iter().map(|card| card.title.clone()).collect();
    assert_eq!(titles, ["A", "B"]);
    assert_eq!(home().count(Place::Sessions), Some(2));
    assert_eq!(home().count(Place::Home), None);
}

/// A set loaded: a recent project pressed is looked at, its page's Play
/// opening it; the loaded set stays (docs/devices-and-modes.md, Loaded).
#[test]
fn a_recent_project_pressed_with_a_set_loaded_is_only_looked_at() {
    let at = Where::default();
    let loaded = Launcher {
        set_loaded: Some(sunday()),
        ..home()
    };
    let looked = Where::default().push(Opened::Session("/songs/A".into()));
    assert_eq!(press(&loaded, &at, None, Press::Recent(0)), Does::Go(looked.clone()));
    assert_eq!(
        press(&loaded, &looked, None, Press::Primary),
        Does::Open("/songs/A".into()),
        "Play opens it"
    );
}

#[test]
fn every_press_at_a_place() {
    let at = Where::default();
    assert_eq!(press(&home(), &at, None, Press::NewProject), Does::NewProject);
    assert_eq!(press(&home(), &at, None, Press::Recent(0)), Does::Open("/songs/A".into()));
    assert_eq!(press(&home(), &at, None, Press::Recent(5)), Does::Nothing, "a row no longer there");
    assert_eq!(
        press(&home(), &at, None, Press::Setlist(0)),
        Does::Go(Where {
            stack: vec![Opened::Setlist(sunday())],
            ..Where::default()
        }),
        "a setlist from Home opens over Home"
    );
    assert_eq!(
        press(&home(), &Where::at(Place::Sessions), None, Press::Session(0)),
        Does::Go(Where::at(Place::Sessions).push(Opened::Session("/songs/A".into())))
    );
    assert_eq!(press(&home(), &at, None, Press::Primary), Does::Nothing);
    assert_eq!(
        press(&home(), &at, None, Press::Back),
        Does::Go(Where::default()),
        "back at a place stays"
    );
    assert_eq!(press(&home(), &at, None, Press::Place(Place::Rig)), Does::Go(Where::at(Place::Rig)));
    assert_eq!(press(&home(), &at, None, Press::Project), Does::Nothing, "no project open");
    let open = Launcher {
        project: Some("Untitled".into()),
        ..home()
    };
    assert_eq!(press(&open, &at, None, Press::Project), Does::Project);
}

#[test]
fn every_press_on_a_setlist() {
    let order = running_order(&resolved(), &library());
    let at = on_sunday();
    let does = |pressed| press(&home(), &at, Some(&order), pressed);
    let play = |from, on| Does::PlaySetlist {
        setlist: sunday(),
        from,
        on,
        full: false,
    };
    let listen = |from, then: Where| Does::Listen {
        setlist: sunday(),
        from: Some(from),
        then,
    };
    let chart = at.show_tab(Tab::Chart);
    assert_eq!(
        does(Press::Song(EntryId(2))),
        listen(EntryId(2), chart.clone()),
        "a song: listened to, on its chart"
    );
    assert_eq!(
        does(Press::Song(EntryId(4))),
        Does::Nothing,
        "a song not on this machine doesn't load"
    );
    assert_eq!(does(Press::Song(EntryId(1))), Does::Nothing, "a section isn't played");
    assert_eq!(
        does(Press::Primary),
        listen(EntryId(2), chart.clone()),
        "Listen: from the first song here"
    );
    assert_eq!(
        does(Press::OpenSet),
        Does::PlaySetlist {
            setlist: sunday(),
            from: None,
            on: None,
            full: true,
        },
        "Open: in full"
    );
    assert_eq!(does(Press::More(More::Mixer)), play(None, Some(More::Mixer)));
    assert_eq!(
        does(Press::PlaySong),
        listen(EntryId(2), at.clone()),
        "the transport plays the song showing"
    );
    let second = at.step_song(1, 2);
    assert_eq!(press(&home(), &second, Some(&order), Press::PlaySong), Does::Nothing, "not here");
    assert_eq!(does(Press::Step(1)), Does::Go(Where { song: 1, ..at.clone() }));
    assert_eq!(does(Press::Step(-1)), Does::Go(at.clone()), "held at the first");
    assert_eq!(
        press(&home(), &second, Some(&order), Press::Step(5)),
        Does::Go(second.clone()),
        "held at the last"
    );
    assert_eq!(
        does(Press::More(More::Notes)),
        Does::Go(Where {
            place: Place::Setlists,
            stack: vec![Opened::Setlist(sunday()), Opened::Notes(sunday())],
            ..Where::default()
        })
    );
    assert_eq!(does(Press::NewProject), Does::NewProject, "New project is on every page");
}

#[test]
fn a_session_plays_its_latest_versions_by_opening_it() {
    let at = Where::at(Place::Sessions).push(Opened::Session("/songs/A".into()));
    assert_eq!(press(&home(), &at, None, Press::Primary), Does::Open("/songs/A".into()));
    assert_eq!(
        press(&home(), &at, None, Press::More(More::Mixer)),
        Does::Nothing,
        "More is a setlist's"
    );
}

#[test]
fn each_kind_has_its_tabs_and_its_primary() {
    assert_eq!(Opened::Setlist(sunday()).tabs().first(), Some(&Tab::Overview));
    assert_eq!(Opened::Setlist(sunday()).tabs().last(), Some(&Tab::More));
    assert_eq!(Opened::Setlist(sunday()).primary(), Some("Listen"));
    assert_eq!(Opened::Session("/a".into()).tabs(), [Tab::Album, Tab::Review]);
    assert_eq!(Opened::Session("/a".into()).primary(), Some("Play the latest versions"));
    assert!(Opened::Notes(sunday()).tabs().is_empty());
}

#[test]
fn ignition_lands_on_the_overview_and_opening_goes_into_its_own_view_with_no_swipe() {
    use crate::navigation::{App, Round, TabSet};
    let at = Where {
        app: App::Ignition,
        ..on_sunday()
    };
    assert_eq!(at.tab(), Some(Tab::Overview), "a setlist opens on its Overview");
    assert_eq!(at.sets(), [TabSet::Overview], "one set at a time: no dots");
    assert_eq!(at.swipe_set(1), at, "no swipe");
    assert_eq!(at.round(), Some(Round::Open), "the round button opens Ignition");
    assert_eq!(
        at.pill(false),
        [Tab::Overview, Tab::More],
        "lighting only: no Teams, Chart or Lyrics"
    );
    for tab in [Tab::Teams, Tab::Chart, Tab::Lyrics, Tab::Notes] {
        assert_eq!(at.show_tab(tab), at, "Ignition hasn't {tab:?}: Session's");
    }
    // Open: Ignition's own view, one set of tabs.
    let lights = at.open_view();
    assert_eq!((lights.tab(), lights.sets()), (Some(Tab::Ignition), vec![TabSet::Ignition]));
    assert_eq!(lights.pill(false), [Tab::Ignition, Tab::Looks, Tab::LightFx, Tab::Rig, Tab::More]);
    assert_eq!(lights.round(), Some(Round::LightingSettings));
    assert_eq!(lights.swipe_set(-1), lights, "no swipe back either");
    // Back, from any of its tabs: the Overview.
    assert_eq!(lights.show_tab(Tab::Looks).pop().tab(), Some(Tab::Overview));
    assert_eq!(at.show_tab(Tab::Session), at, "a set the app hasn't changes nothing");
    assert_eq!(
        App::Ignition.places(),
        [Place::Home, Place::Setlists, Place::LightShows],
        "no sessions, no rigs"
    );
    assert!(!App::Ignition.makes_projects());
    assert_eq!(App::Studio.places().len(), 5, "Studio keeps every place");
}

#[test]
fn a_song_pressed_into_the_app_s_view_opens_it_and_its_other_tabs_leave_it() {
    use crate::navigation::App;
    for (app, tab) in [(App::Session, Tab::Mixer), (App::Ignition, Tab::Looks)] {
        let page = Where { app, ..on_sunday() }.show_tab(Tab::Overview);
        let view = page.open_view();
        assert!(view.opens_from(&page), "{app:?}");
        assert!(view.opens_from(&view), "pressed again");
        assert!(!view.show_tab(tab).opens_from(&view), "another of its tabs");
        assert!(view.step_song(1, 2).opens_from(&view), "another song");
        assert!(!page.opens_from(&view), "back out");
        assert!(!page.show_tab(Tab::Chart).opens_from(&page), "a chart is looked at");
    }
}

#[test]
fn a_song_pressed_in_a_split_app_opens_its_view_on_that_song() {
    use crate::navigation::App;
    let order = running_order(&resolved(), &library());
    let at = Where {
        app: App::Ignition,
        ..on_sunday()
    };
    let does = |pressed| press(&home(), &at, Some(&order), pressed);
    match does(Press::Song(EntryId(2))) {
        Does::Go(next) => assert_eq!((next.tab(), next.song), (Some(Tab::Ignition), 0), "opened, not listened to"),
        other => panic!("{other:?}"),
    }
    match does(Press::OpenSet) {
        Does::Go(next) => assert_eq!(next.tab(), Some(Tab::Ignition), "the set page's Open: into the view too"),
        other => panic!("{other:?}"),
    }
    // Another set's, from its page over this one: there in one press.
    match does(Press::SetlistAt { set: 0, song: 1 }) {
        Does::Go(next) => assert_eq!((next.tab(), next.song), (Some(Tab::Ignition), 1)),
        other => panic!("{other:?}"),
    }
    assert_eq!(does(Press::SetlistAt { set: 9, song: 0 }), Does::Nothing);
    assert_eq!(does(Press::Song(EntryId(1))), Does::Nothing, "a section isn't a song");
    assert_eq!(does(Press::OpenView), Does::Go(at.open_view()));
    assert_eq!(does(Press::Round), Does::Go(at.open_view()));
    assert_eq!(does(Press::Swipe(1)), Does::Go(at.clone()), "a swipe goes nowhere");
}

#[test]
fn session_and_signal_open_into_their_own_views_the_same_way() {
    use crate::navigation::{App, TabSet};
    let session = Where {
        app: App::Session,
        ..on_sunday()
    };
    assert_eq!(session.sets(), [TabSet::Overview]);
    assert_eq!(
        session.open_view().pill(false),
        [Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor]
    );
    assert_eq!(
        App::Session.places(),
        [Place::Home, Place::Setlists, Place::Sessions],
        "the rigs are Signal's"
    );
    assert!(App::Session.makes_projects());
    let signal = Where {
        app: App::Signal,
        ..on_sunday()
    };
    assert_eq!(
        signal.open_view().pill(false),
        [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser]
    );
    assert_eq!(signal.open_view().show_tab(Tab::Ignition), signal.open_view(), "not Ignition's");
}

#[test]
fn signal_is_the_rig_only() {
    use crate::navigation::App;
    let signal = Where {
        app: App::Signal,
        ..on_sunday()
    };
    assert_eq!(
        signal.pill(false),
        [Tab::Overview],
        "the set's songs and their rigs; no More: none of it is Signal's"
    );
    for tab in [Tab::Teams, Tab::Chart, Tab::Lyrics, Tab::Notes, Tab::More] {
        assert_eq!(signal.show_tab(tab), signal, "{tab:?} isn't Signal's");
    }
    assert!(App::Signal.more().is_empty());
    assert_eq!(signal.round(), Some(crate::navigation::Round::Open), "the Overview's round is Open");
    assert_eq!(
        signal.open_view().round(),
        None,
        "no More beside Signal's pill: it would open on nothing"
    );
}

#[test]
fn a_setlists_pill_swipes_through_overview_session_signal_and_ignition() {
    use crate::navigation::TabSet;
    let at = on_sunday();
    let showing = |at: &Where| (at.tab(), at.set());
    assert_eq!(at.set(), Some(TabSet::Overview));
    assert_eq!(
        at.pill(false),
        [Tab::Overview, Tab::Teams, Tab::Chart, Tab::Lyrics],
        "Overview's More is its round button"
    );
    let session = at.swipe_set(1);
    assert_eq!(
        showing(&session),
        (Some(Tab::Session), Some(TabSet::Session)),
        "the next set, on its main page"
    );
    assert_eq!(
        session.pill(false),
        [Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor],
        "four tabs: its round button is More"
    );
    let signal = session.swipe_set(1);
    assert_eq!(
        signal.pill(false),
        [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser],
        "Signal's More is its round button"
    );
    let ignition = signal.swipe_set(1);
    assert_eq!(ignition.tab(), Some(Tab::Ignition));
    assert_eq!(
        ignition.pill(false),
        [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx, Tab::More]
    );
    assert_eq!(ignition.pill(true), ignition.pill(false), "a dedicated show's Cues are in More too");
    let Does::Go(cues) = press(&home(), &ignition, None, Press::More(More::LightingCues)) else {
        panic!("goes")
    };
    assert_eq!(cues.tab(), Some(Tab::Cues), "More's cue list is Ignition's Cues page");
    let Does::Go(colours) = press(&home(), &ignition, None, Press::More(More::ColourPresets)) else {
        panic!("goes")
    };
    assert_eq!(
        showing(&colours),
        (Some(Tab::LightColours), Some(TabSet::Ignition)),
        "Colour Presets, under the feed"
    );
    assert_eq!(ignition.swipe_set(1), ignition, "held at the last");
    assert_eq!(at.swipe_set(-1).tab(), at.tab(), "held at the first");
    assert_eq!(showing(&ignition.swipe_set(-3)), showing(&at), "back to Overview: its first tab");
    assert_eq!(
        (ignition.pop().stack, ignition.pop().tab()),
        (at.stack.clone(), at.tab()),
        "back from a set is the running order"
    );
    let Does::Go(dot) = press(&home(), &at, None, Press::Set(TabSet::Ignition)) else {
        panic!("goes")
    };
    assert_eq!(showing(&dot), showing(&ignition), "a dot goes straight there");
    let Does::Go(swiped) = press(&home(), &at, None, Press::Swipe(1)) else {
        panic!("goes")
    };
    assert_eq!(showing(&swiped), showing(&session));
    assert!(
        Opened::Session("/a".into()).sets().is_empty(),
        "a session's tabs are its pill as they are"
    );
    assert_eq!(Where::at(Place::Home).swipe_set(1), Where::at(Place::Home), "no sets at a place");
}

#[test]
fn a_set_swiped_back_to_opens_on_the_tab_last_shown_in_it() {
    use crate::navigation::TabSet;
    let at = on_sunday();
    let looks = at.show_set(TabSet::Ignition).show_tab(Tab::Looks);
    let mixer = looks.show_set(TabSet::Session).show_tab(Tab::Mixer);
    assert_eq!(mixer.show_set(TabSet::Ignition).tab(), Some(Tab::Looks), "Ignition: Looks again");
    assert_eq!(mixer.swipe_set(1).swipe_set(1).tab(), Some(Tab::Looks), "swiped there too");
    assert_eq!(
        mixer.show_set(TabSet::Signal).tab(),
        Some(Tab::Signal),
        "a set not shown yet: its main tab"
    );
    assert_eq!(
        mixer.show_set(TabSet::Ignition).show_set(TabSet::Session).tab(),
        Some(Tab::Mixer),
        "Session: the mixer again"
    );
    let teams = mixer.show_set(TabSet::Overview);
    assert_eq!(teams.tab(), Some(Tab::Overview));
    let lyrics = teams.show_tab(Tab::Lyrics).show_set(TabSet::Ignition).show_set(TabSet::Overview);
    assert_eq!(lyrics.tab(), Some(Tab::Lyrics), "Overview remembers its tab too");
    let away = mixer.pop().pop().push(Opened::Setlist(sunday()));
    assert_eq!(
        away.show_set(TabSet::Ignition).tab(),
        Some(Tab::Looks),
        "remembered for the session, across back and open"
    );
    assert_eq!(
        press(&home(), &mixer, None, Press::Set(TabSet::Ignition)),
        Does::Go(mixer.show_set(TabSet::Ignition))
    );
}

#[test]
fn each_tab_has_its_round_button_the_default_more() {
    use crate::navigation::{Round, TabSet};
    let at = on_sunday();
    let round = |tab: Tab| at.show_tab(tab).round();
    assert_eq!(round(Tab::Overview), Some(Round::More));
    assert_eq!(round(Tab::Teams), Some(Round::More));
    assert_eq!((round(Tab::Chart), round(Tab::Lyrics)), (Some(Round::Guide), Some(Round::Guide)));
    for tab in [Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor] {
        assert_eq!(round(tab), Some(Round::More), "{tab:?}: Session's is More");
    }
    let album = Where::at(Place::Sessions).push(Opened::Session("/a".into()));
    assert_eq!(album.round(), Some(Round::Play), "a session's Album: play its latest versions");
    for tab in [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser] {
        assert_eq!(round(tab), Some(Round::More), "{tab:?}: Signal's is More");
    }
    for tab in [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx] {
        assert_eq!(round(tab), Some(Round::LightingSettings), "{tab:?}");
    }
    let does = |tab: Tab| press(&home(), &at.show_tab(tab), None, Press::Round);
    assert_eq!(
        does(Tab::Overview),
        Does::Go(Where {
            sheet: true,
            ..at.show_tab(Tab::Overview)
        }),
        "More: the sheet up"
    );
    assert_eq!(does(Tab::Chart), Does::Guide);
    assert_eq!(
        does(Tab::Editor),
        Does::Go(Where {
            sheet: true,
            ..at.show_tab(Tab::Editor)
        }),
        "Session: More"
    );
    assert_eq!(
        press(&home(), &album, None, Press::Round),
        Does::Open("/a".into()),
        "Play: the latest versions"
    );
    assert_eq!(
        does(Tab::Signal),
        Does::Go(Where {
            sheet: true,
            ..at.show_tab(Tab::Signal)
        }),
        "Signal: More"
    );
    assert_eq!(
        does(Tab::Looks),
        Does::LightingSettings,
        "Ignition's pages: Lighting settings, no play"
    );
    assert!(!TabSet::Overview.has_more() && !TabSet::Signal.has_more() && !TabSet::Session.has_more() && TabSet::Ignition.has_more());
    assert_eq!(Where::at(Place::Home).round(), None, "a place has its own");
    assert_eq!(at.push(Opened::Notes(sunday())).round(), None, "Notes: none");
    assert_eq!(press(&home(), &at, None, Press::AddPeople), Does::AddPeople);
}

#[test]
fn each_sets_main_tab_leads_in_its_colour_and_each_tab_says_its_set() {
    use crate::navigation::{Accent, TabSet};
    assert_eq!(TabSet::Overview.accent(), None, "Overview stays as it is");
    assert_eq!(TabSet::Session.accent(), Some(Accent::Blue));
    assert_eq!(TabSet::Signal.accent(), Some(Accent::Green));
    assert_eq!(TabSet::Ignition.accent(), Some(Accent::Orange));
    for main in [Tab::Overview, Tab::Session, Tab::Signal, Tab::Ignition] {
        assert!(main.leads(), "{main:?}");
    }
    assert!(!Tab::Mixer.leads() && !Tab::Looks.leads() && !Tab::More.leads());
    assert_eq!((Tab::SessionFx.name(), Tab::LightFx.name()), ("FX", "FX"));
    assert_eq!(
        (Tab::SessionFx.set(), Tab::LightFx.set()),
        (Some(TabSet::Session), Some(TabSet::Ignition))
    );
    for tab in [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx, Tab::Rig, Tab::Cues] {
        assert!(tab.is_lights(), "{tab:?}");
    }
    assert_eq!(
        TabSet::Ignition.tabs(false),
        [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx],
        "Cues and Rig in More"
    );
    assert_eq!(Tab::LightMacros.name(), "Macros");
    let at = on_sunday().step_song(2, 3);
    assert_eq!(at.show_tab(Tab::Looks).show_tab(Tab::Chart).song, 2, "the song stays across sets");
}

#[test]
fn realtime_opens_from_home_on_ignition_with_no_set() {
    use crate::navigation::TabSet;
    let at = Where::at(Place::Home);
    let Does::Go(realtime) = press(&home(), &at, None, Press::Realtime) else {
        panic!("goes")
    };
    assert_eq!(realtime.top(), Some(&Opened::Realtime));
    assert_eq!(realtime.tab(), Some(Tab::Ignition));
    assert_eq!(realtime.set(), Some(TabSet::Ignition));
    assert_eq!(
        realtime.pill(false),
        [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx, Tab::More],
        "Cues and the Rig in More"
    );
    assert_eq!(realtime.show_tab(Tab::Rig).tab(), Some(Tab::Rig), "still reachable");
    assert_eq!(realtime.show_set(TabSet::Overview), realtime, "no Overview without a set");
    assert_eq!(realtime.show_tab(Tab::Chart), realtime, "no chart without a set");
    assert_eq!(press(&home(), &realtime, None, Press::Primary), Does::Nothing);
    assert_eq!(
        press(&home(), &realtime, None, Press::Round),
        Does::LightingSettings,
        "Lighting settings"
    );
    assert_eq!(realtime.pop(), at, "back is Home");
}

#[test]
fn tabs_more_and_back() {
    let at = on_sunday();
    assert_eq!(at.tab(), Some(Tab::Overview), "the first tab");
    let chart = at.show_tab(Tab::Chart);
    assert_eq!(chart.tab(), Some(Tab::Chart));
    assert_eq!(chart.show_tab(Tab::Overview).tab, None, "the first tab is no tab picked");
    assert_eq!(chart.show_tab(Tab::Album), chart, "a session's tab on a setlist changes nothing");
    let more = chart.show_tab(Tab::More);
    assert!(more.sheet);
    assert_eq!(more.tab(), Some(Tab::Chart), "More is a sheet over the tab, not a tab");
    assert_eq!(more.pop(), chart, "back puts the sheet down");
    assert_eq!(
        chart.pop(),
        Where {
            last: vec![Tab::Chart],
            ..at.clone()
        },
        "back from Chart is the running order (Chart remembered)"
    );
    assert_eq!(at.pop(), Where::at(Place::Setlists), "back from the running order closes it");
    assert_eq!(
        Where::at(Place::Home).show_tab(Tab::Chart),
        Where::at(Place::Home),
        "no tabs at a place"
    );
}

#[test]
fn the_stack_pushes_and_pops() {
    let at = on_sunday().step_song(1, 3);
    assert_eq!(at.push(Opened::Setlist(sunday())), at, "the same again changes nothing");
    let notes = at.push(Opened::Notes(sunday()));
    assert_eq!(notes.stack.len(), 2);
    assert_eq!(notes.pop(), at, "back to the setlist keeps its song");
    assert_eq!(notes.show_place(Place::Home), Where::at(Place::Home), "a place closes everything");
    let chart = at.show_tab(Tab::Chart);
    let over = chart.push(Opened::Notes(sunday()));
    assert_eq!(over.tab(), None, "Notes has no tabs");
    assert_eq!(over.pop(), chart, "and back to the page they were opened from");
    // From the drawer, or from Signal, a thing opens in its own place.
    let drawer = Where::at(Place::Home).with_drawer(true);
    assert_eq!(drawer.pop(), Where::at(Place::Home), "back pulls the drawer in");
    assert_eq!(drawer.push(Opened::Setlist(sunday())), on_sunday());
    assert_eq!(Where::at(Place::Rig).push(Opened::Session("/a".into())).place, Place::Sessions);
}

#[test]
fn section_names_shorten_and_colour_by_kind() {
    let short: Vec<String> = ["Intro", "Verse 1", "Chorus", "Verse 2", "Bridge", "Outro", "Pre-Chorus", "Vamp"]
        .iter()
        .map(|name| section_short(name))
        .collect();
    assert_eq!(short, ["In", "V1", "C", "V2", "B", "Out", "PC", "Vam"]);
    assert_eq!(section_colour("Verse 2"), section_colour("Verse"));
    assert_ne!(section_colour("Chorus"), section_colour("Verse"));
}

#[test]
fn a_songs_key_and_tempo_in_words() {
    let sheet = SongSheet {
        key: Some("Ab".into()),
        tempo: Some(63.2),
        ..SongSheet::default()
    };
    assert_eq!(sheet.key_and_tempo(), "Ab · 63 bpm");
    assert_eq!(SongSheet::default().key_and_tempo(), "");
}

#[test]
fn home_with_nothing_says_how_to_start() {
    assert!(Launcher::default().is_empty());
    assert!(!home().is_empty());
}

#[test]
fn lengths_tempos_and_keys_in_words() {
    assert_eq!(length_words(225.4), "3:45");
    assert_eq!(length_words(3723.0), "1:02:03");
    assert_eq!(tempo_and_length(Some(71.6), Some(200.0)), "72 bpm · 3:20");
    assert_eq!(tempo_and_length(None, Some(59.0)), "0:59");
    assert_eq!(tempo_and_length(None, None), "");
    assert_eq!(key_place("C"), Some(0));
    assert_eq!(key_place("Ab"), Some(8));
    assert_eq!(key_place("G#m"), key_place("Ab"), "the same key spelt two ways");
    assert_eq!(key_place("H"), None);
}

fn date(year: u16, month: u8, day: u8) -> Date {
    Date { year, month, day }
}

#[test]
fn days_and_dates_round_trip_and_weekdays_are_right() {
    assert_eq!(days_of(date(1970, 1, 1)), 0);
    assert_eq!(days_of(date(2026, 10, 15)), 20_741);
    for days in [-1000, 0, 59, 60, 20_741, 30_000] {
        assert_eq!(days_of(date_of(days)), days);
    }
    assert_eq!(weekday(date(2026, 12, 8)), "Tuesday");
    assert_eq!(day_words(date(2026, 12, 8)), "Tuesday, December 8");
}

#[test]
fn when_a_setlist_is_in_words() {
    let today = date(2026, 12, 8);
    assert_eq!(when_words(today, today), "Today");
    assert_eq!(when_words(date(2026, 12, 9), today), "Tomorrow");
    assert_eq!(when_words(date(2026, 12, 13), today), "Sunday");
    assert_eq!(when_words(date(2026, 12, 21), today), "Mon Dec 21");
    assert_eq!(when_words(date(2026, 12, 7), today), "Yesterday");
}

#[test]
fn next_up_is_the_nearest_dated_setlist_from_today_on() {
    let mut late = set("late", "Late", Kind::Service, Some((2026, 12, 20)), 3);
    late.details.starts = Some(TimeOfDay { hour: 19, minute: 30 });
    let setlists = Setlists::from_parts(
        [
            set("past", "Past", Kind::Service, Some((2026, 12, 1)), 2),
            late,
            set("soon", "Soon", Kind::Service, Some((2026, 12, 13)), 5),
            set("undated", "Undated", Kind::Show, None, 1),
        ],
        [],
    );
    let mut home = Launcher {
        setlists: setlist_cards(&setlists),
        today: Some(date(2026, 12, 8)),
        ..Launcher::default()
    };
    let next = home.next_up().expect("one to come");
    assert_eq!((next.name.as_str(), next.when.as_str(), next.songs), ("Soon", "Sunday", 5));
    assert_eq!(home.setlists[next.at].name, "Soon");
    home.today = Some(date(2026, 12, 14));
    assert_eq!(home.next_up().map(|next| next.when), Some("Sunday · 19:30".to_owned()));
    home.today = Some(date(2027, 1, 1));
    assert_eq!(home.next_up(), None, "nothing to come");
    home.today = None;
    assert_eq!(home.next_up(), None, "no today, no next up");
}

#[test]
fn a_colour_has_its_hue_and_a_name_always_the_same_one() {
    use crate::{colour_hue, text_hue};
    assert_eq!(colour_hue(0xff0000), 0);
    assert_eq!(colour_hue(0x00ff00), 120);
    assert_eq!(colour_hue(0x0000ff), 240);
    assert_eq!(colour_hue(0x808080), 0);
    assert_eq!(text_hue("Sunday"), text_hue("Sunday"));
    assert!(text_hue("Sunday") < 360);
}

#[test]
fn a_song_row_says_who_its_by_and_how_long_it_runs() {
    use crate::artist_and_length;
    assert_eq!(artist_and_length(Some("Harbor Lights"), Some(123.0)), "Harbor Lights · 2:03");
    assert_eq!(artist_and_length(None, Some(123.0)), "2:03");
    assert_eq!(artist_and_length(Some("Harbor Lights"), None), "Harbor Lights");
    assert_eq!(artist_and_length(None, None), "");
}

#[test]
fn a_series_opens_on_today_else_the_next_date_else_the_last() {
    let night = |day| crate::ShowNight {
        id: setlist::EventId(format!("jam_{day}")),
        date: Some(date(2026, 12, day)),
        term: "FA26".into(),
        starts: None,
        venue: String::new(),
        slots: Vec::new(),
        unplaced: Vec::new(),
    };
    let nights = [night(1), night(8), night(11)];
    assert_eq!(crate::current_night(&nights, Some(date(2026, 12, 8))), Some(1));
    assert_eq!(crate::current_night(&nights, Some(date(2026, 12, 9))), Some(2));
    assert_eq!(crate::current_night(&nights, Some(date(2026, 12, 20))), Some(2));
    assert_eq!(crate::current_night(&nights, None), Some(2));
    assert_eq!(crate::current_night(&[], Some(date(2026, 12, 8))), None);
}

#[test]
fn mine_lists_my_own_and_what_im_in_an_orgs_lists_all_of_it() {
    let church = people::OrgId("church".into());
    let show = |name: &str, org: Option<&people::OrgId>, with_me: bool| crate::ShowCard {
        id: setlist::EventId(name.into()),
        name: name.into(),
        recurs: None,
        size: 0,
        date: None,
        venue: String::new(),
        setlists: Vec::new(),
        nights: Vec::new(),
        art: None,
        org: org.cloned(),
        with_me,
    };
    let mine = show("recital", None, false);
    let scheduled = show("main", Some(&church), true);
    let not_mine = show("youth", Some(&church), false);
    let home = Launcher {
        me: Some("Sam".into()),
        ..Launcher::default()
    };
    assert!(home.show_here(&mine) && home.show_here(&scheduled) && !home.show_here(&not_mine));
    let org = Launcher {
        scope: Some(church),
        ..home.clone()
    };
    assert!(!org.show_here(&mine) && org.show_here(&scheduled) && org.show_here(&not_mine));
    // Not knowing who I am, everything's mine.
    assert!(Launcher::default().show_here(&not_mine));
}

#[test]
fn busking_starts_on_the_show_and_a_hold_pressed_again_gives_the_stage_back() {
    use crate::busk::{Busk, BuskPress, Drive, Hold};
    let mut busk = Busk::default();
    assert!(
        !busk.auto && !busk.talking && busk.hold.is_none() && busk.focus == 1.0,
        "no hold by default (the show is seen), AUTO off"
    );
    assert_eq!(
        busk.press(BuskPress::Hold(Hold::WalkIn)),
        vec![Drive::Hold {
            hold: Hold::WalkIn,
            fade: 0.0
        }]
    );
    busk.press(BuskPress::Talking);
    assert!(!busk.auto && busk.talking);
    assert_eq!(
        busk.press(BuskPress::Hold(Hold::BlueOut)),
        vec![
            Drive::HoldOff { hold: Hold::WalkIn },
            Drive::Hold {
                hold: Hold::BlueOut,
                fade: 0.0
            }
        ],
        "one hold at a time"
    );
    assert_eq!(
        busk.press(BuskPress::Hold(Hold::BlueOut)),
        vec![Drive::HoldOff { hold: Hold::BlueOut }],
        "let go: its columns given back, nothing else"
    );
    assert_eq!(busk.hold, None);
    busk.press(BuskPress::Section(1));
    busk.press(BuskPress::Section(1));
    busk.press(BuskPress::Section(-1));
    assert_eq!(busk.section, 1);
}

#[test]
fn a_tapped_tempo_averages_the_taps_and_halves_or_doubles_within_bounds() {
    use crate::busk::{Busk, BuskPress};
    let mut busk = Busk::default();
    for at in [0.0, 500.0, 1_000.0, 1_500.0] {
        busk.press(BuskPress::Tap(at));
    }
    assert!((busk.bpm - 120.0).abs() < 1e-9, "{}", busk.bpm);
    // A pause starts a new count: one tap alone changes nothing.
    busk.press(BuskPress::Tap(10_000.0));
    assert!((busk.bpm - 120.0).abs() < 1e-9);
    busk.press(BuskPress::Tap(10_750.0));
    assert!((busk.bpm - 80.0).abs() < 1e-9, "{}", busk.bpm);
    busk.press(BuskPress::Double);
    assert!((busk.bpm - 160.0).abs() < 1e-9);
    busk.press(BuskPress::Double);
    assert!((busk.bpm - 240.0).abs() < 1e-9, "never past the fastest");
    for _ in 0..4 {
        busk.press(BuskPress::Half);
    }
    assert!((busk.bpm - 40.0).abs() < 1e-9, "never under the slowest");
}

fn recital_song(playback: bool) -> crate::ignition::Shows {
    use crate::ignition::{Cue, Shows};
    Shows {
        names: vec!["Main".into(), "Acoustic".into()],
        loaded: Some("Main".into()),
        cues: ["Intro", "Verse", "Chorus"]
            .iter()
            .enumerate()
            .map(|(n, name)| Cue {
                name: (*name).into(),
                at: n as f64 * 20.0,
            })
            .collect(),
        playback,
    }
}

#[test]
fn ignition_is_one_of_four_ways_by_the_show_playback_and_the_auto_switch() {
    use crate::busk::BuskPress;
    use crate::ignition::{Ignition, IgnitionPress, Mode, Shows};
    assert_eq!(
        Ignition::new(recital_song(true)).mode(),
        Mode::Synced,
        "a show with playback follows it"
    );
    assert_eq!(
        Ignition::new(recital_song(false)).mode(),
        Mode::Cues,
        "a show with nothing to follow is stepped"
    );
    let mut nothing = Ignition::new(Shows::default());
    assert_eq!(nothing.mode(), Mode::Manual, "nothing planned, AUTO off by default: by hand");
    nothing.press(IgnitionPress::Busk(BuskPress::Auto));
    assert_eq!(nothing.mode(), Mode::Auto, "AUTO turned on: the auto mode busks");
    let mut show = Ignition::new(recital_song(true));
    show.press(IgnitionPress::Synced(false));
    assert_eq!(show.mode(), Mode::Cues, "unsynced: its cue list");
    show.press(IgnitionPress::TakeOver);
    assert_eq!(
        show.mode(),
        Mode::Manual,
        "taken over: busking by hand (AUTO off), the show still loaded"
    );
    assert_eq!(show.shows.loaded.as_deref(), Some("Main"));
    show.press(IgnitionPress::Resume);
    assert_eq!(show.mode(), Mode::Cues, "back to the show where it was");
}

#[test]
fn go_steps_the_cues_and_loading_asks_the_app() {
    use crate::ignition::{Ask, Ignition, IgnitionPress};
    let mut show = Ignition::new(recital_song(false));
    assert_eq!(show.press(IgnitionPress::Back), None, "nothing before the first GO");
    assert_eq!(show.press(IgnitionPress::Go), Some(Ask::Cue(0.0)));
    assert_eq!(show.press(IgnitionPress::Go), Some(Ask::Cue(20.0)));
    assert_eq!(show.press(IgnitionPress::Go), Some(Ask::Cue(40.0)));
    assert_eq!(show.press(IgnitionPress::Go), Some(Ask::Cue(40.0)), "the last cue holds");
    assert_eq!(show.press(IgnitionPress::Back), Some(Ask::Cue(20.0)));
    assert_eq!(show.press(IgnitionPress::Cue(0)), Some(Ask::Cue(0.0)));
    assert_eq!(show.cue_at(25.0), Some(1));
    assert_eq!(show.press(IgnitionPress::Load("Main".into())), None, "loaded already");
    assert_eq!(
        show.press(IgnitionPress::Load("Acoustic".into())),
        Some(Ask::Load("Acoustic".into()))
    );
    assert_eq!(show.cue, None, "a show loaded starts before its first cue");
}

fn desk_column(id: u32, family: crate::desk::Family, names: &[&str], live: Option<&str>) -> crate::desk::DeskColumn {
    use crate::desk::{DeskColumn, DeskEntry, Whose};
    DeskColumn {
        id,
        name: format!("{id}"),
        family,
        whose: if live.is_some() { Whose::Hand("me".into()) } else { Whose::Show },
        locked: false,
        active: live.is_some(),
        level: 0.5,
        rate: 1.0,
        size: 1.0,
        phase: 0.0,
        entries: names
            .iter()
            .enumerate()
            .map(|(n, name)| DeskEntry {
                id: 100 * id + n as u32,
                name: (*name).into(),
                swatch: vec![format!("#{n}{n}{n}")],
                flash: false,
                live: live == Some(*name),
                held: false,
                off: *name == "OFF",
                level: (family == crate::desk::Family::Level).then_some(0.8),
                effect: None,
                tags: Vec::new(),
            })
            .collect(),
    }
}

#[test]
fn a_press_on_the_phones_desk_goes_to_every_chosen_group_by_the_palettes_name() {
    use crate::desk::{DeskPress, Family, Hold, PhoneDesk};
    let desk = PhoneDesk::of(vec![
        (
            Some("Front".into()),
            desk_column(1, Family::Colour, &["Red", "Blue", "OFF"], Some("Blue")),
        ),
        (Some("Front".into()), desk_column(2, Family::Level, &["Half", "Full"], Some("Full"))),
        (Some("Back".into()), desk_column(3, Family::Colour, &["Blue", "Red", "OFF"], None)),
    ]);
    assert_eq!(desk.groups.len(), 2);
    assert_eq!(desk.groups[0].colour(), vec!["#111".to_owned()], "Front shows its live colour");
    assert_eq!(desk.groups[0].level(), Some(0.8 * 0.5), "its live level times the master");
    let both = [0, 1];
    assert_eq!(
        desk.families(&both, &[Family::Level, Family::Colour, Family::Position]),
        vec![Family::Level, Family::Colour]
    );
    let presses = desk.press_entry(&both, Family::Colour, "Red", |column, entry| DeskPress::Select { column, entry });
    assert_eq!(
        presses,
        vec![
            DeskPress::Select { column: 1, entry: 100 },
            DeskPress::Select { column: 3, entry: 301 }
        ],
        "each column's own Red"
    );
    assert!(!desk.entries(&both, Family::Colour)[1].live, "Blue isn't live on Back");
    assert!(desk.entries(&[0], Family::Colour)[1].live);
    assert_eq!(Hold::of(&desk.columns(&both, Family::Colour)), Hold::Yours);
    assert_eq!(Hold::of(&desk.columns(&[1], Family::Colour)), Hold::Show);
}

#[test]
fn groups_gather_under_their_family_with_the_head_on_main() {
    use crate::desk::{Family, PhoneDesk};
    let names = [
        "Towers",
        "Tower 1",
        "Tower Row 1",
        "Bars",
        "Wall Bars",
        "Key Singer",
        "Key Band",
        "Trees",
        "Tree Left",
    ];
    let desk = PhoneDesk::of(
        names
            .iter()
            .enumerate()
            .map(|(n, name)| (Some((*name).to_owned()), desk_column(n as u32, Family::Level, &["Full"], None)))
            .collect(),
    );
    let all: Vec<usize> = (0..names.len()).collect();
    let clusters = desk.clusters(&all);
    let shown: Vec<(String, Vec<&str>)> = clusters
        .iter()
        .map(|c| (c.name.clone(), c.members.iter().map(|n| names[*n]).collect()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Main".to_owned(), vec!["Towers", "Bars", "Wall Bars", "Trees"]),
            ("Towers".to_owned(), vec!["Towers", "Tower 1", "Tower Row 1"]),
            ("Keys".to_owned(), vec!["Key Singer", "Key Band"]),
            ("Trees".to_owned(), vec!["Trees", "Tree Left"]),
        ]
    );
}

fn rig_fixture(chan: u32, footprint: u16, at: Option<(u16, u16)>) -> crate::address::PatchedFixture {
    crate::address::PatchedFixture {
        chan,
        name: format!("F{chan}"),
        kind: "Par · 8ch".into(),
        footprint,
        addresses: at.into_iter().collect(),
        groups: Vec::new(),
        lamps: Vec::new(),
    }
}

#[test]
fn the_address_page_finds_overlaps_and_the_next_free_channel() {
    use crate::address::{Draft, PhonePatch, Slot};
    let patch = PhonePatch {
        venue: "Room".into(),
        fixtures: vec![
            rig_fixture(1, 8, Some((1, 1))),
            rig_fixture(2, 8, Some((1, 9))),
            rig_fixture(3, 4, Some((1, 15))),
            rig_fixture(4, 6, None),
            rig_fixture(5, 2, Some((2, 1))),
        ],
    };
    assert_eq!(patch.universes(), vec![(1, 3), (2, 1)]);
    assert_eq!(patch.unpatched().len(), 1);
    assert_eq!(patch.conflicts(), vec![(1, 2, 3)], "2 runs 9-16, 3 starts at 15");
    let slots = patch.slots(1);
    assert_eq!(slots[0], Slot::Taken { chan: 1, first: true });
    assert_eq!(slots[14], Slot::Clash);
    assert_eq!(slots[18], Slot::Free);
    assert_eq!(patch.clashes(4, 1, 5), vec![1, 2]);
    assert_eq!(patch.next_free(4, 1), Some(19), "past 3's 15-18");
    assert_eq!(patch.next_free(3, 1), Some(17), "3 itself lifted: 17-20 after 2");
    assert_eq!(
        Draft { universe: 1, start: 510 }.start_by(5, 8).start,
        505,
        "a footprint of 8 ends at 512"
    );
    assert_eq!(Draft { universe: 1, start: 1 }.universe_by(-1).universe, 1);
}

#[test]
fn teams_are_the_sets_band_then_its_nights_crew_by_name() {
    use people::Person;
    use setlist::{Event, EventId, Lineup, Player, Position};
    let mut sunday = set("sunday", "Sunday", Kind::Service, None, 3);
    let mut keys = Position::held("keys", "ana");
    keys.songs = vec![EntryId(2)];
    sunday.details.lineup = Lineup {
        positions: vec![
            Position::held("vocals", "ana"),
            keys,
            Position {
                holders: Vec::new(),
                ..Position::held("drums", "x")
            },
        ],
        players: vec![Player {
            person: people::PersonKey::new("ana"),
            monitor: "IEM 1".into(),
            notes: String::new(),
        }],
    };
    sunday.details.event = Some(EventId("night".into()));
    let mut night = Event::named("night", "Sunday night");
    night.crew = Lineup {
        positions: vec![Position::held("foh", "bo")],
        players: Vec::new(),
    };
    let setlists = Setlists::from_parts([sunday.clone()], [night]).with_people([Person::named("ana", "Ana Ruiz")], []);
    let rows = crate::teams(&sunday, &setlists);
    let seen: Vec<(&str, &str, Vec<&str>, usize, &str)> = rows
        .iter()
        .map(|row| {
            (
                row.group,
                row.position.as_str(),
                row.people.iter().map(String::as_str).collect(),
                row.songs,
                row.monitor.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen[0],
        ("Band", "Vocals", vec!["Ana Ruiz"], 0, "IEM 1"),
        "by name, with their monitor"
    );
    assert_eq!((seen[1].1, seen[1].3), ("Keys", 1), "on one song");
    assert!(seen[2].2.is_empty(), "an open seat");
    assert_eq!(
        (seen[3].0, seen[3].2.clone()),
        ("Crew", vec!["bo"]),
        "the night's crew; someone not among the people by their key"
    );
    assert_eq!(seen.len(), 4);
}

#[test]
fn overviews_pill_is_overview_teams_chart_and_lyrics_and_nothing_says_setlist() {
    let names: Vec<&str> = on_sunday().pill(false).into_iter().map(Tab::name).collect();
    assert_eq!(names, ["Overview", "Teams", "Chart", "Lyrics"], "the set's own page is Overview");
}

#[test]
fn ignitions_tabs_in_a_set_show_the_transport_and_move_the_engines_song() {
    use crate::navigation::App;
    let order = running_order(&resolved(), &library());
    let set = Where {
        app: App::Ignition,
        ..on_sunday()
    };
    assert!(!set.shows_transport(), "the Overview: none");
    let lights = set.open_view();
    for tab in [Tab::Ignition, Tab::Looks, Tab::LightFx, Tab::Rig] {
        let on = lights.show_tab(tab);
        assert!(on.shows_transport() && on.drives_the_engine(), "{tab:?}");
        assert_eq!(press(&home(), &on, Some(&order), Press::Step(1)), Does::StepSong(1));
        assert_eq!(press(&home(), &on, Some(&order), Press::Step(-1)), Does::StepSong(-1));
    }
    let realtime = Where {
        app: App::Ignition,
        ..Where::default()
    }
    .push(Opened::Realtime);
    assert!(!realtime.shows_transport(), "Realtime's busk has no song");
    // Studio's Chart: the transport moves the song Home shows, as it did.
    let chart = on_sunday().show_tab(Tab::Chart);
    assert!(chart.shows_transport() && !chart.drives_the_engine());
    assert!(matches!(press(&home(), &chart, Some(&order), Press::Step(1)), Does::Go(_)));
    let studio_lights = on_sunday().show_tab(Tab::Ignition);
    assert!(
        !studio_lights.shows_transport(),
        "the combined Studio's Ignition set stays as it was"
    );
}

#[test]
fn signals_rig_in_a_set_has_the_songs_transport() {
    use crate::navigation::App;
    let order = running_order(&resolved(), &library());
    let set = Where {
        app: App::Signal,
        ..on_sunday()
    };
    assert!(!set.shows_transport(), "the Overview: none");
    let rig = set.open_view();
    for tab in [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser] {
        let on = rig.show_tab(tab);
        assert!(on.shows_transport() && !on.drives_the_engine(), "{tab:?}");
        let play = press(&home(), &on, Some(&order), Press::PlaySong);
        assert!(matches!(play, Does::Listen { .. }), "{tab:?}: {play:?}");
    }
    let studio = on_sunday().show_tab(Tab::Signal);
    assert!(!studio.shows_transport(), "the combined Studio's stays as it was");
}

#[test]
fn ignitions_more_is_its_lighting_pages_and_sessions_has_none_of_them() {
    use crate::navigation::{App, More};
    assert_eq!(App::Ignition.more(), [More::LightingCues, More::Rig, More::ColourPresets]);
    assert_eq!(
        App::Session.more(),
        [More::Session, More::Mixer, More::LightingVisualizer, More::Notes]
    );
    let order = running_order(&resolved(), &library());
    let at = Where {
        app: App::Ignition,
        ..on_sunday()
    };
    for more in [More::Notes, More::Session, More::Mixer, More::LightingVisualizer] {
        assert_eq!(
            press(&home(), &at, Some(&order), Press::More(more)),
            Does::Nothing,
            "{more:?} isn't Ignition's"
        );
    }
    assert!(matches!(press(&home(), &at, Some(&order), Press::More(More::Rig)), Does::Go(_)));
    // Session keeps Chart, Lyrics and Teams.
    let session = Where {
        app: App::Session,
        ..on_sunday()
    };
    assert_eq!(session.pill(false), [Tab::Overview, Tab::Teams, Tab::Chart, Tab::Lyrics, Tab::More]);
    assert_eq!(session.show_tab(Tab::Chart).tab(), Some(Tab::Chart));
}

#[test]
fn a_songs_lighting_in_words() {
    use crate::SongLights;
    assert_eq!(
        SongLights::Show {
            name: "Recital 2026".into()
        }
        .words(),
        "Light show: Recital 2026"
    );
    assert_eq!(SongLights::Missing { name: "Old".into() }.kind(), "missing");
    assert_eq!(SongLights::InTheSession.words(), "Lighting in the session");
    assert_eq!(SongLights::Dark.words(), "No light show");
}

#[test]
fn browsing_prefers_local_songs_and_compares_only_stored_ids() {
    use crate::{OnDevice, SessionCard, together};
    let local = SessionCard {
        title: "Paper Boats".into(),
        path: "local".into(),
        song_id: Some("one".into()),
        revision: Some(5),
        ..Default::default()
    };
    let remote = |id: Option<&str>, revision, project, online| SessionCard {
        title: local.title.clone(),
        path: format!("there-{project}"),
        song_id: id.map(str::to_owned),
        revision: Some(revision),
        device: Some(OnDevice {
            key: format!("computer-{project}"),
            name: "Studio".into(),
            project,
            online,
            opening: false,
            open: false,
        }),
        ..Default::default()
    };
    let rows = together(
        vec![local.clone()],
        &[
            remote(Some("one"), 5, 1, true),
            remote(Some("one"), 7, 2, true),
            remote(Some("two"), 3, 3, false),
            remote(Some("two"), 3, 4, true),
            remote(None, 5, 5, true),
            remote(None, 5, 6, true),
        ],
    );
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].path, "local");
    assert_eq!(rows[0].copies.len(), 1);
    assert_eq!(rows[0].copies[0].project, 2);
    assert_eq!(rows[1].path, "there-4");
    assert!(rows[1].copies.is_empty());
}

#[test]
fn folders_combine_devices_one_level_at_a_time() {
    use crate::{OnDevice, SessionCard, folders_under, parent_names, together};
    let local = SessionCard {
        folders: parent_names("Record/First"),
        ..Default::default()
    };
    let remote = SessionCard {
        folders: parent_names("Record/Extras/Second"),
        device: Some(OnDevice {
            key: "desk".into(),
            name: "Desk".into(),
            project: 2,
            online: true,
            opening: false,
            open: false,
        }),
        ..Default::default()
    };
    let rows = together(vec![local], &[remote]);
    let top = folders_under(rows.iter(), &[]);
    assert_eq!(top.len(), 1);
    assert!(top["Record"].local);
    assert_eq!(top["Record"].count, 2);
    let next = folders_under(rows.iter(), &["Record".into()]);
    assert_eq!(next.len(), 1);
    assert!(!next["Extras"].local);
    assert_eq!(next["Extras"].count, 1);
}
