//! What only listening tells: a track its own effects let nothing of
//! through, and tracks of one folder that take from each other.

use std::collections::{BTreeMap, BTreeSet};

use effect_chains::Owner;
use project::ProjectState;
use render::{ListenError, Mixdown, Point, Span, Tap};
use routing::Destination;
use track::TrackId;

use crate::{Finding, Kind, inside, listed, name, ways};

/// Quieter than this going in, dBFS, there was nothing to let through.
const PLAYED_DB: f64 = -60.0;
/// Quieter than this coming out, and [`SHUT_DB`] less than went in, nothing
/// was: a shut gate lets a little by, 80 dB down.
const SILENT_DB: f64 = -70.0;
const SHUT_DB: f64 = 40.0;
/// How much less than its parts a folder is before they're said to cancel:
/// half the power.
const CANCELLED_DB: f64 = 3.0;

/// Where to listen for [`heard`]: of `tracks` and what's inside them, all
/// with none named.
#[must_use]
pub fn points(project: &ProjectState, tracks: &BTreeSet<TrackId>) -> Vec<Point> {
    let mut points: BTreeSet<Point> = BTreeSet::new();
    for track in through_effects(project) {
        points.extend([Tap::PreFx, Tap::PostFx].map(|at| Point { track, at }));
    }
    for (folder, parts) in folders(project) {
        points.insert(Point {
            track: folder,
            at: Tap::PreFx,
        });
        points.extend(parts.into_iter().map(Point::post_fader));
    }
    points.into_iter().filter(|point| inside(project, tracks, point.track)).collect()
}

/// Tracks that play audio through effects of their own.
fn through_effects(project: &ProjectState) -> Vec<TrackId> {
    let audio = ways::audio(project);
    audio
        .into_keys()
        .filter(|id| ways::marked(project, *id).is_none() && !ways::is_plain(project, *id) && ways::reaches(project, *id, true))
        .collect()
}

/// Folders that are the sum of the tracks in them and nothing else, with
/// those: two or more, each going there and nowhere before its fader.
fn folders(project: &ProjectState) -> Vec<(TrackId, Vec<TrackId>)> {
    let audio = ways::audio(project);
    let fed = |folder: TrackId| {
        let sends = project.routing.sends().iter().filter(|send| ways::carries(project, send));
        sends
            .into_iter()
            .any(|send| matches!(send.to, Destination::Track { track, .. } if track == folder) && send.audio.is_some())
    };
    let mut found = Vec::new();
    for folder in project.tracks.all().iter().map(|track| track.id) {
        let parts: Vec<TrackId> = project
            .tracks
            .all()
            .iter()
            .filter(|track| {
                track.parent == Some(folder) && project.routing.parent_send(track.id) && ways::shut(project, track.id).is_none()
            })
            .map(|track| track.id)
            .collect();
        if parts.len() > 1 && !audio.contains_key(&folder) && !fed(folder) && ways::reaches(project, folder, true) {
            found.push((folder, parts));
        }
    }
    found
}

/// How loud each point was, RMS in dBFS.
pub type Levels = BTreeMap<Point, f64>;

/// What's read at a time, frames: a quarter of a second of every point is all
/// that's ever held.
const READ: u64 = 12_000;

/// How loud each of `points` is over `span`, in one pass of the mix however
/// many they are: nothing when this mix can't be heard at them so. `advance`
/// is told the frames rendered since it was last asked, 0 before the song is
/// copied, and is where the pass waits or is stopped.
///
/// # Errors
/// What `advance` refused with.
pub fn levels(
    mix: &dyn Mixdown,
    points: Vec<Point>,
    span: Span,
    advance: &mut dyn FnMut(u64) -> Result<(), ListenError>,
) -> Result<Option<Levels>, ListenError> {
    advance(0)?;
    let frames = frames(mix, span);
    let Ok(mut mixing) = mix.start_tapped(&points, false, span.from, span.to, READ as usize) else {
        return Ok(None);
    };
    let mut power = vec![0.0; points.len()];
    let mut played = Vec::new();
    let mut left = frames;
    while left > 0 {
        let now = left.min(READ);
        played.clear();
        if mixing.render(now, &mut played).is_err() {
            return Ok(None);
        }
        for (sum, heard) in power.iter_mut().zip(mixing.tapped(now as usize)) {
            *sum += heard.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>();
        }
        left -= now;
        advance(now)?;
    }
    let rms = |sum: f64| (10.0 * (sum / (2.0 * frames.max(1) as f64)).log10()).max(render::SILENCE);
    Ok(Some(points.into_iter().zip(power.into_iter().map(rms)).collect()))
}

