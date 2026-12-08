use home_model::{Home, RowKind};
use theme::pages::{Pages, Values};

use crate::{
    BUTTON, CARD, EMPTY, PAGES, PLACE, ROW, TITLE, button_values, card_values, empty_values, place_values, row_values, songs_words,
    title_values,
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
                    key: Some("G".into()),
                    here: true
                },
                "Joy",
                false
            )
        )
        .contains("Joy")
    );
    assert!(
        drawn(&pages, PLACE, (64.0, 56.0), &place_values("Home", 0, true, false)).contains("<path"),
        "the house"
    );
}

#[test]
fn the_empty_state_says_where_new_projects_go_and_where_setlists_are_looked_for() {
    let home = Home {
        songs_folder: "/data/Songs".into(),
        setlists_folder: "/data/Setlists".into(),
        ..Home::default()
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
            key: Some("D".into()),
            here: false,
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
