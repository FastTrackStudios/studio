use std::collections::BTreeMap;

use marker::{MarkId, MarkerAction, Region};
use project::{ProjectAction, ProjectState};
use setlist::{
    Availability, Entry, EntryId, Hearing, NotHere, PerformAction, Performance, Piece, Resolved, Setlist, SetlistId, Transition,
};
use song::{Library, LibraryAction, Song, SongId};

use crate::model::{self, Outline, Set, Span};

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn here() -> Availability {
    Availability::Here {
        folder: "/songs/x".into(),
        chart: None,
        length: None,
        key: None,
    }
}

/// A set of a section and four songs, the third not on this machine.
fn resolved() -> Resolved {
    let song = |id: &str, title: &str| Piece::song(SongId(id.into()), title);
    Resolved {
        setlist: Setlist {
            id: SetlistId("set".into()),
            name: "Set".into(),
            details: Default::default(),
            entries: vec![
                entry(1, Piece::Section { name: "Top".into() }),
                entry(2, song("one", "One")),
                entry(3, song("two", "Two")),
                entry(4, song("gone", "Gone")),
                entry(5, song("four", "Four")),
            ],
        },
        availability: vec![
            Availability::NotASong,
            here(),
            here(),
            Availability::NotHere(NotHere::NoSession),
            here(),
        ],
    }
}

fn performance(current: u64) -> Performance {
    Performance {
        setlist: SetlistId("set".into()),
        current: EntryId(current),
        live: false,
        hearing: Hearing::default(),
        playable: vec![EntryId(2), EntryId(3), EntryId(5)],
        vamping: None,
        queued: None,
        stems: Vec::new(),
        pad: setlist::Pad::default(),
        nudge_percent: 0.0,
    }
}

fn library() -> Library {
    let mut one = Song::titled("One");
    one.colour = Some(0x112233);
    Library::default()
        .apply(&LibraryAction::PutSong { song: one, folder: None })
        .unwrap()
}

fn set(current: u64) -> Set {
    Set::of(&resolved(), &library(), Some(&performance(current)))
}

#[test]
fn the_set_is_its_songs_in_order_coloured_and_marked_here_or_not() {
    let set = set(3);
    let titles: Vec<&str> = set.songs.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["One", "Two", "Gone", "Four"], "sections aren't tabs");
    assert_eq!(set.songs[0].colour, 0x112233, "the song's own colour");
    assert_eq!(set.songs[1].colour, song::title_colour("Two"), "else its title's");
    assert_eq!(set.songs.iter().map(|s| s.here).collect::<Vec<_>>(), [true, true, false, true]);
    assert_eq!(set.current, Some(EntryId(3)));
}

#[test]
fn another_setlists_performance_marks_no_song() {
    let mut other = performance(3);
    other.setlist = SetlistId("other".into());
    assert_eq!(Set::of(&resolved(), &library(), Some(&other)).current, None);
}

#[test]
fn a_press_on_a_tab_loads_that_song() {
    assert_eq!(
        model::press(&set(2), EntryId(5)),
        Some(PerformAction::GoToSong { entry: EntryId(5) })
    );
}

#[test]
fn a_press_on_the_song_loaded_or_one_not_here_does_nothing() {
    assert_eq!(model::press(&set(2), EntryId(2)), None);
    assert_eq!(model::press(&set(2), EntryId(4)), None);
    assert_eq!(model::press(&set(2), EntryId(99)), None);
}

#[test]
fn the_arrows_step_to_the_next_and_previous_song_here() {
    assert_eq!(model::step(&set(3), true), Some(PerformAction::NextSong));
    assert_eq!(model::step(&set(3), false), Some(PerformAction::PreviousSong));
    // The song after Two that's here is Four (Gone is skipped, as the performer skips it).
    assert!(model::can_step(&set(3), true));
}

#[test]
fn the_arrows_do_nothing_at_the_ends() {
    assert_eq!(model::step(&set(2), false), None);
    assert_eq!(model::step(&set(5), true), None);
    assert!(!model::can_step(&set(5), true));
}

