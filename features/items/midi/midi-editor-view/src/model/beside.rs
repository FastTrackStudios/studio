//! Several items open in one editor (#842): the one in front, those drawn
//! behind it, and those edited with it, all on the front one's ticks.
//!
//! Alone, or with the others only drawn, the editor's content is the front
//! item's own. Edited together, it's [`Together`]'s: every edit goes out as
//! one `edit_items`, a selection as each item's own notes. Nothing else in
//! the editor knows there is more than one item.

use std::collections::BTreeMap;
use std::rc::Rc;

use item::{Item, ItemId};
use midi_editor::{ItemPress, MidiEditorAction, MidiView};
use midi_item::{MidiItem, MidiItemAction, Note, NoteId, Together};
use midi_selection::{MidiSelection, Pick, SelectionAction};
use tempo_map::TempoMap;
use timebase::Timebase;

use super::camera::Camera;
use super::gesture::{self, Editing, Key};
use super::heard;
use super::measure::{self, Measure};
use super::pointer::{Edit, Selected, done_edits};
use super::rows::Laid;

/// An item open in the editor, as its list names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub item: Item,
    pub name: String,
    /// Its track's; none: the look's.
    pub colour: Option<[u8; 3]>,
}

/// Every MIDI item of `items` in `selected`, in the order they were picked.
pub fn opened_all<'a>(items: impl IntoIterator<Item = &'a Item> + Copy, selected: &[ItemId]) -> Vec<&'a Item> {
    let midi = |id: &ItemId| items.into_iter().find(|item| item.id == *id && item.kind == midi_item::KIND);
    selected.iter().filter_map(midi).collect()
}

/// A colour kept as 0xRRGGBB, by its parts.
#[must_use]
pub fn rgb_of(colour: u32) -> [u8; 3] {
    [16, 8, 0].map(|by| (colour >> by) as u8)
}

/// [`opened_all`] named and coloured by their tracks, as `track` says; a
/// second item of a track is numbered.
pub fn opened_named<'a>(
    items: impl IntoIterator<Item = &'a Item> + Copy,
    selected: &[ItemId],
    track: impl Fn(track::TrackId) -> Option<(String, Option<[u8; 3]>)>,
) -> Vec<Opened> {
    let open = opened_all(items, selected);
    let number = |at: usize| 1 + open[..at].iter().filter(|before| before.track == open[at].track).count();
    open.iter()
        .enumerate()
        .map(|(at, item)| {
            let (name, colour) = track(item.track).unwrap_or_default();
            let name = match number(at) {
                1 => name,
                n => format!("{name} {n}"),
            };
            Opened {
                item: (*item).clone(),
                name,
                colour,
            }
        })
        .collect()
}

/// The one of `open` in front, as `view` has it.
#[must_use]
pub fn in_front<'a>(open: &[&'a Item], view: &MidiView) -> Option<&'a Item> {
    let ids: Vec<ItemId> = open.iter().map(|item| item.id).collect();
    let front = view.items.front(&ids)?;
    open.iter().copied().find(|item| item.id == front)
}

/// The items open, on the front one's ticks.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    /// What it was made from: the items, the tempo, those edited with the
    /// front one and those only drawn.
    from: Option<(Vec<Item>, TempoMap, Vec<ItemId>, Vec<ItemId>)>,
    /// The items edited as one, when more than the front one is.
    together: Option<Rc<Together>>,
    /// Those only drawn.
    behind: Option<Rc<Together>>,
    front: Option<ItemId>,
}

/// A note drawn behind the front item's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ghost {
    pub item: ItemId,
    /// The id it's known by here.
    pub id: NoteId,
    /// On the front item's ticks.
    pub note: Note,
}

/// The same item, its content by reference.
fn same(a: &Item, b: &Item) -> bool {
    a.id == b.id
        && a.data.shares(&b.data)
        && a.ruler == b.ruler
        && [a.position, a.length, a.offset, a.rate].map(f64::to_bits) == [b.position, b.length, b.offset, b.rate].map(f64::to_bits)
}

