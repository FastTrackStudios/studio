//! Items whose content is counted in the project's beats (MIDI), cut and
//! moved so they play the same notes. Where one starts in its content is
//! kept in seconds of the tempo where it starts, so a cut or a move over a
//! tempo change isn't the plain sum of seconds the item's own rule does.

use alloc::vec::Vec;

use item::{Item, ItemAction, ItemError, ItemId, Items};
use tempo_map::TempoMap;
use time::{Beats, Seconds};
use timebase::{Placed, Ruler, Timebase};

/// Closer than this, two offsets are the same (seconds).
const SAME: f64 = 1e-9;

/// The rule for item edits in a song with this tempo.
#[derive(Debug, Clone, Copy)]
pub struct InBeats<'a>(pub &'a TempoMap);

/// How an item's content is counted after an edit, from how it was: what
/// was at `at` seconds of it is at `at * scale + by` (its takes' areas).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Recounted {
    pub id: ItemId,
    pub scale: f64,
    pub by: f64,
}

fn counts_beats(item: &Item) -> bool {
    item.ruler == Ruler::Project && !item.backwards() && !is_lighting(item)
}

/// Lighting's clips are in beats counted from where its content starts on
/// the timeline, whatever its ruler says: a cut leaves that place where it
/// was, a move takes it along.
fn is_lighting(item: &Item) -> bool {
    item.kind == "lighting"
}