fn outline(start: f64, end: f64, sections: &[(f64, f64)]) -> Outline {
    Outline {
        start,
        end,
        sections: sections
            .iter()
            .map(|&(s, e)| Span {
                name: "S".into(),
                start: s,
                end: e,
                colour: 0xff0000,
            })
            .collect(),
    }
}

#[test]
fn each_tab_shows_its_sections_and_how_far_the_set_has_got() {
    let set = set(3);
    let mut outlines = BTreeMap::new();
    outlines.insert(EntryId(2), outline(0.0, 100.0, &[(0.0, 50.0), (50.0, 100.0)]));
    outlines.insert(EntryId(3), outline(10.0, 110.0, &[(10.0, 60.0), (60.0, 110.0)]));
    let left = BTreeMap::from([(EntryId(2), 75.0)]);
    let tabs = model::tabs(&set, &outlines, None, 35.0, &left, 0);
    assert_eq!(tabs.len(), 4);
    assert_eq!(tabs[0].progress, 0.75, "where it was left");
    assert_eq!(tabs[0].sections, [(0.0, 0.5, 0xff0000), (0.5, 1.0, 0xff0000)]);
    assert!(
        tabs[1].current && (tabs[1].progress - 0.25).abs() < 1e-12,
        "the playhead in the song loaded"
    );
    assert_eq!(tabs[1].playing, Some(0));
    assert_eq!(tabs[3].progress, 0.0, "not played yet");
    assert!(tabs[2].sections.is_empty(), "a song not here has no outline");
}

#[test]
fn the_song_loaded_reads_its_outline_from_the_project_open() {
    let set = set(3);
    let live = outline(0.0, 10.0, &[(0.0, 10.0)]);
    let tabs = model::tabs(&set, &BTreeMap::new(), Some(&live), 5.0, &BTreeMap::new(), 0);
    assert_eq!(tabs[1].progress, 0.5);
    assert_eq!(tabs[1].sections.len(), 1);
}

#[test]
fn a_hairline_divides_two_tabs_neither_raised() {
    let tabs = model::tabs(&set(3), &BTreeMap::new(), None, 0.0, &BTreeMap::new(), 0);
    assert_eq!(tabs.iter().map(|t| t.divider).collect::<Vec<_>>(), [false, false, false, true]);
}

#[test]
fn a_long_set_shows_the_tabs_around_the_song_loaded() {
    assert_eq!(model::shown(12, 6, 5), 4..9);
    assert_eq!(model::shown(12, 0, 5), 0..5);
    assert_eq!(model::shown(12, 11, 5), 7..12);
    assert_eq!(model::shown(4, 3, 0), 0..4);
    assert_eq!(model::shown(4, 3, 2), 2..4, "on a phone: the current and the next");
    assert_eq!(model::max_shown(5120.0), 45);
    assert_eq!(model::max_shown(400.0), 2);
}

fn region(id: u64, start: f64, end: f64, name: &str, lane: Option<u32>) -> ProjectAction {
    ProjectAction::Marker(MarkerAction::AddRegion {
        region: Region {
            lane,
            color: Some(0x00ff00),
            ..Region::new(MarkId(id), start, end, name)
        },
    })
}

#[test]
fn a_songs_outline_is_its_song_region_and_its_sections_lane() {
    let project = ProjectState::default()
        .apply_all(&[
            region(1, 0.0, 200.0, "Song", Some(0)),
            region(2, 10.0, 50.0, "VS 1", Some(1)),
            region(3, 50.0, 90.0, "CH 1", Some(1)),
            region(4, 5.0, 9.0, "other", None),
        ])
        .unwrap();
    let outline = model::outline(&project).unwrap();
    assert_eq!((outline.start, outline.end), (0.0, 200.0));
    assert_eq!(
        outline.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["VS 1", "CH 1"]
    );
    assert_eq!(outline.current(60.0), Some(1));
    assert_eq!(outline.current(5.0), None);
}

