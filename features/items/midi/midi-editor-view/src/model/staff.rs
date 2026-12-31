//! The staff over the roll (#851): the item's notes as they're written,
//! bar under bar with the roll's, and what a press or a drag on it means.
//! The notes are the item's own, so a notehead moved here is the note moved
//! there: a press becomes the same [`At`] the roll's is, and the same
//! gestures ([`super::gesture`]) do the rest.
//!
//! - **Up and down** goes by lines and spaces, in the key written there:
//!   a step up from E in C major is F, from F♯ in G major is G.
//! - **Across** goes by what's drawn: a press between two chords is
//!   between their times, however the bar spaces them.

use std::rc::Rc;

use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use score_items::{Bar, Engraved, Geometry, Inks, Instrument, Staff, StaffNote, written};

use super::TPQ;
use super::camera::Camera;
use super::gesture::At;
use super::index::NoteIndex;
use super::measure::Measure;

/// A staff space, pixels: notes read, and the roll keeps its room.
const SPACE: f64 = 6.0;
/// How tall one staff is with room for its ledger lines and marks, and a
/// grand staff, pixels.
pub const ONE_H: f64 = 17.0 * SPACE;
pub const GRAND_H: f64 = 27.0 * SPACE;
/// Pixels a quarter note takes for its staff to be read.
pub const READS_FROM: f64 = 14.0;
/// Bars engraved together.
const PIECE: i32 = 8;
/// Engravings a quarter of an octave of zoom apart, stretched between.
const BUCKETS: f64 = 4.0;
/// Pieces kept.
const KEPT: usize = 24;
/// How far a press may miss a notehead, and move and still be only up or
/// down, pixels.
const NEAR: f64 = 2.0;
const STILL: f64 = 3.0;

/// How tall the staff over the roll is.
#[must_use]
pub fn height_of(instrument: Instrument) -> f64 {
    if instrument.staves() > 1 { GRAND_H } else { ONE_H }
}

/// A notehead where it's drawn: left, top, right, bottom, the strip's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    pub note: NoteId,
    pub area: (f64, f64, f64, f64),
}

/// Bars engraved as one, where they're drawn, ticks.
#[derive(Clone)]
pub struct Piece {
    pub music: Rc<Engraved>,
    /// What's engraved: from the bar before its own, for its clef and key.
    pub engraved: (f64, f64),
    /// What of it is shown.
    pub shown: (f64, f64),
}

/// The staff as it's drawn: what the pointer reads.
#[derive(Clone)]
pub struct Strip {
    pub staff: Staff,
    pub geometry: Geometry,
    pub heads: Vec<Head>,
    /// Where ticks are across it, left to right.
    pub times: Vec<(f64, i64)>,
}

/// What a drag on the staff started at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pressed {
    from: (f64, f64),
    /// The note taken hold of: where it is, and how high it's written.
    note: Option<(At, i32)>,
}

impl Strip {
    /// The note whose head is at `(x, y)`, the nearest of several.
    #[must_use]
    pub fn head_at(&self, (x, y): (f64, f64)) -> Option<NoteId> {
        let on = |head: &&Head| {
            let (left, top, right, bottom) = head.area;
            (left - NEAR..=right + NEAR).contains(&x) && (top - NEAR..=bottom + NEAR).contains(&y)
        };
        let away = |head: &Head| {
            let (left, top, right, bottom) = head.area;
            (x - (left + right) / 2.0).abs() + (y - (top + bottom) / 2.0).abs()
        };
        let near = self.heads.iter().filter(on);
        near.min_by(|a, b| away(a).total_cmp(&away(b))).map(|head| head.note)
    }

    /// The tick drawn at `x`: along the line between what's drawn either
    /// side of it.
    #[must_use]
    pub fn ticks_at(&self, x: f64) -> i64 {
        let after = self.times.partition_point(|(at, _)| *at <= x);
        match (after.checked_sub(1).and_then(|n| self.times.get(n)), self.times.get(after)) {
            (Some((x0, t0)), Some((x1, t1))) => {
                let along = (x - x0) / (x1 - x0).max(1e-9);
                t0 + ((t1 - t0) as f64 * along).round() as i64
            }
            (Some((_, tick)), None) | (None, Some((_, tick))) => *tick,
            (None, None) => 0,
        }
    }