impl InBeats<'_> {
    /// The offset that starts lighting at `position` with the beat it starts
    /// with where it is, `offset` into its content.
    fn lighting_offset(&self, item: &Item, offset: f64, position: f64) -> f64 {
        let first = self.0.tempo_at(Seconds(0.0));
        let beats = |at: f64| {
            if at < 0.0 {
                at * first / 60.0
            } else {
                self.0.beats_at(Seconds(at)).0
            }
        };
        let seconds = |at: f64| {
            if at < 0.0 {
                at * 60.0 / first
            } else {
                self.0.seconds_at(Beats(at)).0
            }
        };
        let into = beats(item.position) - beats(item.position - offset / item.rate);
        let moved = (position - seconds(beats(position) - into)) * item.rate;
        if (moved - offset).abs() <= SAME { offset } else { moved.max(0.0) }
    }

    /// `item`, already at its new place, starting with the beat `was` does.
    fn relit(&self, was: &Item, item: &mut Item) {
        let position = item.position;
        item.offset = self.lighting_offset(was, was.offset, position);
        for (take, before) in item.takes.iter_mut().zip(&was.takes) {
            take.offset = self.lighting_offset(was, before.offset, position);
        }
    }

    /// The tempo at `at` seconds.
    #[must_use]
    pub fn bpm_at(&self, at: f64) -> f64 {
        self.0.tempo_at(Seconds(at))
    }

    /// How far each edge of `item` can be pulled out before its content
    /// runs out ([`Item::room`]).
    #[must_use]
    pub fn room(&self, item: &Item) -> (f64, f64) {
        if !counts_beats(item) {
            return item.room();
        }
        let starts = |offset: f64| {
            let placed = Placed {
                offset,
                ..item.placed(Timebase::Time)
            };
            let first = placed.time_of_content_beats(self.0, Beats(0.0));
            first.map_or(item.position, |first| first.0)
        };
        let first = item
            .takes
            .iter()
            .map(|take| starts(take.offset))
            .fold(starts(item.offset), f64::max);
        ((item.position - first).max(0.0), f64::INFINITY)
    }

    /// The part of `item` from `start` to `end`, playing what it plays
    /// there. None when its content doesn't reach that far.
    #[must_use]
    pub fn part(&self, item: &Item, start: f64, end: f64) -> Option<Item> {
        let mut part = item.clone();
        part.cut_to(start, end);
        if counts_beats(item) { self.recut(item, &part) } else { Some(part) }
    }

    /// `item` at `position`, starting with the same beat of its content.
    #[must_use]
    pub fn moved(&self, item: &Item, position: f64) -> Item {
        let mut moved = Item { position, ..item.clone() };
        if is_lighting(item) {
            self.relit(item, &mut moved);
        } else if counts_beats(item) {
            moved.on_the_same_beat(self.bpm_at(item.position), self.bpm_at(position));
        }
        moved
    }

    /// `action` on `items` by the item contract's rule, what is counted in
    /// beats still playing what it did.
    ///
    /// # Errors
    /// What the item contract refuses. An item to be moved, cut or trimmed
    /// is then as it was; one placed may be there already without its fades.
    pub fn apply(&self, items: &mut Items, action: &ItemAction) -> Result<(), ItemError> {
        self.recounting(items, action).map(|_| ())
    }

    /// [`InBeats::apply`], and whose content is counted otherwise since.
    pub(crate) fn recounting(&self, items: &mut Items, action: &ItemAction) -> Result<Vec<Recounted>, ItemError> {
        if let ItemAction::PlaceItem { id, position, .. } = action {
            let original = items.get(*id).cloned();
            let mut recounted = Vec::new();
            for mut placed in items.placing(action)? {
                if let (ItemAction::AddItem { item }, Some(original)) = (&mut placed, &original) {
                    let moved = self.moved(original, *position);
                    (item.offset, item.takes) = (moved.offset, moved.takes);
                }
                recounted.extend(self.recounting(items, &placed)?);
            }
            return Ok(recounted);
        }
        let named = match action {
            ItemAction::MoveItem { id, .. } | ItemAction::TrimItem { id, .. } | ItemAction::SplitItem { id, .. } => items.get(*id),
            _ => None,
        };
        if let (ItemAction::MoveItem { id, .. }, Some(was)) = (action, named.filter(|item| is_lighting(item)).cloned()) {
            items.apply_in_place(action)?;
            items.update_one(*id, |item| {
                let mut item = item.clone();
                self.relit(&was, &mut item);
                Some(item)
            });
            return Ok(Vec::new());
        }
        let Some(whole) = named.filter(|item| counts_beats(item)).cloned() else {
            return items.apply_in_place(action).map(|()| Vec::new());
        };
        let done = self.cut_or_moved(items, action, &whole);
        if done.is_err() {
            items.update_one(whole.id, |_| Some(whole.clone()));
        }
        done
    }

    fn cut_or_moved(&self, items: &mut Items, action: &ItemAction, whole: &Item) -> Result<Vec<Recounted>, ItemError> {
        let id = whole.id;
        if let ItemAction::TrimItem { start, .. } = action {
            // Room for the item's rule, which counts seconds: whether there
            // is content that far out is asked below, in beats.
            let room = ((whole.position - start) * whole.rate).max(0.0);
            items.update_one(id, |item| {
                let mut item = item.clone();
                item.offset += room;
                item.takes.iter_mut().for_each(|take| take.offset += room);
                Some(item)
            });
        }
        items.apply_in_place(action)?;
        if let ItemAction::MoveItem { position, .. } = action {
            let (was, now) = (self.bpm_at(whole.position), self.bpm_at(*position));
            items.update_one(id, |item| {
                let mut item = item.clone();
                item.on_the_same_beat(was, now);
                Some(item)
            });
            let scale = was / now;
            return Ok(alloc::vec![Recounted { id, scale, by: 0.0 }]);
        }
        let second = match action {
            ItemAction::SplitItem { new_id, .. } => Some(*new_id),
            _ => None,
        };
        let mut recounted = Vec::new();
        for id in [Some(id), second].into_iter().flatten() {
            let Some(item) = items.get(id) else { continue };
            let next = self.recut(whole, item).ok_or(ItemError::BeforeItsContent { id })?;
            let seconds = whole.offset + (item.position - whole.position) * whole.rate;
            let by = next.offset - seconds;
            recounted.push(Recounted { id, scale: 1.0, by });
            items.update_one(id, |_| Some(next));
        }
        Ok(recounted)
    }

    /// `item`, cut from `whole`, starting with the beat `whole` plays there.
    /// None when its content doesn't reach back that far.
    fn recut(&self, whole: &Item, item: &Item) -> Option<Item> {
        let there = |offset: f64| {
            let placed = Placed {
                offset,
                ..whole.placed(Timebase::Time)
            };
            let by_beats = placed.part(self.0, item.position, item.end()).offset;
            // As the seconds say, when that is the same.
            let by_seconds = offset + (item.position - whole.position) * whole.rate;
            let same = (by_seconds - by_beats).abs() <= SAME;
            let offset = if same { by_seconds } else { by_beats };
            (offset >= -SAME).then(|| offset.max(0.0))
        };
        let mut next = item.clone();
        next.offset = there(whole.offset)?;
        for (take, was) in next.takes.iter_mut().zip(&whole.takes) {
            take.offset = there(was.offset)?;
        }
        Some(next)
    }
}
