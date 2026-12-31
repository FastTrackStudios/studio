//! The roll's rows when they aren't a key each (#843): a note map's names
//! in its order with their groups' headers, only the pitches with notes, or
//! a scale's.
//!
//! Every gesture works on [`Laid::content`]: the item with each note's
//! pitch the line it's drawn on, counted from the bottom, so a press, a
//! marquee, a stroke and a drag are the same functions on any rows.
//! [`Folded::done`] then turns what they ask for into the notes' own
//! pitches, with what a row says of the notes drawn on it, and the
//! controller that makes a pitch that row's.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use midi_editor::{MidiRows, MidiView};
use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId, NotePitch};
use note_map::convert::{Controls, SoFar, controls};
use note_map::{MapOwner, NoteMap, NoteMapAction, NoteMaps, Row, RowKey, Shape, While};
use spelling::{KeySignature, Spelling};
use track::TrackId;

use super::gesture::{Done, Editing, fresh_event};
use super::roll::Shown;

/// The most lines there are: a line is counted as a pitch is.
const MOST: usize = 128;

/// A line across the roll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A group's header; folded, its notes are on it.
    Group { name: String, folded: bool },
    /// The map's `n`th row.
    Row(usize),
    /// A pitch the map doesn't name.
    Pitch(u8),
}

/// What the rows are made from: the same again, and they're the same.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    /// Never `Auto` or `Keys`.
    shown: MidiRows,
    folded: BTreeSet<String>,
    /// The scale's pitch classes, of rows that are a scale's.
    scale: [bool; 12],
    map: NoteMap,
}

impl Asked {
    /// What `view` shows of `content`, named by `map`; none: a key a row.
    fn of(view: &MidiView, content: &MidiItem, map: Option<&NoteMap>) -> Option<Asked> {
        let shown = match (view.rows(), map) {
            (MidiRows::Auto, Some(_)) => MidiRows::Named,
            (MidiRows::Auto | MidiRows::Keys, _) => return None,
            (shown, _) => shown,
        };
        let scale = if shown == MidiRows::Scale {
            let scale = view.scale(content);
            std::array::from_fn(|class| scale.contains(60 + class as i32))
        } else {
            [false; 12]
        };
        Some(Asked {
            shown,
            folded: view.named.folded.clone(),
            scale,
            map: map.cloned().unwrap_or_default(),
        })
    }
}

/// The lines, and what's on each.
#[derive(Debug, Clone, PartialEq)]
pub struct Lines {
    asked: Asked,
    /// The bottom one first.
    lines: Vec<Line>,
    /// Which line each of the map's rows is on.
    of_row: BTreeMap<usize, u8>,
    of_pitch: BTreeMap<u8, u8>,
}

/// What a note put on a line becomes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Target {
    pitch: u8,
    channel: Option<u8>,
    held: Option<While>,
    length: Option<i64>,
    velocity: Option<u8>,
    hit: bool,
}

