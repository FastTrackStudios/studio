//! Grace notes: one or two small notes before a melody note, taking no time.
//! A drum's flam (`-flam`) and drag (`-drag`) are on the note's own line;
//! others are written with their pitches (`-grace:B3.C4`).

use kurbo::{BezPath, Point, Rect};
use peniko::Color;

use super::types::{BarAccidentals, MeasureMelodyData, MelodyNoteSegment, melody_pitch_to_line_for_clef_and_key};
use crate::chart::melody::grace_pitches;
use crate::engraver::layout::tlayout::Accidental;
use crate::engraver::layout::tlayout::note::glyphs;
use crate::engraver::notation::MeasureScene;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;

/// The size of a grace note beside a full one.
const SCALE: f64 = 0.66;
/// How wide its head is, in spaces.
const HEAD: f64 = 1.18 * SCALE;
/// Between the last one and what stands left of the note, in spaces.
const GAP: f64 = 0.45;
/// Between two of them.
const BETWEEN: f64 = 0.3;
/// How long its stem is.
const STEM: f64 = 3.5 * SCALE;
/// What a full accidental takes left of its head.
const ACCIDENTAL: f64 = 1.4;
/// What a ghost note's parenthesis takes.
const PARENTHESIS: f64 = 0.5;

/// The grace notes before one note.
#[derive(Debug, Clone, PartialEq)]
pub struct GraceNotes {
    /// Each one's staff line and accidental, first to last.
    heads: Vec<(i32, Accidental)>,
    /// The lowest line of the note they lead to.
    to: i32,
    /// What stands left of that note's head, in spaces.
    clear: f64,
}

/// The grace notes `segment` has: their lines, and the accidentals they show
/// in a bar that has `shown` its own so far.
pub(super) fn heads(segment: &MelodyNoteSegment, data: &MeasureMelodyData, shown: &mut BarAccidentals) -> Vec<(i32, Accidental)> {
    let Some(octave) = segment.octave else { return Vec::new() };
    let own = || (segment.pitch.clone(), octave);
    let pitches = segment.articulations.iter().find_map(|mark| match mark.as_str() {
        "flam" => Some(vec![own()]),
        "drag" => Some(vec![own(), own()]),
        named => grace_pitches(named),
    });
    let head = |(pitch, octave): (String, u8)| {
        let (line, _) = melody_pitch_to_line_for_clef_and_key(&pitch, octave, data.clef, data.key_signature);
        (line, shown.display(&pitch, line, data.key_signature, false))
    };
    pitches.unwrap_or_default().into_iter().map(head).collect()
}

/// `segment` without its grace notes: a cue note has none.
pub(super) fn without(segment: &MelodyNoteSegment) -> MelodyNoteSegment {
    let mut plain = segment.clone();
    plain
        .articulations
        .retain(|mark| !matches!(mark.as_str(), "flam" | "drag") && grace_pitches(mark).is_none());
    plain
}

/// The room left of each note of `data`'s first voice, in spaces, for `own`,
/// its grace notes, and for those of the `lower` voices on the same beat.
pub(super) fn rooms(own: &[(usize, GraceNotes)], data: &MeasureMelodyData, lower: &[(u8, &[MelodyNoteSegment])]) -> Vec<f64> {
    let places = onsets(&data.segments);
    let mut rooms = vec![0.0; places.len()];
    for (i, graces) in own {
        rooms[*i] = graces.room();
    }
    for (_, segments) in lower {
        for (segment, at) in segments.iter().zip(onsets(segments)) {
            let heads = heads(segment, data, &mut BarAccidentals::default());
            let place = places.iter().position(|place| (place - at).abs() < 1e-6);
            if let (Some(i), false) = (place, heads.is_empty()) {
                let graces = GraceNotes::before(segment, heads, &[(0, segment.accidental)]);
                rooms[i] = graces.room().max(rooms[i]);
            }
        }
    }
    rooms
}

/// The beat each of `segments` starts on.
fn onsets(segments: &[MelodyNoteSegment]) -> Vec<f64> {
    let start = |at: &mut f64, segment: &MelodyNoteSegment| {
        let here = *at;
        *at += segment.beats;
        Some(here)
    };
    segments.iter().scan(0.0, start).collect()
}

/// Each note's grace notes drawn into `result`, the bar laid out.
pub(super) fn draw(result: &mut MeasureScene, graces: &[(usize, GraceNotes)], spatium: f64) {
    let notes = result.segments.iter().filter(|segment| segment.seg_type.is_chord_rest());
    let places: Vec<f64> = notes.map(|segment| segment.x).collect();
    for (i, graces) in graces {
        if let Some(x) = places.get(*i) {
            result
                .scene
                .add_child(SceneNode::anonymous_leaf(graces.commands(Point::new(*x, 0.0), spatium)));
        }
    }
}

