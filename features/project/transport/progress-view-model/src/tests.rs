//! The bar from plain values: a project of regions and a tempo map, and a
//! playhead.

use marker::{MarkId, Marker, Marks, Region};
use project::ProjectState;
use tempo_map::{TempoMap, TempoPoint, TimeSignature};

use super::*;

fn region(id: u64, start: f64, end: f64, name: &str, colour: Option<u32>) -> Region {
    Region {
        color: colour,
        ..Region::new(MarkId(id), start, end, name)
    }
}

/// A project of these regions at 120 in 4/4 (2-second bars).
fn project(regions: Vec<Region>) -> ProjectState {
    ProjectState {
        marks: Marks::from_parts([], regions, []),
        ..ProjectState::default()
    }
}

/// Intro 0–4 s (red), Verse 1 4–12 s (green), Chorus 1 12–16 s (no colour).
fn three_sections() -> ProjectState {
    project(vec![
        region(1, 0.0, 4.0, "Intro", Some(0xff0000)),
        region(2, 4.0, 12.0, "Verse 1", Some(0x00ff00)),
        region(3, 12.0, 16.0, "Chorus 1", None),
    ])
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn the_sections_are_spans_of_the_song_in_their_colours() {
    let song = song(&three_sections());
    assert_eq!((song.start, song.end), (0.0, 16.0), "the song ends where its last region does");
    let spans: Vec<_> = song
        .sections
        .iter()
        .map(|s| (s.name.as_str(), s.colour.as_str(), s.from, s.to))
        .collect();
    assert_eq!(
        spans,
        [
            ("Intro", "#ff0000", 0.0, 0.25),
            ("Verse 1", "#00ff00", 0.25, 0.75),
            ("Chorus 1", NO_COLOUR, 0.75, 1.0)
        ]
    );
    assert!(close(song.sections[1].width(), 0.5));
}

#[test]
fn each_section_is_divided_into_its_bars() {
    let song = song(&three_sections());
    // 2-second bars: Intro has 2, Verse 1 has 4.
    assert_eq!(song.sections[0].bars, [0.0, 0.5]);
    assert_eq!(song.sections[1].bars, [0.0, 0.25, 0.5, 0.75]);
}

#[test]
fn the_playhead_is_placed_in_the_song_and_its_section() {
    let song = song(&three_sections());
    let at = place(&song, 6.0);
    assert!(close(at.through_song, 6.0 / 16.0));
    assert_eq!(at.section, Some(1));
    assert!(close(at.through_section, 0.25), "2 s into an 8-second verse");
}

#[test]
fn a_section_starts_at_its_start_and_ends_before_its_end() {
    let song = song(&three_sections());
    assert_eq!(place(&song, 4.0).section, Some(1));
    assert_eq!(place(&song, 3.999).section, Some(0));
}

#[test]
fn the_heading_names_this_section_and_the_next() {
    let song = song(&three_sections());
    assert_eq!(
        heading(&song, 5.0),
        Heading {
            current: Some("Verse 1".into()),
            colour: "#00ff00".into(),
            next: Some("Chorus 1".into()),
        }
    );
    assert_eq!(heading(&song, 13.0).next, None, "nothing after the last");
}

#[test]
fn with_no_regions_the_bar_is_the_song_alone() {
    let mut project = project(Vec::new());
    project.marks = Marks::from_parts([Marker::new(MarkId(1), 10.0, "Hit")], [], []);
    let song = song(&project);
    assert_eq!((song.end, song.sections.len()), (10.0, 0));
    let at = place(&song, 5.0);
    assert_eq!((at.through_song, at.section, at.through_section), (0.5, None, 0.0));
    assert_eq!(
        heading(&song, 5.0),
        Heading {
            current: None,
            colour: NO_SECTION_COLOUR.into(),
            next: None
        }
    );
    assert_eq!(
        strip(&song, None),
        Strip {
            colour: NO_SECTION_COLOUR.into(),
            bars: Vec::new(),
            phrases: Vec::new()
        }
    );
}

#[test]
fn before_the_first_section_is_in_none_and_the_first_is_next() {
    // A count-in: the first section starts at 2 s.
    let song = song(&project(vec![region(1, 2.0, 6.0, "Verse", None), region(2, 6.0, 8.0, "Out", None)]));
    let at = place(&song, 1.0);
    assert_eq!((at.section, at.through_section), (None, 0.0));
    assert!(close(at.through_song, 1.0 / 8.0), "the count-in is on the bar");
    assert_eq!(heading(&song, 1.0).next.as_deref(), Some("Verse"));
    assert_eq!(place(&song, -1.0).through_song, 0.0, "a pre-roll is the bar's start");
}

#[test]
fn after_the_last_section_is_in_none_and_the_bar_is_full() {
    let mut project = three_sections();
    project.marks = Marks::from_parts([Marker::new(MarkId(9), 20.0, "Tail")], project.marks.regions().to_vec(), []);
    let song = song(&project);
    let at = place(&song, 18.0);
    assert_eq!(at.section, None);
    assert!(close(at.through_song, 0.9));
    assert_eq!(place(&song, 99.0).through_song, 1.0);
    assert_eq!(
        heading(&song, 18.0),
        Heading {
            current: None,
            colour: NO_SECTION_COLOUR.into(),
            next: None
        }
    );
}

#[test]
fn between_two_sections_is_in_none_and_the_later_is_next() {
    let song = song(&project(vec![region(1, 0.0, 4.0, "A", None), region(2, 6.0, 10.0, "B", None)]));
    assert_eq!(place(&song, 5.0).section, None);
    assert_eq!(heading(&song, 5.0).next.as_deref(), Some("B"));
    // The gap is bar the sections don't cover.
    assert!(close(song.sections[0].to, 0.4) && close(song.sections[1].from, 0.6));
}

#[test]
fn a_zero_length_song_draws_nothing_moving() {
    let song = song(&ProjectState::default());
    assert_eq!((song.start, song.end, song.length()), (0.0, 0.0, 0.0));
    assert_eq!(
        place(&song, 0.0),
        Place {
            through_song: 0.0,
            section: None,
            through_section: 0.0
        }
    );
    assert_eq!(place(&song, 5.0).through_song, 0.0, "no division by zero");
}

#[test]
fn a_zero_length_region_has_no_bars_and_is_never_current() {
    let song = song(&project(vec![region(1, 2.0, 2.0, "Hit", None), region(2, 0.0, 4.0, "A", None)]));
    let hit = song.sections.iter().find(|s| s.name == "Hit").expect("it's a section");
    assert!(hit.bars.is_empty());
    assert_eq!(place(&song, 2.0).section.map(|i| song.sections[i].name.as_str()), Some("A"));
}

#[test]
fn a_tempo_change_moves_the_bars_and_gets_a_card() {
    let mut project = project(vec![region(1, 0.0, 8.0, "A", None)]);
    // 120 for 4 s (two 2-second bars), then 60: 4-second bars.
    project.tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(4.0, 60.0)]);
    let song = song(&project);
    assert_eq!(song.sections[0].bars, [0.0, 0.25, 0.5]);
    let cards: Vec<_> = song.cards.iter().map(|c| (c.at, c.label.as_str(), c.kind)).collect();
    assert_eq!(
        cards,
        [
            (0.0, "120 bpm", CardKind::Tempo),
            (0.0, "4/4", CardKind::Meter),
            (0.5, "60 bpm", CardKind::Tempo)
        ]
    );
}