#[test]
fn a_reaper_projects_regions_on_no_lane_are_its_sections() {
    let project = ProjectState::default()
        .apply_all(&[region(2, 30.0, 40.0, "Chorus", None), region(1, 10.0, 30.0, "Verse", None)])
        .unwrap();
    let outline = model::outline(&project).unwrap();
    assert_eq!((outline.start, outline.end), (10.0, 40.0));
    assert_eq!(
        outline.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Verse", "Chorus"]
    );
}

#[test]
fn a_session_with_no_regions_has_no_outline() {
    assert_eq!(model::outline(&ProjectState::default()), None);
}

/// FTS draws every page of the setlist's title bar and navigator from its
/// own Frame file: a tab names its song, an arrow its direction, a
/// navigator bar its song.
#[test]
fn fts_draws_every_page_of_the_bar() {
    let pages = theme::pages::Pages::fts();
    for page in [
        crate::BAR,
        crate::SONG,
        crate::STEP_PAGE,
        crate::SWITCHER,
        crate::MENU_ROW,
        crate::NAVIGATOR_SWITCH,
        crate::RULE,
        crate::NAV_BAR,
        crate::NAV_EDGE_PAGE,
    ] {
        assert!(pages.has(page), "{page}");
    }
    let white = theme::Color::rgb(255, 255, 255);
    let tab = model::tabs(&set(3), &BTreeMap::new(), None, 0.0, &BTreeMap::new(), 0).remove(1);
    let drawn = pages
        .draw(
            crate::SONG,
            (200.0, crate::HEIGHT),
            &crate::tab_values(&tab, false),
            "k",
            white,
            &mut |_, _| {},
        )
        .expect("FTS draws a song's tab");
    assert!(drawn.svg.contains("Two"), "{}", drawn.svg);
    let arrow = pages.draw(
        crate::STEP_PAGE,
        (40.0, crate::HEIGHT),
        &crate::step_values(true, true),
        "k",
        white,
        &mut |_, _| {},
    );
    assert!(arrow.expect("FTS draws an arrow").svg.contains("<path"), "a chevron");
    let bar = pages.draw(
        crate::NAV_BAR,
        (300.0, 50.0),
        &crate::nav_values("Silent Night", 0x39d052, 0.4, true),
        "k",
        white,
        &mut |_, _| {},
    );
    assert!(bar.expect("FTS draws a navigator bar").svg.contains("Silent Night"));
}

#[test]
fn picking_a_setlist_in_the_switcher_shows_it_and_the_x_closes_the_one_shown() {
    let listed = |shown: bool| model::Listed {
        id: SetlistId("recital".into()),
        name: "Recital".into(),
        open: true,
        shown,
    };
    assert_eq!(
        model::pick_setlist(&listed(false)),
        Some(PerformAction::OpenSetlist {
            setlist: SetlistId("recital".into()),
            from: None
        })
    );
    assert_eq!(model::pick_setlist(&listed(true)), None, "the one shown already");
    assert_eq!(model::close_setlist(), PerformAction::CloseSetlist);
    let pages = theme::pages::Pages::fts();
    let row = pages.draw(
        crate::MENU_ROW,
        (300.0, 30.0),
        &crate::row_values(&listed(true), false),
        "k",
        theme::Color::rgb(255, 255, 255),
        &mut |_, _| {},
    );
    assert!(row.expect("FTS draws a row").svg.contains("Recital"));
    let switcher = pages.draw(
        crate::SWITCHER,
        (220.0, crate::HEIGHT),
        &crate::switcher_values("Merry", false, false),
        "k",
        theme::Color::rgb(255, 255, 255),
        &mut |_, _| {},
    );
    assert!(switcher.expect("FTS draws the switcher").svg.contains("Merry"));
}

