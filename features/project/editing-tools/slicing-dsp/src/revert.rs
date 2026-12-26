//! A stretch of an edit lane put back as recorded: the edit lane's items
//! over it cleared (one reaching past either end trimmed to what is
//! outside, crossfaded into what comes in) and the source lane's items
//! under it copied onto the edit lane. Every track of the group the same
//! way, as one outcome. Ported from `restore_ops` and `holds`
//! (`engine-edit/src/edit_revert.rs` at `6985ad98f`).

use comping::LaneId;
use item::{Item, ItemAction, ItemId};

use crate::items::{self, Placed};

/// Grain under which two times are one, seconds.
const GRAIN: f64 = 1e-6;

/// The short join a copy keeps where it was cut inside the source lane
/// (the old comp's `JOIN`, `engine-edit/src/comp.rs:28`).
pub const JOIN: f64 = 0.005;

/// Whether a revert lays a protect zone over what it put back: only when
/// asked. A zone nobody asked for hid a whole verse from every quantize
/// after, and nothing said why.
#[must_use]
pub const fn holds(asked: Option<bool>) -> bool {
    matches!(asked, Some(true))
}

/// One track's actions for one stretch, and what they come to.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Restore {
    pub actions: Vec<ItemAction>,
    /// Edit-lane items over the stretch: removed or trimmed to its ends.
    pub cleared: usize,
    /// Source items copied onto the edit lane there.
    pub copied: usize,
    /// Seams crossfaded (one each end, where audio meets).
    pub crossfades: usize,
}

/// What makes one track's edit lane (`edit`, lane `edit_lane`) over
/// `from..to` what its source lane (`source`) is there: each edit item over
/// it removed, or trimmed to what lies outside — reaching `crossfade` into
/// the stretch, faded out (or in) over it — and each source item's part in
/// it copied onto the edit lane, faded over the crossfade where it meets
/// what is outside, else the source's own join.
pub fn restore(
    edit: &[Item],
    source: &[Item],
    edit_lane: LaneId,
    (from, to): (f64, f64),
    crossfade: f64,
    new_id: &mut dyn FnMut() -> ItemId,
) -> Restore {
    let xfade = crossfade.max(0.0);
    let mut out = Restore::default();
    let (mut met_before, mut met_after) = (false, false);
    for item in edit {
        let (at, till) = (item.position, item.end());
        if till <= from + GRAIN || at >= to - GRAIN {
            continue;
        }
        out.cleared += 1;
        let (head, tail) = (at < from - GRAIN, till > to + GRAIN);
        if tail {
            met_after = true;
            // What plays after the stretch, reaching back into it by the
            // crossfade, faded in over it.
            let start = (to - xfade).max(at);
            if head {
                out.actions
                    .push(items::part(item, start, till, to - start, item.fade_out.seconds, new_id));
            } else {
                out.actions
                    .extend(items::trimmed(item, start, till, to - start, item.fade_out.seconds, new_id));
            }
        }
        if head {
            met_before = true;
            // What plays before it, reaching into it by the crossfade.
            let end = (from + xfade).min(till);
            out.actions
                .extend(items::trimmed(item, at, end, item.fade_in.seconds, end - from, new_id));
        } else if !tail {
            out.actions.push(ItemAction::RemoveItem { id: item.id });
        }
    }
    for item in source {
        let start = item.position;
        let (a, b) = (from.max(start), to.min(item.end()));
        if b - a <= GRAIN {
            continue;
        }
        out.copied += 1;
        let fade_in = if (a - from).abs() < GRAIN && met_before {
            xfade
        } else if (a - start).abs() < GRAIN {
            item.fade_in.seconds
        } else {
            JOIN
        };
        let fade_out = if (b - to).abs() < GRAIN && met_after {
            xfade
        } else if (b - item.end()).abs() < GRAIN {
            item.fade_out.seconds
        } else {
            JOIN
        };
        let placed = Placed {
            at: a,
            length: b - a,
            offset: item.content_time(a),
            fade_in,
            fade_out,
            markers: None,
        };
        out.actions.extend(items::copies(item, edit_lane, &placed, &[], new_id));
    }
    out.crossfades = usize::from(met_before && xfade > 0.0) + usize::from(met_after && xfade > 0.0);
    out
}
