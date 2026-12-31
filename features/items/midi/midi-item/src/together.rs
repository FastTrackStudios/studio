//! Several MIDI items edited as one (#842): their notes on one run of
//! ticks, an edit made over all of them, and what each item is after.
//!
//! The ticks are the first item's. Another's note is at the tick that plays
//! when it does, whatever ruler, rate or place its item has; only notes that
//! sound inside their item are here. Where one plays before the first item's
//! content starts, everything is moved later by whole notes (`ahead`), so no
//! tick is before 0 and every grid still falls where it did.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use item::{Item, ItemAction, ItemId, Items};
use tempo_map::TempoMap;
use time::Beats;
use timebase::{Placed, Ruler, Timebase};

use super::{Body, EventId, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use crate::rule::{MidiItemAction, MidiItemError, round};

/// A whole note: every grid the editor has divides it.
const WHOLE: i64 = 4 * TICKS_PER_QUARTER;

/// One item's content ticks as another's, by when they play.
#[derive(Debug, Clone)]
struct Carry {
    from: Placed,
    to: Placed,
    tempo: TempoMap,
}

/// `item` with its content's ticks on a ruler that has beats.
fn placed(item: &Item) -> Result<Placed, MidiItemError> {
    if item.kind != crate::KIND {
        return Err(MidiItemError::NotMidi { id: item.id });
    }
    if item.ruler == Ruler::Time {
        return Err(MidiItemError::NoBeats { id: item.id });
    }
    Ok(item.placed(Timebase::Time))
}

impl Carry {
    fn new(from: &Item, to: &Item, tempo: &TempoMap) -> Result<Carry, MidiItemError> {
        Ok(Carry {
            from: placed(from)?,
            to: placed(to)?,
            tempo: tempo.clone(),
        })
    }

    fn back(&self) -> Carry {
        Carry {
            from: self.to,
            to: self.from,
            tempo: self.tempo.clone(),
        }
    }

    /// When `tick` of the item it's from plays, project seconds.
    fn seconds(&self, tick: i64) -> f64 {
        let at = Beats(tick as f64 / TICKS_PER_QUARTER as f64);
        let at = self.from.time_of_content_beats(&self.tempo, at);
        at.expect("`placed` refused a ruler with no beats").0
    }

    fn tick(&self, tick: i64) -> i64 {
        let at = self.to.content_beats_at(&self.tempo, time::Seconds(self.seconds(tick)));
        round(at.expect("`placed` refused a ruler with no beats").0 * TICKS_PER_QUARTER as f64)
    }

    fn note(&self, note: &Note) -> Note {
        let start = self.tick(note.start);
        Note {
            start,
            length: (self.tick(note.end()) - start).max(1),
            ..*note
        }
    }

    /// Whether `tick` plays between its item's ends.
    fn sounds(&self, tick: i64) -> bool {
        let at = self.seconds(tick) - self.from.position;
        (-1e-6..self.from.length - 1e-6).contains(&at)
    }
}

/// An item beside the first.
#[derive(Debug, Clone)]
struct Member {
    id: ItemId,
    content: MidiItem,
    /// Its ticks as the first's.
    carry: Carry,
}

impl Member {
    /// What its ids are known by among the others' ([`Together::own`] undoes
    /// it): the same whatever else is open and whoever adds a note meanwhile.
    fn salt(&self) -> u64 {
        let mut z = self.id.0.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z ^ (z >> 31)
    }
}

/// Several MIDI items as one.
#[derive(Debug, Clone)]
pub struct Together {
    first: ItemId,
    /// The first item's content and the others' sounding notes, with their
    /// expression and notation. The others' other events aren't here.
    pub content: MidiItem,
    /// How many ticks later than in the first item everything here is.
    pub ahead: i64,
    /// The first item's own.
    own: MidiItem,
    others: Vec<Member>,
    /// Whose each note of the others is (by its place in `others`).
    whose: BTreeMap<NoteId, usize>,
}

fn moved(content: &MidiItem, by: i64) -> MidiItem {
    let mut content = content.clone();
    if by != 0 {
        content.notes.values_mut().for_each(|note| note.start += by);
        content.events.values_mut().for_each(|event| event.at += by);
        if content.length > 0 {
            content.length += by;
        }
    }
    content
}

fn read(item: &Item) -> Result<MidiItem, MidiItemError> {
    MidiItem::of(item).ok_or(MidiItemError::NotMidi { id: item.id })
}

impl Together {
    /// `first` and the `others` beside it. One named twice, or the first
    /// among the others, is taken once.
    pub fn of<'a>(first: &Item, others: impl IntoIterator<Item = &'a Item>, tempo: &TempoMap) -> Result<Together, MidiItemError> {
        placed(first)?;
        let own = read(first)?;
        let mut taken = BTreeSet::from([first.id]);
        let mut members = Vec::new();
        for item in others {
            if taken.insert(item.id) {
                members.push(Member {
                    id: item.id,
                    content: read(item)?,
                    carry: Carry::new(item, first, tempo)?,
                });
            }
        }
        let notes: Vec<(usize, NoteId, Note)> = members
            .iter()
            .enumerate()
            .flat_map(|(n, member)| {
                let sounding = member.content.notes.iter().filter(|(_, note)| member.carry.sounds(note.start));
                sounding.map(move |(id, note)| (n, *id, member.carry.note(note)))
            })
            .collect();
        let earliest = notes.iter().map(|(_, _, note)| note.start).min().unwrap_or(0).min(0);
        let ahead = (-earliest + WHOLE - 1) / WHOLE * WHOLE;
        let mut content = moved(&own, ahead);
        let mut whose = BTreeMap::new();
        for (n, id, note) in notes {
            let member = &members[n];
            let known = NoteId(id.0 ^ member.salt());
            // One id in 2^64 is another's already: that note is left out.
            if content.notes.contains_key(&known) {
                continue;
            }
            let start = note.start + ahead;
            content.notes.insert(known, Note { start, ..note });
            if let Some(list) = member.content.notation.get(&id) {
                content.notation.insert(known, list.clone());
            }
            whose.insert(known, n);
        }
        for member in &members {
            for (id, event) in &member.content.events {
                let Body::Expression { note, .. } = &event.body else { continue };
                let known = NoteId(note.0 ^ member.salt());
                if !whose.contains_key(&known) {
                    continue;
                }
                let mut event = event.clone();
                event.at = member.carry.tick(event.at) + ahead;
                if let Body::Expression { note, .. } = &mut event.body {
                    *note = known;
                }
                content.events.entry(EventId(id.0 ^ member.salt())).or_insert(event);
            }
        }
        Ok(Together {
            first: first.id,
            content,
            ahead,
            own,
            others: members,
            whose,
        })
    }

    /// Whose the note `id` is, and the id it has there. A note not here is
    /// taken for the first item's.
    #[must_use]
    pub fn own(&self, id: NoteId) -> (ItemId, NoteId) {
        match self.whose.get(&id).map(|n| &self.others[*n]) {
            Some(member) => (member.id, NoteId(id.0 ^ member.salt())),
            None => (self.first, id),
        }
    }

    /// The note `id` of `item` as it's known here; none when it isn't here.
    #[must_use]
    pub fn known(&self, item: ItemId, id: NoteId) -> Option<NoteId> {
        if item == self.first {
            return self.content.notes.contains_key(&id).then_some(id);
        }
        let member = self.others.iter().find(|member| member.id == item)?;
        let known = NoteId(id.0 ^ member.salt());
        self.whose.contains_key(&known).then_some(known)
    }

    /// Everything here after `edit` (whose ticks and ids are the ones
    /// here). A note it makes belongs where the note it was made from does:
    /// a copy's original, the note a cut or a chord tone was in; one drawn is
    /// the first item's.
    pub fn after(&self, edit: &MidiItemAction) -> Result<Together, MidiItemError> {
        use MidiItemAction as A;
        if matches!(edit, A::JoinItems { .. } | A::EditItems { .. } | A::MoveNotesToItem { .. }) {
            return Err(MidiItemError::NotTogether);
        }
        let still = self.content.still(edit);
        let edit = still.as_ref().unwrap_or(edit);
        let content = self.content.apply(edit)?;
        let copied: BTreeMap<NoteId, NoteId> = match edit {
            A::CopyNotes { notes, first, .. } => copies(*first, self.content.resolve(notes)),
            A::PlaceNotes {
                notes,
                copies: Some(first),
                ..
            } => copies(*first, notes.iter().map(|to| to.note)),
            _ => BTreeMap::new(),
        };
        let drawn = |id: &NoteId| match edit {
            A::AddNotes { .. } => true,
            A::PlaceNotes { new, .. } => new.iter().any(|new| new.id == *id),
            _ => false,
        };
        let mut whose = self.whose.clone();
        whose.retain(|id, _| content.notes.contains_key(id));
        if !self.others.is_empty() {
            let made = content.notes.iter().filter(|(id, _)| !self.content.notes.contains_key(id));
            for (id, note) in made.filter(|(id, _)| !drawn(id)) {
                let from = copied.get(id).copied().or_else(|| self.over(note));
                if let Some(n) = from.and_then(|from| self.whose.get(&from)) {
                    whose.insert(*id, *n);
                }
            }
        }
        Ok(Together {
            content,
            whose,
            ..self.clone()
        })
    }

    /// The note `made` was made from: the one sounding where it starts, on
    /// its pitch when there's one, the latest of them.
    fn over(&self, made: &Note) -> Option<NoteId> {
        let there = self
            .content
            .notes
            .iter()
            .filter(|(_, note)| note.start <= made.start && made.start < note.end());
        there
            .max_by_key(|(id, note)| (note.pitch == made.pitch, note.start, **id))
            .map(|(id, _)| *id)
    }

    /// Each item that `next` (this, edited) changes, and its content then;
    /// the first item first. What an edit left alone keeps its own ticks,
    /// so an item's notes never drift by being shown beside another's.
    #[must_use]
    pub fn split(&self, next: &Together) -> Vec<(ItemId, MidiItem)> {
        let mut out = Vec::new();
        let theirs = |id: &NoteId| next.whose.contains_key(id);
        let mut own = moved(&next.content, -self.ahead);
        own.notes.retain(|id, _| !theirs(id));
        own.notation.retain(|id, _| !theirs(id));
        own.events
            .retain(|_, event| !matches!(&event.body, Body::Expression { note, .. } if theirs(note)));
        if own != self.own {
            out.push((self.first, own));
        }
        for (n, member) in self.others.iter().enumerate() {
            let content = self.member(n, member, next);
            if content != member.content {
                out.push((member.id, content));
            }
        }
        out
    }

    /// `member`'s content as `next` leaves it.
    fn member(&self, n: usize, member: &Member, next: &Together) -> MidiItem {
        let mut content = member.content.clone();
        let salt = member.salt();
        let back = member.carry.back();
        let is = |whose: &BTreeMap<NoteId, usize>, id: &NoteId| whose.get(id) == Some(&n);
        for id in self.whose.keys().filter(|id| is(&self.whose, id) && !is(&next.whose, id)) {
            let id = NoteId(id.0 ^ salt);
            content.notes.remove(&id);
            content.notation.remove(&id);
        }
        for (known, note) in next.content.notes.iter().filter(|(id, _)| is(&next.whose, id)) {
            let id = NoteId(known.0 ^ salt);
            let was = self.content.notes.get(known).zip(member.content.notes.get(&id));
            let there = Note {
                start: note.start - self.ahead,
                ..*note
            };
            let mut now = back.note(&there);
            if let Some((shown, own)) = was {
                if shown.start == note.start {
                    now.start = own.start;
                }
                if shown.length == note.length {
                    now.length = own.length;
                }
            }
            content.notes.insert(id, now);
            match next.content.notation.get(known) {
                Some(list) => content.notation.insert(id, list.clone()),
                None => content.notation.remove(&id),
            };
        }
        let expression = |all: &Together| -> BTreeMap<EventId, super::Event> {
            let events = all.content.events.iter();
            events
                .filter(|(_, event)| matches!(&event.body, Body::Expression { note, .. } if is(&all.whose, note)))
                .map(|(id, event)| (*id, event.clone()))
                .collect()
        };
        let (was, now) = (expression(self), expression(next));
        for id in was.keys().filter(|id| !now.contains_key(id)) {
            content.events.remove(&EventId(id.0 ^ salt));
        }
        for (id, event) in &now {
            if was.get(id) == Some(event) {
                continue;
            }
            let mut event = event.clone();
            event.at = back.tick(event.at - self.ahead);
            if let Body::Expression { note, .. } = &mut event.body {
                note.0 ^= salt;
            }
            content.events.insert(EventId(id.0 ^ salt), event);
        }
        content
    }
}

