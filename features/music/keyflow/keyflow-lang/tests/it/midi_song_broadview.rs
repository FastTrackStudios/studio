#![cfg(feature = "midi")]
use crate::support;

#[test]
fn marker_chords_match_detected_chords() {
    support::assert_marker_chords_match("tests/midi/Broadview - Slow Pulp.mid");
}
