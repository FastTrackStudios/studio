//! Notes written from a group's hits, kept with them: an edit that moves,
//! copies, finds or takes away a hit does the same to its note, so a drum's
//! samples and a gate keyed by notes play where the drum does.
//!
//! A note is moved, not written again: a velocity turned by hand stays, a
//! note deleted by hand stays away, and one added by hand is left alone.
//!
//! An item of them that was moved or cut since (bars put in before it, the
//! song split) is counted from where it is: what is heard of it follows.

use std::collections::{BTreeMap, BTreeSet};

use editing::{EditGroup, Event, Song};
use event_dsp::key_from_events as key;
use event_dsp::notes::{events_to_notes, has_note};
use item::{Item, ItemAction, KindData, KindValue};
use midi_item::{Body, MidiItem, Note, NoteId};

use crate::written::ON_THE_EVENT;

/// Says on a MIDI item which edit group's hits it was written from.
pub(crate) const WRITTEN_FROM: &str = "written_from";
/// Says on it which pitches are the hits', a hand's own notes aside.
const WRITTEN_PITCHES: &str = "written_pitches";
/// A note pushed or pulled no more than this from its hit is still its
/// hit's, seconds: as near as two hits found are one.
const NUDGED: f64 = 0.010;

/// Whether `item`'s beats are the song's, as it was written: one that was
/// moved or cut since isn't written into, though its notes go with their
/// hits.
pub(crate) fn is_in_place(item: &Item) -> bool {
    (item.position, item.offset, item.rate) == (0.0, 0.0, 1.0) && item.ruler == timebase::Ruler::Project
}

/// Whether `item` was written from `group`'s hits.
pub(crate) fn is_written_from(group: &EditGroup, item: &Item) -> bool {
    item.data.get(WRITTEN_FROM) == Some(&KindValue::Number(group.id.0 as f64))
}

/// The pitches of the hits written in `item`, which holds `content`.
pub(crate) fn pitches_in(item: &Item, content: &MidiItem) -> BTreeSet<u8> {
    match item.data.get(WRITTEN_PITCHES) {
        Some(KindValue::Text(pitches)) => pitches.split(' ').filter_map(|pitch| pitch.parse().ok()).collect(),
        _ => content.notes.values().map(|note| note.pitch).collect(),
    }
}

/// `data` saying the hits' pitches in it are `pitches`.
pub(crate) fn with_pitches(mut data: KindData, pitches: &BTreeSet<u8>) -> KindData {
    let pitches: Vec<String> = pitches.iter().map(ToString::to_string).collect();
    data.insert(WRITTEN_PITCHES.to_owned(), KindValue::Text(pitches.join(" ")));
    data
}

/// An item's content on the song's timeline, in ticks, wherever the item is
/// and whatever was cut off it.
#[derive(Clone, Copy)]
struct Counted<'a> {
    placed: timebase::Placed,
    tempo: &'a tempo_map::TempoMap,
}