impl Beside {
    /// `open` with `front` in front, as `view` shows and locks them; `was`
    /// again while nothing it's made from changed.
    #[must_use]
    pub fn of(open: &[&Item], front: &Item, view: &MidiView, tempo: &TempoMap, was: Option<&Beside>) -> Beside {
        let ids: Vec<ItemId> = open.iter().map(|item| item.id).collect();
        let alone = Beside {
            front: Some(front.id),
            ..Beside::default()
        };
        if ids.len() < 2 {
            return alone;
        }
        let with = view.with_front(&ids);
        let mut drawn = view.behind(&ids);
        drawn.retain(|id| !with.contains(id));
        if let Some(was) = was.filter(|was| was.front == Some(front.id))
            && let Some((items, map, edited, behind)) = &was.from
            && (edited, behind, map) == (&with, &drawn, tempo)
            && items.len() == open.len()
            && items.iter().zip(open).all(|(was, now)| same(was, now))
        {
            return was.clone();
        }
        let among = |ids: &[ItemId]| {
            let others = open.iter().copied().filter(|item| ids.contains(&item.id));
            let all = Together::of(front, others, tempo).ok()?;
            (!ids.is_empty()).then(|| Rc::new(all))
        };
        Beside {
            together: among(&with),
            behind: among(&drawn),
            from: Some((open.iter().map(|item| (*item).clone()).collect(), tempo.clone(), with, drawn)),
            ..alone
        }
    }

    /// Those edited as one, when it's more than the front item.
    #[must_use]
    pub fn together(&self) -> Option<&Rc<Together>> {
        self.together.as_ref()
    }

    /// Whether it's `other`, made of the same.
    #[must_use]
    pub fn same(&self, other: &Beside) -> bool {
        let same = |a: &Option<Rc<Together>>, b: &Option<Rc<Together>>| match (a, b) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.front == other.front && same(&self.together, &other.together) && same(&self.behind, &other.behind)
    }

    /// `item` brought to the front, what's looked at staying where it is.
    #[must_use]
    pub fn focus(&self, item: ItemId, cam: &Camera) -> Vec<Edit> {
        let focus = Edit::View(MidiEditorAction::FocusMidiItem { item: Some(item) });
        let look = || {
            let (items, tempo, ..) = self.from.as_ref()?;
            let of = |id: ItemId| items.iter().find(|item| item.id == id);
            let (front, next) = (of(self.front?)?, of(item)?);
            let left = measure::seconds_of(front, tempo, Timebase::Time, cam.left - self.ahead() as f64)?;
            let looked = Camera {
                zoom: cam.zoom * front.rate / next.rate,
                left: measure::ticks_at(next, tempo, Timebase::Time, left)?,
                ..*cam
            };
            let camera = Some(super::pointer::kept_camera(item, &looked));
            Some(Edit::View(MidiEditorAction::SetMidiCamera { camera }))
        };
        look().into_iter().chain([focus]).collect()
    }

    /// What's edited, when it's more than the front item.
    #[must_use]
    pub fn content(&self) -> Option<&MidiItem> {
        self.together.as_ref().map(|all| &all.content)
    }

    /// How many ticks later than in the front item everything here is.
    #[must_use]
    pub fn ahead(&self) -> i64 {
        self.together.as_ref().map_or(0, |all| all.ahead)
    }

    /// Whose the note `id` is, and its id there.
    #[must_use]
    pub fn own(&self, id: NoteId) -> Option<(ItemId, NoteId)> {
        match &self.together {
            Some(all) => Some(all.own(id)),
            None => self.front.map(|front| (front, id)),
        }
    }

    /// The notes drawn behind.
    #[must_use]
    pub fn ghosts(&self) -> Vec<Ghost> {
        let Some(behind) = &self.behind else { return Vec::new() };
        let by = self.ahead() - behind.ahead;
        let theirs = behind.content.notes.iter().filter_map(|(id, note)| {
            let (item, _) = behind.own(*id);
            let start = note.start + by;
            (Some(item) != self.front).then_some(Ghost {
                item,
                id: *id,
                note: Note { start, ..*note },
            })
        });
        theirs.collect()
    }

    /// What `selection` picks, by the ids here.
    #[must_use]
    pub fn selected(&self, selection: Selected) -> Selected {
        let Some(all) = &self.together else { return selection };
        let more = selection.more.iter();
        let known = more.flat_map(|(item, notes)| notes.iter().filter_map(|id| all.known(*item, *id)));
        let mut notes = selection.notes.clone();
        notes.extend(known);
        Selected {
            notes,
            more: BTreeMap::new(),
            ..selection
        }
    }

