//! The rides of the items an edit cuts, on the items it makes of them: an
//! envelope belongs to one item, so without this a slice would lose the
//! volume, pan, mute or pitch it was recorded under.

use crate::*;
use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime, Span, Target, edits::take_span};
use curve::{Point, Shape};
use editing::EditOutcome;
use editing_engine::comps::Carried;
use parameters::Address;

/// How close two rides' product is followed where both move, seconds.
const CLOSE: f64 = 0.010;
/// How long a jump takes where two rides are made one, seconds.
const JUMP: f64 = 1e-6;

/// A step for each envelope a new item gets.
///
/// # Errors
/// An outcome the document refuses.
pub(super) fn carried(
    project: &ProjectState,
    song: &editing::Song,
    outcome: &EditOutcome,
) -> Result<Vec<ProjectAction>, editing::RequestError> {
    let on_items = project.automation.envelopes().iter().any(|envelope| {
        matches!(
            envelope.target.holder,
            parameters::Holder::Item(_) | parameters::Holder::Take { .. }
        )
    });
    if !on_items {
        return Ok(Vec::new());
    }
    let mut next = project
        .automation
        .envelopes()
        .iter()
        .map(|envelope| envelope.id.0)
        .max()
        .unwrap_or(0);
    let mut steps = Vec::new();
    for new in editing_engine::comps::carried(song, outcome)? {
        for envelope in rides_of(project, song, &new) {
            next += 1;
            steps.push(ProjectAction::Automation(AutomationAction::AddEnvelope {
                envelope: Envelope {
                    id: EnvelopeId(next),
                    ..envelope
                },
            }));
        }
    }
    Ok(steps)
}

/// What `new` plays of the envelopes of the item it is cut from. The take it
/// was cut from had a volume of its own: a slice has no takes, so that is in
/// its item's volume, with what the item's was.
fn rides_of(project: &ProjectState, song: &editing::Song, new: &Carried) -> Vec<Envelope> {
    let on = |target: Target| project.automation.on(&target.address());
    let ride = |envelope: &Envelope, target: Target| over(project, envelope, new, target.address());
    let own = on(Target::ItemVolume(new.from));
    let take = take_played(song, new)
        .and_then(|lane| on(Target::TakeVolume { item: new.from, lane }))
        .filter(|envelope| project.plays(envelope));
    let volume = match (own, take) {
        (None, None) => None,
        (Some(one), None) | (None, Some(one)) => Some(ride(one, Target::ItemVolume(new.to))),
        // Off, it is only kept: the take's is what plays.
        (Some(own), Some(take)) if !project.plays(own) => Some(ride(take, Target::ItemVolume(new.to))),
        (Some(own), Some(take)) => {
            let (own, take) = (ride(own, Target::ItemVolume(new.to)), ride(take, Target::ItemVolume(new.to)));
            Some(Envelope {
                points: both(&own, &take),
                scaling: curve::Scaling::Amplitude,
                ..own
            })
        }
    };
    let others = [
        (Target::ItemPan(new.from), Target::ItemPan(new.to)),
        (Target::ItemMute(new.from), Target::ItemMute(new.to)),
        (Target::ItemPitch(new.from), Target::ItemPitch(new.to)),
    ];
    volume
        .into_iter()
        .chain(others.into_iter().filter_map(|(from, to)| Some(ride(on(from)?, to))))
        .collect()
}

/// The lane of its item's takes that `new` was cut from, when it has takes.
fn take_played(song: &editing::Song, new: &Carried) -> Option<comping::LaneId> {
    let was = song.items.get(new.from)?;
    let middle = was.content_time(was.position + new.starts + new.lasts / 2.0);
    let segments = song.takes.get(&new.from)?.segments();
    segments
        .iter()
        .find(|segment| segment.start <= middle && middle < segment.end)
        .map(|segment| segment.lane)
}

/// `envelope` as it plays over `new`, on `target`: in seconds whatever it
/// counts (an item's plays through the tempo map, then from the item's
/// start), its automation items played into it.
fn over(project: &ProjectState, envelope: &Envelope, new: &Carried, target: Address) -> Envelope {
    let span = Span {
        from: new.starts,
        to: new.starts + new.lasts,
    };
    // Cut as its scaling joins it, so what's between two points stays.
    let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
    for point in &mut points {
        point.value = envelope.scaling.to_curve(point.value);
    }
    let mut ride = Envelope {
        points: straightened(&points, span),
        point_ids: Vec::new(),
        time: EnvelopeTime::Seconds,
        authors: Default::default(),
        target,
        ..envelope.clone()
    };
    ride.points = take_span(&ride, span);
    let (low, high) = automation::range(&ride.target);
    for point in &mut ride.points {
        point.at /= new.rate;
        point.value = ride.scaling.gain(point.value).clamp(low, high);
    }
    ride
}

/// `points` with a bend that an edge of `span` falls inside drawn closely
/// as straight lines there: cut in two, its shape would start over.
fn straightened(points: &[Point], span: Span) -> Vec<Point> {
    let cuts = |point: &Point, next: &Point| [span.from, span.to].iter().any(|edge| point.at < *edge && *edge < next.at);
    let mut out = Vec::with_capacity(points.len());
    for (n, point) in points.iter().enumerate() {
        match points.get(n + 1) {
            Some(next) if !matches!(point.shape, Shape::Linear | Shape::Square) && cuts(point, next) => {
                let (from, to) = (point.at.max(span.from), next.at.min(span.to));
                out.extend(
                    closely(from, to)
                        .chain((to < next.at).then_some(to))
                        .map(|at| straight(at, curve::value_at(points, at))),
                );
            }
            _ => out.push(*point),
        }
    }
    out
}

fn straight(at: f64, value: Option<f64>) -> Point {
    Point::new(at, value.expect("an envelope with a point has a value everywhere"))
}

/// Times from `from` up to `to`, no further apart than [`CLOSE`].
fn closely(from: f64, to: f64) -> impl Iterator<Item = f64> {
    let steps = ((to - from) / CLOSE).ceil().max(1.0) as usize;
    let step = (to - from) / steps as f64;
    (0..steps).map(move |n| from + step * n as f64)
}

/// Two volumes at once, as one: their product wherever either has a point,
/// and closely between, where both move.
fn both(a: &Envelope, b: &Envelope) -> Vec<Point> {
    let joined = |ride: &Envelope| -> Vec<Point> {
        let to_curve = |point: &Point| Point {
            value: ride.scaling.to_curve(point.value),
            ..*point
        };
        ride.points.iter().map(to_curve).collect()
    };
    let (a_joined, b_joined) = (joined(a), joined(b));
    let gain = |ride: &Envelope, joined: &[Point], at: f64| curve::value_at(joined, at).map_or(1.0, |value| ride.scaling.gain(value));
    let mut places: Vec<f64> = a.points.iter().chain(&b.points).map(|point| point.at).collect();
    places.sort_by(f64::total_cmp);
    places.dedup();
    let between = places
        .windows(2)
        // Just before each point too, where one of them may jump.
        .flat_map(|pair| closely(pair[0], pair[1]).chain([(pair[1] - JUMP).max(pair[0])]));
    let (low, high) = automation::range(&a.target);
    between
        .chain(places.last().copied())
        .map(|at| Point::new(at, (gain(a, &a_joined, at) * gain(b, &b_joined, at)).clamp(low, high)))
        .collect()
}