impl<'a> Counted<'a> {
    /// None for one that doesn't play in the song's beats.
    fn of(song: &'a Song, item: &Item) -> Option<Counted<'a>> {
        let in_beats = item.ruler == timebase::Ruler::Project && !item.backwards();
        in_beats.then(|| Counted {
            placed: item.placed(timebase::Timebase::Time),
            tempo: &song.tempo,
        })
    }

    /// The tick of it that plays at `at`.
    fn ticks(&self, at: f64) -> i64 {
        let beats = self
            .placed
            .content_beats_at(self.tempo, time::Seconds(at))
            .map_or(0.0, |beats| beats.0);
        (beats * midi_item::TICKS_PER_QUARTER as f64).round() as i64
    }

    fn seconds(&self, ticks: i64) -> f64 {
        let beats = time::Beats(ticks as f64 / midi_item::TICKS_PER_QUARTER as f64);
        self.placed.time_of_content_beats(self.tempo, beats).map_or(0.0, |at| at.0)
    }
}

/// `item`, which held `was`, made longer when a note of `content` that is
/// new or moved ends after it; what was cut off it before stays unheard.
pub(crate) fn lengthened(song: &Song, item: &Item, was: &MidiItem, content: &mut MidiItem) -> Vec<ItemAction> {
    let Some(counted) = Counted::of(song, item) else {
        return Vec::new();
    };
    let id = item.id;
    let cut = counted.ticks(item.end());
    let as_it_was = |id: &NoteId, note: &Note| was.notes.get(id) == Some(note);
    let changed = content.notes.iter().filter(|(id, note)| !as_it_was(id, note));
    let last = changed.map(|(_, note)| note.end()).max().unwrap_or(0);
    if last <= cut {
        return Vec::new();
    }
    let unheard = |(id, note): (&NoteId, &Note)| (note.start >= cut && as_it_was(id, note)).then_some(*id);
    let gone: Vec<NoteId> = content.notes.iter().filter_map(unheard).collect();
    for id in gone {
        remove(content, id);
    }
    content
        .events
        .retain(|id, event| event.at < cut || was.events.get(id) != Some(&*event));
    let end = counted.seconds(last) + 1.0;
    let lock = |locked| ItemAction::SetItemLock { id, locked };
    let trim = ItemAction::TrimItem {
        id,
        start: item.position,
        end,
    };
    if item.locked {
        vec![lock(false), trim, lock(true)]
    } else {
        vec![trim]
    }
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

impl Went<'_> {
    /// Each place it was with the one it is now: those that stayed first,
    /// so a copy taken out is the one that goes.
    fn pairs(&self) -> Vec<(Option<usize>, Option<f64>)> {
        let mut to = self.to.clone();
        let mut out = Vec::new();
        let mut moved = Vec::new();
        for (n, from) in self.from.iter().enumerate() {
            match to.iter().position(|to| (to - from).abs() <= ON_THE_EVENT) {
                Some(stays) => out.push((Some(n), Some(to.remove(stays)))),
                None => moved.push(n),
            }
        }
        let mut to = to.into_iter();
        out.extend(moved.into_iter().map(|n| (Some(n), to.next())));
        out.extend(to.map(|to| (None, Some(to))));
        out
    }
}

type Heard<'a> = BTreeMap<Stroke, (&'a Event, Vec<f64>)>;

fn heard<'a>(song: &Song, group: &'a EditGroup) -> Heard<'a> {
    let playing = song.playing(group);
    let mut out = Heard::new();
    for event in group.events.iter().filter(|event| has_note(event)) {
        let stroke = (event.class.0.clone(), event.take.0.clone(), (event.at * 10_000.0).round() as i64);
        out.entry(stroke).or_insert((event, Vec::new())).1.extend(playing.heard(event));
    }
    out
}

/// Every hit of `before` and `after`. One found again a little beside where
/// it was is the same one.
fn went<'a>(group: &EditGroup, before: &Heard<'a>, after: &Heard<'a>) -> Vec<Went<'a>> {
    let by_id: BTreeMap<&editing::EventId, &Stroke> = after.iter().map(|(stroke, (event, _))| (&event.id, stroke)).collect();
    let mut found: BTreeSet<&Stroke> = BTreeSet::new();
    let mut out = Vec::new();
    let mut add = |event: &'a Event, from: &[f64], to: &[f64]| {
        if let Some(pitch) = group.note_of(&event.class) {
            let (pitch, from, to) = (pitch.min(127), from.to_vec(), to.to_vec());
            out.push(Went { event, pitch, from, to });
        }
    };
    for (stroke, (event, from)) in before {
        let (class, take, at) = stroke;
        let near = |by: i64| (class.clone(), take.clone(), at + by);
        let free = |other: &Stroke| !before.contains_key(other) && !found.contains(other);
        let again = after
            .get_key_value(stroke)
            .or_else(|| after.range(near(-100)..=near(100)).find(|(other, _)| free(other)))
            // Its recording moved, and it with that.
            .or_else(|| {
                let other = by_id.get(&event.id)?;
                after.get_key_value(*other).filter(|(other, _)| other.0 == *class && free(other))
            });
        found.extend(again.map(|(stroke, _)| stroke));
        let (event, to) = again.map_or((*event, &[][..]), |(_, (event, to))| (*event, &to[..]));
        add(event, from, to);
    }
    for (_, (event, to)) in after.iter().filter(|(stroke, _)| !found.contains(stroke)) {
        add(event, &[], to);
    }
    out
}

