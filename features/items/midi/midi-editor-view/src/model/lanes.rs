//! The lanes under the roll: velocity (a stem per note), and the stack of
//! lanes shown under it, a controller's, the bend's, a pressure's or one
//! dimension of the notes' own expression (#841).

use std::collections::BTreeSet;

use midi_editor::{MidiLane, ShownLane};
use midi_item::{Body, CurveShape, Dimension, EventId, Lane, MidiItem, NoteId};

use super::camera::Camera;
use super::gesture::{Grab, NEAR_PX};

/// A value at `y` pixels down a lane `height` tall: the top is the most it
/// holds, the bottom the least. A lane of whole numbers holds only those.
pub fn value_at(lane: Option<MidiLane>, y: f64, height: f64) -> f64 {
    let (low, high) = range(lane);
    let up = 1.0 - (y / height.max(1.0)).clamp(0.0, 1.0);
    held(lane, low + up * (high - low))
}

/// `value` as the lane can hold it.
pub fn held(lane: Option<MidiLane>, value: f64) -> f64 {
    let (low, high) = range(lane);
    let value = value.clamp(low, high);
    match lane {
        // A hundredth of what it holds: a cent of a semitone.
        Some(MidiLane::Notes { .. }) => (value * 100.0).round() / 100.0,
        _ => value.round(),
    }
}

/// Where `value` is drawn down a lane `height` tall: [`value_at`]'s inverse.
pub fn y_of(lane: Option<MidiLane>, value: f64, height: f64) -> f64 {
    let (low, high) = range(lane);
    (1.0 - (value.clamp(low, high) - low) / (high - low)) * height
}

/// What a lane is drawn from and to: velocity (no lane) 1 to 127, pitch
/// bend −8192 to 8191, a note's own tuning an octave either way, its other
/// dimensions as much as each holds, the rest 0 to 127.
pub fn range(lane: Option<MidiLane>) -> (f64, f64) {
    match lane {
        None => (1.0, 127.0),
        Some(MidiLane::Channel { what: Lane::PitchBend, .. }) => (-8192.0, 8191.0),
        Some(MidiLane::Channel { .. }) => (0.0, 127.0),
        Some(MidiLane::Notes {
            dimension: Dimension::Tuning,
        }) => (-12.0, 12.0),
        Some(MidiLane::Notes { dimension }) => {
            let range = dimension.range();
            (*range.start(), *range.end())
        }
    }
}

/// A dimension, as a lane of it is called.
fn dimension_name(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::Volume => "Note volume",
        Dimension::Pan => "Note pan",
        Dimension::Tuning => "Note bend",
        Dimension::Vibrato => "Note vibrato",
        Dimension::Expression => "Note swell",
        Dimension::Brightness => "Note tone",
        Dimension::Pressure => "Note press",
    }
}

/// A lane's name, as its chooser and its gutter say.
pub fn lane_name(lane: MidiLane) -> String {
    let (channel, what) = match lane {
        MidiLane::Notes { dimension } => return dimension_name(dimension).to_owned(),
        MidiLane::Channel { channel, what } => (channel, what),
    };
    let name = match what {
        Lane::Controller(number) => format!("CC {number}"),
        Lane::PitchBend => "Pitch bend".to_owned(),
        Lane::Program => "Program".to_owned(),
        Lane::ChannelPressure => "Pressure".to_owned(),
        Lane::PolyPressure(note) => format!("Poly {note}"),
    };
    if channel == 0 {
        name
    } else {
        format!("{name} · ch {}", channel + 1)
    }
}

/// What the usual controllers do.
const USUAL: [(u8, &str); 6] = [
    (1, "Modulation"),
    (2, "Breath"),
    (7, "Volume"),
    (10, "Pan"),
    (11, "Expression"),
    (64, "Sustain"),
];

/// A lane as the chooser offers it: a usual controller by what it does.
pub fn offer_name(lane: MidiLane) -> String {
    match lane {
        MidiLane::Channel {
            what: Lane::Controller(number),
            ..
        } => match USUAL.iter().find(|(usual, _)| *usual == number) {
            Some((_, does)) => lane_name(lane).replacen("CC ", &format!("{does} "), 1),
            None => lane_name(lane),
        },
        _ => lane_name(lane),
    }
}

/// Every lane the chooser offers: those the item has events in, the usual
/// controllers, `controller`, the bend, the pressures and the program on
/// the selected notes' channel, and each dimension of a note's own.
pub fn offered(content: &MidiItem, selection: &BTreeSet<NoteId>, shown: &[ShownLane], controller: u8) -> Vec<MidiLane> {
    let first = selection.iter().find_map(|id| content.notes.get(id));
    let channel = first.map_or(0, |note| note.channel);
    let on = |what: Lane| MidiLane::Channel { channel, what };
    let usual = USUAL.iter().map(|(number, _)| Lane::Controller(*number));
    let rest = [Lane::Controller(controller), Lane::PitchBend, Lane::ChannelPressure];
    let key = first.map(|note| Lane::PolyPressure(note.pitch));
    let mut offers: Vec<MidiLane> = usual.chain(rest).chain(key).chain([Lane::Program]).map(on).collect();
    offers.extend(Dimension::ALL.map(|dimension| MidiLane::Notes { dimension }));
    let there = lanes(content)
        .into_iter()
        .map(|(channel, what)| MidiLane::Channel { channel, what });
    for lane in there.chain(shown.iter().map(|shown| shown.lane)) {
        if !offers.contains(&lane) {
            offers.push(lane);
        }
    }
    offers
}

