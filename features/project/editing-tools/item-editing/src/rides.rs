//! Whether two pieces' own envelopes go on from each other: a ride drawn
//! over a take and cut with it does, one drawn on a piece since doesn't.

use alloc::{collections::BTreeMap, vec, vec::Vec};

use automation::{Envelope, EnvelopeTime};
use item::Item;
use parameters::{Holder, ParameterId};
use project::ProjectState;

/// Points closer than this are at one time, seconds: a cut's own rounding.
const AT_ONCE: f64 = 1e-6;

/// Values closer than this are the same.
const SAME: f64 = 1e-6;

/// What an envelope moves on its item: a parameter, or a take's (its lane).
type Moves<'a> = (Option<u64>, &'a ParameterId);

/// Every item's own envelopes, its takes' among them, that play.
pub(crate) struct Rides<'a> {
    project: &'a ProjectState,
    of: BTreeMap<u64, Vec<&'a Envelope>>,
}

impl<'a> Rides<'a> {
    pub(crate) fn of(project: &'a ProjectState) -> Rides<'a> {
        let mut of: BTreeMap<u64, Vec<&'a Envelope>> = BTreeMap::new();
        for envelope in project.automation.envelopes().iter().filter(|envelope| !envelope.bypassed) {
            if let Holder::Item(item) | Holder::Take { item, .. } = envelope.target.holder {
                of.entry(item).or_default().push(envelope);
            }
        }
        Rides { project, of }
    }

    /// `item`'s envelopes as they play, in seconds from its start.
    fn played(&self, item: &Item) -> BTreeMap<Moves<'a>, Envelope> {
        let own = self.of.get(&item.id.0).into_iter().flatten().copied();
        own.map(|envelope| {
            let lane = match envelope.target.holder {
                Holder::Take { lane, .. } => Some(lane),
                _ => None,
            };
            let mut points = automation::flatten_in_seconds(envelope, &self.project.automation_items, &self.project.tempo);
            points.sort_by(|a, b| a.at.total_cmp(&b.at));
            let played = Envelope {
                points,
                time: EnvelopeTime::Seconds,
                ..envelope.clone()
            };
            ((lane, &envelope.target.parameter), played)
        })
        .collect()
    }

    /// Whether `a`'s, were it to play on to where `b` ends, would do there
    /// what `b`'s do: heard the same, whichever points they have.
    pub(crate) fn go_on(&self, a: &Item, b: &Item) -> bool {
        if self.of.is_empty() {
            return true;
        }
        let (before, after) = (self.played(a), self.played(b));
        let later = b.position - a.position;
        before
            .keys()
            .chain(after.keys())
            .all(|moves| alike(before.get(moves), after.get(moves), later, b.length))
    }
}

/// Whether `before` from `later` seconds in gives what `after` does from its
/// start, for `length` seconds; none of either rests where its parameter does.
fn alike(before: Option<&Envelope>, after: Option<&Envelope>, later: f64, length: f64) -> bool {
    let Some(either) = before.or(after) else { return true };
    if [before, after]
        .into_iter()
        .flatten()
        .any(|envelope| envelope.scaling != either.scaling)
    {
        return false;
    }
    let rests = automation::neutral(&either.target);
    let value = |envelope: Option<&Envelope>, at: f64| envelope.and_then(|envelope| envelope.value_at(at)).unwrap_or(rests);
    // Between one point of either and the next, a few places: where two
    // points differ, or how they're joined does, so do these.
    let mut points = vec![0.0, length];
    points.extend(
        before
            .into_iter()
            .flat_map(|envelope| envelope.points.iter().map(move |point| point.at - later)),
    );
    points.extend(after.into_iter().flat_map(|envelope| envelope.points.iter().map(|point| point.at)));
    points.retain(|at| (0.0..=length).contains(at));
    points.sort_by(f64::total_cmp);
    points.windows(2).filter(|pair| pair[1] - pair[0] > AT_ONCE).all(|pair| {
        [0.125, 0.5, 0.875].into_iter().all(|part| {
            let at = pair[0] + (pair[1] - pair[0]) * part;
            (value(before, at + later) - value(after, at)).abs() < SAME
        })
    })
}
