//! A track's lanes in the arrangement: what is heard of its items, its
//! items' volume rides, and its volume and pan envelopes.

use automation::{Envelope, EnvelopeTime, ModeOwner, Target};
use curve::Shape;
use interchange::dawproject::{
    AutomationPoint, AutomationPoints, AutomationTarget, AutomationUnit, ContentType, Interpolation, Lane, LaneContent,
};
use item::Item;
use project::{ProjectState, lanes::Owner};
use track::TrackId;

use crate::{MASTER, Media, Notes, Place, channel_name, clips, rides, track_name, trims};

/// How many straight lines a bent curve is written as.
const STEPS: usize = 16;

/// A lane, and what is on it.
pub(crate) struct Written {
    pub lane: Lane,
    pub kinds: Vec<ContentType>,
}

/// The items of `track` that are heard: on no lane, or on the one playing.
fn heard(project: &ProjectState, track: TrackId) -> Vec<&Item> {
    let playing = project
        .compings
        .get(Owner::Track(track))
        .and_then(|comping| match comping.active() {
            Some(comping::Choice::Lane(lane)) => Some(lane),
            _ => None,
        });
    let mut items: Vec<&Item> = project
        .items
        .on(track)
        .filter(|item| item.lane.is_none_or(|lane| Some(lane) == playing))
        .collect();
    items.sort_by(|a, b| a.position.total_cmp(&b.position));
    items
}

/// `track`'s lanes; it is the `n`th from the top.
pub(crate) fn of(
    project: &ProjectState,
    track: TrackId,
    n: usize,
    media: &dyn Fn(&str) -> Option<Media>,
    notes: &mut Notes,
) -> Vec<Written> {
    let place = Place::Track {
        track: n + 1,
        name: project.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default(),
    };
    let items = heard(project, track);
    let mut lanes = Vec::new();
    let mut kinds = Vec::new();
    let clips: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let (clip, kind) = clips::of(project, item, n, media, notes)?;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
            Some(clip)
        })
        .collect();
    let named = |what: &str| format!("{}-{what}", track_name(track));
    if !clips.is_empty() {
        lanes.push(Written {
            lane: Lane {
                id: named("clips"),
                track: track_name(track),
                time_unit: None,
                content: LaneContent::Clips(clips),
            },
            kinds,
        });
    }
    if let Some(points) = rides::of(project, &items, &place, notes) {
        lanes.push(automation(rides::lane(&named("rides"), &track_name(track), points)));
    }
    let trimmed = trims(project, ModeOwner::Track(track));
    let strip = project.mixer.strip(track);
    let channel = channel_name(track);
    let volume = envelope(project, Target::Volume(track), &channel, "volume", |value| {
        if trimmed { value * strip.gain } else { value }
    });
    let pan = envelope(project, Target::Pan(track), &channel, "pan", |value| {
        normalized(if trimmed { value + strip.pan } else { value })
    });
    lanes.extend([volume, pan].into_iter().flatten().map(|points| {
        automation(Lane {
            id: String::new(),
            track: track_name(track),
            time_unit: None,
            content: LaneContent::Automation(points),
        })
    }));
    lanes
}

/// The master's volume and pan envelopes.
pub(crate) fn of_master(project: &ProjectState) -> Vec<Lane> {
    let trimmed = trims(project, ModeOwner::Master);
    let strip = &project.mixer.master;
    let volume = envelope(project, Target::MasterVolume, "master-channel", "volume", |value| {
        if trimmed { value * strip.gain } else { value }
    });
    let pan = envelope(project, Target::MasterPan, "master-channel", "pan", |value| {
        normalized(if trimmed { value + strip.pan } else { value })
    });
    [volume, pan]
        .into_iter()
        .flatten()
        .map(|points| Lane {
            id: String::new(),
            track: MASTER.into(),
            time_unit: None,
            content: LaneContent::Automation(points),
        })
        .collect()
}

fn automation(lane: Lane) -> Written {
    Written {
        lane,
        kinds: vec![ContentType::Automation],
    }
}

/// A pan, −1 to 1, as the format has one: 0 left, 1 right.
pub(crate) fn normalized(pan: f64) -> f64 {
    (pan.clamp(-1.0, 1.0) + 1.0) / 2.0
}

/// The envelope on `target`, if it plays, moving `channel`'s `what`, each
/// value through `said`.
fn envelope(project: &ProjectState, target: Target, channel: &str, what: &str, said: impl Fn(f64) -> f64) -> Option<AutomationPoints> {
    let envelope = project
        .automation
        .on(&target.address())
        .filter(|envelope| project.plays(envelope))?;
    Some(AutomationPoints {
        id: format!("{channel}-{what}-automation"),
        target: AutomationTarget {
            parameter: Some(format!("{channel}-{what}")),
            ..AutomationTarget::default()
        },
        unit: Some(if what == "pan" {
            AutomationUnit::Normalized
        } else {
            AutomationUnit::Linear
        }),
        points: points(project, envelope)
            .into_iter()
            .map(|point| AutomationPoint {
                value: said(point.value),
                ..point
            })
            .collect(),
    })
}

/// `envelope` with its automation items, in seconds: straight lines and
/// steps as they are, a bent one as [`STEPS`] straight lines.
pub(crate) fn points(project: &ProjectState, envelope: &Envelope) -> Vec<AutomationPoint> {
    let flat = Envelope {
        points: automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo),
        point_ids: Vec::new(),
        time: EnvelopeTime::Seconds,
        ..envelope.clone()
    };
    let straight = envelope.scaling == curve::Scaling::default();
    let mut out = Vec::new();
    for (n, point) in flat.points.iter().enumerate() {
        let interpolation = if point.shape == Shape::Square {
            Interpolation::Hold
        } else {
            Interpolation::Linear
        };
        out.push(AutomationPoint {
            time: point.at,
            value: point.value,
            interpolation,
        });
        let bent = !matches!(point.shape, Shape::Linear | Shape::Square) || (point.shape == Shape::Linear && !straight);
        let Some(next) = flat
            .points
            .get(n + 1)
            .filter(|next| bent && next.at > point.at && next.value != point.value)
        else {
            continue;
        };
        out.extend((1..STEPS).filter_map(|step| {
            let time = point.at + (next.at - point.at) * step as f64 / STEPS as f64;
            Some(AutomationPoint {
                time,
                value: flat.value_at(time)?,
                interpolation: Interpolation::Linear,
            })
        }));
    }
    out
}
