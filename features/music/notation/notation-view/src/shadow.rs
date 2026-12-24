//! The note under the pointer in note input, before it is entered:
//! MuseScore's shadow note. Where the pointer is becomes a place in the
//! music (a bar, a tick, a line of the staff), the note is drawn there, and
//! a click enters it there: the drawing and the click both ask [`under`],
//! so what is seen is what is entered.

use chord_chart::chart::ChartClef;
use engraver::engraver::fonts::bundle::ChartFontBundle;
use keyflow_lang::edit::{Duration, Pitch, Pos, Score, Value};
use kurbo::{Affine, BezPath, Shape as _};
use tool::{Anchor, Geometry, Point, Rect};

use crate::modes::{self, Input, Model};

/// How far off the staff a note is offered, in half spaces: five ledger
/// lines each way. Further is another line's, or the page's words.
const REACH: i32 = 11;
/// How far beside a bar the pointer is still in it, in staff spaces (left
/// of a line's first bar are its clef and its section's label).
const BESIDE: f64 = 1.5;
/// How much nearer the line being written counts, up and down: its notes on
/// ledger lines reach toward the next line's staff.
const WRITING_LINE: f64 = 0.6;

/// The note a click enters, and where it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    /// Where in the music.
    pub at: Pos,
    /// Its staff line, in half spaces down from the top line.
    pub line: i32,
    /// Its pitch's step ([`Pitch::step`]), read in the bar's clef.
    pub step: i32,
    /// Its head's left, and the staff's top, on the page.
    pub x: f64,
    pub top: f64,
    /// A staff space, in the page's units.
    pub space: f64,
    pub duration: Duration,
    /// The accidental armed for it.
    pub accidental: Option<i8>,
    pub rest: bool,
}

/// The note a click at `at` enters, or None where there is no staff.
#[must_use]
pub fn under(geometry: &Geometry, model: &Model, input: &Input, at: Point) -> Option<Shadow> {
    let state = &input.state;
    let (Pos { bar: index, tick }, x, rect) = place(geometry, model, input, at)?;
    let space = rect.h / 4.0;
    let line = ((at.y - rect.y) / (space / 2.0)).round() as i32;
    if !(-REACH..=8 + REACH).contains(&line) {
        return None;
    }
    Some(Shadow {
        at: Pos { bar: index, tick },
        line,
        step: middle_line(clef_of(model, index)?).step() - (line - 4),
        x,
        top: rect.y,
        space,
        duration: state.duration,
        accidental: state.accidental,
        rest: state.rest,
    })
}

/// The place in the music nearest `at`, however far above or below the
/// staff, by the grid of the length chosen: with its x and its bar's staff.
#[must_use]
pub fn place(geometry: &Geometry, model: &Model, input: &Input, at: Point) -> Option<(Pos, f64, Rect)> {
    let bar = bar_near(geometry, input.state.cursor.bar as u32 + 1, at)?;
    let index = (bar.num("number") as u32).checked_sub(1)? as usize;
    let length = model.score.bars.get(index)?.length;
    let places = places(geometry, &model.score, bar, length, grid(input.state.duration, bar));
    let (tick, x) = snapped(&places, bar.rect.x + bar.rect.w, at.x)?;
    Some((Pos { bar: index, tick }, x, bar.rect))
}

/// The bar the pointer is at: over it, above or below it, the line of bar
/// `writing` favoured.
fn bar_near(geometry: &Geometry, writing: u32, at: Point) -> Option<&Anchor> {
    let line = geometry
        .of_kind("bar")
        .find(|bar| bar.num("number") as u32 == writing)
        .map(|bar| bar.rect.y);
    let beside = |rect: &Rect| (rect.x - at.x).max(at.x - (rect.x + rect.w)).max(0.0);
    let away = |rect: &Rect| {
        let dy = (rect.y - at.y).max(at.y - (rect.y + rect.h)).max(0.0);
        let dy = if line.is_some_and(|y| (y - rect.y).abs() < 1.0) {
            dy * WRITING_LINE
        } else {
            dy
        };
        dy.hypot(beside(rect))
    };
    geometry
        .of_kind("bar")
        .min_by(|a, b| away(&a.rect).total_cmp(&away(&b.rect)))
        .filter(|bar| beside(&bar.rect) <= BESIDE * bar.rect.h / 4.0)
}

