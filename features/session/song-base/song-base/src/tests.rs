use alloc::vec;
use alloc::vec::Vec;

use marker::{MarkId, Marks, Region};

use super::*;

fn region(id: u64, start: f64, end: f64, name: &str, lane: Option<u32>) -> Region {
    Region {
        lane,
        ..Region::new(MarkId(id), start, end, name)
    }
}

fn names(marks: &Marks) -> Vec<&str> {
    sections(marks).iter().map(|region| region.name.as_str()).collect()
}

#[test]
fn the_sections_are_the_lane_with_the_most_regions() {
    // A song-long region on lane 0, its parts on lane 1 (old Studio's chart import).
    let marks = Marks::from_parts(
        [],
        [
            region(1, 0.0, 16.0, "SONG", None),
            region(2, 0.0, 8.0, "Verse", Some(1)),
            region(3, 8.0, 16.0, "Chorus", Some(1)),
        ],
        [],
    );
    assert_eq!(names(&marks), ["Verse", "Chorus"]);
}

#[test]
fn of_two_lanes_with_as_many_regions_the_lower_is_the_sections() {
    let marks = Marks::from_parts([], [region(1, 0.0, 4.0, "Two", Some(2)), region(2, 0.0, 4.0, "One", Some(1))], []);
    assert_eq!(names(&marks), ["One"]);
}

#[test]
fn a_song_with_no_regions_has_no_sections() {
    assert!(sections(&Marks::default()).is_empty());
}

fn three() -> SongBase {
    let section = |name: &str, start: f64, end: f64| Section {
        name: name.into(),
        colour: None,
        start,
        end,
    };
    SongBase {
        start: 0.0,
        end: 30.0,
        sections: vec![
            section("Intro", 0.0, 10.0),
            section("Verse", 10.0, 20.0),
            section("Chorus", 20.0, 30.0),
        ],
        ..SongBase::default()
    }
}

#[test]
fn a_section_holds_its_start_and_not_its_end() {
    let base = three();
    assert_eq!(base.section_at(0.0), Some(0));
    assert_eq!(base.section_at(9.99), Some(0));
    assert_eq!(base.section_at(10.0), Some(1));
    assert_eq!(base.section_at(30.0), None, "past the last section");
    assert_eq!(base.length(), 30.0);
}

#[test]
fn a_song_ending_before_it_starts_is_no_length() {
    let base = SongBase {
        start: 5.0,
        end: 2.0,
        ..SongBase::default()
    };
    assert_eq!(base.length(), 0.0);
}

#[test]
fn the_fake_answers_the_base_its_given() {
    let fake = FakeSongBases::new();
    fake.on_base(three);
    assert_eq!(fake.base().sections.len(), 3);
    assert_eq!(fake.calls(), [SongBasesCall::Base]);
}

#[test]
fn a_named_sections_lane_precedes_a_busier_lane() {
    let marks = Marks::from_parts(
        [],
        [
            region(1, 0., 4., "Verse", Some(1)),
            region(2, 0., 1., "First note", Some(2)),
            region(3, 2., 3., "Second note", Some(2)),
        ],
        ["Song".into(), "SECTIONS".into(), "Notes".into()],
    );
    assert_eq!(names(&marks), ["Verse"]);
}
