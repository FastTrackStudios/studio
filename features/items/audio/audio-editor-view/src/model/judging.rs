//! The places worth a listen: what each is in words, which is next, and
//! what accepting one or putting it back comes to.

use std::collections::BTreeSet;

use audio_editor::{Camera, Extent, Quantise};
use editing::{EditGroup, EditQuery, EditRequest, EditingAction, Event, EventId, EventMark, Judged, Origin, Spot, SpotKind, Where};

use super::quantise::patch;

/// How many are listed: past these, the worst are still first.
pub const MOST: u32 = 200;
/// What's heard before the place, and after it, s.
const BEFORE: f64 = 1.0;
const AFTER: f64 = 1.0;
/// Strokes this close are one moment, put back together, s.
const MOMENT: f64 = 0.03;
/// Further out than this, a place is gone in to: this much of the song, s.
const WIDEST: f64 = 8.0;
const SPAN: f64 = 4.0;
/// The longest put back at once, s.
const LONGEST: f64 = 2.0;

/// How the group's edit stands against the bar's lines.
#[must_use]
pub fn query(group: &EditGroup, quantise: &Quantise) -> Option<EditQuery> {
    (!group.events.is_empty()).then(|| EditQuery::Judge { group: group.id, place: Where::everywhere(), settings: patch(quantise), kinds: Vec::new(), limit: Some(MOST) })
}

/// Which place this is, whatever its number in the list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    kind: SpotKind,
    event: Option<EventId>,
    /// Hundredths of a second: an edit elsewhere leaves it the same place.
    at: i64,
}

#[must_use]
pub fn place_of(spot: &Spot) -> Place {
    // One with a hit is that hit wherever it goes.
    let at = if spot.event.is_some() { 0 } else { (spot.at * 100.0).round() as i64 };
    Place { kind: spot.kind, event: spot.event.clone(), at }
}

/// The places left to hear, the worst first: those accepted taken out,
/// those whose hit was locked or placed since, and a hit listed for two
/// reasons kept once, for the worse.
#[must_use]
pub fn left(judged: &Judged, group: &EditGroup, accepted: &BTreeSet<Place>) -> Vec<Spot> {
    let decided = |id: &EventId| group.event(id).is_none_or(|event| event.origin != Origin::Auto || event.placed.is_some());
    let mut seen = BTreeSet::new();
    judged
        .spots
        .iter()
        .filter(|spot| !accepted.contains(&place_of(spot)) && !spot.event.as_ref().is_some_and(decided))
        .filter(|spot| spot.event.as_ref().is_none_or(|event| seen.insert(event.clone())))
        .cloned()
        .collect()
}

/// The place after `now` in the list, or before it: round at the ends.
/// `now` gone from it, the one that took its row.
#[must_use]
pub fn step(spots: &[Spot], now: Option<(&Place, usize)>, forward: bool) -> Option<usize> {
    let last = spots.len().checked_sub(1)?;
    let Some((place, row)) = now else { return Some(if forward { 0 } else { last }) };
    Some(match (spots.iter().position(|spot| place_of(spot) == *place), forward) {
        (Some(at), true) if at == last => 0,
        (Some(at), true) => at + 1,
        (None, true) => if row > last { 0 } else { row },
        (Some(0), false) => last,
        (Some(at), false) => at - 1,
        (None, false) => row.checked_sub(1).unwrap_or(last).min(last),
    })
}

/// What it is, in a word or two, and how much of it.
#[must_use]
pub fn words(spot: &Spot) -> (&'static str, String) {
    let ms = |ms: f64| format!("{ms:.0} ms");
    let signed = |ms: f64| format!("{ms:+.0} ms");
    match spot.kind {
        SpotKind::Gap => ("Gap", ms(spot.amount)),
        SpotKind::Lost => ("Lost", String::new()),
        SpotKind::Doubled => ("Twice", ms(spot.amount)),
        SpotKind::Off => ("Off", signed(spot.amount)),
        SpotKind::FarMove => ("Moved far", signed(spot.amount)),
        SpotKind::Stretched => ("Stretched", format!("{:.0}%", 100.0 / spot.amount.max(0.01))),
        SpotKind::Choice => ("Either line", signed(spot.amount)),
        SpotKind::Unsure => ("Unsure", format!("{:.0}%", spot.amount * 100.0)),
    }
}

/// The stretch heard round a place.
#[must_use]
pub fn round(at: f64) -> (f64, f64) {
    ((at - BEFORE).max(0.0), at + AFTER)
}

/// The camera with the place in the middle, near enough to see its hits.
#[must_use]
pub fn looked_at(camera: Camera, at: f64, extent: &Extent) -> Camera {
    let (from, to) = camera.shown(extent.width);
    if to - from > WIDEST { camera.spanning(at - SPAN / 2.0, at + SPAN / 2.0, extent) } else { camera.centred(at, extent) }
}

/// Accepted: its hit locked, so no search or quantise takes it further. A
/// place with no hit of its own has nothing to lock.
#[must_use]
pub fn accepted(group: &EditGroup, spot: &Spot) -> Vec<EditingAction> {
    spot.event
        .iter()
        .map(|event| EditingAction::MarkEvents { id: group.id, ids: vec![event.clone()], mark: EventMark { approve: Some(true), ..EventMark::default() } })
        .collect()
}

