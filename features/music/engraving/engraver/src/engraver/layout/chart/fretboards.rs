//! The fretboard diagrams under a chart's title (`\fretboards = guitar`):
//! each chord of it once, in the order it comes, as it is held.

use chord_chart::chord::fretboard::{Fretted, Shape, shape_of};
use kurbo::{Circle, Point, Rect, RoundedRect, Shape as _};
use peniko::Color;

use super::ChartLayoutEngine;
use super::chord_layout::chord_to_harmony_params;
use super::chord_renderer::is_placeholder_chord;
use crate::chart::Chart;
use crate::chart::types::ChordInstance;
use crate::engraver::layout::tlayout::harmony::harmony_layout;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::{FillRule, FontStyle, FontWeight, LineCap, PaintCommand, TextAnchor};

/// The gap between two strings, in staff spaces.
const STRING: f64 = 0.95;
/// The gap between two frets, in staff spaces.
const FRET: f64 = 1.25;
/// How big the symbol over a diagram is, of the chart's own.
const SYMBOL: f64 = 0.6;
/// The room between two diagrams, in staff spaces: their fret's number too.
const BETWEEN: f64 = 3.2;

/// Each chord of `chart` once, and the shape it is held in.
fn held(chart: &Chart, on: Fretted) -> Vec<(&ChordInstance, Shape)> {
    let own = chart.settings.frets();
    let mut named: Vec<(&ChordInstance, Shape)> = Vec::new();
    // What each sounds on: a `4` is another chord in another key.
    let mut roots = Vec::new();
    let chords = chart
        .sections
        .iter()
        .enumerate()
        .flat_map(|(at, section)| section.measures().iter().enumerate().map(move |(bar, measure)| (at, bar, measure)))
        .flat_map(|(at, bar, measure)| measure.chords.iter().map(move |chord| (at, bar, chord)));
    for (section, bar, chord) in chords {
        let symbol = &chord.full_symbol;
        if is_placeholder_chord(symbol) {
            continue;
        }
        let key = chart.key_of(section, bar, chord);
        let root = chord.parsed.root.resolve(key).map(|note| note.semitone % 12);
        let known = named
            .iter()
            .zip(&roots)
            .any(|((there, _), on)| there.full_symbol == *symbol && *on == root);
        if known {
            continue;
        }
        let written = own
            .iter()
            .find(|(name, shape)| {
                name == symbol
                    && shape.frets.len() == on.strings().len()
                    && (!chord.parsed.root.is_key_relative() || shape.sounds(&chord.parsed, key, on))
            })
            .map(|(_, shape)| shape.clone());
        if let Some(shape) = written.or_else(|| shape_of(&chord.parsed, key, on)) {
            named.push((chord, shape));
            roots.push(root);
        }
    }
    named
}

