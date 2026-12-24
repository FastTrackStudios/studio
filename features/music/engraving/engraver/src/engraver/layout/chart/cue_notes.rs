//! Cue notes: another player's line drawn small over a bar, so whoever reads
//! it knows where they are. The line is laid out as any voice is, stems up,
//! and then made small in place: every note keeps its line and its beat,
//! and its head, stem, flag and beam shrink about where the note stands.

use kurbo::{Affine, Point};

use crate::engraver::scene::id::ElementType;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;

/// The size of a cue note beside a full one.
pub(super) const SCALE: f64 = 0.7;

/// `scene`, one voice laid out by itself with its stems up, at cue size.
/// Its rests before the first note and after the last say nothing about the
/// cue, and go.
pub(super) fn shrink(scene: &mut SceneNode) {
    let is_note = |node: &SceneNode| matches!(kind(node), Some(ElementType::Note | ElementType::Chord));
    let first = scene.children.iter().position(is_note);
    let last = scene.children.iter().rposition(is_note);
    let mut at = 0;
    scene.children.retain(|node| {
        let inside = first.is_some_and(|first| at > first) && last.is_some_and(|last| at < last);
        at += 1;
        inside || kind(node) != Some(ElementType::Rest)
    });
    // A beamed note's stem is drawn apart from it, in the bar's own places.
    let columns: Vec<f64> = scene
        .children
        .iter()
        .filter(|node| is_note(node))
        .map(|node| node.transform.translation().x)
        .collect();
    for node in &mut scene.children {
        if node.metadata.contains_key("beamed") {
            shrink_beam(node, &columns);
        } else if kind(node).is_some() {
            shrink_column(node);
        } else {
            shrink_text(node);
        }
    }
}

fn kind(node: &SceneNode) -> Option<ElementType> {
    node.id.as_ref().map(|id| id.element_type)
}

/// A stem's x, where it starts at its head, and its end.
fn stem(command: &PaintCommand) -> Option<(f64, f64, f64)> {
    match command {
        PaintCommand::Line { start, end, .. } if (start.x - end.x).abs() < 1e-6 => Some((start.x, start.y, end.y)),
        _ => None,
    }
}

fn first_stem(node: &SceneNode) -> Option<(f64, f64, f64)> {
    node.commands
        .iter()
        .find_map(stem)
        .or_else(|| node.children.iter().find_map(first_stem))
}

/// A note, a chord or a rest, drawn about its own column.
fn shrink_column(node: &mut SceneNode) {
    let stem_of = first_stem(node);
    let along = |y: f64| stem_of.map_or(y, |(_, head, _)| head + (y - head) * SCALE);
    each_command(node, &mut |command| match command {
        PaintCommand::Glyph { position, size, .. } => {
            // A flag hangs from the stem's end and comes in with it.
            if stem_of.is_some_and(|(_, head, end)| (position.y - end).abs() < 1e-6 && (head - end).abs() > 1e-6) {
                position.y = along(position.y);
            }
            position.x *= SCALE;
            *size *= SCALE;
        }
        PaintCommand::Line { start, end, width, .. } => {
            if start.x == end.x {
                end.y = along(end.y);
                *width *= SCALE;
            }
            start.x *= SCALE;
            end.x *= SCALE;
        }
        _ => {}
    });
}

