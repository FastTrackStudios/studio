//! What crosses a barline: ties, slurs, hairpins and gradual tempo changes, drawn once every bar of
//! a line stands where it will. A bar laid by itself can't know where the
//! next one's first note is, so it leaves its open ends here
//! ([`OpenArcs`]) and the line draws each curve in one piece. One that
//! crosses a line break is drawn in two: to the end of its line, and in from
//! the start of the next.

use std::borrow::Cow;

use kurbo::{Affine, Point, Rect};
use peniko::Color;

use super::notation_renderer::{CUE_FONT, CUE_FONT_SIZE_SP, cue_width, hairpins_through};
use crate::chart::notations::{Hairpin, HairpinKind, Placement};
use crate::chart::{GradualTempo, Measure, Pace};
use crate::engraver::layout::tlayout::{
    SlurDirection, SlurEndpoint, SlurObstacle, SlurTieConfig, SlurTieLayout, layout_slur_with_obstacles, layout_tie,
};
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;

/// The least a tie's second half shows of itself on a new line, in spaces.
const SHORTEST_ARRIVAL_SP: f64 = 1.6;

/// A tie that leaves its bar: where it starts (from the bar's left edge and
/// the staff's middle line) and the side it curves to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenTie {
    pub x: f64,
    pub y: f64,
    pub below: bool,
    /// Whether it joins rhythm slashes, not noteheads.
    pub on_slash: bool,
}

/// A slur's one end in a bar, with the notes between it and the barline.
#[derive(Debug, Clone, PartialEq)]
pub struct SlurEnd {
    pub x: f64,
    pub y: f64,
    pub under: Vec<Rect>,
}

/// A bar's curves with an end in another bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenArcs {
    pub ties: Vec<OpenTie>,
    /// The ends of slurs from bars before, the innermost first.
    pub slurs_in: Vec<SlurEnd>,
    /// The starts of slurs into bars after, the outermost first.
    pub slurs_out: Vec<SlurEnd>,
    /// Every note of the bar, for a slur that passes right over it.
    pub notes: Vec<Rect>,
    /// The left edge of the bar's first head; none when it opens on a rest.
    pub first_head: Option<f64>,
}

/// One bar as it stands on its line.
#[derive(Debug, Clone)]
pub(super) struct LaidBar {
    pub(super) measure_idx: usize,
    pub(super) x: f64,
    pub(super) width: f64,
    /// Where its notes and rests are: the tick from the bar's start, and x.
    pub(super) onsets: Vec<(i32, f64)>,
    pub(super) ticks: i32,
    pub(super) ticks_per_beat: f64,
    /// Whether it is written notes, not slashes.
    pub(super) notes: bool,
    /// Its dynamics' ink: a hairpin stops short of them.
    pub(super) dynamics: Vec<Rect>,
    pub(super) arcs: OpenArcs,
}

impl LaidBar {
    /// The x of a tick in the bar: on a note that starts there, between its
    /// neighbours otherwise.
    pub(super) fn x_at(&self, tick: f64) -> f64 {
        let end = (f64::from(self.ticks), self.x + self.width);
        let mut before: Option<(f64, f64)> = None;
        for (at, x) in self.onsets.iter().map(|&(at, x)| (f64::from(at), x)).chain([end]) {
            if at >= tick - 0.5 {
                return match before {
                    Some((from, x0)) if at > tick + 0.5 => x0 + (x - x0) * (tick - from) / (at - from),
                    _ => x,
                };
            }
            before = Some((at, x));
        }
        end.1
    }

    /// The x of a 0-based beat, which may be a fraction.
    pub(super) fn x_at_beat(&self, beat: f64) -> f64 {
        self.x_at(beat * self.ticks_per_beat)
    }
}

/// Where the line is.
#[derive(Debug, Clone, Copy)]
pub(super) struct LineSpan {
    /// Where its first bar starts, after the clef and signatures.
    pub(super) start_x: f64,
    pub(super) staff_y: f64,
    pub(super) spatium: f64,
}

/// The curves still open at the end of a line.
#[derive(Debug, Clone, Default)]
pub(super) struct Carried {
    ties: Vec<OpenTie>,
    /// Its height, once it has left the line it started on.
    slurs: Vec<f64>,
    /// What the bars of the sections before start that may run on (hairpins
    /// and gradual tempos), and those of the section being drawn.
    before: Vec<Measure>,
    here: Vec<Measure>,
}