/// What `next`, `song` edited, comes to for the notes written from
/// `group`'s hits before it. Notes the edit itself changed are left as it
/// has them.
#[must_use]
pub fn follow(song: &Song, next: &Song, group: &EditGroup) -> Vec<ItemAction> {
    // One on a kit's lanes is cut with the kit.
    let on_lanes = |item: &Item| item.lane.is_some() && group.tracks.iter().any(|mic| mic.track == item.track);
    let mut written: Vec<(&Item, Counted<'_>, MidiItem)> = song
        .items
        .all()
        .iter()
        .filter(|item| is_written_from(group, item) && !on_lanes(item))
        .filter_map(|item| Some((item, Counted::of(song, item)?, MidiItem::of(item)?)))
        .collect();
    let Some(later) = next.editing.group(group.id).filter(|_| !written.is_empty()) else {
        return Vec::new();
    };
    let went = went(group, &heard(song, group), &heard(next, later));
    if went.iter().all(|went| went.from == went.to) {
        return Vec::new();
    }
    written.sort_by(|(a, ..), (b, ..)| a.position.total_cmp(&b.position));
    // Where another item of them starts on a track, the one before ends.
    let starts: Vec<(track::TrackId, f64)> = written.iter().map(|(item, ..)| (item.track, item.position)).collect();
    let playing = next.playing(later);
    let mut added = BTreeSet::new();
    let mut out = Vec::new();
    for (item, counted, was) in written {
        if next.items.get(item.id) != Some(item) {
            continue;
        }
        let note_of = |class: &editing::ClassLabel| group.note_of(class);
        let as_written = events_to_notes(&later.events, item.track, note_of, |event| playing.heard(event));
        let end = counted.ticks(item.end());
        // One cut short, or split, ends where it was cut.
        let goes_on = |(track, at): &(track::TrackId, f64)| *track == item.track && *at >= item.end() - NUDGED;
        let is_cut = was.notes.values().any(|note| note.start >= end) || starts.iter().any(goes_on);
        let new = New {
            track: item.track,
            pitches: pitches_in(item, &was),
            velocities: as_written.iter().map(|n| ((n.pitch.min(127), micros(n.at)), n.velocity)).collect(),
            is_key: group.tracks.iter().any(|mic| mic.key && mic.track == item.track),
            from: counted.ticks(item.position).max(0),
            cut: is_cut.then_some(end),
        };
        let mut content = was.clone();
        take_along(counted, &mut content, &went, &new, &mut added);
        if content.notes == was.notes {
            continue;
        }
        let longer = if new.cut.is_some() {
            Vec::new()
        } else {
            lengthened(song, item, &was, &mut content)
        };
        let (id, data) = (item.id, with_pitches(content.write_into(&item.data), &new.pitches));
        out.push(ItemAction::SetItemData { id, data });
        out.extend(longer);
    }
    out
}

/// What the notes written from any group's hits come to when `song` is
/// edited to `next` by hand: a hit deleted, one marked, a slice dragged.
#[must_use]
pub fn all_follow(song: &Song, next: &Song) -> Vec<ItemAction> {
    let groups = song.editing.groups().iter();
    groups.flat_map(|group| follow(song, next, group)).collect()
}

/// Whether notes in `items` were written from any group's hits.
#[must_use]
pub fn any_written(items: &item::Items) -> bool {
    items.all().iter().any(|item| item.data.contains_key(WRITTEN_FROM))
}

fn micros(at: f64) -> i64 {
    (at * 1e6).round() as i64
}

/// A place in the song as an item written from its start has it.
pub(crate) fn ticks(song: &Song, at: f64) -> i64 {
    (song.tempo.beats_at(time::Seconds(at)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64
}

/// What a note new to an item is, and what of the item is heard.
struct New {
    track: track::TrackId,
    /// The pitches of the hits written there.
    pitches: BTreeSet<u8>,
    velocities: BTreeMap<(u8, i64), u8>,
    /// Whether they key a gate.
    is_key: bool,
    /// Where it starts in its content.
    from: i64,
    /// Where it was cut short: nothing after is its to play.
    cut: Option<i64>,
}

impl New {
    /// Whether a note at `at` is heard, of this item.
    fn plays(&self, at: i64) -> bool {
        at >= self.from && self.cut.is_none_or(|cut| at < cut)
    }
}

/// The notes added so far, on whichever item of a track: one place, one note.
type Added = BTreeSet<(track::TrackId, u8, i64)>;

/// The note of each place `went` were, or none: a hand took it away.
fn notes_of(counted: Counted<'_>, content: &MidiItem, went: &[Went<'_>], new: &New) -> Vec<Vec<Option<NoteId>>> {
    let mut by_place: BTreeMap<(u8, i64), Vec<NoteId>> = BTreeMap::new();
    for (id, note) in content.notes.iter().filter(|(_, note)| new.plays(note.start)) {
        by_place.entry((note.pitch, note.start)).or_default().push(*id);
    }
    let mut out: Vec<Vec<Option<NoteId>>> = went.iter().map(|went| vec![None; went.from.len()]).collect();
    // Those on their hits first: a nudged one's is what is left.
    for near in [ON_THE_EVENT, NUDGED] {
        for (went, notes) in went.iter().zip(&mut out) {
            for (at, note) in went.from.iter().zip(notes).filter(|(_, note)| note.is_none()) {
                let on = counted.ticks(*at);
                let there = (went.pitch, counted.ticks(at - near))..=(went.pitch, counted.ticks(at + near));
                let nearest = by_place.range(there).min_by_key(|((_, start), _)| (start - on).abs());
                let Some(place) = nearest.map(|(place, _)| *place) else {
                    continue;
                };
                *note = by_place.get_mut(&place).and_then(Vec::pop);
                if by_place.get(&place).is_some_and(Vec::is_empty) {
                    by_place.remove(&place);
                }
            }
        }
    }
    out
}

fn take_along(counted: Counted<'_>, content: &mut MidiItem, went: &[Went<'_>], new: &New, added: &mut Added) {
    let notes = notes_of(counted, content, went, new);
    let mut next = content.notes.keys().map(|id| id.0 + 1).max().unwrap_or(0);
    let mut add = |content: &mut MidiItem, note: Note, at: f64| {
        if new.plays(note.start) && added.insert((new.track, note.pitch, micros(at))) {
            content.notes.insert(NoteId(next), note);
            next += 1;
        }
    };
    for (went, notes) in went.iter().zip(notes).filter(|(went, _)| went.from != went.to) {
        // How far a hand has it from its hit goes along too.
        let beside = |n: usize| Some((went.from.get(n)?, content.notes.get(&(*notes.get(n)?)?)?));
        let like = (0..notes.len())
            .find_map(beside)
            .map(|(at, note)| (note.start - counted.ticks(*at), *note));
        for (from, to) in went.pairs() {
            let note = from.and_then(|n| notes[n]);
            match (from, to) {
                (Some(n), Some(to)) => {
                    if let Some(id) = note {
                        shift(content, id, counted.ticks(to) - counted.ticks(went.from[n]), new);
                    }
                }
                (Some(_), None) => {
                    if let Some(id) = note {
                        remove(content, id);
                    }
                }
                (None, Some(to)) => {
                    let start = counted.ticks(to).max(0);
                    let lasting = |pitch: u8, seconds: f64, velocity: u8| {
                        let length = (counted.ticks(to + seconds) - start).max(1);
                        Note::new(start, length, pitch, velocity)
                    };
                    if let Some((beside, note)) = like {
                        // A bar copied, its hit's note with it.
                        let start = (start + beside).max(0);
                        add(content, Note { start, ..note }, to);
                    } else if !went.from.is_empty() || !new.pitches.contains(&went.pitch) {
                        // Taken away by hand, or never written here.
                    } else if !new.is_key {
                        let velocity = new.velocities.get(&(went.pitch, micros(to))).copied().unwrap_or(100);
                        add(content, lasting(went.pitch, event_dsp::notes::NOTE_SECS, velocity), to);
                    } else if key::is_sure(went.event) {
                        add(content, lasting(went.pitch, key::CLICK_SECS, key::click_velocity()), to);
                    }
                }
                (None, None) => {}
            }
        }
    }
}

/// Note `id` put `by` ticks later, where it is still heard, its expression
/// with it.
fn shift(content: &mut MidiItem, id: NoteId, by: i64, new: &New) {
    let Some(note) = content.notes.get_mut(&id) else { return };
    let start = (note.start + by).min(new.cut.map_or(i64::MAX, |cut| cut - 1)).max(new.from);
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

#[cfg(test)]
mod tests {
    use editing::{ClassLabel, EventId};

    use super::*;

    #[test]
    fn a_copy_taken_out_takes_its_own_note_not_the_one_that_stays() {
        let event = Event::new(EventId::new("Kick@1"), ClassLabel::new("Kick"), 1.0);
        let pairs = |from: &[f64], to: &[f64]| {
            let (from, to) = (from.to_vec(), to.to_vec());
            let event = &event;
            Went {
                event,
                pitch: 36,
                from,
                to,
            }
            .pairs()
        };
        assert_eq!(pairs(&[1.0, 5.0], &[5.0]), [(Some(1), Some(5.0)), (Some(0), None)]);
        assert_eq!(pairs(&[1.0], &[1.0, 5.0]), [(Some(0), Some(1.0)), (None, Some(5.0))]);
        assert_eq!(pairs(&[1.0, 5.0], &[1.02, 5.02]), [(Some(0), Some(1.02)), (Some(1), Some(5.02))]);
        assert_eq!(pairs(&[], &[2.0]), [(None, Some(2.0))]);
    }
}
