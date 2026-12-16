#![cfg(feature = "midi")]
use super::support;

#[test]
fn marker_chords_match_detected_chords() {
    support::assert_marker_chords_match("tests/midi/Cryin' - Mateus Asato.mid");
}
