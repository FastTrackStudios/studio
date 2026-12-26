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
    lengthened_until(song, item, was, content, None)
}

fn lengthened_until(song: &Song, item: &Item, was: &MidiItem, content: &mut MidiItem, until: Option<f64>) -> Vec<ItemAction> {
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
    let end = (counted.seconds(last) + 1.0).min(until.unwrap_or(f64::INFINITY));
    if end <= item.end() {
        return Vec::new();
    }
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

/// One item of written notes, and what it comes to.
struct Page<'a> {
    item: &'a Item,
    before: Counted<'a>,
    heard: std::ops::Range<i64>,
    counted: Counted<'a>,
    until: Option<f64>,
    was: MidiItem,
    content: MidiItem,
    /// The pitches of the hits written there.
    pitches: BTreeSet<u8>,
    /// Where it starts in its content.
    from: i64,
    /// Where it was cut short: nothing after is its to play.
    cut: Option<i64>,
}

impl Page<'_> {
    /// Whether what plays at `at` s is this one's to hold.
    fn holds(&self, at: f64) -> bool {
        self.plays(self.counted.ticks(at))
    }

    fn plays(&self, at: i64) -> bool {
        at >= self.from && self.cut.is_none_or(|cut| at < cut)
    }

    /// Note `id` put at `start`, where it is still heard, its expression
    /// with it.
    fn put(&mut self, id: NoteId, start: i64) {
        let last = self.cut.map_or(i64::MAX, |cut| cut - 1);
        let Some(note) = self.content.notes.get_mut(&id) else { return };
        let start = start.min(last).max(self.from);
        let by = start - note.start;
        note.start = start;
        for event in self.content.events.values_mut().filter(|event| is_of(event, id)) {
            event.at = (event.at + by).max(0);
        }
    }

    fn remove(&mut self, id: NoteId) {
        remove(&mut self.content, id);
    }

    fn add(&mut self, note: Note) -> NoteId {
        let next = self.content.notes.keys().map(|id| id.0 + 1).max().unwrap_or(0);
        self.content.notes.insert(NoteId(next), note);
        self.pitches.insert(note.pitch);
        NoteId(next)
    }
}

/// What `next`, `song` edited, comes to for the notes written from
/// `group`'s hits before it. Notes the edit itself changed are left as it
/// has them, and none is written where it put one itself. A muted hit's
/// note goes with it as any other's: what the sample is heard without.
#[must_use]
pub fn follow(song: &Song, next: &Song, group: &EditGroup) -> Vec<ItemAction> {
    // One on a kit's lanes is cut with the kit.
    let on_lanes = |item: &Item| item.lane.is_some() && group.tracks.iter().any(|mic| mic.track == item.track);
    let is_written = |item: &&Item| is_written_from(group, item) && !on_lanes(item);
    let written: Vec<&Item> = song.items.all().iter().filter(is_written).collect();
    let Some(later) = next.editing.group(group.id).filter(|_| !written.is_empty()) else {
        return Vec::new();
    };
    let (before, after) = (unmuted(song), unmuted(next));
    let went = went(group, &heard(&before, group), &heard(&after, later));
    let tempo_changed = song.tempo != next.tempo;
    if !tempo_changed && went.iter().all(|went| went.from == went.to) {
        return Vec::new();
    }
    let playing = after.playing(later);
    let tracks: BTreeSet<track::TrackId> = written.iter().map(|item| item.track).collect();
    let mut out = Vec::new();
    for track in tracks {
        let there: Vec<&Item> = next.items.on(track).filter(is_written).collect();
        let stays = |item: &&&Item| {
            song.items
                .get(item.id)
                .is_some_and(|was| was == **item || (tempo_changed && was.track == item.track && was.data == item.data))
        };
        let mut pages: Vec<Page<'_>> = there
            .iter()
            .filter(stays)
            .filter_map(|item| page(song, next, item, &there))
            .collect();
        pages.sort_by(|a, b| a.item.position.total_cmp(&b.item.position));
        let note_of = |class: &editing::ClassLabel| group.note_of(class);
        let as_written = events_to_notes(&later.events, track, note_of, |event| playing.heard(event));
        let new = New {
            velocities: as_written.iter().map(|n| ((n.pitch.min(127), micros(n.at)), n.velocity)).collect(),
            is_key: group.tracks.iter().any(|mic| mic.key && mic.track == track),
            put: there
                .iter()
                .filter(|item| !stays(item))
                .flat_map(|item| notes_heard(next, item))
                .collect(),
        };
        take_along(&mut pages, &went, &new, tempo_changed);
        for mut page in pages {
            if page.content.notes == page.was.notes {
                continue;
            }
            let longer = lengthened_until(next, page.item, &page.was, &mut page.content, page.until);
            let data = with_pitches(page.content.write_into(&page.item.data), &page.pitches);
            out.push(ItemAction::SetItemData { id: page.item.id, data });
            out.extend(longer);
        }
    }
    out
}

