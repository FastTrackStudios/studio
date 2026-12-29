//! The rides of the items an edit cuts, on the items it makes of them: an
//! envelope belongs to one item, so without this a slice would lose the
//! volume, pan, mute or pitch it was recorded under.

use std::collections::{BTreeMap, BTreeSet};

use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime, Span, Target, edits::take_span};
use comping::LaneId;
use curve::{Point, Scaling, Shape};
use editing::EditOutcome;
use editing_engine::comps::Carried;
use item::ItemId;
use project::{ProjectAction, ProjectState};

/// How close two rides' product is followed where both move, seconds.
const CLOSE: f64 = 0.010;
/// How long a jump takes where two rides are made one, seconds.
const JUMP: f64 = 1e-6;

type ItemTarget = fn(ItemId) -> Target;

/// The rides on one item, each as it plays.
#[derive(Default)]
struct Rides {
    volume: Option<Ride>,
    /// Each take's own volume, by its lane.
    takes: BTreeMap<LaneId, Ride>,
    others: Vec<(ItemTarget, Ride)>,
}

/// An envelope as it plays: its points in seconds from the item's start,
/// whatever it counts (an item's plays through the tempo map, then from the
/// item's start), its automation items played into them, valued as its
/// scaling joins them.
struct Ride {
    points: Vec<Point>,
    /// Everything else about it.
    envelope: Envelope,
    plays: bool,
}

/// A step for each envelope a new item gets: its recording's rides, and
/// with `by_hand` what a hand drew on the slice that played it before.
///
/// # Errors
/// An outcome the document refuses.
pub(super) fn carried(
    project: &ProjectState,
    song: &editing::Song,
    outcome: &EditOutcome,
    by_hand: bool,
) -> Result<Vec<ProjectAction>, editing::RequestError> {
    let rides = rides(project);
    let long =
        |item: &item::Item| item.fade_in.seconds > editing::render::SEAM_LIMIT || item.fade_out.seconds > editing::render::SEAM_LIMIT;
    if rides.is_empty() && !song.items.all().iter().any(long) {
        return Ok(Vec::new());
    }
    let next = project
        .automation
        .envelopes()
        .iter()
        .map(|envelope| envelope.id.0)
        .max()
        .unwrap_or(0)
        + 1;
    // The old edit can itself still be one whole recording. Compare
    // what it played, including its fade, with the proposed slice.
    let lines_for = |new: &Carried| {
        let mut lines = rides.get(&new.from).map_or_else(Vec::new, |rides| rides.over(song, new));
        if let Some(source) = song.items.get(new.from).filter(|item| long(item))
            && let Some(fade) = fade_line(source, new)
        {
            match lines.iter_mut().find(|line| line.target == fade.target) {
                Some(line) if project.plays(line) => *line = both(line.clone(), &fade),
                Some(line) => *line = fade,
                None => lines.push(fade),
            }
        }
        lines
    };
    let mut made: BTreeMap<ItemId, Vec<Envelope>> = BTreeMap::new();
    let (source, before) = if by_hand {
        editing_engine::comps::carried_and_previous(song, outcome)?
    } else {
        (editing_engine::comps::carried(song, outcome)?, Vec::new())
    };
    for new in source {
        let lines = lines_for(&new);
        if !lines.is_empty() {
            made.insert(new.to, lines);
        }
    }
    for new in before {
        let lines = lines_for(&new);
        if lines.is_empty() {
            continue;
        }
        let length = song.items.get(new.from).map_or(0.0, |was| was.length);
        // Where the new slice plays what the old one did, from its start.
        let shared = (
            (-new.starts / new.rate).max(0.0),
            ((length - new.starts) / new.rate).min(new.lasts / new.rate),
        );
        let own = made.entry(new.to).or_default();
        for ride in lines {
            match own.iter_mut().find(|other| other.target == ride.target) {
                Some(other) if alike(other, &ride, shared) => {}
                Some(other) => *other = ride,
                None => own.push(ride),
            }
        }
    }
    Ok(made
        .into_values()
        .flatten()
        .zip(next..)
        .map(|(envelope, id)| {
            let envelope = Envelope {
                id: EnvelopeId(id),
                ..envelope
            };
            ProjectAction::Automation(AutomationAction::AddEnvelope { envelope })
        })
        .collect())
}