impl Carried {
    /// The section's bars with those before it that something runs on from,
    /// and how many those are.
    pub(super) fn run_on<'m>(&mut self, measures: &'m [Measure], first: usize) -> (Cow<'m, [Measure]>, usize) {
        let marks = |measure: &Measure| Measure {
            hairpins: measure.hairpins.clone(),
            pace: measure.pace.clone(),
            ..Measure::new()
        };
        if first == 0 {
            self.before.append(&mut self.here);
            self.before.drain(..self.before.len().saturating_sub(64));
            self.here = measures.iter().map(marks).collect();
        }
        let whole = self.before.len();
        let runs_on = self.before.iter().enumerate().any(|(at, measure)| {
            let paces = measure.pace.iter().filter_map(|pace| match pace {
                Pace::Gradual(gradual) => Some(gradual.end_measure_offset),
                Pace::ATempo { .. } => None,
            });
            let hairpins = measure.hairpins.iter().map(|hairpin| hairpin.end_measure_offset);
            hairpins.chain(paces).any(|bars| at + usize::from(bars) >= whole)
        });
        if runs_on {
            (Cow::Owned([&self.before[..], &self.here[..]].concat()), whole)
        } else {
            (Cow::Borrowed(measures), 0)
        }
    }
}

/// Every tie and slur of the line that crosses a barline or a line break.
pub(super) fn line_arcs(bars: &[LaidBar], line: LineSpan, carried: &mut Carried, id_counter: &mut u64) -> Vec<SceneNode> {
    let mut nodes = Vec::new();
    line_ties(bars, line, carried, id_counter, &mut nodes);
    line_slurs(bars, line, carried, id_counter, &mut nodes);
    for node in &mut nodes {
        // Heights are from the staff's middle line, as inside a bar.
        node.transform = Affine::translate((0.0, line.staff_y + 2.0 * line.spatium));
    }
    nodes
}

fn endpoint(x: f64, y: f64) -> SlurEndpoint {
    SlurEndpoint { x, y, stem_up: false }
}

fn side(below: bool) -> SlurDirection {
    if below { SlurDirection::Down } else { SlurDirection::Up }
}

fn curve(layout: SlurTieLayout, element: ElementType, kind: &str, id_counter: &mut u64) -> SceneNode {
    let mut node = SceneNode::leaf(SemanticId::new(element, *id_counter), layout.commands);
    node.set_element_type(kind);
    *id_counter += 1;
    node
}

fn line_ties(bars: &[LaidBar], line: LineSpan, carried: &mut Carried, id_counter: &mut u64, nodes: &mut Vec<SceneNode>) {
    let sp = line.spatium;
    let config = SlurTieConfig::default();
    let mut draw = |tie: OpenTie, from: f64, to: f64| {
        let layout = layout_tie(
            &endpoint(from, tie.y),
            &endpoint(to, tie.y),
            side(tie.below),
            *id_counter,
            sp,
            &config,
        );
        nodes.push(curve(
            layout,
            ElementType::Tie,
            if tie.on_slash { "chord_tie" } else { "melody_tie" },
            id_counter,
        ));
    };
    let arrives = |bar: &LaidBar| bar.arcs.first_head.map(|x| bar.x + x - 0.1 * sp);
    for tie in std::mem::take(&mut carried.ties) {
        if let Some(to) = bars.first().and_then(arrives) {
            draw(tie, (line.start_x - 0.5 * sp).min(to - SHORTEST_ARRIVAL_SP * sp), to);
        }
    }
    for (k, bar) in bars.iter().enumerate() {
        for &tie in &bar.arcs.ties {
            let from = bar.x + tie.x;
            let barline = bar.x + bar.width;
            match bars.get(k + 1) {
                Some(next) => draw(tie, from, arrives(next).unwrap_or(barline - 0.2 * sp)),
                None => {
                    draw(tie, from, barline - 0.1 * sp);
                    carried.ties.push(tie);
                }
            }
        }
    }
}