/// The place as recorded on every mic, up to the hits either side, and
/// kept so. `plays` says where a hit plays now.
#[must_use]
pub fn put_back(group: &EditGroup, spot: &Spot, lead: f64, plays: impl Fn(&Event) -> Option<f64>) -> EditRequest {
    let own = spot.event.as_ref().and_then(|id| group.event(id));
    let (first, last) = own.map_or((spot.at, spot.at), |event| (event.at.min(spot.at), event.at.max(spot.at)));
    // Where each other hit is on both sides of the edit.
    let spans = || group.events.iter().map(|event| {
        let plays = plays(event).unwrap_or(event.at);
        (event.at.min(plays), event.at.max(plays))
    });
    let from = match own {
        Some(_) => first,
        // No hit of its own: from the hit it follows.
        None => spans().map(|(from, _)| from).filter(|from| *from <= first + MOMENT && first - from < LONGEST).fold(f64::NEG_INFINITY, f64::max).max(first - LONGEST),
    };
    let to = spans().map(|(from, _)| from).filter(|next| *next > last + MOMENT).fold(last + LONGEST, f64::min);
    let from = (from - lead).max(0.0);
    EditRequest::Revert { group: group.id, place: Where::span(from, (to - lead).max(from + MOMENT)), hold: true, keep_manual: false }
}

/// The hit sent to the other line it could belong on.
#[must_use]
pub fn other_line(group: &EditGroup, spot: &Spot) -> Option<EditRequest> {
    let (event, seconds) = (spot.event.clone()?, spot.other?);
    Some(EditRequest::Place { group: group.id, ids: vec![event], to: editing::Shift::To { seconds }, snap: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroupId, Preset};

    fn spot(kind: SpotKind, event: Option<&str>, at: f64, amount: f64) -> Spot {
        Spot { kind, at, count: String::new(), event: event.map(|id| EventId(id.into())), class: None, track: None, amount, weight: 0.5, other: None, why: String::new() }
    }

    fn group() -> EditGroup {
        let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
        for (id, at) in [("a", 1.0), ("a2", 1.01), ("b", 1.5), ("c", 2.25)] {
            group.events.push(Event::new(EventId(id.into()), ClassLabel::new("Kick"), at));
        }
        group
    }

    #[test]
    fn whats_accepted_is_gone_and_a_hit_is_listed_once() {
        let judged = Judged { spots: vec![spot(SpotKind::Off, Some("a"), 1.0, 20.0), spot(SpotKind::Gap, None, 3.0, 9.0), spot(SpotKind::Unsure, Some("a"), 1.0, 0.4)], ..Judged::default() };
        assert_eq!(left(&judged, &group(), &BTreeSet::new()).len(), 2);
        let gap = place_of(&judged.spots[1]);
        assert_eq!(left(&judged, &group(), &BTreeSet::from([gap])).iter().map(|spot| spot.kind).collect::<Vec<_>>(), [SpotKind::Off]);
    }

    #[test]
    fn a_hit_locked_since_is_out_of_the_list_before_its_judged_again() {
        let judged = Judged { spots: vec![spot(SpotKind::Off, Some("a"), 1.0, 20.0), spot(SpotKind::Off, Some("b"), 1.5, 9.0)], ..Judged::default() };
        let mut group = group();
        group.events[0].origin = Origin::Approved;
        assert_eq!(left(&judged, &group, &BTreeSet::new()).len(), 1);
        group.events[2].placed = Some(1.4);
        assert!(left(&judged, &group, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn next_goes_down_the_list_and_takes_the_row_of_one_thats_gone() {
        let spots = [spot(SpotKind::Off, Some("a"), 1.0, 20.0), spot(SpotKind::Off, Some("b"), 1.5, 15.0), spot(SpotKind::Gap, None, 3.0, 9.0)];
        let place = |n: usize| place_of(&spots[n]);
        assert_eq!(step(&spots, None, true), Some(0));
        assert_eq!(step(&spots, None, false), Some(2));
        assert_eq!(step(&spots, Some((&place(0), 0)), true), Some(1));
        assert_eq!(step(&spots, Some((&place(2), 2)), true), Some(0));
        assert_eq!(step(&spots, Some((&place(0), 0)), false), Some(2));
        let gone = place_of(&spot(SpotKind::Off, Some("z"), 1.2, 18.0));
        assert_eq!(step(&spots, Some((&gone, 1)), true), Some(1), "accepted: the next moved up into its row");
        assert_eq!(step(&spots, Some((&gone, 3)), true), Some(0));
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn each_place_says_what_it_is_and_how_much() {
        assert_eq!(words(&spot(SpotKind::Off, None, 0.0, -23.4)), ("Off", "-23 ms".into()));
        assert_eq!(words(&spot(SpotKind::Stretched, None, 0.0, 0.8)), ("Stretched", "125%".into()));
        assert_eq!(words(&spot(SpotKind::Lost, None, 0.0, 0.0)), ("Lost", String::new()));
    }

    #[test]
    fn a_hit_is_put_back_up_to_the_next_moment_and_held() {
        let back = |spot: &Spot| match put_back(&group(), spot, 0.005, |event| Some(event.at - 0.02)) {
            EditRequest::Revert { place, hold, .. } => (hold, place.spans[0].from, place.spans[0].to),
            other => panic!("{other:?}"),
        };
        let (hold, from, to) = back(&spot(SpotKind::Off, Some("a"), 0.98, 20.0));
        // The hit 10 ms after it goes with it; the one at 1.5 plays at 1.48.
        assert!(hold && (from - 0.975).abs() < 1e-9 && (to - 1.475).abs() < 1e-9, "{from} {to}");
        // A stretched slice has no hit of its own: from the one it follows.
        let (_, from, to) = back(&spot(SpotKind::Stretched, None, 1.7, 0.8));
        assert!((from - 1.475).abs() < 1e-9 && (to - 2.225).abs() < 1e-9, "{from} {to}");
    }
}