/// Whether two rides come to the same over `from..to`: a slice's that
/// nobody touched is its recording's.
fn alike(one: &Envelope, other: &Envelope, (from, to): (f64, f64)) -> bool {
    /// How far apart two are the same: a tenth of a decibel.
    const SAME: f64 = 0.01;
    let joined = |ride: &Envelope| -> Vec<Point> {
        let to_curve = |point: &Point| Point {
            value: ride.scaling.to_curve(point.value),
            ..*point
        };
        ride.points.iter().map(to_curve).collect()
    };
    let (ones, others) = (joined(one), joined(other));
    let at = |ride: &Envelope, points: &[Point], t: f64| curve::value_at(points, t).map(|value| ride.scaling.gain(value));
    one.bypassed == other.bypassed
        && closely(from, to.max(from)).all(|t| match (at(one, &ones, t), at(other, &others, t)) {
            (Some(a), Some(b)) => (a - b).abs() <= SAME * a.abs().max(1.0),
            (a, b) => a == b,
        })
}

/// The items with a ride of their own.
pub(super) fn ridden(project: &ProjectState) -> BTreeSet<ItemId> {
    let targets = project.automation.envelopes().iter();
    targets
        .filter_map(|envelope| match Target::from_address(&envelope.target)? {
            Target::ItemVolume(id) | Target::ItemPan(id) | Target::ItemMute(id) | Target::ItemPitch(id) => Some(id),
            Target::TakeVolume { item, .. } => Some(item),
            _ => None,
        })
        .collect()
}

/// Every item's rides, read once.
fn rides(project: &ProjectState) -> BTreeMap<ItemId, Rides> {
    let mut all: BTreeMap<ItemId, Rides> = BTreeMap::new();
    for envelope in project.automation.envelopes() {
        let Some(target) = Target::from_address(&envelope.target) else {
            continue;
        };
        let ride = || Ride::of(project, envelope);
        match target {
            Target::ItemVolume(id) => all.entry(id).or_default().volume = Some(ride()),
            Target::TakeVolume { item, lane } => {
                all.entry(item).or_default().takes.insert(lane, ride());
            }
            Target::ItemPan(id) => all.entry(id).or_default().others.push((Target::ItemPan, ride())),
            Target::ItemMute(id) => all.entry(id).or_default().others.push((Target::ItemMute, ride())),
            Target::ItemPitch(id) => all.entry(id).or_default().others.push((Target::ItemPitch, ride())),
            _ => {}
        }
    }
    all
}

impl Rides {
    /// What `new` plays of these, the rides of the item it is cut from. The
    /// take it was cut from had a volume of its own: a slice has no takes,
    /// so that is in its item's volume, with what the item's was.
    fn over(&self, song: &editing::Song, new: &Carried) -> Vec<Envelope> {
        let to = Target::ItemVolume(new.to);
        let take = take_played(song, new)
            .and_then(|lane| self.takes.get(&lane))
            .filter(|ride| ride.plays);
        let volume = match (&self.volume, take) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) => Some(one.over(new, to)),
            // Off, it is only kept: the take's is what plays.
            (Some(own), Some(take)) if !own.plays => Some(take.over(new, to)),
            (Some(own), Some(take)) => Some(both(own.over(new, to.clone()), &take.over(new, to))),
        };
        let others = self.others.iter().map(|(on, ride)| ride.over(new, on(new.to)));
        volume.into_iter().chain(others).collect()
    }
}

/// The lane of its item's takes that `new` was cut from, when it has takes.
fn take_played(song: &editing::Song, new: &Carried) -> Option<LaneId> {
    let was = song.items.get(new.from)?;
    let middle = was.content_time(was.position + new.starts + new.lasts / 2.0);
    let segments = song.takes.get(&new.from)?.segments();
    segments
        .iter()
        .find(|segment| segment.start <= middle && middle < segment.end)
        .map(|segment| segment.lane)
}