#[test]
fn the_navigator_opens_the_song_loaded_into_its_sections() {
    let set = set(3);
    let loaded = outline(0.0, 100.0, &[(0.0, 40.0), (40.0, 100.0)]);
    let rows = model::navigator(&set, &BTreeMap::new(), Some(&loaded), 70.0, &BTreeMap::from([(EntryId(2), 10.0)]));
    assert_eq!(rows.len(), 4);
    assert!(rows[1].open && !rows[0].open);
    assert!(rows[0].sections.is_empty(), "only the song loaded is opened");
    assert_eq!(rows[1].sections.len(), 2);
    assert_eq!((rows[1].sections[0].progress, rows[1].sections[1].progress), (1.0, 0.5));
    assert!(rows[1].sections[1].lit && !rows[1].sections[0].lit);
    assert_eq!(rows[1].sections[1].start, 40.0, "a press plays from here");
    assert!((rows[1].progress - 0.7).abs() < 1e-12);
}

#[test]
fn the_title_bar_shows_as_many_tabs_as_fit_at_110_px() {
    assert_eq!(model::tabs_shown(5120.0), 41);
    assert_eq!(model::tabs_shown(1440.0), 8);
    assert_eq!(model::tabs_shown(800.0), 3);
    assert_eq!(model::tabs_shown(600.0), 2);
}

#[test]
fn a_narrow_bar_shows_the_tabs_that_fit_its_switcher_narrower_first() {
    // A laptop's Ignition (1440 less its faces): as tabs_shown says.
    assert_eq!(model::fit(646.0), (model::SWITCHER, 2));
    // A phone held sideways (844 less its faces): one tab, the switcher narrower.
    assert_eq!(model::fit(376.0), (model::SWITCHER_NARROW, 1));
    // No room for even one: none, never a row of dots running past the bar.
    assert_eq!(model::fit(300.0), (model::SWITCHER_NARROW, 0));
    // Studio's ultrawide: unchanged.
    assert_eq!(model::fit(5120.0).1, model::tabs_shown(5120.0));
}

/// The songs of a show kept as one session: each its part of the show's
/// outline, its own colour.
#[test]
fn a_part_of_a_show_shows_its_part_of_the_show() {
    let piece = |title: &str, start, end| Piece::Song {
        song: SongId("show".into()),
        title: title.into(),
        artist: None,
        arrangement: None,
        key: None,
        tempo: None,
        part: Some(setlist::Part { start, end }),
        plan: setlist::SongPlan::default(),
    };
    let resolved = Resolved {
        setlist: Setlist {
            id: SetlistId("set".into()),
            name: "Show".into(),
            details: Default::default(),
            entries: vec![entry(1, piece("Intro", 0.0, 100.0)), entry(2, piece("Drive", 100.0, 300.0))],
        },
        availability: vec![here(), here()],
    };
    let set = Set::of(
        &resolved,
        &Library::default(),
        Some(&Performance {
            current: EntryId(2),
            playable: vec![EntryId(1), EntryId(2)],
            ..performance(2)
        }),
    );
    assert_ne!(set.songs[0].colour, set.songs[1].colour, "each its own title's colour");
    let show = outline(0.0, 300.0, &[(0.0, 50.0), (50.0, 100.0), (100.0, 200.0), (200.0, 300.0)]);
    let tabs = model::tabs(&set, &BTreeMap::new(), Some(&show), 150.0, &BTreeMap::new(), 0);
    assert_eq!(
        tabs[1].sections,
        [(0.0, 0.5, 0xff0000), (0.5, 1.0, 0xff0000)],
        "its two sections, across its own width"
    );
    assert_eq!(tabs[1].progress, 0.25, "50 s into its 200");
    assert_eq!(tabs[1].playing, Some(0));
}