    /// `edits` made on what's here, as the project's.
    #[must_use]
    pub fn sent(&self, edits: Vec<Edit>, view: &MidiView) -> Vec<Edit> {
        let extend = view.lengthens();
        let ahead = self.ahead() as f64;
        edits
            .into_iter()
            .flat_map(|edit| match edit {
                Edit::Item(action) => vec![Edit::Item(self.wrapped(action, extend))],
                Edit::Select(SelectionAction::SelectNotes {
                    notes, how: Pick::Only, ..
                }) if self.together.is_some() => self.selects(notes),
                Edit::View(MidiEditorAction::SetMidiCamera { camera: Some(camera) }) => {
                    let left = camera.left - ahead;
                    vec![Edit::View(MidiEditorAction::SetMidiCamera {
                        camera: Some(midi_editor::Camera { left, ..camera }),
                    })]
                }
                other => vec![other],
            })
            .collect()
    }

    fn wrapped(&self, action: MidiItemAction, extend: bool) -> MidiItemAction {
        use MidiItemAction as A;
        let several = matches!(action, A::JoinItems { .. } | A::EditItems { .. } | A::MoveNotesToItem { .. });
        if several || (self.together.is_none() && !extend) {
            return action;
        }
        let with = self.together.as_ref().and(self.from.as_ref()).map(|(_, _, with, _)| with.clone());
        A::EditItems {
            first: action.item(),
            others: with.unwrap_or_default(),
            edit: Box::new(action),
            extend,
        }
    }

    /// `notes` selected, each in its own item.
    fn selects(&self, notes: Vec<NoteId>) -> Vec<Edit> {
        let Some(front) = self.front else { return Vec::new() };
        let mut of: BTreeMap<ItemId, Vec<NoteId>> = BTreeMap::new();
        for (item, id) in notes.into_iter().filter_map(|id| self.own(id)) {
            of.entry(item).or_default().push(id);
        }
        let own = SelectionAction::SelectNotes {
            item: front,
            notes: of.remove(&front).unwrap_or_default(),
            how: Pick::Only,
        };
        let rest = of.into_iter().map(|(item, notes)| SelectionAction::SelectBeside { item, notes });
        std::iter::once(own).chain(rest).map(Edit::Select).collect()
    }

    /// What a press on `item` in the list does with `notes` selected, new
    /// ones numbered from `first`.
    #[must_use]
    pub fn pressed(&self, item: ItemId, notes: &[NoteId], first: NoteId, view: &MidiView, cam: &Camera) -> Vec<Edit> {
        let copy = match view.item_press() {
            ItemPress::Focus => return self.focus(item, cam),
            ItemPress::Move => false,
            ItemPress::Copy => true,
        };
        let mut of: BTreeMap<ItemId, Vec<NoteId>> = BTreeMap::new();
        for (from, id) in notes.iter().filter_map(|id| self.own(*id)).filter(|(from, _)| *from != item) {
            of.entry(from).or_default().push(id);
        }
        let mut next = first;
        let mut made = Vec::new();
        let mut edits = Vec::new();
        for (from, notes) in of {
            let ids = (next.0..).take(notes.len()).map(NoteId);
            made.extend(ids);
            edits.push(Edit::Item(MidiItemAction::MoveNotesToItem {
                id: from,
                to: item,
                first: next,
                copy,
                notes: notes.into(),
            }));
            next = NoteId(first.0 + made.len() as u64);
        }
        // Moved, they're followed: still selected, their item in front.
        if !copy && !made.is_empty() {
            edits.extend(self.focus(item, cam));
            edits.push(Edit::Select(SelectionAction::SelectNotes {
                item,
                notes: made,
                how: Pick::Only,
            }));
        }
        edits
    }
}