/// How many frames [`levels`] renders over `span`.
#[must_use]
pub fn frames(mix: &dyn Mixdown, span: Span) -> u64 {
    (span.seconds() * f64::from(mix.rate())).round() as u64
}

/// What `levels` ([`points`] of this song, listened to over `span`) tell.
#[must_use]
pub fn heard(project: &ProjectState, span: Span, levels: &Levels) -> Vec<Finding> {
    let rms = |track: TrackId, at: Tap| levels.get(&Point { track, at }).copied();
    let stretch = format!("{} to {}", clock(span.from), clock(span.to));
    let mut found = Vec::new();
    for track in through_effects(project) {
        let (Some(before), Some(after)) = (rms(track, Tap::PreFx), rms(track, Tap::PostFx)) else {
            continue;
        };
        if before < PLAYED_DB || after > SILENT_DB || before - after < SHUT_DB {
            continue;
        }
        let called = name(project, track);
        let gates = gates(project, track);
        found.push(Finding {
            key: format!("silenced:{}", track.0),
            kind: Kind::SilencedByEffects,
            tracks: vec![track],
            slot: None,
            what: match gates.as_slice() {
                [] => format!("{called} isn't heard: its effects let nothing through"),
                gates => format!(
                    "{called} isn't heard: {} never open{}",
                    listed(gates),
                    if gates.len() == 1 { "s" } else { "" }
                ),
            },
            why: format!(
                "From {stretch}, {before:.0} dBFS (RMS) goes into its effects and nothing that can be heard comes out of the last one."
            ),
            fix: None,
            intended: false,
        });
    }
    for (folder, parts) in folders(project) {
        let Some(sum) = rms(folder, Tap::PreFx) else { continue };
        let each: Option<Vec<f64>> = parts.iter().map(|part| rms(*part, Tap::PostFader)).collect();
        let Some(each) = each else { continue };
        let playing: Vec<(TrackId, f64)> = parts.into_iter().zip(each).filter(|(_, rms)| *rms > PLAYED_DB).collect();
        let apart = 10.0 * playing.iter().map(|(_, rms)| 10f64.powf(rms / 10.0)).sum::<f64>().log10();
        if playing.len() < 2 || apart - sum < CANCELLED_DB {
            continue;
        }
        let names: Vec<String> = playing.iter().map(|(track, _)| name(project, *track)).collect();
        found.push(Finding {
            key: format!("cancelling:{}", folder.0),
            kind: Kind::Cancelling,
            tracks: core::iter::once(folder).chain(playing.iter().map(|(track, _)| *track)).collect(),
            slot: None,
            what: format!("Tracks in {} cancel each other: {}", name(project, folder), listed(&names)),
            why: format!(
                "From {stretch}, together they are {:.1} dB quieter than the same tracks would be with nothing in common: one is upside down or late against another. Try the polarity of each, or line them up (`listen.align_mics`).",
                apart - sum
            ),
            fix: None,
            intended: false,
        });
    }
    found
}

/// The gates on `track` that are on.
fn gates(project: &ProjectState, track: TrackId) -> Vec<String> {
    let Some(chain) = project.effects.chain(Owner::Track(track)) else {
        return Vec::new();
    };
    let blocks = chain
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
    blocks
        .filter(|(layer, block)| block.kind.processor().id == "gate" && !chain.is_block_off(layer, block))
        .map(|(_, block)| {
            if block.name.is_empty() {
                "its gate".to_owned()
            } else {
                block.name.clone()
            }
        })
        .collect()
}

/// `seconds` as a clock shows them.
fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0);
    format!("{}:{:04.1}", (whole / 60.0).floor(), whole % 60.0)
}