impl Lines {
    /// The lines `asked` makes of `content`; none when there'd be no line.
    fn of(asked: Asked, content: &MidiItem) -> Option<Lines> {
        let map = &asked.map;
        let sent = sent_for(map, content);
        let (mut rows, mut pitches) = (BTreeSet::new(), BTreeSet::new());
        for note in content.notes.values() {
            match row_of(map, note, &sent).filter(|_| asked.shown != MidiRows::Scale) {
                Some(row) => rows.insert(row),
                None => pitches.insert(note.pitch),
            };
        }
        // The top one first, each row and pitch with the line it's on.
        let mut lines: Vec<(Line, Vec<usize>)> = Vec::new();
        match asked.shown {
            MidiRows::Scale => {
                let shown = |pitch: &u8| asked.scale[usize::from(pitch % 12)] || pitches.contains(pitch);
                lines.extend((0..=127).rev().filter(shown).map(|pitch| (Line::Pitch(pitch), Vec::new())));
            }
            MidiRows::Used => {
                let named = rows.iter().map(|row| (map.rows[*row].pitch, Line::Row(*row)));
                let mut all: Vec<(u8, Line)> = named.chain(pitches.iter().map(|pitch| (*pitch, Line::Pitch(*pitch)))).collect();
                all.sort_by_key(|(pitch, _)| std::cmp::Reverse(*pitch));
                lines.extend(all.into_iter().map(|(_, line)| {
                    let rows = if let Line::Row(row) = line { vec![row] } else { Vec::new() };
                    (line, rows)
                }));
            }
            _ => {
                // More rows than there can be lines: those with no notes go first.
                let room = MOST.saturating_sub(pitches.len() + map.groups().len());
                let crowded = map.rows.len() > room;
                for group in map.groups() {
                    let of_it: Vec<usize> = (0..map.rows.len()).filter(|row| map.rows[*row].group == group).collect();
                    let folded = asked.folded.contains(group);
                    if !group.is_empty() {
                        let name = group.to_owned();
                        let on = if folded { of_it.clone() } else { Vec::new() };
                        lines.push((Line::Group { name, folded }, on));
                    }
                    if group.is_empty() || !folded {
                        let shown = of_it.into_iter().filter(|row| !crowded || rows.contains(row));
                        lines.extend(shown.map(|row| (Line::Row(row), vec![row])));
                    }
                }
                lines.extend(pitches.iter().rev().map(|pitch| (Line::Pitch(*pitch), Vec::new())));
            }
        }
        lines.truncate(MOST);
        if lines.is_empty() {
            return None;
        }
        lines.reverse();
        let (mut of_row, mut of_pitch) = (BTreeMap::new(), BTreeMap::new());
        for (at, (line, rows)) in lines.iter().enumerate() {
            of_row.extend(rows.iter().map(|row| (*row, at as u8)));
            if let Line::Pitch(pitch) = line {
                of_pitch.insert(*pitch, at as u8);
            }
        }
        Some(Lines {
            lines: lines.into_iter().map(|(line, _)| line).collect(),
            of_row,
            of_pitch,
            asked,
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Never: rows with no line are a key each.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    #[must_use]
    pub fn get(&self, line: u8) -> Option<&Line> {
        self.lines.get(usize::from(line))
    }

    /// The map's row `line` is.
    #[must_use]
    pub fn row(&self, line: u8) -> Option<&Row> {
        match self.get(line)? {
            Line::Row(row) => self.asked.map.rows.get(*row),
            Line::Group { .. } | Line::Pitch(_) => None,
        }
    }

    /// What names `line`'s row in the map, or would.
    #[must_use]
    pub fn key(&self, line: u8) -> Option<RowKey> {
        match self.get(line)? {
            Line::Pitch(pitch) => Some(RowKey::of_pitch(*pitch)),
            Line::Row(_) => self.row(line).map(Row::key),
            Line::Group { .. } => None,
        }
    }

    /// The pitch of `line`'s notes; none for a header.
    #[must_use]
    pub fn pitch(&self, line: u8) -> Option<u8> {
        self.key(line).map(|key| key.pitch)
    }

    /// Whether notes on `line` are marks, not bars.
    #[must_use]
    pub fn hits(&self, line: u8) -> bool {
        self.row(line).is_some_and(|row| row.shape == Shape::Hit)
    }

    /// The line a note is on: the bottom one when it has none of its own.
    fn line_of(&self, note: &Note, sent: &SoFar) -> u8 {
        let named = row_of(&self.asked.map, note, sent).and_then(|row| self.of_row.get(&row));
        named.or_else(|| self.of_pitch.get(&note.pitch)).copied().unwrap_or(0)
    }

    /// `content` with each note on its line.
    #[must_use]
    pub fn lined(&self, content: &MidiItem) -> MidiItem {
        let sent = sent_for(&self.asked.map, content);
        let mut lined = content.clone();
        for note in lined.notes.values_mut() {
            note.pitch = self.line_of(note, &sent);
        }
        lined
    }

    /// The row's name and colour of each of `notes`, where the map has one.
    #[must_use]
    pub fn named(&self, content: &MidiItem, notes: &[NoteId]) -> BTreeMap<NoteId, (String, Option<[u8; 3]>)> {
        let sent = sent_for(&self.asked.map, content);
        let rows = &self.asked.map.rows;
        let found = notes.iter().filter_map(|id| {
            let row = &rows[row_of(&self.asked.map, content.notes.get(id)?, &sent)?];
            Some((*id, (row.label().to_owned(), row.colour)))
        });
        found.collect()
    }

    /// Notes as drawn on the lines, put right: a hit is as wide as it's
    /// tall round where it starts, and each has its own pitch again.
    pub fn dress(&self, shown: &mut [Shown], content: &MidiItem, spelt: &BTreeMap<NoteId, Spelling>) {
        let ids: Vec<NoteId> = shown.iter().map(|note| note.id).collect();
        let named = self.named(content, &ids);
        for note in shown {
            if self.hits(note.pitch) {
                note.x -= note.h / 2.0;
                note.w = note.h;
            }
            if let Some(own) = content.notes.get(&note.id) {
                note.pitch = own.pitch;
                let spelling = spelt
                    .get(&note.id)
                    .copied()
                    .unwrap_or_else(|| KeySignature::C_MAJOR.spell(own.pitch));
                note.name = super::roll::name(spelling, own.pitch);
            }
            if let Some((name, _)) = named.get(&note.id) {
                note.name.clone_from(name);
            }
        }
    }

    /// `by` lines on from `line`, headers stepped over, never off the end.
    fn step(&self, line: u8, by: i32) -> u8 {
        let last = self.len() as i32 - 1;
        let to = (i32::from(line) + by).clamp(0, last);
        let holds = |at: &i32| self.pitch(*at as u8).is_some();
        let on = |found: Option<i32>| found.map(|at| at as u8);
        let (up, down) = ((to..=last).find(holds), (0..=to).rev().find(holds));
        let found = if by >= 0 { on(up).or(on(down)) } else { on(down).or(on(up)) };
        found.unwrap_or(line)
    }

    fn target(&self, line: u8) -> Option<Target> {
        if let Some(row) = self.row(line) {
            return Some(Target {
                pitch: row.pitch,
                channel: row.channel,
                held: row.held,
                length: row.length,
                velocity: row.velocity,
                hit: row.shape == Shape::Hit,
            });
        }
        Some(Target {
            pitch: self.pitch(line)?,
            ..Target::default()
        })
    }
}

/// What the map's controllers were sent; nothing read when it has none.
fn sent_for(map: &NoteMap, content: &MidiItem) -> SoFar {
    if map.rows.iter().any(|row| row.held.is_some()) {
        SoFar::of(content)
    } else {
        SoFar::default()
    }
}

fn row_of(map: &NoteMap, note: &Note, sent: &SoFar) -> Option<usize> {
    map.row_of(note.pitch, note.channel, |controller| {
        sent.value(note.channel, controller, note.start)
    })
}

/// An item as its rows are shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Laid {
    lines: Lines,
    /// The item with each note on its line.
    pub content: Rc<MidiItem>,
}

impl Laid {
    /// `content` on the rows `view` shows, named by `map`; none: on the
    /// keys, as it is. `was` is handed back while they'd be the same (its
    /// `content` made from this one).
    #[must_use]
    pub fn of(view: &MidiView, content: &MidiItem, map: Option<&NoteMap>, was: Option<&Laid>) -> Option<Laid> {
        let asked = Asked::of(view, content, map)?;
        if let Some(was) = was.filter(|was| was.lines.asked == asked) {
            return Some(was.clone());
        }
        let lines = Lines::of(asked, content)?;
        let content = Rc::new(lines.lined(content));
        Some(Laid { lines, content })
    }

    #[must_use]
    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    /// It beside the item it was laid from.
    #[must_use]
    pub fn beside<'a>(&'a self, real: &'a MidiItem) -> Folded<'a> {
        Folded { lines: &self.lines, real }
    }
}

/// The lines a gesture's content is on, and the item's own notes.
#[derive(Debug, Clone, Copy)]
pub struct Folded<'a> {
    pub lines: &'a Lines,
    pub real: &'a MidiItem,
}

/// A note put somewhere: from which one, its new self, and the row's controller range.
struct Put {
    from: NoteId,
    note: Note,
    held: Option<While>,
}

impl Folded<'_> {
    /// What a gesture on the lines asks for, as an edit of the item's own notes.
    #[must_use]
    pub fn done(&self, ed: &Editing<'_>, mut done: Done) -> Done {
        use MidiItemAction as A;
        let Some(action) = done.action.take() else { return done };
        let action = match action {
            A::AddNotes { notes, .. } => {
                let added = self.added(ed, notes);
                let Some((action, made)) = added else { return Done::default() };
                done.selection = done.selection.map(|_| made);
                action
            }
            A::MoveNotes {
                id,
                notes,
                ticks,
                semitones,
            } => {
                let which = ed.content.resolve(&notes);
                match self.placed(ed, &which, (ticks, semitones), None) {
                    Some(action) => action,
                    None if ticks == 0 => return Done::default(),
                    None => A::MoveNotes {
                        id,
                        notes,
                        ticks,
                        semitones: 0,
                    },
                }
            }
            A::TransposeNotes { notes, semitones, .. } => {
                let which = ed.content.resolve(&notes);
                let Some(action) = self.placed(ed, &which, (0, semitones), None) else {
                    return Done::default();
                };
                action
            }
            A::CopyNotes {
                id,
                notes,
                ticks,
                semitones,
                first,
            } => {
                let which = ed.content.resolve(&notes);
                self.placed(ed, &which, (ticks, semitones), Some(first)).unwrap_or(A::CopyNotes {
                    id,
                    notes,
                    ticks,
                    semitones: 0,
                    first,
                })
            }
            other => other,
        };
        Done {
            action: Some(action),
            ..done
        }
    }