fn line_slurs(bars: &[LaidBar], line: LineSpan, carried: &mut Carried, id_counter: &mut u64, nodes: &mut Vec<SceneNode>) {
    let sp = line.spatium;
    let config = SlurTieConfig::default();
    // The open slurs, the outermost first: where each starts, and what it has
    // passed over.
    let mut open: Vec<(Option<Point>, f64, Vec<Rect>)> = carried.slurs.drain(..).map(|y| (None, y, Vec::new())).collect();
    let at = |bar: &LaidBar, rects: &[Rect]| -> Vec<Rect> { rects.iter().map(|r| *r + kurbo::Vec2::new(bar.x, 0.0)).collect() };
    let mut draw = |from: Point, to: Point, under: &[Rect]| -> Rect {
        let obstacles: Vec<SlurObstacle> = under.iter().map(|r| SlurObstacle::note(*r)).collect();
        let layout = layout_slur_with_obstacles(
            &endpoint(from.x, from.y),
            &endpoint(to.x, to.y),
            SlurDirection::Up,
            &obstacles,
            *id_counter,
            sp,
            &config,
        );
        let ink = layout.bbox;
        nodes.push(curve(layout, ElementType::Slur, "melody_slur", id_counter));
        ink
    };
    for bar in bars {
        for end in &bar.arcs.slurs_in {
            let Some((start, _, mut under)) = open.pop() else { break };
            under.extend(at(bar, &end.under));
            let to = Point::new(bar.x + end.x, end.y);
            let from = start.unwrap_or_else(|| Point::new((line.start_x - 0.5 * sp).min(to.x - 2.0 * sp), end.y));
            let ink = draw(from, to, &under);
            // The slur around it goes over it.
            if let Some((_, _, under)) = open.last_mut() {
                under.push(ink);
            }
        }
        for (_, _, under) in &mut open {
            under.extend(at(bar, &bar.arcs.notes));
        }
        for begin in &bar.arcs.slurs_out {
            open.push((Some(Point::new(bar.x + begin.x, begin.y)), begin.y, at(bar, &begin.under)));
        }
    }
    let Some(last) = bars.last() else { return };
    carried.slurs = open.iter().map(|(_, y, _)| *y).collect();
    while let Some((start, y, under)) = open.pop() {
        let from = start.unwrap_or_else(|| Point::new(line.start_x - 0.5 * sp, y));
        let ink = draw(from, Point::new(last.x + last.width - 0.2 * sp, y), &under);
        if let Some((_, _, under)) = open.last_mut() {
            under.push(ink);
        }
    }
}

/// The line's hairpins, each one wedge from its first beat to its last
/// however many barlines it crosses, with whether it sits above the staff.
///
/// A wedge opens evenly over its whole length: half of it on one line and
/// half on the next, the first ends half open and the second starts so.
/// `bars` are of the section that starts at `measures[from]`.
pub(super) fn line_hairpins(
    (measures, from): (&[Measure], usize),
    bars: &[LaidBar],
    line: LineSpan,
    id_counter: &mut u64,
) -> Vec<(SceneNode, bool)> {
    let Some(first) = bars.first() else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    for (k, bar) in bars.iter().enumerate() {
        for (hairpin, bars_in) in hairpins_through(measures, from + bar.measure_idx) {
            // Once a line: where it starts, or the line's first bar for one
            // that came from the line before.
            if bars_in != 0 && bar.measure_idx != first.measure_idx {
                continue;
            }
            if let Some(node) = wedge(&hairpin, usize::from(bars_in), &bars[k..], line, *id_counter) {
                *id_counter += 1;
                nodes.push((node, matches!(hairpin.placement, Placement::Above)));
            }
        }
    }
    nodes
}

/// `hairpin` over `bars`, the first of which is `bars_in` bars after the one
/// it starts in.
fn wedge(hairpin: &Hairpin, bars_in: usize, bars: &[LaidBar], line: LineSpan, id: u64) -> Option<SceneNode> {
    let sp = line.spatium;
    // As MuseScore draws it: 1.15 spaces open, 0.12 thick.
    let (opening, stroke, pad) = (1.15 * sp, 0.12 * sp, 0.3 * sp);
    let first = bars.first()?;
    let last_bar = usize::from(hairpin.end_measure_offset).checked_sub(bars_in)?;
    let beats = |bar: &LaidBar| f64::from(bar.ticks) / bar.ticks_per_beat;
    let start_beat = f64::from(hairpin.start_beat.max(1)) - 1.0;
    let begins = bars_in == 0;
    let mut x0 = if begins { first.x_at_beat(start_beat) } else { line.start_x };
    let (mut x1, ends) = match bars.get(last_bar) {
        Some(bar) => {
            let end_beat = f64::from(hairpin.end_beat.max(1));
            let x = if end_beat >= beats(bar) {
                bar.x + bar.width
            } else {
                bar.x_at_beat(end_beat)
            };
            (x - pad, true)
        }
        None => bars.last().map(|bar| (bar.x + bar.width - pad, false))?,
    };
    // Between the dynamics it runs from and to, never through them.
    let middle = (x0 + x1) / 2.0;
    for ink in bars.iter().take(last_bar + 1).flat_map(|bar| &bar.dynamics) {
        if ink.x1 <= x0 || ink.x0 >= x1 {
            continue;
        }
        if ink.center().x < middle {
            x0 = x0.max(ink.x1 + pad);
        } else {
            x1 = x1.min(ink.x0 - pad);
        }
    }
    let x1 = x1.max(x0 + 1.5 * sp);
    // How far along it this line starts and stops, in bars.
    let whole = (usize::from(hairpin.end_measure_offset) as f64 + 1.0).max(1.0);
    let t0 = if begins { 0.0 } else { bars_in as f64 / whole };
    let t1 = if ends {
        1.0
    } else {
        ((bars_in + bars.len()) as f64 / whole).min(1.0)
    };
    let open_at = |t: f64| match hairpin.kind {
        HairpinKind::Crescendo => opening * t,
        HairpinKind::Decrescendo => opening * (1.0 - t),
    };
    let y = match hairpin.placement {
        Placement::Above => line.staff_y - 2.5 * sp,
        // Level with the dynamics' letters.
        Placement::Below => line.staff_y + 5.6 * sp,
    };
    let (a, b) = (open_at(t0) / 2.0, open_at(t1) / 2.0);
    let stroke_line = |from: f64, to: f64| PaintCommand::line(Point::new(x0, y + from), Point::new(x1, y + to), Color::BLACK, stroke);
    let mut node = SceneNode::leaf(
        SemanticId::new(ElementType::Articulation, id),
        vec![stroke_line(-a, -b), stroke_line(a, b)],
    );
    node.set_element_type("hairpin");
    node.metadata
        .insert(super::select::mark_keys::BEAT.to_string(), hairpin.start_beat.max(1).to_string());
    node.metadata
        .insert(super::select::mark_keys::BARS_IN.to_string(), bars_in.to_string());
    Some(node)
}

