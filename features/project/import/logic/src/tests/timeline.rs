//! The timeline decoders against sessions whose answers are known: the
//! fixtures are LogicProFormatWriter's (see the crate's `NOTICE`), and the
//! expected values are the ones its own tests hold.

use crate::timeline::{MeterPoint, TempoPoint, Timeline};
use crate::timemap::TimeMap;

fn timeline(name: &str) -> Timeline {
    let path = format!("{}/tests/fixtures/lpfw/{name}/ProjectData", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Timeline::read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn tempo(tick: i64, bpm: f64) -> TempoPoint {
    TempoPoint { tick, bpm }
}

fn meter(tick: i64, numerator: u8, denominator: u32) -> MeterPoint {
    MeterPoint {
        tick,
        numerator,
        denominator,
    }
}

#[test]
fn a_session_with_a_tempo_change_and_a_meter_change_reads_both_maps() {
    let t = timeline("TEST_exportall_multi");
    assert_eq!(t.initial_bpm, Some(120.0));
    assert_eq!(t.tempo_map, [tempo(0, 120.0), tempo(3840, 90.0)]);
    assert_eq!(t.meter_map, [meter(0, 4, 4), meter(3840, 3, 4)]);
}

#[test]
fn ticks_become_seconds_through_the_tempo_map() {
    let t = timeline("TEST_exportall_multi");
    let clock = TimeMap::new(&t.tempo_map, &t.meter_map);
    // Four quarter notes at 120, then at 90 from tick 3840.
    assert!((clock.tick_to_seconds(3840) - 2.0).abs() < 1e-9);
    assert!((clock.tick_to_seconds(7680) - (2.0 + 4.0 * 60.0 / 90.0)).abs() < 1e-9);
    assert_eq!(clock.tick_to_seconds(0), 0.0);
}

#[test]
fn ticks_become_bars_through_the_meter_map() {
    let t = timeline("TEST_exportall_multi");
    let clock = TimeMap::new(&t.tempo_map, &t.meter_map);
    assert_eq!(clock.tick_to_bar_beat(0), (1, 1.0));
    // Observed in Logic: with the 3/4 change at bar 2, tick 7680 is bar 3, beat 2.
    assert_eq!(clock.tick_to_bar_beat(7680), (3, 2.0));
}

#[test]
fn markers_come_back_with_their_names_in_ruler_order() {
    let t = timeline("F11_markers");
    let want = [(3840, "MARKERONE"), (11520, "MARKERTWO"), (19200, "MARKERTHREE")];
    let got: Vec<_> = t.markers.iter().map(|m| (m.tick, m.name.as_str())).collect();
    assert_eq!(got, want);
}

#[test]
fn a_session_with_three_sections_marked_reads_them() {
    // Read from the file, not taken from the reference's tests: the three section names Logic stored.
    let got: Vec<_> = timeline("TEST_exportall_multi")
        .markers
        .into_iter()
        .map(|m| (m.tick, m.name))
        .collect();
    assert_eq!(
        got,
        [(0, "INTRO".to_owned()), (3840, "VERSE".to_owned()), (7680, "CHORUS".to_owned())]
    );
}

#[test]
fn the_session_reader_fills_its_markers_and_tempo_events_from_the_same_decoders() {
    let bundle = format!("{}/tests/fixtures/logic/FileDecrypt.logicx", env!("CARGO_MANIFEST_DIR"));
    let session = crate::read_session(&bundle).expect("fixture parses");
    let bytes = std::fs::read(format!("{bundle}/Alternatives/000/ProjectData")).expect("project data");
    let timeline = Timeline::read(&bytes).expect("timeline");
    assert_eq!(session.tempo_events.len(), timeline.tempo_map.len());
    assert_eq!(session.markers.len(), timeline.markers.len());
    for (event, point) in session.tempo_events.iter().zip(&timeline.tempo_map) {
        assert_eq!(event.bpm, point.bpm);
        assert_eq!(event.position_beats, point.tick as f64 / 960.0);
    }
}