    /// Where each of `notes` goes, `ticks` later and `lines` up. A note
    /// that stays on its line keeps its pitch, on a folded group's too.
    fn puts(&self, ed: &Editing<'_>, notes: &[NoteId], ticks: i64, by: i32) -> Vec<Put> {
        let sent = sent_for(&self.lines.asked.map, self.real);
        let put = |id: &NoteId| {
            let (own, line) = (*self.real.notes.get(id)?, ed.content.notes.get(id)?.pitch);
            let to = if by == 0 { line } else { self.lines.step(line, by) };
            let mut note = own;
            note.start += ticks;
            let held = if to == line {
                row_of(&self.lines.asked.map, &own, &sent).and_then(|row| self.lines.asked.map.rows[row].held)
            } else {
                let target = self.lines.target(to)?;
                note.pitch = target.pitch;
                note.channel = target.channel.unwrap_or(own.channel);
                target.held
            };
            if note.pitch != own.pitch {
                note.spelling = None;
            }
            Some(Put { from: *id, note, held })
        };
        notes.iter().filter_map(put).collect()
    }

    /// The controller events `puts` need, those staying where they are
    /// (all but `gone`) kept on their rows.
    fn controls(&self, ed: &Editing<'_>, puts: &[Put], gone: &[NoteId]) -> Controls {
        if puts.iter().all(|put| put.held.is_none()) {
            return Controls::default();
        }
        let map = &self.lines.asked.map;
        let sent = sent_for(map, self.real);
        let gone: BTreeSet<&NoteId> = gone.iter().collect();
        let staying = self.real.notes.iter().filter(|(id, _)| !gone.contains(id)).filter_map(|(_, note)| {
            let held = map.rows[row_of(map, note, &sent)?].held?;
            Some((note.start, note.channel, held))
        });
        let put = puts.iter().filter_map(|put| Some((put.note.start, put.note.channel, put.held?)));
        controls(self.real, staying.chain(put), fresh_event(self.real, ed.ids))
    }