    /// The pitch written at `y`, in the key at `tick`; none past the keyboard.
    #[must_use]
    pub fn pitch_at(&self, y: f64, tick: i64) -> Option<u8> {
        let (on, steps) = self.geometry.position_at(y);
        let clef = self.staff.instrument.clefs[usize::from(on.clamp(1, 2) - 1)]?;
        written::pitch_at(&self.staff, clef.bottom_line() + steps, tick)
    }

    /// Where `(x, y)` is, on no note.
    #[must_use]
    pub fn at(&self, (x, y): (f64, f64)) -> Option<At> {
        let ticks = self.ticks_at(x);
        Some(At {
            ticks,
            pitch: self.pitch_at(y, ticks)?,
        })
    }

    /// A press at `(x, y)`, on `note`'s head or on none.
    #[must_use]
    pub fn pressed(&self, from: (f64, f64), note: Option<(NoteId, Note)>) -> Pressed {
        let held = note.and_then(|(id, note)| {
            let written = self.staff.notes.iter().find(|written| written.id == id)?;
            let at = At {
                ticks: note.start,
                pitch: note.pitch,
            };
            Some((at, written::height(&self.staff, written)))
        });
        Pressed { from, note: held }
    }

    /// Where the pointer at `(x, y)` has taken what was `pressed`: a note
    /// by lines and spaces from where it's written, and as far across as
    /// the roll goes. Past the keyboard: none.
    #[must_use]
    pub fn dragged(&self, pressed: &Pressed, (x, y): (f64, f64), cam: &Camera) -> Option<At> {
        let Some((at, height)) = pressed.note else { return self.at((x, y)) };
        let across = x - pressed.from.0;
        let later = if across.abs() < STILL { 0.0 } else { across / cam.zoom * TPQ };
        let ticks = at.ticks + later.round() as i64;
        let steps = ((pressed.from.1 - y) / (self.geometry.spatium / 2.0)).round() as i32;
        let pitch = match steps {
            // Where it was: an accidental it has stays.
            0 => Some(at.pitch),
            steps => written::pitch_at(&self.staff, height + steps, ticks),
        };
        Some(At { ticks, pitch: pitch? })
    }
}

/// What of an item its staff is the same by, whatever part of it shows.
#[derive(Clone)]
struct Part {
    content: Rc<MidiItem>,
    name: String,
    /// Its clef, keys and marks on no note, with no bars and no notes.
    blank: Staff,
}

/// The staff's engravings, kept: a drag engraves again only the bars it
/// changes, a scroll only those that come in.
#[derive(Default)]
pub struct Engraver {
    part: Option<Part>,
    kept: Vec<(Staff, Geometry, Inks, Rc<Engraved>)>,
}

/// What's drawn of an item now: the content a drag would leave (of the
/// notes `near` and those held; none: no drag), over what it has.
pub struct Drawn<'a> {
    pub content: &'a MidiItem,
    pub preview: Option<(&'a MidiItem, &'a [NoteId])>,
    pub index: &'a NoteIndex,
}

impl Drawn<'_> {
    /// The notes from tick `from` to `to`, as they're written.
    fn notes(&self, (from, to): (i64, i64)) -> Vec<StaffNote> {
        let of = |midi: &MidiItem, id: NoteId| {
            let note = midi.notes.get(&id).filter(|note| !note.muted)?;
            Some(StaffNote::of(id, note, midi.notation.get(&id).map_or(&[][..], Vec::as_slice)))
        };
        let (all, _) = self.index.within((from, to), (0, 127));
        let mut notes: Vec<StaffNote> = match self.preview {
            None => all.into_iter().filter_map(|id| of(self.content, id)).collect(),
            Some((preview, near)) => {
                let near: std::collections::BTreeSet<&NoteId> = near.iter().collect();
                let still = all.into_iter().filter(|id| !near.contains(id) && !preview.notes.contains_key(id));
                let still = still.filter_map(|id| of(self.content, id));
                // A preview may have no notation: it's what the item has.
                let moved = preview.notes.iter().filter(|(_, note)| !note.muted).map(|(id, note)| {
                    let notation = preview.notation.get(id).or_else(|| self.content.notation.get(id));
                    StaffNote::of(*id, note, notation.map_or(&[][..], Vec::as_slice))
                });
                still.chain(moved).collect()
            }
        };
        notes.retain(|note| note.start < to && note.start + note.length > from);
        notes.sort_by_key(|note| (note.start, note.pitch, note.id));
        notes
    }
}

