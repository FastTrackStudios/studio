//! The tempo map, the meter map and the markers, as REAPER's tempo envelope and markers.

use std::collections::BTreeSet;

use logic::timeline::{MeterPoint, TempoPoint, Timeline};
use logic::timemap::TimeMap;
use rpp::builder::ReaperProjectBuilder;

/// The tempo the song opens with: its first tempo point, else the song record's, else 120.
fn opening_tempo(timeline: &Timeline) -> f64 {
    timeline.tempo_map.first().map(|p| p.bpm).or(timeline.initial_bpm).unwrap_or(120.0)
}

/// The signature the song opens with: its first meter point, else 4/4.
fn opening_meter(timeline: &Timeline) -> (i32, i32) {
    timeline
        .meter_map
        .first()
        .map_or((4, 4), |m| (i32::from(m.numerator), m.denominator as i32))
}

/// The tempo in force at `tick`.
fn tempo_at(map: &[TempoPoint], opening: f64, tick: i64) -> f64 {
    map.iter().rev().find(|p| p.tick <= tick).map_or(opening, |p| p.bpm)
}

/// The signature in force at `tick`.
fn meter_at(map: &[MeterPoint], opening: (i32, i32), tick: i64) -> (i32, i32) {
    map.iter()
        .rev()
        .find(|m| m.tick <= tick)
        .map_or(opening, |m| (i32::from(m.numerator), m.denominator as i32))
}

/// The project's opening tempo and signature, a tempo envelope when either
/// changes (REAPER keeps a time signature on the envelope's points), and the
/// markers.
pub(crate) fn apply(builder: ReaperProjectBuilder, timeline: &Timeline, clock: &TimeMap) -> ReaperProjectBuilder {
    let bpm = opening_tempo(timeline);
    let meter = opening_meter(timeline);
    let mut builder = builder.tempo_with_time_sig(bpm, meter.0, meter.1);

    let changes: BTreeSet<i64> = timeline
        .tempo_map
        .iter()
        .map(|p| p.tick)
        .chain(timeline.meter_map.iter().map(|m| m.tick))
        .filter(|&t| t > 0)
        .collect();
    if !changes.is_empty() {
        builder = builder.tempo_envelope(|envelope| {
            let mut previous = meter;
            let mut envelope = envelope.point_with_time_sig(0.0, bpm, meter.0, meter.1);
            for tick in changes {
                let (now_bpm, now_meter) = (tempo_at(&timeline.tempo_map, bpm, tick), meter_at(&timeline.meter_map, meter, tick));
                let at = clock.tick_to_seconds(tick);
                envelope = if now_meter == previous {
                    envelope.point(at, now_bpm)
                } else {
                    envelope.point_with_time_sig(at, now_bpm, now_meter.0, now_meter.1)
                };
                previous = now_meter;
            }
            envelope
        });
    }

    for (i, marker) in timeline.markers.iter().enumerate() {
        builder = builder.marker(i as i32 + 1, clock.tick_to_seconds(marker.tick), &marker.name);
    }
    builder
}
