use super::*;
use song_base::{Reference, Section};
use tempo_map::{TempoMap, TimeSignature};
use timeline_lanes::Item;

fn base() -> SongBase {
    let section = |name: &str, start: f64, end: f64| Section { name: name.into(), colour: None, start, end };
    SongBase {
        start: 0.0,
        end: 40.0,
        sections: vec![section("Intro", 0.0, 8.0), section("Verse", 8.0, 24.0), section("Chorus", 24.0, 40.0)],
        tempo: TempoMap::from_points(120.0, TimeSignature::new(4, 4), []),
        reference: vec![Reference { source: "Media/Song_mastered.wav".into(), at: 0.0, length: 40.0, offset: 0.0 }],
    }
}

fn patch_lane() -> Lane {
    let item = Item { start: 8.0, length: 16.0, name: "Crunch".into(), colour: None, page: "item.lighting", muted: false, fill: None, wave: None };
    Lane { name: "Patches".into(), height: 32.0, colour: None, items: vec![item] }
}

#[test]
fn the_reference_comes_first_then_the_apps_lanes_under_the_sections_and_markers() {
    let markers = vec![Marker { name: "Key change".into(), at: 24.0, colour: None }];
    let made = Arrangement::of(&base(), markers, &|_| None, vec![patch_lane()]);
    assert_eq!(made.lanes.iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(), ["Reference", "Patches"]);
    assert_eq!(made.song.regions.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Intro", "Verse", "Chorus"]);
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
    let view = View { zoom: 10.0, scroll: 5.0, ..View::default() };
    let x_before = (12.0 - view.scroll) * view.zoom;
    let after = zoomed(Some(&view), 40.0, 400.0, 2.0, 12.0);
    assert_eq!(after.zoom, 20.0);
    assert!(((12.0 - after.scroll) * after.zoom - x_before).abs() < 1e-9);
    // From fitted: 40 s across 400 px is 10 px a second.
    assert_eq!(zoomed(None, 40.0, 400.0, 1.0, 0.0).zoom, 10.0);
}

#[test]
fn playing_off_the_view_pages_it_on() {
    let view = View { zoom: 10.0, scroll: 0.0, ..View::default() };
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
