//! The lanes under the roll: velocity (a stem per note), and a lane for
//! each controller or pitch bend the item's events have.

use std::collections::BTreeSet;

use midi_item::{Body, EventId, Lane, MidiItem, NoteId};

use super::camera::Camera;
use super::gesture::{Grab, NEAR_PX};

/// A value at `y` pixels down a lane `height` tall: the top is the most it
/// holds, the bottom the least.
pub fn value_at(lane: Option<Lane>, y: f64, height: f64) -> i32 {
    let (low, high) = range(lane);
    let up = 1.0 - (y / height.max(1.0)).clamp(0.0, 1.0);
    (f64::from(low) + up * f64::from(high - low)).round() as i32
}

/// Where `value` is drawn down a lane `height` tall: [`value_at`]'s inverse.
pub fn y_of(lane: Option<Lane>, value: i32, height: f64) -> f64 {
    let (low, high) = range(lane);
    (1.0 - f64::from(value - low) / f64::from((high - low).max(1))) * height
}

/// What a lane holds, least to most: velocity (no lane) 1 to 127, pitch
/// bend −8192 to 8191, the rest 0 to 127.
pub fn range(lane: Option<Lane>) -> (i32, i32) {
    match lane {
        None => (1, 127),
        Some(Lane::PitchBend) => (-8192, 8191),
        Some(Lane::Controller(_) | Lane::Program | Lane::ChannelPressure | Lane::PolyPressure(_)) => (0, 127),
    }
}

/// A lane's name, as its chooser and its gutter say.
pub fn lane_name(channel: u8, lane: Lane) -> String {
    let name = match lane {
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

/// A lane's points in time order: id, tick, value.
pub fn points(content: &MidiItem, channel: u8, lane: Lane) -> Vec<(EventId, i64, i32)> {
    let mut points: Vec<_> = content
        .events
        .iter()
        .filter_map(|(id, event)| match &event.body {
            Body::Channel { channel: on, message, .. } if *on == channel && message.lane() == lane => {
                Some((*id, event.at, message.value()))
            }
            _ => None,
        })
        .collect();
    points.sort_by_key(|(id, at, _)| (*at, *id));
    points
}

/// The point at `x`, `y` in a lane `height` tall, within [`NEAR_PX`].
pub fn point_at(content: &MidiItem, channel: u8, lane: Lane, camera: &Camera, x: f64, y: f64, height: f64) -> Option<EventId> {
    points(content, channel, lane)
        .into_iter()
        .map(|(id, at, value)| (id, (camera.x_of(at as f64) - x).hypot(y_of(Some(lane), value, height) - y)))
        .filter(|(_, far)| *far <= NEAR_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// What a press in a controller lane takes hold of: a point, or the lane
/// to add one to.
pub fn press_lane(content: &MidiItem, channel: u8, lane: Lane, camera: &Camera, x: f64, y: f64, height: f64) -> Grab {
    match point_at(content, channel, lane, camera, x, y, height).and_then(|id| content.events.get(&id).map(|event| (id, event))) {
        Some((event, found)) => {
            let value = match &found.body {
                Body::Channel { message, .. } => message.value(),
                _ => 0,
            };
            Grab::Point {
                event,
                from: camera.ticks_at(x).round() as i64,
                at: found.at,
                value,
            }
        }
        None => Grab::NewPoint { channel, lane },
    }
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
