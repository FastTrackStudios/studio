//! What the editor draws of the items open beside the one in front, and of
//! the song over the roll: the notes behind, where each item lasts, its
//! button in the list, the chords and the markers.

use std::cell::RefCell;
use std::rc::Rc;

use item::{Item, ItemId};
use midi_editor::{BandMark, MidiView};
use midi_editor_canvas::{Band, Stretch};
use midi_item::MidiItem;
use tempo_map::TempoMap;
use theme::Color;
use theme::pages::{Pages, Values};
use timebase::Timebase;
use tool::{Anchor, Rect, Value};

use crate::model::bar::Placed;
use crate::model::beside::{Beside, Ghost, Opened};
use crate::model::camera::Camera;
use crate::model::layout::{BAND_H, BAR_H, RULER_H};
use crate::model::measure;
use crate::model::rows::Lines;

/// The notes behind, each on the line it's drawn on; made again only when
/// they or the lines change.
#[derive(Clone)]
pub struct Behind {
    beside: Beside,
    lined: Rc<MidiItem>,
    pub ghosts: Rc<[Ghost]>,
}

impl Behind {
    /// `beside`'s, on `lines` as `lined` was put on them; `kept` while both
    /// are the same.
    pub fn of(beside: &Beside, lines: Option<&Lines>, lined: &Rc<MidiItem>, kept: &RefCell<Option<Behind>>) -> Behind {
        if let Some(was) = kept
            .borrow()
            .as_ref()
            .filter(|was| was.beside.same(beside) && Rc::ptr_eq(&was.lined, lined))
        {
            return was.clone();
        }
        let mut ghosts = beside.ghosts();
        if let Some(lines) = lines {
            let theirs = MidiItem {
                notes: ghosts.iter().map(|ghost| (ghost.id, ghost.note)).collect(),
                ..MidiItem::default()
            };
            let on = lines.lined(&theirs);
            for ghost in &mut ghosts {
                ghost.note = on.notes[&ghost.id];
            }
        }
        let now = Behind {
            beside: beside.clone(),
            lined: lined.clone(),
            ghosts: ghosts.into(),
        };
        *kept.borrow_mut() = Some(now.clone());
        now
    }

    /// Those between ticks `from` and `to`.
    pub fn within(&self, from: f64, to: f64) -> impl Iterator<Item = &Ghost> {
        let shown = move |ghost: &&Ghost| ghost.note.end() as f64 >= from && ghost.note.start as f64 <= to;
        self.ghosts.iter().filter(shown)
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::rgb(r, g, b)
}

/// The colour of `item` among `open`, or the look's `own`.
fn colour_of(open: &[Opened], item: ItemId, own: Color) -> Color {
    let colour = open.iter().find(|open| open.item.id == item).and_then(|open| open.colour);
    colour.map_or(own, rgb)
}

/// `ghosts` as the canvas draws them.
pub fn painted_ghosts<'a>(
    ghosts: impl Iterator<Item = &'a Ghost>,
    open: &[Opened],
    (lines, own): (Option<&Lines>, Color),
    look: usize,
) -> Vec<midi_editor_canvas::Note> {
    ghosts
        .map(|ghost| {
            let colour = colour_of(open, ghost.item, own);
            let note = &ghost.note;
            let values = Values::new()
                .color("note.color", colour)
                .num("note.velocity", f64::from(note.velocity) / 127.0)
                .flag("note.selected", false)
                .flag("note.muted", note.muted)
                .flag("note.dimmed", false)
                .flag("note.ghost", true)
                .text("note.label", "");
            midi_editor_canvas::Note {
                start: note.start as f64,
                end: note.end() as f64,
                pitch: note.pitch,
                kind: crate::view::note_kind(lines.is_some_and(|lines| lines.hits(note.pitch))),
                ghost: true,
                name: None,
                key: super::view::hash_of((values.key(), look)),
                values,
                stem: 1.0,
            }
        })
        .collect()
}