/// `shape`'s diagram, its nut's left end at `at`, `space` a staff space.
fn diagram(shape: &Shape, at: Point, space: f64) -> Vec<PaintCommand> {
    let ink = Color::BLACK;
    let (string, fret) = (space * STRING, space * FRET);
    let strings = shape.frets.len();
    let (first, shown) = (shape.first_fret(), shape.shown());
    let right = at.x + string * (strings - 1) as f64;
    let bottom = at.y + fret * f64::from(shown);
    let line = |from: Point, to: Point, width: f64| PaintCommand::Line {
        start: from,
        end: to,
        width,
        color: ink,
        line_cap: LineCap::Butt,
    };
    let filled = |path: kurbo::BezPath| PaintCommand::Fill {
        path,
        color: ink,
        fill_rule: FillRule::NonZero,
    };
    let thin = space * 0.1;
    let mut drawn: Vec<PaintCommand> = (0..=shown)
        .map(|n| {
            let y = at.y + fret * f64::from(n);
            // The nut, when the neck is shown from its top.
            let width = if n == 0 && first == 1 { space * 0.4 } else { thin };
            line(Point::new(at.x - thin / 2.0, y), Point::new(right + thin / 2.0, y), width)
        })
        .collect();
    let x_of = |n: usize| at.x + string * n as f64;
    let y_of = |n: u8| at.y + fret * (f64::from(n - first) + 0.5);
    let dot = string * 0.4;
    for (n, held) in shape.frets.iter().enumerate() {
        let x = x_of(n);
        drawn.push(line(Point::new(x, at.y), Point::new(x, bottom), thin));
        let above = Point::new(x, at.y - space * 0.75);
        let small = space * 0.28;
        match *held {
            None => {
                for by in [-1.0, 1.0] {
                    let from = Point::new(above.x - small, above.y - small * by);
                    let to = Point::new(above.x + small, above.y + small * by);
                    drawn.push(line(from, to, thin));
                }
            }
            Some(0) => drawn.push(PaintCommand::Stroke {
                path: Circle::new(above, small).to_path(0.05),
                color: ink,
                width: thin,
                line_cap: LineCap::Butt,
                line_join: Default::default(),
                dash_pattern: Vec::new(),
                dash_offset: 0.0,
            }),
            Some(at_fret) => drawn.push(filled(Circle::new(Point::new(x, y_of(at_fret)), dot).to_path(0.05))),
        }
    }
    if let Some((at_fret, from, to)) = shape.barre() {
        let y = y_of(at_fret);
        let across = Rect::new(x_of(from), y - dot, x_of(to), y + dot);
        drawn.push(filled(RoundedRect::from_rect(across, 0.0).to_path(0.05)));
    }
    if first > 1 {
        drawn.push(PaintCommand::Text {
            text: format!("{first}fr"),
            font_family: "sans-serif".to_owned(),
            font_size: space * 1.3,
            position: Point::new(right + space * 0.7, y_of(first) + space * 0.45),
            color: ink,
            anchor: TextAnchor::Start,
            weight: FontWeight::Normal,
            style: FontStyle::Normal,
        });
    }
    drawn
}

impl ChartLayoutEngine {
    /// The diagrams of `chart`'s chords, in rows from `at` to `right`: the
    /// height they take, none when it asks for none.
    pub(super) fn add_fretboards(&self, root: &mut SceneNode, chart: &Chart, at: Point, right: f64) -> f64 {
        let Some(on) = chart.settings.fretboards().filter(|_| !self.config.snippet_mode) else {
            return 0.0;
        };
        let held = held(chart, on);
        if held.is_empty() {
            return 0.0;
        }
        let space = self.config.spatium;
        let mut style = self.config.harmony_style.clone();
        style.root_size *= SYMBOL;
        let symbol_room = style.root_size + space * 1.3;
        let neck = space * STRING * (on.strings().len() - 1) as f64;
        let step = neck + space * BETWEEN;
        let a_row = (((right - at.x + space * BETWEEN) / step).floor() as usize).max(1);
        let mut y = at.y;
        for row in held.chunks(a_row) {
            let nut = y + symbol_room;
            let mut tallest = 0;
            for (n, (chord, shape)) in row.iter().enumerate() {
                let x = at.x + space * 0.5 + step * n as f64;
                let (laid, mut symbol) = harmony_layout(&chord_to_harmony_params(chord, &style));
                let middle = x + neck / 2.0 - laid.bounds.center().x;
                symbol.transform = kurbo::Affine::translate((middle, nut - space * 1.5)) * symbol.transform;
                root.add_child(symbol);
                root.add_child(SceneNode::anonymous_leaf(diagram(shape, Point::new(x, nut), space)));
                tallest = tallest.max(shape.shown());
            }
            y = nut + space * (FRET * f64::from(tallest) + 1.2);
        }
        y + space * 2.5 - at.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_written_for_a_number_is_only_for_the_key_it_sounds_in() {
        let shapes = |key: &str, bars: &str| -> Vec<String> {
            let text = format!("Song - Band\n{key} 90bpm 4/4\n\\frets = \"4 x33211\"\n\nVS 2\n{bars}\n");
            let chart = keyflow_lang::text::chart::parse_chart(&text).expect("parses");
            held(&chart, Fretted::Guitar).iter().map(|(_, shape)| shape.to_string()).collect()
        };
        assert_eq!(shapes("#C", "4\n#G 4"), ["x33211", "x32010"]);
        assert_eq!(shapes("#C", "4 // #G 4 //\n1"), ["x33211", "x32010", "320003"]);
        assert!(!shapes("#D", "4\n4").contains(&"x33211".to_owned()));
    }
}
