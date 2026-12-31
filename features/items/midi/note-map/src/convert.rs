//! Notes written for one map, rewritten for another: each note is on a row
//! of the first, the row plays a [`Row::part`], and the second's row that
//! plays it is where the note goes. A part the second lacks goes to the
//! nearest it has, by the [`Parts`] both are written in.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, NewEvent, NoteId, NotePitch};

use crate::{NoteMap, While};

/// The parts maps are written in: each, and the one to play where there's
/// none of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    pub nearest: BTreeMap<String, Option<String>>,
}

impl Parts {
    /// The row of `map` that plays `part`, or the nearest to it it has.
    fn row<'a>(&'a self, map: &NoteMap, part: &'a str) -> Option<usize> {
        let mut part = part;
        // As far as there are parts: a circle ends.
        for _ in 0..=self.nearest.len() {
            if let Some(at) = map.rows.iter().position(|row| !part.is_empty() && row.part == part) {
                return Some(at);
            }
            part = self.nearest.get(part)?.as_deref()?;
        }
        None
    }
}

/// Controller events that go, and those that come in their place.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Controls {
    pub remove: Vec<EventId>,
    pub add: Vec<NewEvent>,
}

/// Where a controller has to be in a range: a tick, a channel, the range.
pub type Want = (i64, u8, While);

/// The events that put each controller in the range it's wanted in, where
/// it isn't already. New ones count up from `first`.
#[must_use]
pub fn controls(content: &MidiItem, wants: impl IntoIterator<Item = Want>, first: EventId) -> Controls {
    let sent = all_sent(content);
    let mut out = Controls::default();
    let mut added: BTreeMap<(u8, u8), (i64, u8)> = BTreeMap::new();
    // One range a place: the last asked for.
    let wants: BTreeMap<(i64, u8, u8), While> = wants
        .into_iter()
        .map(|(at, channel, held)| ((at, channel, held.controller), held))
        .collect();
    for ((at, channel, controller), held) in wants {
        let lane = (channel, controller);
        let now = last(&sent, lane, at)
            .into_iter()
            .chain(added.get(&lane).copied())
            .max_by_key(|(then, _)| *then);
        let there = now.map_or(held.unsent, |(_, value)| (held.low..=held.high).contains(&value));
        if there {
            continue;
        }
        let gone = content
            .events
            .iter()
            .filter(|(_, event)| event.at == at && controller_of(event).is_some_and(|(on, which, _)| (on, which) == lane));
        out.remove.extend(gone.map(|(id, _)| *id));
        // The middle of the range: as far as it can be from the next.
        let value = held.low + (held.high - held.low) / 2;
        added.insert(lane, (at, value));
        out.add.push(NewEvent {
            id: EventId(first.0 + out.add.len() as u64),
            event: Event {
                at,
                body: Body::Channel {
                    channel,
                    message: Message::Controller { controller, value },
                    shape: CurveShape::Square,
                },
            },
        });
    }
    out
}

/// What each controller of an item was last sent, at any tick.
#[derive(Debug, Clone, Default)]
pub struct SoFar(Sent);

impl SoFar {
    #[must_use]
    pub fn of(content: &MidiItem) -> SoFar {
        SoFar(all_sent(content))
    }

    /// The last value `controller` was sent on `channel` by `at`.
    #[must_use]
    pub fn value(&self, channel: u8, controller: u8, at: i64) -> Option<u8> {
        last(&self.0, (channel, controller), at).map(|(_, value)| value)
    }
}

/// What a conversion leaves: each note's new pitch, and the controller
/// events that go with them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Converted {
    pub notes: Vec<NotePitch>,
    pub controls: Controls,
    /// Notes on no row, or whose part the other map has nothing near: left
    /// as they are.
    pub left: usize,
}

impl Converted {
    /// Whether nothing would change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.controls == Controls::default()
    }
}

/// Every controller's values in time order, by its channel and number.
type Sent = BTreeMap<(u8, u8), Vec<(i64, u8)>>;

/// What controller `event` sends: its channel, number and value.
fn controller_of(event: &Event) -> Option<(u8, u8, u8)> {
    match event.body {
        Body::Channel {
            channel,
            message: Message::Controller { controller, value },
            ..
        } => Some((channel, controller, value)),
        _ => None,
    }
}

fn all_sent(content: &MidiItem) -> Sent {
    let mut sent = Sent::new();
    for event in content.events.values() {
        if let Some((channel, controller, value)) = controller_of(event) {
            sent.entry((channel, controller)).or_default().push((event.at, value));
        }
    }
    for values in sent.values_mut() {
        values.sort_by_key(|(at, _)| *at);
    }
    sent
}

/// The last value a lane was sent by `at`, and when.
fn last(sent: &Sent, lane: (u8, u8), at: i64) -> Option<(i64, u8)> {
    let values = sent.get(&lane)?;
    values.partition_point(|(then, _)| *then <= at).checked_sub(1).map(|n| values[n])
}

/// `notes` of `content` (none: all), written for `from`, as `to` has them.
/// New events count up from `first`.
#[must_use]
pub fn converted(
    content: &MidiItem,
    notes: &BTreeSet<NoteId>,
    (from, to): (&NoteMap, &NoteMap),
    parts: &Parts,
    first: EventId,
) -> Converted {
    let mut out = Converted::default();
    let mut wants: Vec<Want> = Vec::new();
    let sent = SoFar::of(content);
    let mut in_order: Vec<_> = content
        .notes
        .iter()
        .filter(|(id, _)| notes.is_empty() || notes.contains(id))
        .collect();
    in_order.sort_by_key(|(id, note)| (note.start, note.pitch, **id));
    let whole = in_order.len() == content.notes.len();
    for (id, note) in in_order {
        let row = from.row_of(note.pitch, note.channel, |controller| {
            sent.value(note.channel, controller, note.start)
        });
        let part = row.map(|row| from.rows[row].part.as_str());
        let Some(target) = part.and_then(|part| parts.row(to, part)) else {
            out.left += 1;
            continue;
        };
        let target = &to.rows[target];
        wants.extend(target.held.map(|held| (note.start, note.channel, held)));
        let channel = target.channel.filter(|channel| *channel != note.channel);
        if target.pitch != note.pitch || channel.is_some() {
            out.notes.push(NotePitch {
                note: *id,
                pitch: target.pitch,
                channel,
            });
        }
    }
    out.controls = controls(content, wants, first);
    // A controller only the first map reads says nothing in the second.
    let reads = |map: &NoteMap, controller: u8| {
        map.rows
            .iter()
            .any(|row| row.held.is_some_and(|held| held.controller == controller))
    };
    if whole && out.left == 0 {
        let gone = content
            .events
            .iter()
            .filter(|(_, event)| controller_of(event).is_some_and(|(_, controller, _)| reads(from, controller) && !reads(to, controller)));
        out.controls.remove.extend(gone.map(|(id, _)| *id));
    }
    out
}

/// `content` as its instrument is sent it, each note at the pitch its row
/// [plays](crate::Row::plays); none when every row plays its own.
#[must_use]
pub fn played(map: &NoteMap, content: &MidiItem) -> Option<MidiItem> {
    if map.rows.iter().all(|row| row.plays.is_none()) {
        return None;
    }
    let sent = SoFar::of(content);
    let mut out = content.clone();
    for note in out.notes.values_mut() {
        let row = map.row_of(note.pitch, note.channel, |controller| {
            sent.value(note.channel, controller, note.start)
        });
        if let Some(pitch) = row.and_then(|row| map.rows[row].plays) {
            note.pitch = pitch;
        }
    }
    Some(out)
}