/// From and to where each open item lasts, on the front one's ticks.
#[must_use]
pub fn bounds(open: &[Opened], front: &Item, tempo: &TempoMap, view: &MidiView, ahead: i64) -> Vec<(ItemId, f64, f64)> {
    let ids: Vec<ItemId> = open.iter().map(|open| open.item.id).collect();
    if ids.len() < 2 {
        return Vec::new();
    }
    let behind = view.behind(&ids);
    let shown = |open: &&Opened| open.item.id == front.id || behind.contains(&open.item.id);
    let at = |seconds: f64| measure::ticks_at(front, tempo, Timebase::Time, seconds).map(|at| at + ahead as f64);
    open.iter()
        .filter(shown)
        .filter_map(|open| Some((open.item.id, at(open.item.position)?, at(open.item.end())?)))
        .collect()
}

/// What a key of the editor's does with `open` open: the edits, in order
/// (each run while the one before was taken). None with no MIDI item open.
pub fn key_edits(
    open: &[&Item],
    tempo: &TempoMap,
    selection: &MidiSelection,
    view: &MidiView,
    named: impl FnOnce(&Item) -> Option<note_map::NoteMap>,
    (ids, key): (u64, Key),
) -> Option<Vec<Edit>> {
    edits(open, tempo, (selection, view, ids), named, |ed, beside, picked| {
        let done = done_edits(ed.item, picked, gesture::key(ed, key));
        let heard = heard::keyed(ed, beside, key, &done);
        (done, heard)
    })
}

/// What a chord played on a MIDI keyboard does with step input on, as
/// [`key_edits`] a key.
pub fn step_edits(
    open: &[&Item],
    tempo: &TempoMap,
    selection: &MidiSelection,
    view: &MidiView,
    named: impl FnOnce(&Item) -> Option<note_map::NoteMap>,
    (ids, chord): (u64, &[super::step::Struck]),
) -> Option<Vec<Edit>> {
    // It was heard as it was played.
    edits(open, tempo, (selection, view, ids), named, |ed, _, picked| {
        (done_edits(ed.item, picked, super::step::written(ed, chord)), Vec::new())
    })
}

/// What a key of the chart's note input does to the item in front
/// ([`super::entry`]), as [`key_edits`] a key. None when it means nothing
/// there, or no MIDI item is open.
pub fn entry_edits(
    open: &[&Item],
    tempo: &TempoMap,
    selection: &MidiSelection,
    view: &MidiView,
    named: impl FnOnce(&Item) -> Option<note_map::NoteMap>,
    (ids, entry, op): (u64, &mut super::entry::Entry, keyflow_lang::edit::Op),
) -> Option<Vec<Edit>> {
    let mut is_ours = false;
    let edits = edits(open, tempo, (selection, view, ids), named, |ed, beside, picked| {
        let Some(done) = entry.enter(ed, op) else {
            return (Vec::new(), Vec::new());
        };
        is_ours = true;
        let done = done_edits(ed.item, picked, done);
        let heard = heard::keyed(ed, beside, Key::Insert, &done);
        (done, heard)
    })?;
    is_ours.then_some(edits)
}

/// What `does` makes of the editor on `open`: the edits as they're sent,
/// and after them what's heard.
fn edits(
    open: &[&Item],
    tempo: &TempoMap,
    (selection, view, ids): (&MidiSelection, &MidiView, u64),
    named: impl FnOnce(&Item) -> Option<note_map::NoteMap>,
    does: impl FnOnce(&Editing<'_>, &Beside, &Selected) -> (Vec<Edit>, Vec<Edit>),
) -> Option<Vec<Edit>> {
    let item = in_front(open, view)?;
    let beside = Beside::of(open, item, view, tempo, None);
    let content = match beside.content() {
        Some(content) => content.clone(),
        None => MidiItem::of(item)?,
    };
    let picked = beside.selected(Selected::of(selection, item.id)).kept(&content);
    let laid = Laid::of(view, &content, named(item).as_ref(), None);
    let ed = Editing {
        item: item.id,
        content: laid.as_ref().map_or(&content, |laid| &laid.content),
        rows: laid.as_ref().map(|laid| laid.beside(&content)),
        selection: &picked.notes,
        points: &picked.points,
        lanes: &view.shown_lanes(&super::lanes::lanes(&content)),
        view,
        ids,
        index: None,
        mouse: &super::mouse::MidiBindings::default(),
        measure: Some(&Measure::of(item, tempo).ahead(beside.ahead())),
    };
    let (done, heard) = does(&ed, &beside, &picked);
    Some(beside.sent(done, view).into_iter().chain(heard).collect())
}
