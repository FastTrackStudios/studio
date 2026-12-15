//! A track's MIDI as one timeline in quarter notes: what a hosted plug-in
//! reads ahead of the playhead (`plugin_host::TrackTimeline`, CLAP's
//! `com.fasttrackstudio.host-timeline/1`).
//!
//! It is the [`schedule`](crate::schedule) the player plays, so what the
//! plug-in reads is exactly what it would be sent: items cut at their
//! edges, looped items repeated, muted items and notes left out, every item
//! through its timebase. Worked out at a microsecond a frame, then each
//! frame read as project quarter notes through the tempo map.

use item::{Item, Song};
use plugin_host::{Control, TempoPoint, TimelineControl, TimelineNote, TrackTimeline};
use tempo_map::{TempoMap, TempoShape};
use time::{SampleRate, Seconds};

/// Frames a second the timeline is worked out at: a microsecond each.
const RATE: u32 = 1_000_000;

/// `items`' timeline on `song`; `None` when they hold no notes and no
/// controllers.
#[must_use]
pub fn timeline(items: &[&Item], song: &Song<'_>) -> Option<TrackTimeline> {
    let schedule = crate::schedule(items, song, SampleRate::constant(RATE));
    let qn = |frame: i64| song.tempo.beats_at(Seconds(frame as f64 / f64::from(RATE))).0;
    let notes: Vec<TimelineNote> = schedule
        .notes
        .iter()
        .map(|span| TimelineNote {
            start_qn: qn(span.start),
            end_qn: qn(span.end),
            channel: span.channel,
            key: span.pitch,
            velocity: span.velocity.max(1),
            release_velocity: 64,
        })
        .collect();
    let controls: Vec<TimelineControl> = schedule
        .events
        .iter()
        .filter_map(|event| {
            let [status, one, two] = event.bytes;
            let control = match status & 0xf0 {
                0xb0 => Control::Cc { controller: one, value: two },
                0xe0 => Control::PitchBend {
                    value: u16::from(one) | (u16::from(two) << 7),
                },
                0xd0 => Control::ChannelPressure { value: one },
                0xa0 => Control::PolyPressure { key: one, value: two },
                0xc0 => Control::Program { program: one },
                _ => return None,
            };
            Some(TimelineControl {
                qn: qn(event.frame),
                channel: status & 0x0f,
                control,
            })
        })
        .collect();
    if notes.is_empty() && controls.is_empty() {
        return None;
    }
    let end = items.iter().filter(|item| !item.muted).map(|item| item.end()).fold(0.0, f64::max);
    Some(TrackTimeline {
        end_qn: song.tempo.beats_at(Seconds(end)).0,
        notes,
        controls,
        tempo: tempo_points(song.tempo),
    })
}

/// The tempo map's points, each with its quarter note and its meter (the
/// last one set, carried on); the first at 0.
fn tempo_points(map: &TempoMap) -> Vec<TempoPoint> {
    let mut signature = map.signature;
    let first = TempoPoint {
        qn: 0.0,
        seconds: 0.0,
        bpm: map.bpm,
        numerator: signature.numerator as u16,
        denominator: signature.denominator as u16,
        ramp: false,
    };
    let mut points = vec![first];
    for point in map.points() {
        signature = point.signature.unwrap_or(signature);
        let placed = TempoPoint {
            qn: map.beats_at(Seconds(point.at)).0,
            seconds: point.at,
            bpm: point.bpm,
            numerator: signature.numerator as u16,
            denominator: signature.denominator as u16,
            ramp: !matches!(point.shape, TempoShape::Hold),
        };
        match points.last_mut() {
            // A point at 0 is the first: its tempo and meter.
            Some(last) if last.seconds == placed.seconds => *last = placed,
            _ => points.push(placed),
        }
    }
    points
}