#[test]
fn a_part_of_a_session_with_no_regions_still_fills_as_it_plays() {
    let piece = Piece::Song {
        song: SongId("show".into()),
        title: "Drive".into(),
        artist: None,
        arrangement: None,
        key: None,
        tempo: None,
        part: Some(setlist::Part { start: 100.0, end: 300.0 }),
        plan: setlist::SongPlan::default(),
    };
    let resolved = Resolved {
        setlist: Setlist {
            id: SetlistId("set".into()),
            name: "Show".into(),
            details: Default::default(),
            entries: vec![entry(1, piece)],
        },
        availability: vec![here()],
    };
    let set = Set::of(
        &resolved,
        &Library::default(),
        Some(&Performance {
            current: EntryId(1),
            playable: vec![EntryId(1)],
            ..performance(1)
        }),
    );
    let tabs = model::tabs(&set, &BTreeMap::new(), None, 200.0, &BTreeMap::new(), 0);
    assert_eq!(tabs[0].progress, 0.5);
}

/// Old Studio's tab: the dot and the title together, centred in the tab
/// (a 9 px dot, 7 apart), padded 12; the title at 12, weight 600.
#[test]
fn a_tabs_dot_and_title_are_centred_together() {
    let pages = theme::pages::Pages::fts();
    let tab = model::tabs(&set(3), &BTreeMap::new(), None, 0.0, &BTreeMap::new(), 0).remove(1);
    let svg = pages
        .draw(
            crate::SONG,
            (400.0, crate::HEIGHT),
            &crate::tab_values(&tab, false),
            "k",
            theme::Color::rgb(255, 255, 255),
            &mut |_, _| {},
        )
        .expect("FTS draws a tab")
        .svg;
    // The title drawn whole, and as wide as the page measured it: the dot's
    // left edge and the title's right edge equally far from the tab's.
    assert!(svg.contains(">Two</text>"), "the whole title: {svg}");
    let x_of = |tag: &str, attribute: &str| -> f64 {
        let at = svg.find(tag).unwrap_or_else(|| panic!("{tag} in {svg}"));
        let rest = &svg[at..];
        let from = rest.find(&format!("{attribute}=\"")).expect("the attribute") + attribute.len() + 2;
        rest[from..rest[from..].find('"').expect("closed") + from]
            .parse()
            .expect("a number")
    };
    let dot = x_of("rx=\"4.5\"", "x");
    let dot = svg[..svg.find("rx=\"4.5\"").expect("the dot")]
        .rfind("<rect")
        .map(|at| {
            let rest = &svg[at..];
            let from = rest.find("x=\"").expect("x") + 3;
            rest[from..rest[from..].find('"').expect("closed") + from]
                .parse::<f64>()
                .expect("a number")
        })
        .unwrap_or(dot);
    let title = x_of("<text", "x");
    assert!(
        (title - dot - 16.0).abs() < 1.5,
        "the title 7 after the 9 px dot (a pixel of the text box's inset): dot {dot}, title {title}"
    );
    let width = 400.0 - 2.0 * dot - 16.0;
    assert!(
        width > 15.0 && width < 40.0,
        "the group centred: a title {width:.1} wide for \"Two\" (dot at {dot})"
    );
}

/// The rects an svg draws in `fill`: (x, y, width, height).
fn rects_in(svg: &str, fill: &str) -> Vec<(f64, f64, f64, f64)> {
    let number = |rect: &str, name: &str| -> f64 {
        rect.find(&format!(" {name}=\"")).map_or(0.0, |at| {
            let rest = &rect[at + name.len() + 3..];
            rest[..rest.find('"').unwrap()].parse().unwrap()
        })
    };
    svg.split("<rect")
        .skip(1)
        .filter(|rect| rect.contains(&format!("fill=\"{fill}\"")))
        .map(|rect| (number(rect, "x"), number(rect, "y"), number(rect, "width"), number(rect, "height")))
        .collect()
}