impl Engraver {
    /// The staff `content` on a track named `name` is written on.
    pub fn instrument(&mut self, content: &Rc<MidiItem>, name: &str) -> Instrument {
        let same = |part: &&Part| Rc::ptr_eq(&part.content, content) && part.name == name;
        if let Some(part) = self.part.as_ref().filter(same) {
            return part.blank.instrument;
        }
        let pitches: Vec<u8> = content.notes.values().filter(|note| !note.muted).map(|note| note.pitch).collect();
        let blank = Staff::blank(content, Instrument::for_track(name, &pitches), name);
        let instrument = blank.instrument;
        self.part = Some(Part {
            content: content.clone(),
            name: name.to_owned(),
            blank,
        });
        instrument
    }

    /// The staff [`Engraver::instrument`] last read, drawn: the bars `cam`
    /// shows across `width` pixels, `inks` its colours.
    pub fn strip(&mut self, drawn: &Drawn<'_>, measure: &Measure, (cam, width): (&Camera, f64), inks: Inks) -> Option<(Strip, Vec<Piece>)> {
        let blank = self.part.as_ref()?.blank.clone();
        if cam.zoom < READS_FROM {
            return None;
        }
        // Whole pieces, and the bar before each: the same pieces wherever
        // the roll is scrolled to.
        let first = measure.bar_at(cam.ticks_at(0.0)).bar;
        let first = (first - 1).div_euclid(PIECE) * PIECE + 1;
        let bars = measure.bars((first - 1).max(1), cam.ticks_at(width));
        let ends = (bars.first()?.start, bars.last().map(|bar| bar.start + bar.length)?);
        let staves = blank.instrument.staves();
        let staff = Staff {
            notes: drawn.notes(ends),
            seconds: bars.last()?.seconds.1,
            bars,
            ..blank
        };
        let bucket = 2f64.powf((cam.zoom.log2() * BUCKETS).round() / BUCKETS);
        let mut strip = Strip {
            geometry: Geometry {
                widths: Vec::new(),
                height: height_of(staff.instrument),
                spatium: SPACE,
                staves,
                chart: false,
            },
            staff,
            heads: Vec::new(),
            times: Vec::new(),
        };
        let mut pieces = Vec::new();
        for (from, to, lead) in pieces_of(&strip.staff.bars) {
            let geometry = Geometry {
                widths: strip.staff.bars[from..to]
                    .iter()
                    .map(|bar| bar.length as f64 / TPQ * bucket)
                    .collect(),
                ..strip.geometry.clone()
            };
            let Some(music) = self.engraved(strip.staff.window(from, to), geometry, inks) else {
                continue;
            };
            let bars = &strip.staff.bars[from..to];
            let (Some(begin), Some(own), Some(last)) = (bars.first(), bars.get(lead), bars.last()) else {
                continue;
            };
            let end = (last.start + last.length) as f64;
            let left = cam.x_of(begin.start as f64);
            let by = (cam.x_of(end) - left) / music.width.max(1e-9);
            let mut times: Vec<(f64, i64)> = Vec::new();
            for (n, bar) in bars.iter().enumerate().skip(lead) {
                times.push((cam.x_of(bar.start as f64), bar.start));
                let ended = music
                    .barlines
                    .get(n)
                    .map_or(cam.x_of((bar.start + bar.length) as f64), |x| left + x * by);
                times.push((ended, bar.start + bar.length));
            }
            for head in music.heads.iter().filter(|head| head.bar >= lead) {
                let Some(bar) = bars.get(head.bar) else { continue };
                if let Some(first) = head.boxes.first() {
                    times.push((left + (first.x0 + first.x1) / 2.0 * by, bar.start + i64::from(head.tick)));
                }
                strip.heads.extend(head.boxes.iter().zip(&head.notes).map(|(at, note)| {
                    // A head keeps its shape where the bars are stretched.
                    let (middle, half) = (left + (at.x0 + at.x1) / 2.0 * by, (at.x1 - at.x0) / 2.0);
                    Head {
                        note: *note,
                        area: (middle - half, at.y0, middle + half, at.y1),
                    }
                }));
            }
            strip.times.extend(times);
            pieces.push(Piece {
                music,
                engraved: (begin.start as f64, end),
                shown: (own.start as f64, end),
            });
        }
        // Later is never drawn before: a bar laid wider than its room
        // doesn't fold time.
        strip.times.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut latest = i64::MIN;
        strip.times.retain(|(_, tick)| {
            let keeps = *tick >= latest;
            latest = latest.max(*tick);
            keeps
        });
        Some((strip, pieces))
    }