/// The stems of a beamed group and its beams. Every stem is shortened by the
/// same length, so the beam keeps its slope.
fn shrink_beam(node: &mut SceneNode, columns: &[f64]) {
    let mut stems = Vec::new();
    each_command(node, &mut |command| stems.extend(stem(command)));
    let (Some(&(first_x, _, first_y)), Some(&(last_x, _, last_y))) = (stems.first(), stems.last()) else {
        return;
    };
    let shortest = stems.iter().map(|(_, head, end)| (head - end).abs()).fold(f64::INFINITY, f64::min);
    let up = stems[0].1 > stems[0].2;
    let down = shortest * (1.0 - SCALE) * if up { 1.0 } else { -1.0 };
    // A stem stands off its column by the head's width, now a smaller one.
    let column = columns.iter().copied().filter(|x| *x <= first_x).fold(f64::NEG_INFINITY, f64::max);
    let left = if column.is_finite() {
        (first_x - column) * (1.0 - SCALE)
    } else {
        0.0
    };
    // The beams' thickness and the space between them shrink about the line
    // through the stems' ends.
    let slope = if (last_x - first_x).abs() < 1e-6 {
        0.0
    } else {
        (last_y - first_y) / (last_x - first_x)
    };
    let base = first_y - slope * first_x;
    let rest = 1.0 - SCALE;
    let beams = Affine::new([1.0, rest * slope, 0.0, SCALE, -left, rest * base + down]);
    each_command(node, &mut |command| match command {
        PaintCommand::Line { start, end, width, .. } => {
            start.x -= left;
            end.x -= left;
            end.y += down;
            *width *= SCALE;
        }
        PaintCommand::Fill { path, .. } => path.apply_affine(beams),
        _ => {}
    });
}

/// A tuplet's number: small, where it is.
fn shrink_text(node: &mut SceneNode) {
    each_command(node, &mut |command| match command {
        PaintCommand::Text { font_size, .. } => *font_size *= SCALE,
        PaintCommand::Glyph { size, .. } => *size *= SCALE,
        _ => {}
    });
}

fn each_command(node: &mut SceneNode, change: &mut impl FnMut(&mut PaintCommand)) {
    node.commands.iter_mut().for_each(&mut *change);
    for child in &mut node.children {
        each_command(child, change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engraver::scene::id::SemanticId;
    use peniko::Color;

    fn head(y: f64) -> PaintCommand {
        PaintCommand::Glyph {
            codepoint: '\u{e0a4}',
            position: Point::new(0.0, y),
            size: 5.0,
            color: Color::BLACK,
        }
    }

    fn column(kind: ElementType, x: f64, commands: Vec<PaintCommand>) -> SceneNode {
        let mut node = SceneNode::leaf(SemanticId::new(kind, 1), commands);
        node.transform = Affine::translate((x, 0.0));
        node
    }

    #[test]
    fn a_note_keeps_its_line_and_its_beat_and_its_stem_shortens() {
        let mut scene = SceneNode::new();
        scene.add_child(column(
            ElementType::Chord,
            30.0,
            vec![
                head(5.0),
                PaintCommand::line(Point::new(5.6, 4.0), Point::new(5.6, -13.5), Color::BLACK, 0.6),
            ],
        ));
        shrink(&mut scene);
        let note = &scene.children[0];
        assert!((note.transform.translation().x - 30.0).abs() < 1e-9);
        let PaintCommand::Glyph { position, size, .. } = &note.commands[0] else {
            panic!("head")
        };
        assert!((position.y - 5.0).abs() < 1e-9 && (size - 3.5).abs() < 1e-9);
        let (x, from, to) = stem(&note.commands[1]).expect("stem");
        assert!((x - 5.6 * SCALE).abs() < 1e-9 && (from - 4.0).abs() < 1e-9 && (to - (4.0 - 17.5 * SCALE)).abs() < 1e-9);
    }

    #[test]
    fn rests_around_the_cue_are_not_drawn_and_those_in_it_are() {
        let mut scene = SceneNode::new();
        for kind in [
            ElementType::Rest,
            ElementType::Note,
            ElementType::Rest,
            ElementType::Note,
            ElementType::Rest,
        ] {
            scene.add_child(column(kind, 0.0, vec![head(0.0)]));
        }
        shrink(&mut scene);
        assert_eq!(
            scene.children.iter().filter_map(kind).collect::<Vec<_>>(),
            [ElementType::Note, ElementType::Rest, ElementType::Note]
        );
    }
}
