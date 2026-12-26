//! An automation curve cut where a layout cuts the song: each block takes its
//! points along, and gets one at an edge where its curve would else be another
//! than it was, as the points that set it are in another section.

use curve::{Point, Shape};
use tempo_map::SAME_TIME;

use crate::layout::Block;

/// How near an edge its value is read, on the side it's of.
const BESIDE: f64 = 1e-9;

/// Values nearer than this are the same.
const SAME_VALUE: f64 = 1e-6;

/// How many straight lines a bent segment cut by an edge is drawn in: its
/// shape would be squeezed into what's left of it.
const BENT: u32 = 32;

/// A point of the curve as it's laid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Laid {
    /// Which of the curve's it is, or none: one put in.
    pub(crate) was: Option<usize>,
    pub(crate) point: Point,
}

fn put_in(point: Point) -> Laid {
    Laid { was: None, point }
}

/// `points` (in time) as `blocks` lay the song, in time.
pub(crate) fn laid(points: &[Point], blocks: &[Block]) -> Vec<Laid> {
    if points.is_empty() {
        return Vec::new();
    }
    let blocks = joined(blocks);
    let before_the_song = points.iter().enumerate().take_while(|(_, point)| point.at < 0.0);
    let mut laid: Vec<Laid> = before_the_song
        .map(|(n, point)| Laid {
            was: Some(n),
            point: *point,
        })
        .collect();
    for (n, block) in blocks.iter().enumerate() {
        laid.extend(in_block(points, block, blocks.get(n + 1)));
    }
    for block in &blocks {
        tidy(&mut laid, block.at);
    }
    let mut n = 0;
    while n < laid.len() {
        if laid[n].was.is_none() && changes_nothing(&laid, n) {
            laid.remove(n);
        } else {
            n += 1;
        }
    }
    laid
}

/// `blocks` in the order they're played, one that goes on from the one
/// before it as it did joined to it.
fn joined(blocks: &[Block]) -> Vec<Block> {
    let mut sorted = blocks.to_vec();
    sorted.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut joined: Vec<Block> = Vec::new();
    for block in sorted {
        match joined.last_mut() {
            Some(last) if same(last.to, block.from) && same(last.place(last.to), block.at) => last.to = block.to,
            _ => joined.push(block),
        }
    }
    joined
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME_TIME
}

/// Whether part of a segment of this shape isn't a segment of it too.
fn bends(shape: Shape) -> bool {
    !matches!(shape, Shape::Linear | Shape::Square)
}

/// The curve between `from` and `to`, neither with it, in straight lines.
fn lines(points: &[Point], from: f64, to: f64) -> impl Iterator<Item = Point> + '_ {
    (1..BENT).filter_map(move |n| {
        let at = from + (to - from) * f64::from(n) / f64::from(BENT);
        Some(Point::new(at, curve::value_at(points, at)?))
    })
}

/// What `block` plays of the curve through `points`, with a point at each
/// edge of it; `next` is what follows it.
fn in_block(points: &[Point], block: &Block, next: Option<&Block>) -> Vec<Laid> {
    let inside = points
        .iter()
        .enumerate()
        .filter(|(_, point)| point.at >= 0.0 && point.at >= block.from - SAME_TIME && point.at < block.to - SAME_TIME);
    let mut out: Vec<Laid> = inside
        .map(|(n, point)| Laid {
            was: Some(n),
            point: *point,
        })
        .collect();

    let starts_with_one = out.first().is_some_and(|first| same(first.point.at, block.from));
    // The song starts where it did.
    if !starts_with_one
        && (block.from > SAME_TIME || block.at > SAME_TIME)
        && let Some(value) = curve::value_at(points, block.from + BESIDE)
    {
        let after = points.partition_point(|point| point.at <= block.from);
        let cut = after.checked_sub(1).map(|n| points[n]);
        let mut start = vec![put_in(match cut {
            Some(cut) if !bends(cut.shape) => Point {
                at: block.from,
                value,
                ..cut
            },
            _ => Point::new(block.from, value),
        })];
        if let (Some(cut), Some(to)) = (cut, points.get(after))
            && bends(cut.shape)
        {
            start.extend(lines(points, block.from, to.at.min(block.to)).map(put_in));
        }
        out.splice(0..0, start);
    }

    if block.to.is_finite()
        && let Some(value) = curve::value_at(points, block.to - BESIDE)
    {
        let after = points.partition_point(|point| point.at < block.to - SAME_TIME);
        let cut = after
            .checked_sub(1)
            .filter(|_| points.get(after).is_some_and(|to| to.at > block.to + SAME_TIME));
        // One that comes from before the block is drawn already.
        if let (Some(cut), Some(last)) = (cut, out.last_mut())
            && last.was == Some(cut)
            && bends(last.point.shape)
        {
            (last.point.shape, last.point.tension) = (Shape::Linear, 0.0);
            let from = last.point.at;
            out.extend(lines(points, from, block.to).map(put_in));
        }
        // Held through what is put in after it.
        let gap = next.is_some_and(|next| next.at > block.place(block.to) + SAME_TIME);
        out.push(put_in(Point {
            shape: if gap { Shape::Square } else { Shape::Linear },
            ..Point::new(block.to, value)
        }));
    }

    // At the very time of an edge, not a rounding off it.
    let edges = [block.at].into_iter().chain(next.map(|next| next.at));
    for laid in &mut out {
        let at = block.place(laid.point.at);
        laid.point.at = edges.clone().find(|edge| same(*edge, at)).unwrap_or(at);
    }
    out
}

/// Of the points at the time `at` of an edge only the first and the last are
/// heard: the rest go, and so does a first one put in where the one after it
/// says the same.
fn tidy(laid: &mut Vec<Laid>, at: f64) {
    let from = laid.partition_point(|laid| laid.point.at < at);
    let to = laid.partition_point(|laid| laid.point.at <= at);
    if to - from < 2 {
        return;
    }
    let (first, second) = (laid[from], laid[from + 1]);
    let from = if first.was.is_none() && (first.point.value - second.point.value).abs() <= SAME_VALUE {
        laid.remove(from);
        from..to - 1
    } else {
        from..to
    };
    if from.len() > 2 {
        laid.drain(from.start + 1..from.end - 1);
    }
}

/// Whether the curve is the same without its `n`th point.
fn changes_nothing(laid: &[Laid], n: usize) -> bool {
    let at = laid[n].point.at;
    let (before, after) = (n.checked_sub(1).map(|n| laid[n].point), laid.get(n + 1).map(|laid| laid.point));
    let without: Vec<Point> = before.into_iter().chain(after).collect();
    let with: Vec<Point> = before.into_iter().chain([laid[n].point]).chain(after).collect();
    let halfway = |other: Option<Point>| other.map(|other| (other.at + at) / 2.0);
    let looked_at = [Some(at - BESIDE), Some(at + BESIDE), halfway(before), halfway(after)];
    looked_at.into_iter().flatten().all(|at| {
        let (with, without) = (curve::value_at(&with, at), curve::value_at(&without, at));
        with.zip(without)
            .is_some_and(|(with, without)| (with - without).abs() <= SAME_VALUE)
    })
}
