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
use plugin_host::{Control, ExpressionKind, TempoPoint, TimelineControl, TimelineExpression, TimelineNote, TrackTimeline};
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
    // The articulations the notes name, each once, in the order first named.
    let mut articulations: Vec<String> = Vec::new();
    let mut named = |name: &str| -> u16 {
        let at = articulations.iter().position(|known| known == name).unwrap_or_else(|| {
            articulations.push(name.to_owned());
            articulations.len() - 1
        });
        u16::try_from(at).unwrap_or(u16::MAX)
    };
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
            id: Some(note_id(span.source)),
            articulation: schedule
                .articulations
                .get(&(span.source.item, span.source.note))
                .map(|name| named(name)),
        })
        .collect();
    let index: std::collections::HashMap<crate::NoteSource, u32> = schedule
        .notes
        .iter()
        .enumerate()
        .map(|(i, span)| (span.source, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    let expressions: Vec<TimelineExpression> = schedule
        .expressions
        .iter()
        .filter_map(|expression| {
            Some(TimelineExpression {
                qn: qn(expression.frame),
                note: *index.get(&expression.source)?,
                kind: kind_of(expression.dimension),
                value: expression.value,
            })
        })
        .collect();
    let controls: Vec<TimelineControl> = schedule
        .events
        .iter()
        .filter_map(|event| {
            let [status, one, two] = event.bytes;
            let control = match status & 0xf0 {
                0xb0 => Control::Cc {
                    controller: one,
                    value: two,
                },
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
        expressions,
        articulations,
        loop_qn: None,
        regions: Vec::new(),
    })
}

/// A note's id on the timeline: the same note (its item, its id in the
/// item, its lap) always has the same, a non-negative `i32` as CLAP takes.
#[must_use]
pub fn note_id(source: crate::NoteSource) -> i32 {
    // FNV-1a over the three numbers: stable across runs and platforms.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source
        .item
        .to_le_bytes()
        .into_iter()
        .chain(source.note.to_le_bytes())
        .chain(source.lap.to_le_bytes())
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash as u32 & 0x7fff_ffff) as i32
}

/// A note expression's kind on the timeline: CLAP's, in the same order.
fn kind_of(dimension: midi_item::Dimension) -> ExpressionKind {
    use midi_item::Dimension;
    match dimension {
        Dimension::Volume => ExpressionKind::Volume,
        Dimension::Pan => ExpressionKind::Pan,
        Dimension::Tuning => ExpressionKind::Tuning,
        Dimension::Vibrato => ExpressionKind::Vibrato,
        Dimension::Expression => ExpressionKind::Expression,
        Dimension::Brightness => ExpressionKind::Brightness,
        Dimension::Pressure => ExpressionKind::Pressure,
    }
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