fn copies(first: NoteId, from: impl IntoIterator<Item = NoteId>) -> BTreeMap<NoteId, NoteId> {
    let from = from.into_iter().enumerate();
    from.map(|(n, id)| (NoteId(first.0 + n as u64), id)).collect()
}

/// The item `id` of `items`.
fn found(items: &Items, id: ItemId) -> Result<&Item, MidiItemError> {
    items.get(id).ok_or(MidiItemError::NoSuchItem { id })
}

fn pool(item: &Item) -> Option<&item::KindValue> {
    let pool = item.data.get(crate::POOL)?;
    (!matches!(pool, item::KindValue::Text(name) if name.is_empty())).then_some(pool)
}

/// Each item's new content written, with everything that shares its pool;
/// of two that share one, the first.
fn written(items: &Items, contents: &[(ItemId, MidiItem)]) -> Vec<ItemAction> {
    let mut done = BTreeSet::new();
    let mut actions = Vec::new();
    for (id, content) in contents {
        let Some(item) = items.get(*id) else { continue };
        let shares = |other: &&Item| other.id == *id || (other.kind == crate::KIND && pool(item).is_some() && pool(other) == pool(item));
        for other in items.all().into_iter().filter(shares) {
            if done.insert(other.id) {
                actions.push(ItemAction::SetItemData {
                    id: other.id,
                    data: content.write_into(&other.data),
                });
            }
        }
    }
    actions
}