#[test]
fn a_meter_change_gets_a_card_and_starts_a_bar() {
    let mut project = project(vec![region(1, 0.0, 7.0, "A", None)]);
    // 4/4 at 120 (2-second bars) to 4 s, then 3/4 (1.5-second bars).
    project.tempo = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint {
            signature: Some(TimeSignature::new(3, 4)),
            ..TempoPoint::new(4.0, 120.0)
        }],
    );
    let song = song(&project);
    let starts: Vec<f64> = song.sections[0].bars.iter().map(|f| (f * 7.0 * 1e6).round() / 1e6).collect();
    assert_eq!(starts, [0.0, 2.0, 4.0, 5.5]);
    assert_eq!(song.cards.last().map(|c| c.label.as_str()), Some("3/4"));
}

#[test]
fn a_section_starting_mid_bar_begins_with_what_is_left_of_it() {
    let song = song(&project(vec![region(1, 1.0, 5.0, "A", None)]));
    // Bars start at 2 and 4 s: 1–2, 2–4, 4–5.
    assert_eq!(song.sections[0].bars, [0.0, 0.25, 0.75]);
}

#[test]
fn the_section_bar_draws_a_phrase_line_after_every_four_bars() {
    let song = song(&project(vec![region(1, 0.0, 20.0, "Long", Some(0x123456))]));
    let strip = strip(&song, Some(0));
    assert_eq!(strip.bars.len(), 10);
    assert_eq!(strip.colour, "#123456");
    assert_eq!(strip.phrases, [0.4, 0.8], "after bars 4 and 8, none at the end");
}