    fn engraved(&mut self, staff: Staff, geometry: Geometry, inks: Inks) -> Option<Rc<Engraved>> {
        let same = |(of, at, with, _): &(Staff, Geometry, Inks, Rc<Engraved>)| *with == inks && *at == geometry && *of == staff;
        if let Some(n) = self.kept.iter().position(same) {
            let kept = self.kept.remove(n);
            let music = kept.3.clone();
            self.kept.push(kept);
            return Some(music);
        }
        let music = score_items::engrave_staff(&staff, &geometry, Some(inks));
        let music = Rc::new(
            music
                .inspect_err(|why| tracing::warn!(error = %why, "the staff didn't engrave"))
                .ok()?,
        );
        if self.kept.len() >= KEPT {
            self.kept.remove(0);
        }
        self.kept.push((staff, geometry, inks, music.clone()));
        Some(music)
    }
}

/// `bars` in pieces that end every [`PIECE`] bars of the song: each from
/// and to which, and how many of its first are only there to lead in.
fn pieces_of(bars: &[Bar]) -> Vec<(usize, usize, usize)> {
    let piece = |bar: &Bar| (bar.number - 1).div_euclid(PIECE);
    let mut found = Vec::new();
    let Some(begin) = bars.first() else { return found };
    // The bar before the first piece is only its lead-in.
    let mut from = usize::from(bars.len() > 1 && bars.get(1).is_some_and(|next| piece(next) != piece(begin)));
    while from < bars.len() {
        let of = piece(&bars[from]);
        let to = bars[from..]
            .iter()
            .position(|bar| piece(bar) != of)
            .map_or(bars.len(), |n| from + n);
        let lead = usize::from(from > 0);
        found.push((from - lead, to, lead));
        from = to;
    }
    found
}

/// The written lengths a panel offers: a name, and how long, ticks.
pub const LENGTHS: [(&str, i64); 8] = [
    ("1/1", 4 * TICKS_PER_QUARTER),
    ("1/2.", 3 * TICKS_PER_QUARTER),
    ("1/2", 2 * TICKS_PER_QUARTER),
    ("1/4.", TICKS_PER_QUARTER * 3 / 2),
    ("1/4", TICKS_PER_QUARTER),
    ("1/8.", TICKS_PER_QUARTER * 3 / 4),
    ("1/8", TICKS_PER_QUARTER / 2),
    ("1/16", TICKS_PER_QUARTER / 4),
];

/// What the notes selected are all written as, where they agree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Agrees {
    pub any: bool,
    pub voice: Option<u8>,
    /// Upper or lower; by the pitch.
    pub staff: Option<Option<u8>>,
    /// Another length than what's played; as played.
    pub length: Option<Option<i64>>,
    pub marks: Vec<midi_item::Mark>,
    /// Whether there are two staves to choose from.
    pub grand: bool,
}

impl Agrees {
    /// Of `notes` in `content`.
    #[must_use]
    pub fn of<'n>(content: &MidiItem, notes: impl IntoIterator<Item = &'n NoteId>, grand: bool) -> Agrees {
        let written: Vec<_> = notes
            .into_iter()
            .filter_map(|id| Some((content.notes.get(id)?.length, content.written(*id)?)))
            .collect();
        fn all<T: PartialEq>(mut each: impl Iterator<Item = T>) -> Option<T> {
            let first = each.next()?;
            each.all(|next| next == first).then_some(first)
        }
        let has = |mark: &midi_item::Mark| written.iter().all(|(_, written)| written.marks.contains(mark));
        let marks = written.first().map(|(_, first)| first.marks.clone()).unwrap_or_default();
        Agrees {
            any: !written.is_empty(),
            voice: all(written.iter().map(|(_, written)| written.voice)),
            staff: all(written.iter().map(|(_, written)| written.staff)),
            length: all(written
                .iter()
                .map(|(played, written)| (written.length != *played).then_some(written.length))),
            marks: marks.into_iter().filter(has).collect(),
            grand,
        }
    }
}