    /// `notes` moved, or with `copies` copied, the copies counted from it;
    /// none when it's only a move in time.
    fn placed(&self, ed: &Editing<'_>, notes: &[NoteId], (ticks, by): (i64, i32), copies: Option<NoteId>) -> Option<MidiItemAction> {
        let puts = self.puts(ed, notes, ticks, by);
        let gone = if copies.is_some() { &[] } else { notes };
        let controls = self.controls(ed, &puts, gone);
        let changes = |put: &Put| {
            let own = self.real.notes.get(&put.from);
            own.is_some_and(|own| (own.pitch, own.channel) != (put.note.pitch, put.note.channel))
        };
        if !puts.iter().any(changes) && controls == Controls::default() {
            return None;
        }
        let places = puts.iter().map(|put| NotePitch {
            note: put.from,
            pitch: put.note.pitch,
            channel: Some(put.note.channel),
        });
        Some(MidiItemAction::PlaceNotes {
            id: ed.item,
            notes: places.collect(),
            ticks,
            copies,
            new: Vec::new(),
            remove_events: controls.remove,
            add_events: controls.add,
        })
    }

    /// `notes` drawn on lines, as their rows have them, and which there are
    /// then: one on a header is none.
    fn added(&self, ed: &Editing<'_>, notes: Vec<NewNote>) -> Option<(MidiItemAction, BTreeSet<NoteId>)> {
        let puts: Vec<Put> = notes
            .iter()
            .filter_map(|new| {
                let target = self.lines.target(new.note.pitch)?;
                let mut note = new.note;
                note.pitch = target.pitch;
                note.channel = target.channel.unwrap_or(note.channel);
                note.velocity = target.velocity.unwrap_or(note.velocity);
                // A bar dragged longer than a cell is as long as it was drawn.
                if target.hit || note.length <= ed.view.grid {
                    note.length = target.length.unwrap_or(note.length);
                }
                Some(Put {
                    from: new.id,
                    note,
                    held: target.held,
                })
            })
            .collect();
        if puts.is_empty() {
            return None;
        }
        let made = puts.iter().map(|put| put.from).collect();
        let new: Vec<NewNote> = puts
            .iter()
            .map(|put| NewNote {
                id: put.from,
                note: put.note,
            })
            .collect();
        let controls = self.controls(ed, &puts, &[]);
        let action = if controls == Controls::default() {
            MidiItemAction::AddNotes { id: ed.item, notes: new }
        } else {
            MidiItemAction::PlaceNotes {
                id: ed.item,
                notes: Vec::new(),
                ticks: 0,
                copies: None,
                new,
                remove_events: controls.remove,
                add_events: controls.add,
            }
        };
        Some((action, made))
    }
}