/// How far apart notes of `duration` are offered in a stretch with nothing
/// written in it: the value itself, a dotted one's dot counted only where
/// the beat is dotted (6/8).
fn grid(duration: Duration, bar: &Anchor) -> u32 {
    let compound = bar.num("unit") as u32 == 8 && (bar.num("beats") as u32).is_multiple_of(3);
    if compound {
        duration.ticks()
    } else {
        Duration { dots: 0, ..duration }.ticks()
    }
    .max(1)
}

/// Where in `bar` a note may go: each thing drawn in it, and between two of
/// them every `grid` ticks of the bar (an empty bar is one rest, and takes
/// a quarter on each beat). Each place's tick and x.
fn places(geometry: &Geometry, score: &Score, bar: &Anchor, length: u32, grid: u32) -> Vec<(u32, f64)> {
    let mut slots: Vec<(u32, f64)> = geometry
        .of_kind("beat")
        .filter(|slot| slot.parent.as_deref() == Some(bar.id.as_str()))
        .map(|slot| {
            (
                modes::pos(score, bar.num("number") as u32, slot.num("tick") as i32).tick,
                slot.rect.x,
            )
        })
        .filter(|(tick, _)| *tick < length)
        .collect();
    slots.sort_by_key(|(tick, _)| *tick);
    if slots.is_empty() {
        slots.push((0, bar.rect.x));
    }
    let end = (length, bar.rect.x + bar.rect.w);
    let mut out = Vec::new();
    for (i, &(tick, x)) in slots.iter().enumerate() {
        let (next, next_x) = slots.get(i + 1).copied().unwrap_or(end);
        out.push((tick, x));
        let mut between = (tick / grid + 1) * grid;
        while between < next {
            out.push((between, x + (next_x - x) * f64::from(between - tick) / f64::from(next - tick)));
            between += grid;
        }
    }
    out
}

/// The place `x` is at: up to half way to the next is this one's.
fn snapped(places: &[(u32, f64)], right: f64, x: f64) -> Option<(u32, f64)> {
    let nexts = places.iter().skip(1).map(|(_, x)| *x).chain([right]);
    places
        .iter()
        .zip(nexts)
        .find(|((_, from), to)| x < from + (to - from) / 2.0)
        .map(|(place, _)| *place)
        .or(places.last().copied())
}

/// The clef bar `index` (from 0) is drawn in, as the engraver reads it: its
/// section's, else the chart's.
fn clef_of(model: &Model, index: usize) -> Option<ChartClef> {
    let mut before = 0;
    for section in keyflow_lang::edit::sections(&model.chart) {
        before += section.measures().len();
        if index < before {
            return Some(section.clef.unwrap_or_else(|| model.chart.clef()));
        }
    }
    None
}

/// The pitch on a clef's middle line.
fn middle_line(clef: ChartClef) -> Pitch {
    match clef {
        ChartClef::Treble | ChartClef::Percussion => Pitch::new('B', 0, 4),
        ChartClef::Bass => Pitch::new('D', 0, 3),
        ChartClef::Alto => Pitch::new('C', 0, 4),
        ChartClef::Tenor => Pitch::new('A', 0, 3),
    }
}

/// A shadow as shapes to fill: SVG paths, and the box they are in on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub shapes: Vec<String>,
    pub rect: Rect,
}

