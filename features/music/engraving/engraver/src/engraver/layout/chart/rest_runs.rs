//! Multi-measure rests (`R1*4`): a run of whole-bar rests drawn as one bar.
//!
//! Every bar of the run is laid out, side by side in one bar's width, so the
//! cursor walks through it and each can be picked. What the page draws is the
//! first bar's: the thick bar across the whole width and the count over it.
//! The barlines inside are left out where the lines are drawn.

use std::ops::Range;

use kurbo::{Point, Rect};
use peniko::Color;

use crate::chart::RestRun;
use crate::chart::types::Measure;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;
use crate::engraver::scene::{ElementType, SemanticId};

/// The bars of `measures` as they're drawn: a long rest one unit, any other
/// bar its own.
pub(super) fn units(measures: &[Measure]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::with_capacity(measures.len());
    for (at, measure) in measures.iter().enumerate() {
        match out.last_mut() {
            Some(unit) if measure.rest_run.is_some_and(|run| run.index > 0 && run.index == at - unit.start) => unit.end = at + 1,
            _ => out.push(at..at + 1),
        }
    }
    out
}

/// What a bar of `run` draws, given `alone`, what it would by itself: the
/// first the rest, from `from` (where its music starts) over all the run's
/// bars, each `bar_width` wide, with a changed meter kept; the others nothing.
pub(super) fn scene(alone: &SceneNode, run: RestRun, from: f64, bar_width: f64, ctx: &LayoutContext<'_>, id: u64) -> SceneNode {
    if !run.is_first() {
        return SceneNode::group(SemanticId::new(ElementType::Measure, id));
    }
    let sp = ctx.spatium();
    let (left, right) = (from, (bar_width * run.bars as f64 - sp * 1.2).max(from + sp));
    let block = |rect: Rect| PaintCommand::filled_rect(rect, Color::BLACK);
    let mut paints = vec![
        block(Rect::new(left, -sp * 0.5, right, sp * 0.5)),
        block(Rect::new(left, -sp, left + sp * 0.16, sp)),
        block(Rect::new(right - sp * 0.16, -sp, right, sp)),
    ];
    // The count in the meter's figures, over the middle of the staff.
    let count: String = run
        .bars
        .to_string()
        .bytes()
        .map(|digit| char::from_u32(0xe080 + u32::from(digit - b'0')).unwrap_or('\u{e080}'))
        .collect();
    let size = sp * 4.0;
    let width = count.chars().count() as f64 * size * FIGURE_WIDTH;
    let middle = f64::midpoint(left, right);
    paints.push(PaintCommand::text(
        &count,
        "Leland",
        size,
        Point::new(middle - width * 0.5, -sp * 3.6),
        Color::BLACK,
    ));

    let mut rest = SceneNode::leaf(SemanticId::new(ElementType::Rest, id), paints);
    rest.metadata.insert("multi_rest".to_string(), run.bars.to_string());
    let mut scene = SceneNode::group(SemanticId::new(ElementType::Measure, id));
    let is_meter = |node: &&SceneNode| node.id.as_ref().is_some_and(|id| id.element_type == ElementType::TimeSignature);
    for meter in alone.children.iter().filter(is_meter) {
        scene.add_child(meter.clone());
    }
    scene.add_child(rest);
    scene
}

/// How wide a meter figure is of its size (1.7 of 4 staff spaces).
pub(super) const FIGURE_WIDTH: f64 = 0.43;
