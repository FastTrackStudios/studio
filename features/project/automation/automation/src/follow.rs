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

use crate::EnvelopeTime;
use crate::edits::{Span, take_span};
use crate::{Automation, AutomationAction, EnvelopeId};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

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
    follow_all(automation, core::slice::from_ref(moved), &TempoMap::default(), |_| None)
}

/// Plan from the original envelopes, even when one destination lies over
/// another source. Track sends and effects follow only along their own track.
pub fn follow_all(automation: &Automation, moves: &[ItemMove], tempo: &TempoMap, owner: impl Fn(&Address) -> Option<u64>) -> Followed {
    let mut out = Followed::default();
    if automation.leave_points || moves.is_empty() {
        return out;
    }
    let count = |time: EnvelopeTime, at: f64| match time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => tempo.beats_at(Seconds(at)).0,
    };
    let mut pastes = Vec::new();
    for envelope in automation.envelopes() {
        let strip = matches!(envelope.target.holder, Holder::Track(_));
        let track = match envelope.target.holder {
            Holder::Track(track) => track,
            Holder::Send(_) | Holder::Slot(_) => {
                let Some(track) = owner(&envelope.target) else { continue };
                track
            }
            _ => continue,
        };
        for moved in moves.iter().filter(|m| m.from_track == track) {
            let same = track == moved.to_track;
            if (same && moved.by.abs() < 1e-10) || (!same && !strip) {
                continue;
            }
            // A section's own level stays with the section.
            if envelope.parts().is_some() {
                continue;
            }
            let span = Span {
                from: count(envelope.time, moved.span.from),
                to: count(envelope.time, moved.span.to),
            };
            if span.check().is_err() || envelope.points.is_empty() {
                continue;
            }
            // A ride crossing both edges has no point inside the clip.
            // Avoid creating new seams on an untouched flat extension.
            let first = envelope.points.partition_point(|p| p.at < span.from);
            if envelope.points.get(first).is_none_or(|p| p.at > span.to) && envelope.value_at(span.from) == envelope.value_at(span.to) {
                continue;
            }
            let destination = if same {
                envelope
            } else {
                let to = Address::new(Holder::Track(moved.to_track), envelope.target.parameter.clone());
                let Some(destination) = automation.on(&to) else {
                    out.left_behind.push(envelope.id);
                    continue;
                };
                destination
            };
            let at = count(destination.time, moved.span.from + moved.by);
            let mut points = take_span(envelope, span);
            // A beat envelope may cross a tempo change, or land on a
            // seconds envelope. Carry each point with the audio.
            if envelope.time == EnvelopeTime::Beats || destination.time == EnvelopeTime::Beats {
                for point in &mut points {
                    let original = span.from + point.at;
                    let seconds = match envelope.time {
                        EnvelopeTime::Beats => tempo.seconds_at(Beats(original)).0,
                        EnvelopeTime::Seconds => original,
                    };
                    point.at = (count(destination.time, seconds + moved.by) - at).max(0.0);
                }
            }
            if !moved.copy {
                out.actions.push(AutomationAction::CutSpan {
                    id: envelope.id,
                    span,
                    close: false,
                });
            }
            pastes.push(AutomationAction::PasteSpan {
                id: destination.id,
                points,
                at,
                replace: true,
            });
        }
    }
    out.actions.extend(pastes);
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
    if automation.leave_points {
        return Vec::new();
    }
    let on = |envelope: &&crate::Envelope| match (tracks, envelope.target.holder) {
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