/// The notes on `line` muted, or playing again when all are.
#[must_use]
pub fn mute(ed: &Editing<'_>, line: u8) -> Done {
    let on: Vec<(NoteId, bool)> = notes_where(ed, |at| at == line);
    silenced(ed, &on)
}

/// Only the notes on `line` playing, or every one again.
#[must_use]
pub fn solo(ed: &Editing<'_>, line: u8) -> Done {
    let others: Vec<(NoteId, bool)> = notes_where(ed, |at| at != line);
    silenced(ed, &others)
}

fn notes_where(ed: &Editing<'_>, on: impl Fn(u8) -> bool) -> Vec<(NoteId, bool)> {
    let notes = ed.content.notes.iter().filter(|(_, note)| on(note.pitch));
    notes.map(|(id, note)| (*id, note.muted)).collect()
}

fn silenced(ed: &Editing<'_>, notes: &[(NoteId, bool)]) -> Done {
    if notes.is_empty() {
        return Done::default();
    }
    Done {
        action: Some(MidiItemAction::SetNotesMuted {
            id: ed.item,
            notes: notes.iter().map(|(id, _)| *id).collect::<Vec<_>>().into(),
            muted: !notes.iter().all(|(_, muted)| *muted),
        }),
        ..Done::default()
    }
}

/// The note map an item's shown with: whose it is (none: its instrument's
/// own), and the maps there are to take.
#[derive(Debug, Clone, PartialEq)]
pub struct Names {
    pub item: item::ItemId,
    pub track: TrackId,
    pub owner: Option<MapOwner>,
    pub map: Option<Rc<NoteMap>>,
    /// What the track's programs are called: kept when its rows are changed
    /// for another map's.
    pub programs: Vec<note_map::ProgramName>,
    pub library: Rc<Vec<NoteMap>>,
}