/// `bounds` as the canvas draws them: each item's page's fields.
pub fn painted_bounds(bounds: &[(ItemId, f64, f64)], open: &[Opened], front: ItemId, own: Color) -> Vec<(f64, f64, Values)> {
    bounds
        .iter()
        .map(|(item, from, to)| {
            let values = Values::new()
                .color("item.color", colour_of(open, *item, own))
                .flag("item.focused", *item == front);
            (*from, *to, values)
        })
        .collect()
}

/// An open item's button in the list as its page takes it.
pub fn chip(item: ItemId, placed: &Placed, open: &[Opened], view: &MidiView, own: Color) -> Values {
    Values::new()
        .text("item.name", &placed.label)
        .color("item.color", colour_of(open, item, own))
        .flag("item.focused", placed.on)
        .flag("item.shown", placed.on || !view.items.hidden.contains(&item))
        .flag("item.locked", view.items.locked.contains(&item))
}

/// From and to where the eye and the lock are in an open item's button.
pub fn chip_parts(pages: &Pages, width: f64) -> [(f64, f64); 2] {
    let height = midi_editor_canvas::authored(pages, "editor.itemlist").1;
    let places = pages.places("editor.itemlist", (width, height), &Values::new());
    ["eye", "lock"].map(|part| places.target(part).map_or((0.0, 0.0), |at| (at.x0, at.x1)))
}

/// A row of the song over the roll: what it's of and its stretches, on the
/// item's ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct SongBand {
    pub chords: bool,
    pub marks: Vec<(f64, f64, BandMark)>,
}

/// The rows of `bands` that `view` shows and that have something in them.
pub fn song_bands(bands: &midi_editor::Bands, view: &MidiView, (item, tempo, ahead): (&Item, &TempoMap, i64)) -> Vec<SongBand> {
    let (chords, markers) = view.bands();
    let band = |chords: bool, marks: &[BandMark]| SongBand {
        chords,
        marks: on_ticks(marks, item, tempo, ahead),
    };
    let mut shown = Vec::new();
    if chords && !bands.chords.is_empty() {
        shown.push(band(true, &bands.chords));
    }
    if markers && !bands.markers.is_empty() {
        shown.push(band(false, &bands.markers));
    }
    shown
}

/// `marks` from and to their ticks in `item`; one with no end lasts until
/// the next, the last for good.
fn on_ticks(marks: &[BandMark], item: &Item, tempo: &TempoMap, ahead: i64) -> Vec<(f64, f64, BandMark)> {
    let at = |seconds: f64| measure::ticks_at(item, tempo, Timebase::Time, seconds).map(|at| at + ahead as f64);
    let next = |from: f64| marks.iter().map(|mark| mark.from).find(|at| *at > from);
    let placed: Vec<(f64, f64, BandMark)> = marks
        .iter()
        .filter_map(|mark| {
            let to = mark.to.or_else(|| next(mark.from)).map_or(Some(f64::INFINITY), at)?;
            Some((at(mark.from)?, to, mark.clone()))
        })
        .collect();
    // One name a place: of two that start together (the song and its first
    // section), the shorter's.
    let covered = |n: usize| {
        let (from, to, _) = placed[n];
        let others = placed.iter().enumerate().filter(|(other, _)| *other != n);
        let mut together = others.filter(|(_, (start, ..))| (start - from).abs() < 1.0);
        together.any(|(other, (_, end, _))| *end < to || (*end == to && other > n))
    };
    (0..placed.len()).filter(|n| !covered(*n)).map(|n| placed[n].clone()).collect()
}

/// `bands` as the canvas draws them.
pub fn painted_bands(bands: &[SongBand], own: Color) -> Vec<Band> {
    let stretch = |(from, to, mark): &(f64, f64, BandMark)| {
        let values = Values::new()
            .text("band.name", &mark.name)
            .color("band.color", mark.colour.map_or(own, rgb))
            .flag("band.region", mark.to.is_some());
        Stretch {
            from: *from,
            to: *to,
            key: super::view::hash_of(values.key()),
            values,
        }
    };
    let painted = |band: &SongBand| {
        let stretches = band.marks.iter().map(stretch).collect();
        if band.chords {
            Band::Chords(stretches)
        } else {
            Band::Markers(stretches)
        }
    };
    bands.iter().map(painted).collect()
}