/// `item` as it is before the edit, with what else of them is `there`.
fn page<'a>(song: &'a Song, next: &'a Song, item: &'a Item, there: &[&Item]) -> Option<Page<'a>> {
    let original = song.items.get(item.id)?;
    let before = Counted::of(song, original)?;
    let counted = Counted::of(next, item)?;
    let was = MidiItem::of(item)?;
    // A hit can move into the space left by inserted bars. Extend the
    // preceding item only as far as the next one, dropping hidden copies.
    let until = there
        .iter()
        .filter(|other| other.id != item.id && other.position >= item.end() - NUDGED)
        .map(|other| other.position)
        .min_by(f64::total_cmp);
    Some(Page {
        before,
        heard: before.ticks(original.position)..before.ticks(original.end()),
        until,
        item,
        counted,
        pitches: pitches_in(item, &was),
        from: counted.ticks(item.position).max(0),
        cut: until.map(|at| counted.ticks(at)),
        content: was.clone(),
        was,
    })
}

/// The notes heard of `item`: each pitch, and where.
fn notes_heard(song: &Song, item: &Item) -> Vec<(u8, f64)> {
    let (Some(counted), Some(content)) = (Counted::of(song, item), MidiItem::of(item)) else {
        return Vec::new();
    };
    let notes = content.notes.values().map(|note| (note.pitch, counted.seconds(note.start)));
    notes.filter(|(_, at)| *at >= item.position - NUDGED && *at < item.end()).collect()
}

/// `song` with every item heard.
fn unmuted(song: &Song) -> Song {
    let mut song = song.clone();
    song.items.update(|item| {
        item.muted.then(|| Item {
            muted: false,
            ..item.clone()
        })
    });
    song
}

/// What the notes written from any group's hits come to when `song` is
/// edited to `next`: a hit deleted, one marked, a slice dragged.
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

/// What a note new to a track is.
struct New {
    velocities: BTreeMap<(u8, i64), u8>,
    /// Whether they key a gate.
    is_key: bool,
    /// The notes the edit itself put on the track.
    put: Vec<(u8, f64)>,
}

impl New {
    fn is_put(&self, pitch: u8, at: f64) -> bool {
        self.put.iter().any(|(on, there)| *on == pitch && (there - at).abs() <= NUDGED)
    }
}

/// The note of each place `went` were, by its page, or none: a hand took it
/// away.
fn notes_of(pages: &[Page<'_>], went: &[Went<'_>]) -> Vec<Vec<Option<(usize, NoteId)>>> {
    let mut out: Vec<Vec<Option<(usize, NoteId)>>> = went.iter().map(|went| vec![None; went.from.len()]).collect();
    for (n, page) in pages.iter().enumerate() {
        let mut by_place: BTreeMap<(u8, i64), Vec<NoteId>> = BTreeMap::new();
        for (id, note) in page.content.notes.iter().filter(|(_, note)| page.heard.contains(&note.start)) {
            by_place.entry((note.pitch, note.start)).or_default().push(*id);
        }
        // Those on their hits first: a nudged one's is what is left.
        for near in [ON_THE_EVENT, NUDGED] {
            for (went, notes) in went.iter().zip(&mut out) {
                for (at, note) in went.from.iter().zip(notes).filter(|(_, note)| note.is_none()) {
                    let on = page.before.ticks(*at);
                    let there = (went.pitch, page.before.ticks(at - near))..=(went.pitch, page.before.ticks(at + near));
                    let nearest = by_place.range(there).min_by_key(|((_, start), _)| (start - on).abs());
                    let Some(place) = nearest.map(|(place, _)| *place) else {
                        continue;
                    };
                    *note = by_place.get_mut(&place).and_then(Vec::pop).map(|id| (n, id));
                    if by_place.get(&place).is_some_and(Vec::is_empty) {
                        by_place.remove(&place);
                    }
                }
            }
        }
    }
    out
}