/// A tempo's words over the staff: where they start, and where the dashes
/// after them end.
pub(super) struct TempoWords {
    x: f64,
    words: String,
    to: Option<f64>,
}

/// The line's tempo words: `rit.` with a dashed line to where it ends,
/// however many barlines it crosses, and `a tempo` on its beat. One that
/// came from the line before opens with its word in brackets.
pub(super) fn line_paces((measures, from): (&[Measure], usize), bars: &[LaidBar], line: LineSpan) -> Vec<TempoWords> {
    let Some(first) = bars.first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let opens = from + first.measure_idx;
    for (i, measure) in measures.iter().enumerate().take(opens) {
        for pace in &measure.pace {
            if let Pace::Gradual(gradual) = pace
                && let Some(left) = (i + usize::from(gradual.end_measure_offset)).checked_sub(opens)
            {
                out.push(TempoWords {
                    x: line.start_x,
                    words: format!("({})", gradual.kind.printed()),
                    to: Some(dashes_end(gradual, left, bars, line)),
                });
            }
        }
    }
    for (k, bar) in bars.iter().enumerate() {
        for pace in measures.get(from + bar.measure_idx).into_iter().flat_map(|measure| &measure.pace) {
            let (words, to) = match pace {
                Pace::ATempo { .. } => ("a tempo", None),
                Pace::Gradual(gradual) => {
                    let left = usize::from(gradual.end_measure_offset);
                    (gradual.kind.printed(), Some(dashes_end(gradual, left, &bars[k..], line)))
                }
            };
            out.push(TempoWords {
                x: bar.x_at_beat(f64::from(pace.beat().max(1)) - 1.0),
                words: words.to_owned(),
                to,
            });
        }
    }
    out
}

/// Where the dashes of a change that ends in the bar `left` after the first
/// of `bars` end on this line.
fn dashes_end(gradual: &GradualTempo, left: usize, bars: &[LaidBar], line: LineSpan) -> f64 {
    let end = |bar: &LaidBar| bar.x + bar.width - 0.5 * line.spatium;
    match bars.get(left) {
        Some(bar) => {
            let beats = f64::from(bar.ticks) / bar.ticks_per_beat;
            let beat = f64::from(gradual.end_beat);
            if beat >= beats { end(bar) } else { bar.x_at_beat(beat) }
        }
        None => bars.last().map_or(line.start_x, end),
    }
}

impl TempoWords {
    /// Drawn in italics over the staff, `dx` further along, the dashes
    /// ending where they did.
    pub(super) fn node(&self, dx: f64, line: LineSpan, id: u64) -> SceneNode {
        let x = self.x + dx;
        let sp = line.spatium;
        let size = CUE_FONT_SIZE_SP * sp;
        let baseline = line.staff_y - 2.8 * sp;
        let mut paints = vec![PaintCommand::text(
            &self.words,
            CUE_FONT,
            size,
            Point::new(x, baseline),
            Color::BLACK,
        )];
        if let Some(to) = self.to {
            // As MuseScore draws them, a space and a half long.
            let (dash, gap, y) = (1.5 * sp, 1.0 * sp, baseline - 0.25 * size);
            let mut from = x + cue_width(&self.words) * size + 0.8 * sp;
            while from + 0.5 * dash <= to {
                let until = (from + dash).min(to);
                paints.push(PaintCommand::line(
                    Point::new(from, y),
                    Point::new(until, y),
                    Color::BLACK,
                    0.15 * sp,
                ));
                from = until + gap;
            }
        }
        // Slanted by hand: the face has no italic of its own, and an export
        // would leave it upright (as a suspension's figure is).
        let slant = 0.2;
        let skew = Affine::new([1.0, 0.0, -slant, 1.0, slant * baseline, 0.0]);
        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Tempo, id), paints).with_transform(skew);
        node.set_element_type("pace");
        node
    }
}
