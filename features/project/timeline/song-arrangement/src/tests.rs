use super::*;
use song_base::{Reference, Section};
use tempo_map::{TempoMap, TimeSignature};
use timeline_lanes::Item;

fn base() -> SongBase {
    let section = |name: &str, start: f64, end: f64| Section {
        name: name.into(),
        colour: None,
        start,
        end,
    };
    SongBase {
        start: 0.0,
        end: 40.0,
        sections: vec![
            section("Intro", 0.0, 8.0),
            section("Verse", 8.0, 24.0),
            section("Chorus", 24.0, 40.0),
        ],
        tempo: TempoMap::from_points(120.0, TimeSignature::new(4, 4), []),
        reference: vec![Reference {
            source: "Media/Song_mastered.wav".into(),
            at: 0.0,
            length: 40.0,
            offset: 0.0,
        }],
    }
}

fn patch_lane() -> Lane {
    let item = Item {
        start: 8.0,
        length: 16.0,
        name: "Crunch".into(),
        colour: None,
        page: "item.lighting",
        muted: false,
        fill: None,
        wave: None,
    };
    Lane {
        name: "Patches".into(),
        height: 32.0,
        colour: None,
        items: vec![item],
    }
}

#[test]
fn the_reference_comes_first_then_the_apps_lanes_under_the_sections_and_markers() {
    let markers = vec![Marker {
        name: "Key change".into(),
        at: 24.0,
        colour: None,
    }];
    let made = Arrangement::of(&base(), markers, &|_| None, vec![patch_lane()]);
    assert_eq!(
        made.lanes.iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(),
        ["Reference", "Patches"]
    );
    assert_eq!(
        made.song.regions.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["Intro", "Verse", "Chorus"]
    );
    assert_eq!(made.song.markers[0].name, "Key change");
    assert_eq!(made.end(), 40.0);
}

#[test]
fn loop_takes_the_section_under_the_playhead_and_a_second_press_stops() {
    let song = Arrangement::of(&base(), Vec::new(), &|_| None, Vec::new()).song;
    assert_eq!(section_at(&song, 10.0), Some((8.0, 24.0)));
    assert_eq!(loop_press(&song, 10.0, false), Some(Ask::Loop { start: 8.0, end: 24.0 }));
    assert_eq!(loop_press(&song, 10.0, true), Some(Ask::Unloop));
    assert_eq!(loop_press(&song, 50.0, false), None, "past the last section: nothing to loop");
}

#[test]
fn zooming_keeps_the_second_it_zooms_about_where_it_was() {
    let view = View {
        zoom: 10.0,
        scroll: 5.0,
        ..View::default()
    };
    let x_before = (12.0 - view.scroll) * view.zoom;
    let after = zoomed(Some(&view), 40.0, 400.0, 2.0, 12.0);
    assert_eq!(after.zoom, 20.0);
    assert!(((12.0 - after.scroll) * after.zoom - x_before).abs() < 1e-9);
    // From fitted: 40 s across 400 px is 10 px a second.
    assert_eq!(zoomed(None, 40.0, 400.0, 1.0, 0.0).zoom, 10.0);
}

#[test]
fn playing_off_the_view_pages_it_on() {
    let view = View {
        zoom: 10.0,
        scroll: 0.0,
        ..View::default()
    };
    assert_eq!(followed(Some(&view), 100.0, 5.0), None, "10 s in view");
    assert_eq!(followed(Some(&view), 100.0, 12.0).map(|v| v.scroll), Some(11.0));
    assert_eq!(followed(None, 100.0, 12.0), None, "fitted: the whole song shows");
}

#[test]
fn the_clock_reads_minutes_seconds_and_tenths() {
    assert_eq!(clock(0.0), "0:00.0");
    assert_eq!(clock(83.46), "1:23.5");
}

#[test]
fn section_steps_go_to_the_next_start_or_back_to_this_ones_or_the_one_before() {
    let song = Arrangement::of(&base(), Vec::new(), &|_| None, Vec::new()).song;
    assert_eq!(section_step(&song, 10.0, 1), Some(24.0));
    assert_eq!(section_step(&song, 30.0, 1), None, "the last section: nowhere further");
    assert_eq!(section_step(&song, 10.0, -1), Some(8.0), "two seconds in: back to its start");
    assert_eq!(section_step(&song, 8.5, -1), Some(0.0), "just in: the one before");
    assert_eq!(section_step(&song, 0.5, -1), Some(0.0));
}

#[test]
fn the_nudge_amount_steps_round() {
    assert_eq!(next_nudge(NUDGE_FIRST), 50.0);
    assert_eq!(next_nudge(100.0), 5.0);
}

/// What `key` (as a window reports it) does, pressed alone, at `at`.
fn key(key: &str, shift: bool, at: f64, playing: bool) -> Option<keys::Answer> {
    let map = keys::Keymap::shipped();
    let song = Arrangement::of(
        &base(),
        vec![Marker {
            name: "Hit".into(),
            at: 12.0,
            colour: None,
        }],
        &|_| None,
        Vec::new(),
    )
    .song;
    let chord = keys::chord(key, false, false, shift, false)?;
    match map.pressed(&[chord]) {
        keys::Pressed::Command(command) => keys::answer(command, &song, 40.0, at, playing, false),
        _ => None,
    }
}

#[test]
fn the_arrangement_keys_are_the_shipped_profiles() {
    assert_eq!(key(" ", false, 10.0, false), Some(keys::Answer::Ask(Ask::Play)), "Space plays");
    assert_eq!(key(" ", false, 10.0, true), Some(keys::Answer::Ask(Ask::Pause)), "and stops");
    assert_eq!(
        key(" ", true, 10.0, true),
        Some(keys::Answer::Ask(Ask::Pause)),
        "Shift-Space pauses"
    );
    assert_eq!(
        key("Enter", false, 10.0, false),
        Some(keys::Answer::Ask(Ask::Seek(0.0))),
        "Enter: the start"
    );
    assert_eq!(
        key(".", false, 10.0, false),
        Some(keys::Answer::Ask(Ask::Seek(12.0))),
        ". the next marker"
    );
    assert_eq!(key(".", false, 12.0, false), Some(keys::Answer::Ask(Ask::Seek(24.0))), "or section");
    assert_eq!(
        key(",", false, 10.0, false),
        Some(keys::Answer::Ask(Ask::Seek(8.0))),
        ", the one before"
    );
    assert_eq!(key("r", false, 10.0, false), None, "record: not the arrangement's");
}

#[test]
fn a_zoom_sequence_waits_for_its_second_key() {
    let map = keys::Keymap::shipped();
    let z = keys::chord("z", false, false, false, false).expect("z");
    assert_eq!(map.pressed(std::slice::from_ref(&z)), keys::Pressed::Wait);
    let song = Arrangement::of(&base(), Vec::new(), &|_| None, Vec::new()).song;
    let keys::Pressed::Command(command) = map.pressed(&[z.clone(), keys::chord("x", false, false, false, false).expect("x")]) else {
        panic!("z x is bound")
    };
    assert_eq!(keys::answer(command, &song, 40.0, 0.0, false, false), Some(keys::Answer::Fit));
}