impl GraceNotes {
    /// Those of `heads` before `segment`, whose own heads are `note`.
    pub(super) fn before(segment: &MelodyNoteSegment, heads: Vec<(i32, Accidental)>, note: &[(i32, Accidental)]) -> Self {
        let altered = note.iter().any(|(_, accidental)| *accidental != Accidental::None);
        let ghost = segment.articulations.iter().any(|mark| mark == "ghost");
        let room = |stands: bool, room: f64| if stands { room } else { 0.0 };
        Self {
            heads,
            to: note.iter().map(|(line, _)| *line).min().unwrap_or(0),
            clear: room(altered, ACCIDENTAL) + room(ghost, PARENTHESIS),
        }
    }

    /// Where each head starts, in spaces from the note's own: left of it.
    fn columns(&self) -> Vec<f64> {
        let mut right = -(self.clear + GAP);
        let mut columns: Vec<f64> = Vec::with_capacity(self.heads.len());
        for (_, accidental) in self.heads.iter().rev() {
            columns.push(right - HEAD);
            right -= HEAD + accidental_width(*accidental) + BETWEEN;
        }
        columns.reverse();
        columns
    }

    /// The room they take left of the note's head, in spaces.
    pub(super) fn room(&self) -> f64 {
        match (self.columns().first(), self.heads.first()) {
            (Some(x), Some((_, accidental))) => accidental_width(*accidental) - x,
            _ => 0.0,
        }
    }

    /// What draws them, stems up, the note's own head starting at `note` on
    /// the staff's middle line.
    fn commands(&self, note: Point, spatium: f64) -> Vec<PaintCommand> {
        let at = |x: f64, y: f64| note + kurbo::Vec2::new(x, y) * spatium;
        let small = |glyph, x, y| PaintCommand::glyph(glyph, at(x, y), spatium * SCALE, Color::BLACK);
        let columns = self.columns();
        let ys = || self.heads.iter().map(|(line, _)| y_of(*line));
        let top = ys().fold(f64::INFINITY, f64::min) - STEM;
        let mut out = Vec::new();
        for ((x, y), (line, accidental)) in columns.iter().zip(ys()).zip(&self.heads) {
            out.push(small(glyphs::NOTEHEAD_BLACK, *x, y));
            out.extend(accidental.glyph().map(|glyph| small(glyph, x - accidental_width(*accidental), y)));
            let ledger = |line: i32| {
                let (from, to) = (at(x - 0.2, y_of(line)), at(x + HEAD + 0.2, y_of(line)));
                PaintCommand::line(from, to, Color::BLACK, 0.12 * spatium)
            };
            out.extend(ledgers(*line).map(ledger));
            let (foot, tip) = (at(stem_x(*x), y - 0.168 * SCALE), at(stem_x(*x), top));
            out.push(PaintCommand::line(foot, tip, Color::BLACK, 0.08 * spatium));
        }
        if let (Some(first), Some(last)) = (columns.first(), columns.last()) {
            let (first, last) = (stem_x(*first), stem_x(*last));
            if self.heads.len() > 1 {
                let beam = |y: f64| {
                    let (from, to) = (at(first - 0.04, y), at(last + 0.04, y + 0.3));
                    PaintCommand::filled_rect(Rect::from_points(from, to), Color::BLACK)
                };
                out.extend([beam(top), beam(top + 0.5)]);
            } else {
                out.push(small('\u{E240}', first - 0.04, top));
                let slash = (at(first - 0.5, top + 1.25), at(first + 0.7, top + 0.35));
                out.push(PaintCommand::line(slash.0, slash.1, Color::BLACK, 0.1 * spatium));
            }
        }
        if let (Some(x), Some(y)) = (columns.first(), ys().next()) {
            let (from, to) = (at(x + HEAD / 2.0, y + 0.55), at(-0.1, y_of(self.to) + 0.6));
            out.push(PaintCommand::filled_path(slur(from, to, spatium), Color::BLACK));
        }
        out
    }
}

/// A small slur under the notes, from one point to another.
fn slur(from: Point, to: Point, spatium: f64) -> BezPath {
    let middle = |down: f64| Point::new((from.x + to.x) / 2.0, from.y.max(to.y) + down * spatium);
    let mut path = BezPath::new();
    path.move_to(from);
    path.quad_to(middle(0.75), to);
    path.quad_to(middle(0.5), from);
    path.close_path();
    path
}

/// How far down from the middle line `line` is, in spaces.
fn y_of(line: i32) -> f64 {
    -f64::from(line) / 2.0
}

/// Where the stem of a head that starts at `x` is.
fn stem_x(x: f64) -> f64 {
    x + HEAD - 0.04
}

/// What a grace note's accidental takes left of its head.
fn accidental_width(accidental: Accidental) -> f64 {
    match accidental {
        Accidental::None => 0.0,
        accidental => accidental.width() * SCALE + 0.12,
    }
}

/// The ledger lines a head on `line` needs, outside the staff's five.
fn ledgers(line: i32) -> impl Iterator<Item = i32> {
    (3..=line.abs() / 2).map(move |nth| 2 * nth * line.signum())
}