/// A song's progress shows as a line along its tab's foot, and as each
/// navigator bar's fill and the edge's: drawn as far as it's played. (Their
/// rectangles were designed 0 wide, or 0 tall, which Frame doesn't draw
/// whatever their bindings say: no progress showed anywhere.)
#[test]
fn how_far_a_song_has_played_is_drawn() {
    let pages = theme::pages::Pages::fts();
    let mut tab = model::tabs(&set(3), &BTreeMap::new(), None, 0.0, &BTreeMap::new(), 0).remove(1);
    tab.progress = 0.5;
    let draw = |role: &str, size: (f64, f64), values: &theme::pages::Values| {
        pages
            .draw(role, size, values, "k", theme::Color::rgb(255, 255, 255), &mut |_, _| {})
            .expect("FTS draws it")
            .svg
    };
    let colour = |rgb: u32| format!("rgb({},{},{})", rgb >> 16, (rgb >> 8) & 0xFF, rgb & 0xFF);
    let svg = draw(crate::SONG, (400.0, crate::HEIGHT), &crate::tab_values(&tab, false));
    assert_eq!(
        rects_in(&svg, &colour(tab.colour)).last().copied(),
        Some((0.0, crate::HEIGHT - 2.0, 200.0, 2.0)),
        "half the tab's foot in its colour: {svg}"
    );
    let svg = draw(crate::NAV_BAR, (300.0, 50.0), &crate::nav_values("Verse 1", 0x34D399, 0.25, false));
    assert!(
        rects_in(&svg, "rgba(52,211,153,0.33)").iter().any(|r| (r.2 - 75.0).abs() < 1e-6),
        "a quarter of the bar filled: {svg}"
    );
    let svg = draw(crate::NAV_EDGE_PAGE, (6.0, 200.0), &crate::nav_values("", 0x34D399, 0.5, false));
    assert!(
        rects_in(&svg, "rgb(52,211,153)").iter().any(|r| (r.3 - 100.0).abs() < 1e-6),
        "half the edge filled: {svg}"
    );
}

/// A show made up: sections of two songs, the second's from 100 s.
fn a_show() -> project::ProjectState {
    let regions = [
        (0.0, 40.0, "Verse"),
        (40.0, 90.0, "Chorus"),
        (100.0, 120.0, "Intro"),
        (120.0, 160.0, "Verse 1"),
        (160.0, 200.0, "Outro"),
    ];
    project::ProjectState::from(project::Parts {
        marks: marker::Marks::from_parts(
            [],
            regions
                .iter()
                .enumerate()
                .map(|(n, (from, to, name))| marker::Region::new(marker::MarkId(n as u64 + 1), *from, *to, *name)),
            [],
        ),
        ..project::Parts::default()
    })
}

#[test]
fn a_part_of_a_show_is_its_stretch_on_the_bar_with_only_its_sections() {
    let bar = model::on_the_bar(&a_show(), Some(((100.0, 180.0), "Two")));
    let at = |name: &str| bar.marks.markers().iter().find(|m| m.name == name).map(|m| m.at);
    assert_eq!((at("=START"), at("=END")), (Some(100.0), Some(180.0)), "from its start to its end");
    let regions: Vec<(f64, f64, &str)> = bar.marks.regions().iter().map(|r| (r.start, r.end, r.name.as_str())).collect();
    assert_eq!(
        regions,
        [(100.0, 120.0, "Intro"), (120.0, 160.0, "Verse 1"), (160.0, 180.0, "Outro")],
        "its own, the last cut at its end"
    );
    assert!(bar.items.all().is_empty(), "the bar reads no item");
}

#[test]
fn a_part_with_no_sections_is_one_plain_section() {
    let bar = model::on_the_bar(&a_show(), Some(((300.0, 360.0), "Three")));
    let regions: Vec<(f64, f64, &str, Option<u32>)> = bar
        .marks
        .regions()
        .iter()
        .map(|r| (r.start, r.end, r.name.as_str(), r.color))
        .collect();
    assert_eq!(regions, [(300.0, 360.0, "Three", None)]);
}

#[test]
fn a_song_of_its_own_is_its_whole_session_on_the_bar() {
    let show = a_show();
    let bar = model::on_the_bar(&show, None);
    assert_eq!(bar.marks.regions(), show.marks.regions());
    assert_eq!(
        bar.marks.markers().iter().find(|m| m.name == "=END").map(|m| m.at),
        Some(200.0),
        "where the session ends"
    );
}