impl Ride {
    fn of(project: &ProjectState, envelope: &Envelope) -> Ride {
        let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
        for point in &mut points {
            point.value = envelope.scaling.to_curve(point.value);
        }
        Ride {
            points,
            plays: project.plays(envelope),
            envelope: Envelope {
                points: Vec::new(),
                point_ids: Vec::new(),
                time: EnvelopeTime::Seconds,
                authors: Default::default(),
                ..envelope.clone()
            },
        }
    }

    /// What of it plays over `new`, on `target`.
    fn over(&self, new: &Carried, target: Target) -> Envelope {
        let span = Span {
            from: new.starts,
            to: new.starts + new.lasts,
        };
        // Only the points around it: a song's slices each read a few.
        let points = &self.points;
        let first = points.partition_point(|point| point.at < span.from).saturating_sub(1);
        let last = (points.partition_point(|point| point.at <= span.to) + 1).min(points.len());
        let mut ride = Envelope {
            points: straightened(&points[first..last], span),
            target: target.into(),
            // Its points are on their curve already.
            scaling: Scaling::Amplitude,
            ..self.envelope.clone()
        };
        ride.points = take_span(&ride, span);
        ride.scaling = self.envelope.scaling;
        let (low, high) = automation::range(&ride.target);
        for point in &mut ride.points {
            point.at /= new.rate;
            point.value = ride.scaling.gain(point.value).clamp(low, high);
        }
        ride
    }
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
fn both(own: Envelope, take: &Envelope) -> Envelope {
    let joined = |ride: &Envelope| -> Vec<Point> {
        let to_curve = |point: &Point| Point {
            value: ride.scaling.to_curve(point.value),
            ..*point
        };
        ride.points.iter().map(to_curve).collect()
    };
    let gain = |scaling: Scaling, joined: &[Point], at: f64| curve::value_at(joined, at).map_or(1.0, |value| scaling.gain(value));
    let (own_joined, take_joined) = (joined(&own), joined(take));
    let mut places: Vec<f64> = own.points.iter().chain(&take.points).map(|point| point.at).collect();
    places.sort_by(f64::total_cmp);
    places.dedup();
    let (low, high) = automation::range(&own.target);
    let points = places
        .windows(2)
        // Just before each point too, where one of them may jump.
        .flat_map(|pair| closely(pair[0], pair[1]).chain([(pair[1] - JUMP).max(pair[0])]))
        .chain(places.last().copied())
        .map(|at| {
            let value = gain(own.scaling, &own_joined, at) * gain(take.scaling, &take_joined, at);
            Point::new(at, value.clamp(low, high))
        })
        .collect();
    Envelope {
        points,
        scaling: Scaling::Amplitude,
        ..own
    }
}

/// The recording's gain at each slice time, including the part of a
/// curved fade already played by preceding slices.
fn fade_line(source: &item::Item, new: &Carried) -> Option<Envelope> {
    let end = new.starts + new.lasts;
    let (head, tail) = editing::render::partial_fades(source, new.starts, end);
    if !head && !tail {
        return None;
    }
    let (a, b) = (source.fade_in, source.fade_out);
    let mut points = Vec::new();
    // Only subdivide the part inside the fade. Sampling a steep curve
    // at 128 intervals over its full duration keeps interpolation error small.
    let mut draw = |from: f64, to: f64, fade: item::Fade, out: bool| {
        let steps = ((to - from) / fade.seconds * 128.0).ceil().max(1.0) as usize;
        for n in 0..=steps {
            let at = from + (to - from) * n as f64 / steps as f64;
            let (elapsed, bend) = if out { (source.length - at, -fade.curve) } else { (at, fade.curve) };
            let level = fade.shape.bent(elapsed / fade.seconds, bend);
            points.push(Point::new((at - new.starts) / new.rate, level));
        }
    };
    if head {
        draw(new.starts, end.min(a.seconds), a, false);
    }
    if tail {
        draw(new.starts.max(source.length - b.seconds), end, b, true);
    }
    Some(Envelope {
        points,
        ..Envelope::new(EnvelopeId(0), Target::ItemVolume(new.to))
    })
}
