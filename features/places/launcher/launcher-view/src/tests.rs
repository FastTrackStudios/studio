use launcher_model::{Launcher, RowKind};
use theme::pages::{Pages, Values};

use launcher_model::SongSheet;

use crate::{
    BUTTON, CARD, EMPTY, HERO, ICON, PAGES, PHONE_WIDTH, PLACE, ROW, SEGMENT, SIDE_ROW, SONG_HEAD, TAB, TITLE, button_values, card_values,
    colour_of, empty_values, hero_values, icon_values, page_width, place_values, row_values, segment_values, side_values, song_head_values,
    songs_words, tab_values, title_values,
};

fn drawn(pages: &Pages, role: &str, size: (f64, f64), values: &Values) -> String {
    pages
        .draw(role, size, values, "k", theme::Color::rgb(255, 255, 255), &mut |_, _| {})
        .unwrap_or_else(|| panic!("FTS draws {role}"))
        .svg
}

/// FTS draws every page Home and the rail use, each with what it binds.
#[test]
fn fts_draws_every_page_of_home() {
    let pages = Pages::fts();
    for page in PAGES {
        assert!(pages.has(page), "{page}");
    }
    assert!(drawn(&pages, BUTTON, (240.0, 44.0), &button_values("New project", "Ctrl+N", true, false)).contains("New project"));
    assert!(drawn(&pages, TITLE, (800.0, 64.0), &title_values("Home", "Songs in /songs")).contains("Songs in /songs"));
    assert!(
        drawn(
            &pages,
            CARD,
            (400.0, 60.0),
            &card_values("Sunday", "2026-12-13 · Service", "5 songs", true)
        )
        .contains("5 songs")
    );
    assert!(
        drawn(
            &pages,
            ROW,
            (600.0, 42.0),
            &row_values(
                &RowKind::Song {
                    number: 3,
                    artist: None,
                    key: Some("G".into()),
                    tempo: Some(72.0),
                    length: Some(225.0),
                    folder: Some("/songs/Joy".into()),
                },
                "Joy",
                false
            )
        )
        .contains("72 bpm · 3:45")
    );
    assert!(
        drawn(&pages, PLACE, (64.0, 56.0), &place_values("Home", 0, true, false)).contains("<path"),
        "the house"
    );
}

#[test]
fn the_empty_state_says_where_new_projects_go_and_where_setlists_are_looked_for() {
    let home = Launcher {
        songs_folder: "/data/Songs".into(),
        setlists_folder: "/data/Setlists".into(),
        ..Launcher::default()
    };
    let svg = drawn(&Pages::fts(), EMPTY, (720.0, 120.0), &empty_values(&home));
    assert!(svg.contains("Nothing here yet"), "{svg}");
    assert!(svg.contains("/data/Songs"));
    assert!(svg.contains("/data/Setlists"));
}

#[test]
fn a_song_not_on_this_machine_says_so_and_a_section_is_a_heading() {
    let gone = row_values(
        &RowKind::Song {
            number: 2,
            artist: None,
            key: Some("D".into()),
            tempo: None,
            length: None,
            folder: None,
        },
        "Gone",
        false,
    );
    assert!(!gone.flag_of("row.here"));
    assert!(drawn(&Pages::fts(), ROW, (600.0, 42.0), &gone).contains("not here"));
    assert!(row_values(&RowKind::Section, "Opener", false).flag_of("row.section"));
}

#[test]
fn songs_are_counted_in_words() {
    assert_eq!(songs_words(1), "1 song");
    assert_eq!(songs_words(0), "0 songs");
    assert_eq!(songs_words(9), "9 songs");
}

#[test]
fn fts_draws_the_places_tabs_and_a_songs_head() {
    let pages = Pages::fts();
    assert!(drawn(&pages, SIDE_ROW, (240.0, 40.0), &side_values("Setlists", "7", true, false)).contains("Setlists"));
    assert!(drawn(&pages, TAB, (80.0, 48.0), &tab_values("Chart", true, false)).contains("Chart"));
    for n in 0..=20 {
        assert!(drawn(&pages, ICON, (24.0, 24.0), &icon_values(n, 1)).contains('<'), "icon {n}");
    }
    let hero = drawn(
        &pages,
        HERO,
        (600.0, 128.0),
        &hero_values("sunday Morning", "2026-12-14 · Service", "Chapel", "3 songs", 2, false),
    );
    assert!(hero.contains("sunday Morning") && hero.contains("Chapel"), "{hero}");
    let head = song_head_values(&SongSheet {
        number: 1,
        of: 4,
        title: "Goodness of God".into(),
        key: Some("Ab".into()),
        tempo: Some(63.0),
        sections: Vec::new(),
    });
    let svg = drawn(&pages, SONG_HEAD, (600.0, 40.0), &head);
    assert!(
        svg.contains("1/4") && svg.contains("Goodness of God") && svg.contains("Ab · 63 bpm"),
        "{svg}"
    );
    assert!(drawn(&pages, SEGMENT, (60.0, 22.0), &segment_values("Verse 1", true)).contains("V1"));
}

#[test]
fn a_heros_tile_has_the_first_letter_and_a_colour_that_stays() {
    let svg = drawn(&Pages::fts(), HERO, (600.0, 128.0), &hero_values("sunday", "", "", "", 0, false));
    assert!(svg.contains(">S<"), "{svg}");
    assert_eq!(colour_of("Sunday Morning"), colour_of("Sunday Morning"));
    assert!(colour_of("anything") < 6);
}

#[test]
fn a_chart_is_as_wide_as_a_phone_or_the_page_beside_the_sidebar() {
    assert_eq!(page_width(390.0), 366.0);
    assert!(page_width(PHONE_WIDTH + 1.0) < PHONE_WIDTH);
    assert_eq!(page_width(4000.0), 1000.0, "never wider than a page reads");
}

#[test]
fn on_a_phone_a_long_title_wraps_to_two_lines_and_isnt_cut() {
    let values = hero_values("Sunday Morning Worship", "Service", "Chapel", "3 songs", 1, true);
    let svg = drawn(&Pages::fts(), HERO, (366.0, 136.0), &values);
    assert!(!svg.contains('…'), "not cut: {svg}");
    assert!(svg.contains("Sunday") && svg.contains("Worship"), "{svg}");
}
