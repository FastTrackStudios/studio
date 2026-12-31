//! MIDI recorded into an item that's there: what's played beside its notes,
//! or in place of them.

use std::collections::BTreeSet;

use comping::{Choice, Comping};
use item::{Item, ItemId};
use midi_item::{Body, EventId, Lane, MidiItem, MidiItemAction, NewEvent, NewNote, NoteId, Target};
use recording::MidiMerge;

/// The item of `on_track` a pass from `at` goes into: a MIDI item sounding
/// there, unlocked, in what plays. Of several, the one that starts last.
pub(crate) fn target<'a>(on_track: &'a [Item], comping: &Comping, at: f64) -> Option<&'a Item> {
    let plays = |item: &Item| {
        let Some(lane) = item.lane else { return true };
        match comping.active() {
            None => true,
            Some(Choice::Lane(chosen)) => chosen == lane,
            Some(Choice::Comp(_)) => comping
                .segments()
                .iter()
                .any(|segment| segment.lane == lane && (segment.start..segment.end).contains(&at)),
        }
    };
    on_track
        .iter()
        .filter(|item| item.kind == midi_item::KIND && !item.locked && !item.muted && item.ruler != timebase::Ruler::Time)
        .filter(|item| item.position <= at + 1e-6 && at < item.position + item.length - 1e-6 && plays(item))
        .max_by(|a, b| a.position.total_cmp(&b.position))
}

/// The spans `how` clears, in order and apart: all of what was recorded, or
/// where something was played in it.
fn cleared(how: MidiMerge, played: &MidiItem, (from, to): (i64, i64)) -> Vec<(i64, i64)> {
    match how {
        MidiMerge::NewTake | MidiMerge::Overdub => Vec::new(),
        MidiMerge::Replace => vec![(from, to)],
        MidiMerge::TouchReplace => {
            let mut held: Vec<(i64, i64)> = played.notes.values().map(|note| (note.start, note.end())).collect();
            held.sort_unstable();
            let mut spans: Vec<(i64, i64)> = Vec::new();
            for (start, end) in held {
                match spans.last_mut() {
                    Some(last) if start <= last.1 => last.1 = last.1.max(end),
                    _ => spans.push((start, end)),
                }
            }
            spans
        }
    }
}

/// `played` into `content` of item `id`, recorded over the ticks `span`, as
/// edits of it in order.
pub(crate) fn merged(content: &MidiItem, id: ItemId, played: &MidiItem, span: (i64, i64), how: MidiMerge) -> Vec<MidiItemAction> {
    let mut edits = Vec::new();
    let spans = cleared(how, played, span);
    let (mut gone, mut cut) = (Vec::new(), Vec::new());
    for (note_id, note) in &content.notes {
        if spans.iter().any(|(from, to)| (*from..*to).contains(&note.start)) {
            gone.push(*note_id);
        } else if let Some((from, _)) = spans.iter().find(|(from, _)| (note.start + 1..note.end()).contains(from)) {
            cut.push(MidiItemAction::ResizeNote {
                id,
                note: *note_id,
                start: note.start,
                length: from - note.start,
            });
        }
    }
    if !gone.is_empty() {
        edits.push(MidiItemAction::RemoveNotes {
            id,
            notes: Target::Notes(gone),
        });
    }
    edits.extend(cut);
    // A pedal or a wheel moved replaces what it did there before.
    let moved: BTreeSet<(u8, String)> = played.events.values().filter_map(|event| lane(&event.body)).collect();
    let events: Vec<EventId> = content
        .events
        .iter()
        .filter(|(_, event)| {
            !spans.is_empty() && (span.0..span.1).contains(&event.at) && lane(&event.body).is_some_and(|lane| moved.contains(&lane))
        })
        .map(|(event, _)| *event)
        .collect();
    if !events.is_empty() {
        edits.push(MidiItemAction::RemoveEvents { id, events });
    }
    let next = content.notes.keys().last().map_or(0, |last| last.0 + 1);
    let numbered = |note: NoteId| NoteId(next + note.0);
    if !played.notes.is_empty() {
        edits.push(MidiItemAction::AddNotes {
            id,
            notes: played
                .notes
                .iter()
                .map(|(note, value)| NewNote {
                    id: numbered(*note),
                    note: *value,
                })
                .collect(),
        });
    }
    let next = content.events.keys().last().map_or(0, |last| last.0 + 1);
    if !played.events.is_empty() {
        let new = |(event, value): (&EventId, &midi_item::Event)| NewEvent {
            id: EventId(next + event.0),
            event: value.clone(),
        };
        edits.push(MidiItemAction::AddEvents {
            id,
            events: played.events.iter().map(new).collect(),
        });
    }
    for (note, list) in &played.notation {
        edits.extend(list.iter().map(|notation| MidiItemAction::AddNoteNotation {
            id,
            note: numbered(*note),
            notation: notation.clone(),
        }));
    }
    edits
}

/// A channel message's lane, to tell apart.
fn lane(body: &Body) -> Option<(u8, String)> {
    match body {
        Body::Channel { channel, message, .. } => {
            let lane: Lane = message.lane();
            Some((*channel, format!("{lane:?}")))
        }
        _ => None,
    }
}