/// The keys each chord doesn't have, from its tick to its end.
pub fn off_chord(bands: &midi_editor::Bands, (item, tempo, ahead): (&Item, &TempoMap, i64)) -> Vec<(f64, f64, [bool; 12])> {
    on_ticks(&bands.chords, item, tempo, ahead)
        .into_iter()
        .filter(|(_, _, chord)| chord.tones != 0)
        .map(|(from, to, chord)| (from, to, std::array::from_fn(|class| chord.tones & (1 << class) == 0)))
        .collect()
}

/// Where `bands` are, for a script and a test: each stretch in sight, under
/// a tool bar `bar` tall.
pub fn band_anchors(bands: &[SongBand], cam: &Camera, (keys, bar, roll_w): (f64, f64, f64)) -> Vec<Anchor> {
    let in_row = |(n, band): (usize, &SongBand)| {
        let y = bar + RULER_H + n as f64 * BAND_H;
        let (id, field) = if band.chords {
            ("chord", "song_chord")
        } else {
            ("marker", "song_marker")
        };
        let place = move |(at, (from, to, mark)): (usize, &(f64, f64, BandMark))| {
            let (x0, x1) = (cam.x_of(*from).max(0.0), cam.x_of(*to).min(roll_w));
            let w = (x1 - x0).max(1.0);
            let on = Rect {
                x: keys + x0,
                y,
                w,
                h: BAND_H,
            };
            (*to > cam.left && x0 < roll_w)
                .then(|| Anchor::new(format!("{id}:{at}"), id, on).with(field, Value::Text(mark.name.as_str().into())))
        };
        band.marks.iter().enumerate().filter_map(place).collect::<Vec<_>>()
    };
    bands.iter().enumerate().flat_map(in_row).collect()
}

/// Where the notes behind are, each with its item's name.
pub fn ghost_anchors<'a>(
    ghosts: impl Iterator<Item = &'a Ghost>,
    open: &[Opened],
    cam: &Camera,
    roll: (f64, f64, f64, f64),
) -> Vec<Anchor> {
    let (roll_x, roll_y, roll_w, roll_h) = roll;
    ghosts
        .filter_map(|ghost| {
            let note = &ghost.note;
            let (x, y) = (cam.x_of(note.start as f64), cam.y_of(note.pitch));
            let end = cam.x_of(note.end() as f64);
            let seen = end > 0.0 && x < roll_w && y + cam.row > 0.0 && y < roll_h;
            let of = open.iter().find(|open| open.item.id == ghost.item)?;
            let (id, name) = (ghost.id.0, Value::Text(of.name.as_str().into()));
            let on = Rect {
                x: roll_x + x,
                y: roll_y + y,
                w: end - x,
                h: cam.row,
            };
            seen.then(|| Anchor::new(format!("ghost:{id}"), "ghost", on).with("ghost_of", name))
        })
        .collect()
}

/// Where an open item's eye and lock are in its button.
pub fn chip_anchors(item: ItemId, placed: &Placed, parts: [(f64, f64); 2], view: &MidiView) -> [Anchor; 2] {
    let name = || Value::Text(placed.label.as_str().into());
    let place = |(from, to): (f64, f64)| Rect {
        x: placed.x + from,
        y: placed.y,
        w: to - from,
        h: BAR_H,
    };
    let [eye, lock] = parts.map(place);
    let inside = format!("item:{}", item.0);
    let shown = Value::Flag(!view.items.hidden.contains(&item));
    let locked = Value::Flag(view.items.locked.contains(&item));
    [
        Anchor::new(format!("{inside}@eye"), "item@eye", eye)
            .inside(inside.clone())
            .with("item_eye", name())
            .with("on", shown),
        Anchor::new(format!("{inside}@lock"), "item@lock", lock)
            .inside(inside)
            .with("item_lock", name())
            .with("on", locked),
    ]
}
