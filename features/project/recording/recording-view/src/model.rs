//! What the page says, from plain values: the project, the recorder and
//! what the engine says of its inputs and its disk.

use std::collections::BTreeMap;

use comping::{Choice, LaneId};
use item::{Item, ItemId, Rating};
use mixer::StripId;
use mixer_view_model::{input::input_text, strips};
use project::ProjectState;
use project::lanes::Owner;
use recording::{PassId, Phase, Recorder, RecordingSettings};
use track::TrackId;

/// How late somebody playing into a track is heard, the device counted in.
#[derive(Debug, Clone, PartialEq)]
pub struct Late {
    pub track: TrackId,
    pub ms: f64,
    /// Why it's over what was asked for, where the engine knows.
    pub why: Option<String>,
}

/// What the engine says; nothing, where none is here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    pub late: Vec<Late>,
    /// The latest an input should be heard, ms.
    pub budget_ms: u32,
    /// How long the armed inputs can record till the disk is full, seconds.
    pub seconds_left: Option<u64>,
    /// Under this much it's low, seconds.
    pub low_seconds: u64,
    /// How takes are written: `24-bit`.
    pub depth: &'static str,
}

/// Room on the recording disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Enough,
    Low,
    /// A recording is refused.
    Full,
}

/// A track to record on.
#[derive(Debug, Clone, PartialEq)]
pub struct Armable {
    pub track: TrackId,
    pub name: String,
    pub input: String,
    pub armed: bool,
    pub late: Option<Late>,
    /// Heard later than was asked for.
    pub over: bool,
}

/// What was said of a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Kept,
    Maybe,
    Discarded,
}

impl Verdict {
    pub const ALL: [Verdict; 3] = [Verdict::Kept, Verdict::Maybe, Verdict::Discarded];

    /// The stars it is on a take, which the timeline shows too.
    pub fn rating(self) -> Rating {
        match self {
            Verdict::Kept => Rating::Up(3),
            Verdict::Maybe => Rating::Up(1),
            Verdict::Discarded => Rating::Down,
        }
    }

    fn of(rating: Rating) -> Verdict {
        match rating {
            Rating::Up(0..=2) => Verdict::Maybe,
            Rating::Up(_) => Verdict::Kept,
            Rating::Down => Verdict::Discarded,
        }
    }
}

/// One track's part of a pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its track's.
    pub name: String,
    pub item: ItemId,
    pub track: TrackId,
    /// None: recorded on a track with no lanes, or taken off them since.
    pub lane: Option<LaneId>,
    /// What the song plays on its track.
    pub chosen: bool,
}

/// Everything recorded in one go, start to stop or once round a loop.
#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    pub id: PassId,
    /// From 1, the first recorded.
    pub number: usize,
    pub start: f64,
    pub seconds: f64,
    pub parts: Vec<Part>,
    /// Silence put in place of what was lost.
    pub gaps: usize,
    /// The same on every part, or none.
    pub verdict: Option<Verdict>,
    /// Found after a crash, and nobody has looked at it yet.
    pub recovered: bool,
    /// What the song plays on each of its tracks.
    pub chosen: bool,
    /// Heard over what's chosen, to compare.
    pub auditioned: bool,
}

/// A recording under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Running {
    /// Playing up to where it starts.
    Lead,
    /// Its pass, from 1.
    Pass(u32),
    /// Past the punch's end.
    Out,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub running: Option<Running>,
    pub settings: RecordingSettings,
    pub tracks: Vec<Armable>,
    pub depth: &'static str,
    pub seconds_left: Option<u64>,
    pub room: Room,
    /// The latest first; what was found after a crash before the rest.
    pub passes: Vec<Pass>,
}

impl Shown {
    pub fn armed(&self) -> usize {
        self.tracks.iter().filter(|track| track.armed).count()
    }
}

pub fn shown(project: &ProjectState, recorder: &Recorder, machine: &Machine) -> Shown {
    let tracks = strips(project, None)
        .into_iter()
        .filter(|strip| !strip.is_folder)
        .filter_map(|strip| {
            let StripId::Track(track) = strip.id else { return None };
            let late = machine.late.iter().find(|late| late.track == track).cloned();
            Some(Armable {
                track,
                input: input_text(&strip),
                armed: strip.armed,
                over: late.as_ref().is_some_and(|late| late.ms > f64::from(machine.budget_ms)),
                late,
                name: strip.name,
            })
        })
        .collect();
    Shown {
        running: match recorder {
            Recorder::Idle => None,
            Recorder::Recording { recording } => Some(match recording.phase {
                Phase::Lead { .. } => Running::Lead,
                Phase::Recording { pass, .. } => Running::Pass(pass),
                Phase::PunchedOut => Running::Out,
            }),
        },
        settings: project.recording,
        tracks,
        depth: machine.depth,
        seconds_left: machine.seconds_left,
        room: match machine.seconds_left {
            Some(seconds) if seconds < Recorder::LEAST_SPACE => Room::Full,
            Some(seconds) if seconds < machine.low_seconds => Room::Low,
            _ => Room::Enough,
        },
        passes: passes(project),
    }
}

/// What was said of `item`, on the lane it was recorded to.
fn said(item: &Item) -> Option<Verdict> {
    item.take(item.lane?)?.rating.map(Verdict::of)
}

/// `every` one the same, or none.
fn agreed<T: PartialEq>(mut every: impl Iterator<Item = Option<T>>) -> Option<T> {
    let first = every.next()??;
    every.all(|other| other.as_ref() == Some(&first)).then_some(first)
}

fn passes(project: &ProjectState) -> Vec<Pass> {
    let mut recorded: BTreeMap<PassId, Vec<&Item>> = BTreeMap::new();
    for item in project.items.all().iter() {
        if let Some(pass) = PassId::of(item) {
            recorded.entry(pass).or_default().push(item);
        }
    }
    let mut passes: Vec<Pass> = recorded
        .into_iter()
        .enumerate()
        .map(|(before, (id, items))| {
            let start = items.iter().map(|item| item.position).fold(f64::INFINITY, f64::min);
            let end = items.iter().map(|item| item.position + item.length).fold(start, f64::max);
            let comping = |item: &Item| project.compings.get(Owner::Track(item.track));
            let parts: Vec<Part> = items
                .iter()
                .map(|item| Part {
                    name: project.tracks.get(item.track).map(|track| track.name.clone()).unwrap_or_default(),
                    item: item.id,
                    track: item.track,
                    lane: item.lane,
                    chosen: item
                        .lane
                        .is_some_and(|lane| comping(item).and_then(|comping| comping.choice()) == Some(Choice::Lane(lane))),
                })
                .collect();
            Pass {
                id,
                number: before + 1,
                start,
                seconds: end - start,
                gaps: items.iter().map(|item| recording::gaps_of(item).len()).sum(),
                verdict: agreed(items.iter().map(|item| said(item))),
                recovered: items.iter().any(|item| recording::is_recovered(item)),
                chosen: parts.iter().all(|part| part.chosen),
                auditioned: items
                    .iter()
                    .all(|item| item.lane.is_some() && comping(item).and_then(|comping| comping.auditioned()) == item.lane),
                parts,
            }
        })
        .collect();
    passes.sort_by_key(|pass| (!pass.recovered, std::cmp::Reverse(pass.number)));
    passes
}
