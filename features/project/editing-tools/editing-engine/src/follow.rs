//! Notes written from a group's hits, kept with them: an edit that moves,
//! copies, finds or takes away a hit does the same to its note, so a drum's
//! samples and a gate keyed by notes play where the drum does.
//!
//! A note is moved, not written again: a velocity turned by hand stays, a
//! note deleted by hand stays away, and one added by hand is left alone.

use std::collections::{BTreeMap, BTreeSet};

use editing::{EditGroup, EditOutcome, Event, RequestError, Song};
use event_dsp::key_from_events as key;
use event_dsp::notes::{events_to_notes, has_note};
use item::{Item, ItemAction, KindValue};
use midi_item::{Body, MidiItem, Note, NoteId};

use crate::written::ON_THE_EVENT;

/// Says on a MIDI item which edit group's hits it was written from.
pub(crate) const WRITTEN_FROM: &str = "written_from";

/// Whether `item`'s beats are the song's, as it was written: one that was
/// moved or cut since isn't written into.
pub(crate) fn is_in_place(item: &Item) -> bool {
    (item.position, item.offset, item.rate) == (0.0, 0.0, 1.0) && item.ruler == timebase::Ruler::Project
}

/// Whether `item` was written from `group`'s hits.
pub(crate) fn is_written_from(group: &EditGroup, item: &Item) -> bool {
    item.data.get(WRITTEN_FROM) == Some(&KindValue::Number(group.id.0 as f64))
}

/// `content` put in `item`, which held `was`: longer when a note new or
/// moved ends after it, and what was cut off it before stays unheard.
pub(crate) fn put_back(song: &Song, item: &Item, was: &MidiItem, mut content: MidiItem) -> Vec<ItemAction> {
    let id = item.id;
    let cut = ticks(song, item.end());
    let as_it_was = |id: &NoteId, note: &Note| was.notes.get(id) == Some(note);
    let changed = content.notes.iter().filter(|(id, note)| !as_it_was(id, note));
    let last = changed.map(|(_, note)| note.end()).max().unwrap_or(0);
    let mut longer = Vec::new();
    if last > cut {
        let unheard = |(id, note): (&NoteId, &Note)| (note.start >= cut && as_it_was(id, note)).then_some(*id);
        let gone: Vec<NoteId> = content.notes.iter().filter_map(unheard).collect();
        for id in gone {
            remove(&mut content, id);
        }
        content
            .events
            .retain(|id, event| event.at < cut || was.events.get(id) != Some(event));
        let end = song
            .tempo
            .seconds_at(time::Beats(last as f64 / midi_item::TICKS_PER_QUARTER as f64))
            .0
            + 1.0;
        let lock = |locked| ItemAction::SetItemLock { id, locked };
        longer.extend(item.locked.then(|| lock(false)));
        longer.push(ItemAction::TrimItem { id, start: 0.0, end });
        longer.extend(item.locked.then(|| lock(true)));
    }
    let data = content.write_into(&item.data);
    [ItemAction::SetItemData { id, data }].into_iter().chain(longer).collect()
}

/// A hit where it was recorded, whatever its id: its class, its take, and
/// the time to a tenth of a millisecond.
type Stroke = (String, String, i64);

/// A hit, and where it was and is heard, in order.
struct Went<'a> {
    event: &'a Event,
    pitch: u8,
    from: Vec<f64>,
    to: Vec<f64>,
}

fn heard<'a>(song: &Song, group: &'a EditGroup) -> BTreeMap<Stroke, (&'a Event, Vec<f64>)> {
    let playing = song.playing(group);
    let mut out: BTreeMap<Stroke, (&Event, Vec<f64>)> = BTreeMap::new();
    for event in group.events.iter().filter(|event| has_note(event)) {
        let stroke = (event.class.0.clone(), event.take.0.clone(), (event.at * 10_000.0).round() as i64);
        out.entry(stroke).or_insert((event, Vec::new())).1.extend(playing.heard(event));
    }
    out
}

