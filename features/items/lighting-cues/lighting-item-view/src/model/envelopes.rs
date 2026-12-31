//! A clip's envelope as a lane: what it draws, and what a stroke on it
//! asks for. The gestures are the automation lane's own
//! ([`automation_lane::gesture`]): the clip's points are lent to one as an
//! envelope of values 0 to 1 over beats, and what comes back is the clip's
//! whole curve, one edit and so one undo.

use automation::{Automation, AutomationAction, Envelope, EnvelopeId, PointId, Target};
use automation_lane::gesture;
use curve::Point;
use lighting_item::{ClipParam, Edit};

use super::{Change, ClipRow, Editor, item_edit};

/// How closely a free stroke is kept, of the lane's height.
const THINNED: f64 = 0.01;

/// The parameters `row` has an envelope for.
pub fn params(row: &ClipRow) -> impl Iterator<Item = ClipParam> + use<> {
    let sized = row.is_effect;
    ClipParam::ALL.into_iter().filter(move |param| sized || *param != ClipParam::Size)
}

/// `param`'s name on its button.
#[must_use]
pub fn label(param: ClipParam) -> &'static str {
    match param {
        ClipParam::Level => "Level",
        ClipParam::Size => "Size",
        ClipParam::Rate => "Rate",
        ClipParam::Offset => "Offset",
    }
}

fn height(param: ClipParam, value: f64) -> f64 {
    let (low, high) = param.range();
    (value - low) / (high - low)
}

fn value(param: ClipParam, height: f64) -> f64 {
    let (low, high) = param.range();
    low + (high - low) * height.clamp(0.0, 1.0)
}

fn points(row: &ClipRow, param: ClipParam) -> &[Point] {
    row.envelopes.get(&param).map_or(&[], Vec::as_slice)
}

/// `row`'s curve of `param` as an automation lane's envelope.
fn lent(row: &ClipRow, param: ClipParam) -> Envelope {
    let points = points(row, param)
        .iter()
        .map(|point| Point {
            value: height(param, point.value),
            ..*point
        })
        .collect();
    let point_ids = (1..=self::points(row, param).len()).map(|n| PointId(n as u64)).collect();
    // Any parameter that goes from 0 to 1.
    let target = Target::ItemMute(item::ItemId(u64::from(row.id.0)));
    Envelope {
        points,
        point_ids,
        ..Envelope::new(EnvelopeId(1), target)
    }
}

/// `action` on `row`'s curve of `param`, as the clip's edit.
fn asks(editor: &Editor, row: &ClipRow, param: ClipParam, action: &AutomationAction) -> Option<Change> {
    let after = Automation::from_envelopes([lent(row, param)]).apply(action).ok()?;
    let points = after.get(EnvelopeId(1))?.points.iter().map(|point| Point {
        value: value(param, point.value),
        ..*point
    });
    Some(set(editor, row, param, points.collect()))
}

fn set(editor: &Editor, row: &ClipRow, param: ClipParam, points: Vec<Point>) -> Change {
    item_edit(
        editor,
        Edit::SetClipEnvelope {
            clip: row.id,
            param,
            points,
        },
    )
}

/// How high the curve is at `beat` of the clip, 0 to 1.
#[must_use]
pub fn height_at(row: &ClipRow, param: ClipParam, beat: f64) -> f64 {
    height(param, curve::value_at(points(row, param), beat).unwrap_or_else(|| param.rest()))
}

/// Its points inside the clip: which each is, its beat and how high.
#[must_use]
pub fn dots(row: &ClipRow, param: ClipParam) -> Vec<(usize, f64, f64)> {
    let inside = |(_, point): &(usize, &Point)| (0.0..=row.length).contains(&point.at);
    points(row, param)
        .iter()
        .enumerate()
        .filter(inside)
        .map(|(n, point)| (n, point.at, height(param, point.value)))
        .collect()
}

/// The point under the pointer at `beat` and `height`, in a lane `wide` by
/// `tall` pixels.
#[must_use]
pub fn point_at(row: &ClipRow, param: ClipParam, (beat, height): (f64, f64), (wide, tall): (f64, f64)) -> Option<usize> {
    let view = gesture::View {
        per_pixel: row.length / wide.max(1.0),
        height: tall,
        grid: None,
    };
    let own = lent(row, param);
    gesture::point_at(&own, &view, beat, height).and_then(|id| own.index_of(id))
}

/// The points in the band from one corner to the other (beats, heights).
#[must_use]
pub fn band(row: &ClipRow, param: ClipParam, from: (f64, f64), to: (f64, f64)) -> Vec<usize> {
    let own = lent(row, param);
    gesture::marquee(&own, from, to)
        .into_iter()
        .filter_map(|id| own.index_of(id))
        .collect()
}

/// A pencil stroke: the path drawn (beats of the clip, heights 0 to 1)
/// written over its span.
#[must_use]
pub fn stroke(editor: &Editor, row: &ClipRow, param: ClipParam, path: &[(f64, f64)]) -> Option<Change> {
    let path: Vec<(f64, f64)> = path.iter().map(|(at, height)| (at.clamp(0.0, row.length), *height)).collect();
    let action = gesture::pencil(&lent(row, param), &path, THINNED)?;
    asks(editor, row, param, &action)
}

/// The points `picked` moved together by `beats` and `heights` (of the lane).
#[must_use]
pub fn moved(editor: &Editor, row: &ClipRow, param: ClipParam, picked: &[usize], beats: f64, heights: f64) -> Option<Change> {
    let own = lent(row, param);
    let ids: Vec<PointId> = picked.iter().filter_map(|n| own.point_ids.get(*n).copied()).collect();
    let action = gesture::drag_selection(&own, &ids, beats, heights)?;
    asks(editor, row, param, &action)
}

/// The point `n` taken away.
#[must_use]
pub fn without(editor: &Editor, row: &ClipRow, param: ClipParam, n: usize) -> Option<Change> {
    let own = lent(row, param);
    let action = gesture::delete(&own, *own.point_ids.get(n)?)?;
    asks(editor, row, param, &action)
}

/// The curve taken off: `param` at rest again (a double-click). `None` when
/// it has none.
#[must_use]
pub fn reset(editor: &Editor, row: &ClipRow, param: ClipParam) -> Option<Change> {
    (!points(row, param).is_empty()).then(|| set(editor, row, param, Vec::new()))
}