impl Shadow {
    /// The note as it will be engraved: its head, stem, flag and dots, the
    /// accidental armed, its ledger lines; or the rest. None without the
    /// music fonts.
    #[must_use]
    pub fn ink(&self) -> Option<Ink> {
        let fonts = ChartFontBundle::shared().ok()?;
        // In staff spaces from the head's left and the staff's top; a font's
        // outlines are y up.
        let glyph = |c: char, x: f64, y: f64| Some(Affine::translate((x, y)) * Affine::FLIP_Y * fonts.glyph_outline(c, 4.0)?);
        let bar = |x0: f64, y0: f64, x1: f64, y1: f64| kurbo::Rect::new(x0, y0, x1, y1).to_path(0.01);
        let mut shapes: Vec<BezPath> = Vec::new();
        let y = f64::from(self.line) / 2.0;
        let value = self.duration.value;
        // Where the dots go: past the head or the flag, never on a line.
        let mut right;
        let mut dots_y = if self.line % 2 == 0 { y - 0.5 } else { y };
        if self.rest {
            let (c, y) = match value {
                Value::Whole => ('\u{E4E3}', 1.0),
                Value::Half => ('\u{E4E4}', 2.0),
                Value::Quarter => ('\u{E4E5}', 2.0),
                Value::Eighth => ('\u{E4E6}', 2.0),
                Value::Sixteenth => ('\u{E4E7}', 2.0),
                Value::ThirtySecond => ('\u{E4E8}', 2.0),
                Value::SixtyFourth => ('\u{E4E9}', 2.0),
            };
            let rest = glyph(c, 0.0, y)?;
            right = rest.bounding_box().x1;
            dots_y = 1.5;
            shapes.push(rest);
        } else {
            let head = glyph(
                match value {
                    Value::Whole => '\u{E0A2}',
                    Value::Half => '\u{E0A3}',
                    _ => '\u{E0A4}',
                },
                0.0,
                y,
            )?;
            let width = head.bounding_box().x1;
            right = width;
            shapes.push(head);
            // Ledger lines, out to the note's.
            for line in (self.line..=-2).chain(10..=self.line).filter(|line| line % 2 == 0) {
                let y = f64::from(line) / 2.0;
                shapes.push(bar(-0.55, y - 0.08, width + 0.55, y + 0.08));
            }
            let flags: u8 = match value {
                Value::Eighth => 1,
                Value::Sixteenth => 2,
                Value::ThirtySecond => 3,
                Value::SixtyFourth => 4,
                _ => 0,
            };
            if value != Value::Whole {
                let up = self.line > 4;
                let long = 3.5 + 0.75 * f64::from(flags.saturating_sub(2));
                let (x, tip) = if up { (width - 0.12, y - long) } else { (0.0, y + long) };
                shapes.push(bar(x, tip.min(y), x + 0.12, tip.max(y)));
                if flags > 0 {
                    // Up and down, an eighth's to a sixty-fourth's, in SMuFL's order.
                    let c = char::from_u32(0xE240 + 2 * u32::from(flags - 1) + u32::from(!up))?;
                    let flag = glyph(c, x, tip)?;
                    if up {
                        right = right.max(flag.bounding_box().x1);
                    }
                    shapes.push(flag);
                }
            }
            if let Some(alter) = self.accidental {
                let sign = glyph(
                    match alter {
                        2.. => '\u{E263}',
                        1 => '\u{E262}',
                        0 => '\u{E261}',
                        -1 => '\u{E260}',
                        _ => '\u{E264}',
                    },
                    0.0,
                    y,
                )?;
                shapes.push(Affine::translate((-0.3 - sign.bounding_box().x1, 0.0)) * sign);
            }
        }
        for _ in 0..self.duration.dots {
            let dot = glyph('\u{E1E7}', right + 0.35, dots_y)?;
            right = dot.bounding_box().x1;
            shapes.push(dot);
        }
        let bounds = shapes.iter().map(|shape| shape.bounding_box()).reduce(|a, b| a.union(b))?;
        // On the page, from the corner of the box they fill.
        let place = Affine::scale(self.space) * Affine::translate((-bounds.x0, -bounds.y0));
        Some(Ink {
            shapes: shapes.into_iter().map(|shape| (place * shape).to_svg()).collect(),
            rect: Rect {
                x: self.x + bounds.x0 * self.space,
                y: self.top + bounds.y0 * self.space,
                w: bounds.width() * self.space,
                h: bounds.height() * self.space,
            },
        })
    }
}

#[cfg(test)]
mod tests;