/// What `outcome` comes to for the notes written from `group`'s hits
/// before it.
///
/// # Errors
///
/// An action of `outcome` the song refuses.
pub(crate) fn follow(song: &Song, group: &EditGroup, outcome: &EditOutcome) -> Result<Vec<ItemAction>, RequestError> {
    // One on a kit's lanes is cut with the kit.
    let on_lanes = |item: &Item| item.lane.is_some() && group.tracks.iter().any(|mic| mic.track == item.track);
    let written: Vec<(&Item, MidiItem)> = song
        .items
        .all()
        .iter()
        .filter(|item| is_written_from(group, item) && is_in_place(item) && !on_lanes(item))
        .filter_map(|item| Some((item, MidiItem::of(item)?)))
        .collect();
    if written.is_empty() || outcome.is_empty() {
        return Ok(Vec::new());
    }
    let next = song.after(outcome)?;
    let later = next.group(group.id)?;
    let (before, after) = (heard(song, group), heard(&next, later));
    let strokes: BTreeSet<&Stroke> = before.keys().chain(after.keys()).collect();
    let went: Vec<Went<'_>> = strokes
        .into_iter()
        .filter_map(|stroke| {
            let (was, is) = (before.get(stroke), after.get(stroke));
            let event = is.or(was)?.0;
            let places = |of: Option<&(&Event, Vec<f64>)>| of.map_or_else(Vec::new, |(_, places)| places.clone());
            Some(Went {
                event,
                pitch: group.note_of(&event.class)?.min(127),
                from: places(was),
                to: places(is),
            })
        })
        .filter(|went| went.from != went.to)
        .collect();
    if went.is_empty() {
        return Ok(Vec::new());
    }
    // The velocities of those heard for the first time.
    let playing = next.playing(later);
    let mut out = Vec::new();
    for (item, mut content) in written.into_iter().filter(|(item, _)| next.items.get(item.id) == Some(*item)) {
        let as_written = events_to_notes(
            &later.events,
            item.track,
            |class| group.note_of(class),
            |event| playing.heard(event),
        );
        let velocities: BTreeMap<(u8, i64), u8> = as_written.iter().map(|n| ((n.pitch.min(127), micros(n.at)), n.velocity)).collect();
        let was = content.clone();
        let is_key = group.tracks.iter().any(|mic| mic.key && mic.track == item.track);
        take_along(song, &mut content, &went, is_key, &velocities);
        if content.notes == was.notes {
            continue;
        }
        out.extend(put_back(song, item, &was, content));
    }
    Ok(out)
}

fn micros(at: f64) -> i64 {
    (at * 1e6).round() as i64
}

/// A place in the song as an item written from its start has it.
pub(crate) fn ticks(song: &Song, at: f64) -> i64 {
    (song.tempo.beats_at(time::Seconds(at)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64
}

fn take_along(song: &Song, content: &mut MidiItem, went: &[Went<'_>], is_key: bool, velocities: &BTreeMap<(u8, i64), u8>) {
    let pitches: BTreeSet<u8> = content.notes.values().map(|note| note.pitch).collect();
    let mut by_place: BTreeMap<(u8, i64), Vec<NoteId>> = BTreeMap::new();
    for (id, note) in &content.notes {
        by_place.entry((note.pitch, note.start)).or_default().push(*id);
    }
    // Whose note each is, before any is moved.
    let mut note_at = |pitch: u8, at: f64| -> Option<NoteId> {
        let (from, on, to) = (ticks(song, at - ON_THE_EVENT), ticks(song, at), ticks(song, at + ON_THE_EVENT));
        let there = by_place.range((pitch, from)..=(pitch, to)).filter(|(_, ids)| !ids.is_empty());
        let nearest = *there.min_by_key(|((_, start), _)| (start - on).abs())?.0;
        by_place.get_mut(&nearest)?.pop()
    };
    let notes: Vec<Vec<Option<NoteId>>> = went
        .iter()
        .map(|went| went.from.iter().map(|at| note_at(went.pitch, *at)).collect())
        .collect();
    let mut next = content.notes.keys().map(|id| id.0 + 1).max().unwrap_or(0);
    let mut add = |content: &mut MidiItem, note: Note| {
        content.notes.insert(NoteId(next), note);
        next += 1;
    };
    for (went, notes) in went.iter().zip(notes) {
        let like = notes.iter().flatten().next().and_then(|id| content.notes.get(id)).copied();
        for (n, at) in went.to.iter().enumerate() {
            let start = ticks(song, *at).max(0);
            match (notes.get(n), like) {
                (Some(Some(id)), _) => shift(content, *id, start),
                // Taken away by hand.
                (Some(None), _) => {}
                // A bar copied, its hit's note with it.
                (None, Some(like)) => add(content, Note { start, ..like }),
                (None, None) if went.from.is_empty() && pitches.contains(&went.pitch) => {
                    let length = |seconds: f64| (ticks(song, at + seconds) - start).max(1);
                    if !is_key {
                        let velocity = velocities.get(&(went.pitch, micros(*at))).copied().unwrap_or(100);
                        add(content, Note::new(start, length(event_dsp::notes::NOTE_SECS), went.pitch, velocity));
                    } else if key::is_sure(went.event) {
                        add(
                            content,
                            Note::new(start, length(key::CLICK_SECS), went.pitch, key::click_velocity()),
                        );
                    }
                }
                (None, None) => {}
            }
        }
        for id in notes.into_iter().skip(went.to.len()).flatten() {
            remove(content, id);
        }
    }
}

/// Note `id` starting at `start`, its expression with it.
fn shift(content: &mut MidiItem, id: NoteId, start: i64) {
    let Some(note) = content.notes.get_mut(&id) else { return };
    let by = start - note.start;
    note.start = start;
    for event in content.events.values_mut() {
        if matches!(event.body, Body::Expression { note, .. } if note == id) {
            event.at = (event.at + by).max(0);
        }
    }
}

fn remove(content: &mut MidiItem, id: NoteId) {
    content.notes.remove(&id);
    content.notation.remove(&id);
    content
        .events
        .retain(|_, event| !matches!(event.body, Body::Expression { note, .. } if note == id));
}
