//! The line that says a recorded part plays late for somebody playing live.

use effect_chains::Owner;
use project::ProjectState;
use track::{Track, TrackId};

use crate::late_parts::{of_the_song, row, says};

#[test]
fn a_part_that_is_late_is_said_by_its_tracks_name_with_how_late_and_the_way_out() {
    let project = ProjectState::from_parts([Track::new(TrackId(1), "Guitar"), Track::new(TrackId(2), "Bass")], []);
    let late = |id, frames| studio_engine::PartLate {
        on: Owner::Track(TrackId(id)),
        frames,
        why: "Keys are played through the mix".into(),
    };
    let said = |parts: &[_]| of_the_song(&project, parts, 48_000);
    assert_eq!(says(&said(&[])), None);
    let one = said(&[late(1, 384)]);
    assert_eq!(
        says(&one).as_deref(),
        Some("Guitar: the recorded part plays 8.0 ms late while you play live")
    );
    assert_eq!(
        row(&one[0]),
        "Guitar · 8.0 ms late · disarm the track to hear it in time · Keys are played through the mix"
    );
    let both = said(&[late(1, 384), late(2, 47)]);
    assert_eq!(says(&both).as_deref(), Some("2 recorded parts play late while you play live"));
}