/// Every lane the item's events have, by channel then kind.
pub fn lanes(content: &MidiItem) -> Vec<(u8, Lane)> {
    let mut found: Vec<(u8, Lane)> = Vec::new();
    for event in content.events.values() {
        if let Body::Channel { channel, message, .. } = &event.body {
            let lane = (*channel, message.lane());
            if !found.contains(&lane) {
                found.push(lane);
            }
        }
    }
    let order = |lane: &Lane| match *lane {
        Lane::Controller(number) => (0, i32::from(number)),
        Lane::PitchBend => (1, 0),
        Lane::ChannelPressure => (2, 0),
        Lane::PolyPressure(note) => (3, i32::from(note)),
        Lane::Program => (4, 0),
    };
    found.sort_by_key(|(channel, lane)| (*channel, order(lane)));
    found
}

/// A lane's point: where, how much, how it goes to the next, and whose
/// (a note's own expression).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub id: EventId,
    pub at: i64,
    pub value: f64,
    pub shape: CurveShape,
    pub note: Option<NoteId>,
}

/// A lane's points in time order. Of the notes' own expression, those of
/// `notes`, or of every note while that's empty.
pub fn points(content: &MidiItem, lane: MidiLane, notes: &BTreeSet<NoteId>) -> Vec<Point> {
    let mut points: Vec<Point> = content
        .events
        .iter()
        .filter_map(|(id, event)| {
            let (value, shape, note) = match (&event.body, lane) {
                (Body::Channel { channel, message, shape }, MidiLane::Channel { channel: on, what })
                    if *channel == on && message.lane() == what =>
                {
                    (f64::from(message.value()), *shape, None)
                }
                (Body::Expression { note, dimension, value }, MidiLane::Notes { dimension: of })
                    if *dimension == of && (notes.is_empty() || notes.contains(note)) =>
                {
                    (*value, CurveShape::Square, Some(*note))
                }
                _ => return None,
            };
            Some(Point {
                id: *id,
                at: event.at,
                value,
                shape,
                note,
            })
        })
        .collect();
    points.sort_by_key(|point| (point.at, point.id));
    points
}

/// What's drawn between a lane's points: from a tick to a tick, from a
/// value to a value; the last held to its note's end (`None`: for good).
pub type Piece = (f64, Option<f64>, f64, f64);

/// How many straight pieces a bent segment is drawn with.
const PIECES: u32 = 16;

/// The lines through `points`, which [`points`] gave.
pub fn pieces(content: &MidiItem, points: &[Point]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for (n, point) in points.iter().enumerate() {
        let next = points[n + 1..].iter().find(|next| next.note == point.note);
        let from = point.at as f64;
        let Some(next) = next else {
            let end = point.note.and_then(|note| content.notes.get(&note)).map(|note| note.end() as f64);
            pieces.push((from, end, point.value, point.value));
            continue;
        };
        let (span, by) = (next.at as f64 - from, next.value - point.value);
        let bends = match point.shape {
            CurveShape::Square => 0,
            _ if by == 0.0 => 1,
            CurveShape::Linear => 1,
            _ => PIECES,
        };
        if bends == 0 {
            pieces.push((from, Some(next.at as f64), point.value, point.value));
        }
        let at = |k: u32| f64::from(k) / f64::from(bends.max(1));
        for k in 0..bends {
            let (a, b) = (at(k), at(k + 1));
            pieces.push((
                from + span * a,
                Some(from + span * b),
                point.value + by * point.shape.ease(a),
                point.value + by * point.shape.ease(b),
            ));
        }
    }
    pieces
}

/// The point at `x`, `y` in `shown`, within [`NEAR_PX`].
pub fn point_at(content: &MidiItem, shown: &ShownLane, notes: &BTreeSet<NoteId>, camera: &Camera, (x, y): (f64, f64)) -> Option<Point> {
    points(content, shown.lane, notes)
        .into_iter()
        .map(|point| {
            let far = (camera.x_of(point.at as f64) - x).hypot(y_of(Some(shown.lane), point.value, shown.height) - y);
            (point, far)
        })
        .filter(|(_, far)| *far <= NEAR_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(point, _)| point)
}

/// The note whose expression is drawn at `tick`: one sounding there, a
/// selected one first, then the last to start.
pub fn note_at(content: &MidiItem, selection: &BTreeSet<NoteId>, tick: i64) -> Option<NoteId> {
    content
        .notes
        .iter()
        .filter(|(_, note)| (note.start..note.end()).contains(&tick))
        .max_by_key(|(id, note)| (selection.contains(id), note.start, **id))
        .map(|(id, _)| *id)
}

/// The stem at `x` in the velocity lane: a note starting within
/// [`NEAR_PX`], a selected one first (a chord's stems are one line).
pub fn stem_at(content: &MidiItem, camera: &Camera, x: f64, selection: &BTreeSet<NoteId>) -> Option<NoteId> {
    content
        .notes
        .iter()
        .map(|(id, note)| (*id, (camera.x_of(note.start as f64) - x).abs()))
        .filter(|(_, far)| *far <= NEAR_PX)
        .min_by(|a, b| {
            (!selection.contains(&a.0), a.1)
                .partial_cmp(&(!selection.contains(&b.0), b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(id, _)| id)
}

/// What a press on a stem takes hold of: that note, or every selected
/// note when it's one of them.
pub fn press_stem(content: &MidiItem, note: NoteId, selection: &BTreeSet<NoteId>) -> Option<Grab> {
    let base = content.notes.get(&note)?.velocity;
    let notes = if selection.contains(&note) {
        selection.iter().copied().filter(|id| content.notes.contains_key(id)).collect()
    } else {
        vec![note]
    };
    Some(Grab::Velocity { notes, base })
}