#[test]
fn the_sections_are_the_lane_with_the_most_regions() {
    // A song-long region on lane 0, its parts on lane 1 (old Studio's chart import).
    let mut parts = vec![region(1, 0.0, 16.0, "SONG", None)];
    parts.extend(
        [(2, 0.0, 8.0, "Verse"), (3, 8.0, 16.0, "Chorus")].map(|(id, from, to, name)| Region {
            lane: Some(1),
            ..region(id, from, to, name, None)
        }),
    );
    let song = song(&project(parts));
    let names: Vec<_> = song.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Verse", "Chorus"]);
}

#[test]
fn of_two_lanes_with_as_many_regions_the_lower_is_the_sections() {
    let regions = vec![
        Region {
            lane: Some(2),
            ..region(1, 0.0, 4.0, "Two", None)
        },
        Region {
            lane: Some(1),
            ..region(2, 0.0, 4.0, "One", None)
        },
    ];
    let song = song(&project(regions));
    assert_eq!(song.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["One"]);
}

#[test]
fn a_start_marker_moves_the_songs_start() {
    let mut project = three_sections();
    project.marks = Marks::from_parts([Marker::new(MarkId(9), 4.0, "=START")], project.marks.regions().to_vec(), []);
    let song = song(&project);
    assert_eq!((song.start, song.end), (4.0, 16.0));
    assert_eq!(song.sections[0].to, 0.0, "the intro is before the song");
}

#[test]
fn a_tap_on_a_section_seeks_to_its_start() {
    let song = song(&three_sections());
    assert_eq!(seek_to_section(&song, 1), Some(4.0));
    assert_eq!(seek_to_section(&song, 3), None);
}

#[test]
fn a_tap_on_a_bar_seeks_to_where_it_starts() {
    let song = song(&three_sections());
    assert_eq!(seek_to_bar(&song, 1, 2), Some(8.0));
    assert_eq!(seek_to_bar(&song, 1, 4), None);
    assert_eq!(seek_to_bar(&song, 7, 0), None);
}

#[test]
fn a_name_is_shown_whole_where_it_fits_and_not_at_all_where_it_does_not() {
    // 1,200 pixels wide, 5.5 a letter, 8 of padding.
    assert_eq!(label("Verse 1", 0.25, BAR_PIXELS), Some("Verse 1"));
    assert_eq!(
        label("Verse 1", 0.03, BAR_PIXELS),
        None,
        "36 pixels less padding is 28: 38.5 don't fit"
    );
    assert_eq!(label("", 1.0, BAR_PIXELS), None);
    // A phone's bar: a narrow section's name left off, not run into the next.
    assert_eq!(label("INST", 0.06, 360.0), None, "21.6 pixels less padding is 13.6: 22 don't fit");
    assert_eq!(label("INST", 0.1, 360.0), Some("INST"), "36 pixels less padding is 28: 22 fit");
    assert_eq!(label("INST", 0.06, BAR_PIXELS), Some("INST"));
}

#[test]
fn colours_are_css() {
    assert_eq!(css_colour(0x0a0b0c), "#0a0b0c");
    assert_eq!(css_colour(0xff_ffffff), "#ffffff", "anything above the colour is dropped");
}

#[test]
fn a_sections_name_on_the_bar_is_the_charts_short_form() {
    use crate::short;
    let names = [
        "Verse",
        "PreCh",
        "Chorus 1",
        "Verse 2",
        "Pre-Chorus 2",
        "Chorus 2",
        "Bridge",
        "Outro",
        "Intro",
        "Drum Break",
    ];
    let shorts: Vec<String> = names.iter().map(|name| short(name)).collect();
    assert_eq!(
        shorts,
        ["VS", "PRE", "CH 1", "VS 2", "PRE 2", "CH 2", "BR", "OUT", "IN", "Drum Break"]
    );
}

#[test]
fn a_drag_let_go_across_the_song_bar_is_that_place_in_the_song_held_to_it() {
    let song = Song {
        start: 10.0,
        end: 110.0,
        sections: Vec::new(),
        cards: Vec::new(),
    };
    assert_eq!(seek_to_fraction(&song, 0.25), Some(35.0));
    assert_eq!(
        (seek_to_fraction(&song, -0.5), seek_to_fraction(&song, 1.5)),
        (Some(10.0), Some(110.0)),
        "held to the bar"
    );
    assert_eq!(
        seek_to_fraction(&Song { end: 10.0, ..song.clone() }, 0.5),
        None,
        "no length, nowhere"
    );
    assert_eq!(seek_to_fraction(&song, f64::NAN), None);
}
