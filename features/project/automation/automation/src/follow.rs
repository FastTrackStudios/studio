//! Points that move with items (automation 11, #1122): when an item moves
//! (or is copied), the points under it on its track's envelopes go with it,
//! as one rule: [`follow`]. The caller (an item move in the arrangement,
//! #858's editing) sends what it gives with the item's own edit, as one
//! step.
//!
//! The span under the item is taken with an edge point at each end (so the
//! curve outside it never changes), cut from where it was (not when
//! copying: the source stays), and laid over the destination span,
//! replacing what was there. Moved to another track, a **strip
//! parameter's** points go to the same parameter there (its envelope must
//! exist: one that doesn't is listed as left behind); an effect's
//! parameters stay where they are (the effect didn't move). (The epic's
//! recommendation for both open questions: on by default, strip
//! parameters follow across tracks.)

use alloc::vec::Vec;

use parameters::{Address, Holder};

use crate::edits::{Convert, Span};
use crate::{Automation, AutomationAction, Envelope, EnvelopeId};

/// An item edit, as the points under it see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemMove {
    /// The track it was on, and the span it covered there.
    pub from_track: u64,
    pub span: Span,
    /// The track it's on now (the same one for a move along its track).
    pub to_track: u64,
    /// How far it moved in time.
    pub by: f64,
    /// Copied (the source stays) or moved.
    pub copy: bool,
}

/// What following an item move does: the actions (in order: cuts, then
/// pastes), and the envelopes whose points stayed behind (no envelope on
/// the same parameter of the destination track).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Followed {
    pub actions: Vec<AutomationAction>,
    pub left_behind: Vec<EnvelopeId>,
}

/// The actions that carry `moved`'s points on `automation`'s envelopes:
/// every envelope of the source track's strip with points in the span.
#[must_use]
pub fn follow(automation: &Automation, moved: &ItemMove) -> Followed {
    let mut out = Followed::default();
    let Ok(span) = moved.span.check() else { return out };
    let on_track = |envelope: &&Envelope| envelope.target.holder == Holder::Track(moved.from_track);
    for envelope in automation.envelopes().iter().filter(on_track) {
        if !envelope.points.iter().any(|point| point.at >= span.from && point.at <= span.to) {
            continue;
        }
        let to = Address::new(Holder::Track(moved.to_track), envelope.target.parameter.clone());
        let Some(destination) = automation.on(&to) else {
            out.left_behind.push(envelope.id);
            continue;
        };
        if !moved.copy {
            out.actions.push(AutomationAction::CutSpan {
                id: envelope.id,
                span,
                close: false,
            });
        }
        out.actions.push(AutomationAction::CopySpan {
            from: envelope.id,
            span,
            to: destination.target.clone(),
            at: span.from + moved.by,
            convert: Convert::Plain,
            new_id: destination.id,
        });
    }
    // A copy reads its source as it was: the cuts go after every copy.
    let (cuts, copies): (Vec<_>, Vec<_>) = out
        .actions
        .drain(..)
        .partition(|action| matches!(action, AutomationAction::CutSpan { .. }));
    out.actions = copies.into_iter().chain(cuts).collect();
    // A move along its own track: the cut must not take what the paste laid.
    if !moved.copy && moved.from_track == moved.to_track {
        out.actions = reorder_same_track(out.actions);
    }
    out
}

/// A move along its own track: the copy reads the source span first, then
/// only the part of the source span the destination doesn't cover is cut,
/// so a short move (the two spans overlapping) never cuts what it laid.
fn reorder_same_track(actions: Vec<AutomationAction>) -> Vec<AutomationAction> {
    let mut out = Vec::new();
    let mut cuts = Vec::new();
    for action in actions {
        match action {
            AutomationAction::CopySpan { from, span, at, .. } => {
                let dest = Span {
                    from: at,
                    to: at + (span.to - span.from),
                };
                out.push(action);
                if dest.from > span.from {
                    cuts.push(AutomationAction::CutSpan {
                        id: from,
                        span: Span {
                            from: span.from,
                            to: dest.from.min(span.to),
                        },
                        close: false,
                    });
                }
                if dest.to < span.to {
                    cuts.push(AutomationAction::CutSpan {
                        id: from,
                        span: Span {
                            from: dest.to.max(span.from),
                            to: span.to,
                        },
                        close: false,
                    });
                }
            }
            AutomationAction::CutSpan { .. } => {}
            other => out.push(other),
        }
    }
    out.extend(cuts);
    out
}

/// Time taken out or put in across the song (ripple, insert/delete time):
/// what it does to every envelope on `tracks` (all of them when `None`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ripple {
    /// This span deleted, what follows pulled back to close it.
    Delete(Span),
    /// `length` seconds put in at `at`, what follows pushed later.
    Insert { at: f64, length: f64 },
}

/// The actions that carry `ripple` on every envelope of `tracks` (all of
/// them when `None`): a delete cuts its span and closes it, an insert
/// shifts what follows (#858's ripple calls this).
#[must_use]
pub fn ripple(automation: &Automation, tracks: Option<&[u64]>, ripple: Ripple) -> Vec<AutomationAction> {
    let on = |envelope: &&Envelope| match (tracks, envelope.target.holder) {
        (None, _) => true,
        (Some(tracks), Holder::Track(track)) => tracks.contains(&track),
        (Some(_), _) => false,
    };
    automation
        .envelopes()
        .iter()
        .filter(on)
        .map(|envelope| match ripple {
            Ripple::Delete(span) => AutomationAction::CutSpan {
                id: envelope.id,
                span,
                close: true,
            },
            Ripple::Insert { at, length } => AutomationAction::ShiftSpan {
                id: envelope.id,
                from: at,
                by: length,
            },
        })
        .collect()
}