/// [`MidiItemAction::EditItems`] as actions on items.
pub(crate) fn edit_items(
    items: &Items,
    tempo: &TempoMap,
    (first, others): (ItemId, &[ItemId]),
    edit: &MidiItemAction,
    extend: bool,
) -> Result<Vec<ItemAction>, MidiItemError> {
    let others = others.iter().map(|id| found(items, *id)).collect::<Result<Vec<_>, _>>()?;
    let all = Together::of(found(items, first)?, others, tempo)?;
    let contents = all.split(&all.after(edit)?);
    let mut actions = written(items, &contents);
    if extend {
        for (id, content) in &contents {
            let item = found(items, *id)?;
            let was = read(item)?;
            let new = content.notes.iter().filter(|(id, note)| was.notes.get(id) != Some(*note));
            let carry = Carry::new(item, item, tempo)?;
            let end = new.map(|(_, note)| carry.seconds(note.end())).fold(item.end(), f64::max);
            if end > item.end() + 1e-6 {
                actions.push(ItemAction::TrimItem {
                    id: *id,
                    start: item.position,
                    end,
                });
            }
        }
    }
    Ok(actions)
}

/// [`MidiItemAction::MoveNotesToItem`] as actions on items.
pub(crate) fn move_notes(
    items: &Items,
    tempo: &TempoMap,
    (from, to): (ItemId, ItemId),
    notes: &crate::Target,
    first: NoteId,
    copy: bool,
) -> Result<Vec<ItemAction>, MidiItemError> {
    let (source, target) = (found(items, from)?, found(items, to)?);
    let same = from == to || (pool(source).is_some() && pool(source) == pool(target));
    if same {
        return Err(MidiItemError::NotTogether);
    }
    let carry = Carry::new(source, target, tempo)?;
    let (mut left, mut into) = (read(source)?, read(target)?);
    let mut made = BTreeMap::new();
    let mut ids = left.resolve(notes);
    if ids.iter().any(|id| left.notes.contains_key(id)) {
        ids.retain(|id| left.notes.contains_key(id));
    }
    for (new, id) in copies(first, ids) {
        let note = left.notes.get(&id).ok_or(MidiItemError::NoSuchNote { note: id })?;
        if into.notes.contains_key(&new) {
            return Err(MidiItemError::NoteExists { note: new });
        }
        into.notes.insert(new, carry.note(note));
        if let Some(list) = left.notation.get(&id) {
            into.notation.insert(new, list.clone());
        }
        made.insert(id, new);
    }
    let mut next = into.events.keys().next_back().map_or(0, |id| id.0);
    for event in left.events.values() {
        let Body::Expression { note, .. } = &event.body else { continue };
        let Some(new) = made.get(note) else { continue };
        let mut event = event.clone();
        event.at = carry.tick(event.at);
        if let Body::Expression { note, .. } = &mut event.body {
            *note = *new;
        }
        next = next.wrapping_add(1);
        while into.events.contains_key(&EventId(next)) {
            next = next.wrapping_add(1);
        }
        into.events.insert(EventId(next), event);
    }
    into.check()?;
    let mut contents = vec![(to, into)];
    if !copy {
        left = left.apply(&MidiItemAction::RemoveNotes {
            id: from,
            notes: crate::Target::Notes(made.keys().copied().collect()),
        })?;
        contents.push((from, left));
    }
    Ok(written(items, &contents))
}