fn take_along(pages: &mut [Page<'_>], went: &[Went<'_>], new: &New, tempo_changed: bool) {
    let notes = notes_of(pages, went);
    for (went, notes) in went.iter().zip(notes).filter(|(went, _)| tempo_changed || went.from != went.to) {
        // How far a hand has it from its hit goes along too.
        let beside = |n: usize| {
            let (page, id) = notes[n]?;
            let page = &pages[page];
            let note = page.content.notes.get(&id)?;
            Some((note.start - page.before.ticks(went.from[n]), *note))
        };
        let besides: Vec<Option<(i64, Note)>> = (0..notes.len()).map(beside).collect();
        let like = besides.iter().flatten().next().copied();
        for (from, to) in went.pairs() {
            let known = from.and_then(|n| Some((notes[n]?, besides[n]?, went.from[n])));
            match (known, to) {
                (Some(((on, id), (beside, _), was)), Some(to)) => {
                    let far = (to - was).abs() > NUDGED;
                    let holds = pages[on]
                        .holds(to)
                        .then_some(on)
                        .or_else(|| pages.iter().position(|page| page.holds(to)));
                    match holds {
                        _ if far && new.is_put(went.pitch, to) => pages[on].remove(id),
                        Some(page) if page != on => carry(pages, (on, id), page, (to, beside)),

                        _ => {
                            let start = pages[on].counted.ticks(to) + beside;
                            pages[on].put(id, start);
                        }
                    }
                }
                (Some(((on, id), ..)), None) => pages[on].remove(id),
                (None, Some(to)) if from.is_none() && !new.is_put(went.pitch, to) => {
                    let Some(page) = pages.iter_mut().find(|page| page.holds(to)) else {
                        continue;
                    };
                    let start = page.counted.ticks(to).max(0);
                    let lasting = |seconds: f64, velocity: u8| {
                        let length = (page.counted.ticks(to + seconds) - start).max(1);
                        Note::new(start, length, went.pitch, velocity)
                    };
                    let note = if let Some((beside, note)) = like {
                        // A bar copied, its hit's note with it.
                        let start = (start + beside).max(0);
                        Some(Note { start, ..note })
                    } else if !went.from.is_empty() || !page.pitches.contains(&went.pitch) {
                        // Taken away by hand, or never written here.
                        None
                    } else if !new.is_key {
                        let velocity = new.velocities.get(&(went.pitch, micros(to))).copied().unwrap_or(100);
                        Some(lasting(event_dsp::notes::NOTE_SECS, velocity))
                    } else {
                        key::is_sure(went.event).then(|| lasting(key::CLICK_SECS, key::click_velocity()))
                    };
                    if let Some(note) = note {
                        page.add(note);
                    }
                }
                (None, _) => {}
            }
        }
    }
}

/// Note `id` of the page `on` put `beside` the time `at` on the page `to`,
/// all that is written of it with it.
fn carry(pages: &mut [Page<'_>], (on, id): (usize, NoteId), to: usize, (at, beside): (f64, i64)) {
    let from = &mut pages[on].content;
    let Some(note) = from.notes.get(&id).copied() else { return };
    let events: Vec<midi_item::Event> = from.events.values().filter(|event| is_of(event, id)).cloned().collect();
    let notation = from.notation.get(&id).cloned();
    remove(from, id);
    let page = &mut pages[to];
    let start = (page.counted.ticks(at) + beside).max(page.from);
    let new = page.add(Note { start, ..note });
    if let Some(notation) = notation {
        page.content.notation.insert(new, notation);
    }
    let next = page.content.events.keys().map(|id| id.0 + 1).max().unwrap_or(0);
    for (n, mut event) in (next..).zip(events) {
        event.at = (event.at + start - note.start).max(0);
        if let Body::Expression { note, .. } = &mut event.body {
            *note = new;
        }
        page.content.events.insert(midi_item::EventId(n), event);
    }
}

/// Whether `event` is note `id`'s expression.
fn is_of(event: &midi_item::Event, id: NoteId) -> bool {
    matches!(event.body, Body::Expression { note, .. } if note == id)
}

fn remove(content: &mut MidiItem, id: NoteId) {
    content.notes.remove(&id);
    content.notation.remove(&id);
    content.events.retain(|_, event| !is_of(event, id));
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