impl Default for Names {
    fn default() -> Names {
        Names {
            item: item::ItemId(0),
            track: TrackId(0),
            owner: None,
            map: None,
            programs: Vec::new(),
            library: Rc::default(),
        }
    }
}

impl Names {
    /// `map` as `owner` takes it: a track's programs are still called what
    /// they were, unless the map names its own.
    fn taken_by(&self, owner: MapOwner, map: &NoteMap) -> NoteMapAction {
        let mut map = map.clone();
        if owner == MapOwner::Track(self.track) && map.programs.is_empty() {
            map.programs.clone_from(&self.programs);
        }
        NoteMapAction::SetNoteNames { owner, map }
    }

    /// `action` on the map shown; on the instrument's own it's a copy the
    /// track then has.
    fn on(&self, action: impl FnOnce(MapOwner) -> NoteMapAction) -> Option<NoteMapAction> {
        let track = MapOwner::Track(self.track);
        let offered = match (self.owner, &self.map) {
            (Some(owner), _) => return Some(action(owner)),
            (None, None) => return Some(action(track)),
            (None, Some(offered)) => offered,
        };
        let maps = NoteMaps::from_maps([(track, NoteMap::clone(offered))]);
        let next = maps.apply(&action(track), |_| true).ok()?;
        Some(self.taken_by(track, next.get(track)?))
    }

    /// The map's row `key` is, or the one naming it would add.
    #[must_use]
    pub fn row(&self, key: RowKey) -> Row {
        let there = self.map.as_ref().and_then(|map| map.row(key)).cloned();
        there.unwrap_or_else(|| Row {
            channel: key.channel,
            ..Row::named(key.pitch, super::roll::key_name(key.pitch, None))
        })
    }

    fn has(&self, key: RowKey) -> bool {
        self.map.as_ref().is_some_and(|map| map.row(key).is_some())
    }

    /// Row `key` as `change` leaves it, added when the map lacks it.
    #[must_use]
    pub fn changed(&self, key: RowKey, change: impl FnOnce(&mut Row)) -> Option<NoteMapAction> {
        let mut value = self.row(key);
        change(&mut value);
        if self.has(key) {
            self.on(|owner| NoteMapAction::SetNoteName { owner, row: key, value })
        } else {
            self.on(|owner| NoteMapAction::AddNoteName {
                owner,
                row: value,
                at: None,
            })
        }
    }

    /// Row `key` where `other` is.
    #[must_use]
    pub fn moved(&self, key: RowKey, other: RowKey) -> Option<NoteMapAction> {
        let to = self.map.as_ref()?.rows.iter().position(|row| row.key() == other)?;
        if key == other || !self.has(key) {
            return None;
        }
        self.on(|owner| NoteMapAction::MoveNoteName { owner, row: key, to })
    }

    #[must_use]
    pub fn removed(&self, key: RowKey) -> Option<NoteMapAction> {
        self.has(key)
            .then(|| self.on(|owner| NoteMapAction::RemoveNoteName { owner, row: key }))
            .flatten()
    }

    /// The library's map `name` taken: the track's from now, or with
    /// `notes` the item's, its notes rewritten for it.
    #[must_use]
    pub fn taken(&self, name: &str, content: &MidiItem, ids: u64, notes: bool) -> (Option<MidiItemAction>, Option<NoteMapAction>) {
        let Some(map) = self.library.iter().find(|map| map.name == name) else {
            return (None, None);
        };
        let from = self.map.as_ref().filter(|_| notes);
        let Some(from) = from else {
            let owner = self.owner.unwrap_or(MapOwner::Track(self.track));
            return (None, Some(self.taken_by(owner, map)));
        };
        let parts = note_map_library::parts();
        let to = note_map::convert::converted(content, &BTreeSet::new(), (from, map), &parts, fresh_event(content, ids));
        let rewritten = (!to.is_empty()).then(|| MidiItemAction::PlaceNotes {
            id: self.item,
            notes: to.notes,
            ticks: 0,
            copies: None,
            new: Vec::new(),
            remove_events: to.controls.remove,
            add_events: to.controls.add,
        });
        let owner = MapOwner::Item(self.item);
        (rewritten, Some(self.taken_by(owner, map)))
    }
}
