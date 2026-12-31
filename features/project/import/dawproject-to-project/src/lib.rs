//! Opens a DAWproject file, the exchange format other DAWs write, as the
//! actions that build its song ([`open`]), and lists what it holds that the
//! project doesn't get ([`NotCarried`]). Its other half is
//! `project-to-dawproject`.
//!
//! What crosses: the tempo and meter with their changes; markers; tracks in
//! their folders with their colour, notes, level, pan, mute, solo, sends and
//! output; the master; audio, note and video clips ([`clips`]) with their
//! fades, warps, loops, controllers and rides; volume, pan and mute
//! automation; plug-ins by format and id, a VST3 with its state
//! ([`devices`]).
//!
//! The file's ids are names inside that one file: the project's are its own.
//! Times are in quarter notes or seconds, as each timeline says; the project
//! keeps seconds, by the file's own tempo.

mod archive;
mod clips;
mod devices;

use std::collections::BTreeMap;

pub use archive::open_file;
use automation::{Envelope, EnvelopeId, Mode, ModeOwner, OwnedMode, Target};
use curve::{Point, Shape};
use interchange::dawproject::{
    AutomationPoints, AutomationUnit, Channel, ChannelRole, ClipContent, DawProject, ExpressionType, FileReference, Interpolation, Lane,
    LaneContent, TimeUnit, Track as Source,
};
use marker::{MarkId, Marker, Marks};
use mixer::{Look, Strip};
use project::{Parts, ProjectAction, ProjectState, TrackEntry};
use routing::{SendId, Tap};
use serde::Serialize;
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
use time::{Beats, Seconds};
use track::{Track, TrackId};

/// Where the files a project names are.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    /// The path the project plays a clip's media from: a file beside the
    /// project as the file has it, one in the archive where it was put.
    pub media: &'a dyn Fn(&FileReference) -> String,
    /// A plug-in's state, by its path in the archive.
    pub state: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

impl Files<'_> {
    /// Media by the paths the file has, and no plug-in's state.
    pub const AS_NAMED: Files<'static> = Files {
        media: &|file| file.path.clone(),
        state: &|_| None,
    };
}

/// A DAWproject, opened.
#[derive(Debug, Clone)]
pub struct Opened {
    /// The song.
    pub project: ProjectState,
    /// What builds it from an empty document.
    pub actions: Vec<ProjectAction>,
    /// What the file holds that the song doesn't.
    pub not_carried: Vec<NotCarried>,
}

/// One thing the file holds that the project doesn't: where, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotCarried {
    pub place: Place,
    pub what: What,
}

/// Where in the file something is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Place {
    Project,
    Master,
    /// A track: its number from the top (the first is 1) and its name.
    Track {
        track: usize,
        name: String,
    },
    /// A clip: its track's number, and where it starts in seconds.
    Clip {
        track: usize,
        at: f64,
    },
}

/// What isn't carried.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// Scenes: the project has no clip launcher.
    Scenes { count: usize },
    /// The song's credits (its title, its artist…).
    Metadata,
    /// A device of the other program's own, which only it has.
    Device { name: String },
    /// A plug-in's settings, in a preset only its own format's host reads:
    /// it opens as it loads.
    DeviceState { name: String },
    /// Automation of anything but volume, pan and mute.
    Automation { count: usize },
    /// A send, or an output, to something that isn't a track here.
    Sends { count: usize },
    /// Lanes of a track the file doesn't have.
    Lanes { count: usize },
    /// A clip with nothing in it, or that lasts no time.
    EmptyClip,
    /// Expression inside a clip its kind has none like.
    ClipExpression { count: usize },
    /// Media inside the file that couldn't be put beside it, and why.
    Media { name: String, why: String },
    /// Smooth curves, drawn as an S.
    SmoothCurves { count: usize },
}

#[derive(Default)]
pub(crate) struct Notes {
    list: Vec<NotCarried>,
}

impl Notes {
    fn add(&mut self, place: &Place, what: What) {
        self.list.push(NotCarried {
            place: place.clone(),
            what,
        });
    }

    fn count(&mut self, place: &Place, count: usize, what: impl FnOnce(usize) -> What) {
        if count > 0 {
            self.add(place, what(count));
        }
    }
}

/// The file's tempo, which its quarter notes are placed by.
pub(crate) struct Clock {
    pub tempo: TempoMap,
}

impl Clock {
    /// `at`, in `unit`, in seconds.
    pub fn seconds(&self, at: f64, unit: TimeUnit) -> f64 {
        match unit {
            TimeUnit::Seconds => at,
            TimeUnit::Beats => self.tempo.seconds_at(Beats(at)).0,
        }
    }

    /// The quarter note at `at` seconds.
    pub fn beats(&self, at: f64) -> f64 {
        self.tempo.beats_at(Seconds(at)).0
    }
}

/// A track of the file, and what it is here.
struct Placed<'a> {
    source: &'a Source,
    id: TrackId,
    parent: Option<TrackId>,
    /// Its number from the top.
    number: usize,
}

/// `file` as the actions that build its song. Its files are where `files`
/// says.
pub fn open(file: &DawProject, files: Files<'_>) -> Opened {
    let mut notes = Notes::default();
    let clock = Clock { tempo: tempo(file) };
    notes.count(&Place::Project, file.scenes.len(), |count| What::Scenes { count });
    if file
        .metadata
        .as_ref()
        .is_some_and(|credits| credits.title.is_some() || credits.artist.is_some())
    {
        notes.add(&Place::Project, What::Metadata);
    }

    let mut tracks = Vec::new();
    let mut masters = Vec::new();
    place(&file.tracks, None, &mut tracks, &mut masters);
    let by_channel: BTreeMap<&str, TrackId> = tracks
        .iter()
        .filter_map(|track| Some((track.source.channel.as_ref()?.id.as_str(), track.id)))
        .collect();
    let master = masters.first().and_then(|master| master.channel.as_ref());

    let mut parts = Parts::default();
    let mut numbers = devices::Numbers::default();
    for track in &tracks {
        let source = track.source;
        let at = place_of(track);
        let strip = source.channel.as_ref().map(strip).unwrap_or_default();
        parts.tracks.push(TrackEntry {
            track: Track {
                parent: track.parent,
                ..Track::new(track.id, source.name.clone())
            },
            strip,
            look: Look {
                color: source.color.as_deref().and_then(colour),
                notes: source
                    .comment
                    .as_ref()
                    .filter(|said| !said.is_empty())
                    .map(|said| said.chars().take(mixer::MAX_NOTES).collect()),
                ..Look::default()
            },
            ports: Default::default(),
            timebase: None,
        });
        let Some(channel) = &source.channel else { continue };
        sends(channel, track, master, &by_channel, &mut parts, &at, &mut notes);
        let slots = devices::slots(&channel.devices, files, &mut numbers, &at, &mut notes);
        if !slots.is_empty() {
            parts.fx.push(effect_chains::old::ChainSlots {
                chain: effect_chains::Owner::Track(track.id),
                slots,
            });
        }
    }
    if let Some(channel) = master {
        parts.master = strip(channel);
        let slots = devices::slots(&channel.devices, files, &mut numbers, &Place::Master, &mut notes);
        if !slots.is_empty() {
            parts.fx.push(effect_chains::old::ChainSlots {
                chain: effect_chains::Owner::Master,
                slots,
            });
        }
    }

    let mut marks = Vec::new();
    if let Some(arrangement) = &file.arrangement {
        let unit = arrangement.marker_unit;
        marks.extend(arrangement.markers.iter().map(|mark| (mark, unit)));
        let mut read = Lanes {
            clock: &clock,
            files,
            unit: arrangement.time_unit,
            items: Vec::new(),
            envelopes: Vec::new(),
            modes: Vec::new(),
        };
        let mut nowhere = 0;
        for lane in &arrangement.lanes {
            if let LaneContent::Markers(markers) = &lane.content {
                let unit = lane.time_unit.unwrap_or(arrangement.time_unit);
                marks.extend(markers.iter().map(|mark| (mark, unit)));
                continue;
            }
            if let Some(track) = tracks.iter().find(|track| track.source.id == lane.track) {
                read.lane(lane, track, &mut notes);
            } else if masters.iter().any(|master| master.id == lane.track) || parameter_of(lane, master).is_some() {
                read.master(lane, master, &mut notes);
            } else if let Some((track, points)) = tracks.iter().find_map(|track| {
                let LaneContent::Automation(points) = &lane.content else {
                    return None;
                };
                parameter_of(lane, track.source.channel.as_ref()).map(|_| (track, points))
            }) {
                // Automation on no track names its channel all the same.
                read.automation(points, lane, track, &mut notes);
            } else {
                nowhere += 1;
            }
        }
        for track in &tracks {
            read.rides(track, &arrangement.lanes);
        }
        notes.count(&Place::Project, nowhere, |count| What::Lanes { count });
        parts.items = read.items;
        parts.envelopes = read.envelopes;
        parts.automation_modes = read.modes;
    }
    let mut markers: Vec<Marker> = marks
        .iter()
        .map(|(mark, unit)| Marker {
            color: mark.color.as_deref().and_then(colour),
            ..Marker::new(MarkId(0), clock.seconds(mark.time, *unit), mark.name.clone())
        })
        .collect();
    markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    for (n, mark) in markers.iter_mut().enumerate() {
        mark.id = MarkId(n as u64 + 1);
    }
    parts.marks = Marks::from_parts(markers, [], []);
    parts.tempo = clock.tempo;

    let project = ProjectState::from(parts);
    Opened {
        actions: project.building_actions(),
        project,
        not_carried: notes.list,
    }
}

/// The tracks of `from` from the top, folders before what's in them; the
/// master apart.
fn place<'a>(from: &'a [Source], parent: Option<TrackId>, tracks: &mut Vec<Placed<'a>>, masters: &mut Vec<&'a Source>) {
    for source in from {
        if source.channel.as_ref().is_some_and(|channel| channel.role == ChannelRole::Master) {
            masters.push(source);
            place(&source.children, parent, tracks, masters);
            continue;
        }
        let number = tracks.len() + 1;
        let id = TrackId(number as u64);
        tracks.push(Placed {
            source,
            id,
            parent,
            number,
        });
        place(&source.children, Some(id), tracks, masters);
    }
}

fn place_of(track: &Placed<'_>) -> Place {
    Place::Track {
        track: track.number,
        name: track.source.name.clone(),
    }
}

/// `#RRGGBB`, or that with an opacity after it; anything else is no colour.
fn colour(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let known = matches!(digits.len(), 6 | 8) && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    known.then(|| u32::from_str_radix(&digits[..6], 16).ok()).flatten()
}

fn strip(channel: &Channel) -> Strip {
    let number = |value: f64, otherwise: f64| if value.is_finite() { value } else { otherwise };
    Strip {
        gain: number(channel.volume, 1.0).clamp(0.0, mixer::MAX_GAIN),
        pan: number(channel.pan, 0.0).clamp(-1.0, 1.0),
        muted: channel.muted,
        soloed: channel.solo,
        ..Strip::default()
    }
}

/// `track`'s sends, and where it goes when that isn't its folder or the
/// master.
fn sends(
    channel: &Channel,
    track: &Placed<'_>,
    master: Option<&Channel>,
    by_channel: &BTreeMap<&str, TrackId>,
    parts: &mut Parts,
    place: &Place,
    notes: &mut Notes,
) {
    let mut unlike = 0;
    let mut add = |to: TrackId, change: &dyn Fn(&mut routing::Send)| {
        let mut send = routing::Send::to_track(SendId(parts.sends.len() as u64 + 1), track.id, to);
        change(&mut send);
        parts.sends.push(send);
    };
    for send in &channel.sends {
        let Some(to) = by_channel.get(send.destination.as_str()).filter(|to| **to != track.id) else {
            unlike += 1;
            continue;
        };
        add(*to, &|made| {
            made.gain = send.volume.clamp(0.0, mixer::MAX_GAIN);
            made.pan = send.pan.clamp(-1.0, 1.0);
            made.muted = !send.enabled;
            made.tap = if send.pre_fader { Tap::PreFader } else { Tap::PostFader };
            made.output = Some(false);
        });
    }
    let to_master = |id: &str| master.is_some_and(|master| master.id == id);
    match channel.destination.as_deref() {
        // Out of its folder, straight to the master, isn't a way a track goes.
        Some(id) if to_master(id) => unlike += usize::from(track.parent.is_some()),
        Some(id) => match by_channel.get(id) {
            Some(to) if Some(*to) == track.parent => {}
            Some(to) if *to != track.id => {
                add(*to, &|made| made.output = Some(true));
                parts.parent_send_off.push(track.id);
            }
            _ => unlike += 1,
        },
        // Going nowhere, in a file that says where the others go.
        None if master.is_some() => parts.parent_send_off.push(track.id),
        None => {}
    }
    notes.count(place, unlike, |count| What::Sends { count });
}

/// The file's tempo and meter, and their changes.
fn tempo(file: &DawProject) -> TempoMap {
    let at_start = &file.transport;
    let signature = |numerator: u8, denominator: u8| TimeSignature {
        numerator: u32::from(numerator),
        denominator: u32::from(denominator),
    };
    let starting = signature(at_start.numerator, at_start.denominator);
    let Some(arrangement) = &file.arrangement else {
        return TempoMap::from_points(at_start.tempo, starting, []);
    };
    let mut changes = arrangement.tempo_automation.clone();
    changes.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut points: Vec<TempoPoint> = Vec::new();
    // Each in seconds, by how long the quarter notes before it last: at the
    // tempo it had, or at the middle of the two a ramp goes between.
    let (mut time, mut seconds, mut bpm, mut ramp) = (0.0, 0.0, at_start.tempo, false);
    for change in changes.iter().filter(|change| change.bpm > 0.0 && change.time.is_finite()) {
        let since = (change.time - time).max(0.0);
        seconds = match arrangement.tempo_unit {
            TimeUnit::Seconds => change.time.max(0.0),
            TimeUnit::Beats if ramp => seconds + since * 120.0 / (bpm + change.bpm),
            TimeUnit::Beats => seconds + since * 60.0 / bpm,
        };
        ramp = matches!(change.interpolation, Interpolation::Linear | Interpolation::Cubic);
        (time, bpm) = (change.time, change.bpm);
        // The tempo it starts with is said already.
        if seconds == 0.0 && !ramp && bpm == at_start.tempo {
            continue;
        }
        points.push(TempoPoint {
            at: seconds,
            bpm,
            signature: None,
            shape: if ramp { TempoShape::Linear } else { TempoShape::Hold },
            tension: 0.0,
        });
    }
    let map = TempoMap::from_points(at_start.tempo, starting, points.iter().copied());
    for change in &arrangement.time_sig_automation {
        let at = match arrangement.tempo_unit {
            TimeUnit::Seconds => change.time,
            TimeUnit::Beats => map.seconds_at(Beats(change.time)).0,
        };
        let changed = signature(change.numerator, change.denominator);
        if at <= 0.0 && changed == starting {
            continue;
        }
        const SAME: f64 = 1e-6;
        if let Some(point) = points.iter_mut().find(|point| (point.at - at).abs() < SAME) {
            point.signature = Some(changed);
            continue;
        }
        let before = points.iter().rev().find(|point| point.at < at);
        let shape = before.map_or(TempoShape::Hold, |point| point.shape);
        points.push(TempoPoint {
            at,
            bpm: map.tempo_at(Seconds(at)),
            signature: Some(changed),
            shape,
            tension: 0.0,
        });
        points.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    TempoMap::from_points(at_start.tempo, starting, points)
}

/// Which of a channel's own controls a lane moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Volume,
    Pan,
    Mute,
}

fn control(points: &AutomationPoints, channel: Option<&Channel>) -> Option<Control> {
    let named = points.target.parameter.as_deref().filter(|name| !name.is_empty())?;
    let ids = &channel?.ids;
    [(&ids.volume, Control::Volume), (&ids.pan, Control::Pan), (&ids.mute, Control::Mute)]
        .into_iter()
        .find_map(|(id, control)| (id.as_deref() == Some(named)).then_some(control))
}

fn parameter_of(lane: &Lane, channel: Option<&Channel>) -> Option<Control> {
    match &lane.content {
        LaneContent::Automation(points) => control(points, channel),
        _ => None,
    }
}

/// A track-long ride of its items' volume.
fn is_ride(points: &AutomationPoints) -> bool {
    points.target.parameter.is_none() && points.target.expression == Some(ExpressionType::Gain)
}

/// The arrangement's lanes, as they're read.
struct Lanes<'a> {
    clock: &'a Clock,
    files: Files<'a>,
    /// The arrangement's own unit.
    unit: TimeUnit,
    items: Vec<item::Item>,
    envelopes: Vec<Envelope>,
    modes: Vec<OwnedMode>,
}

impl Lanes<'_> {
    fn lane(&mut self, lane: &Lane, track: &Placed<'_>, notes: &mut Notes) {
        let unit = lane.time_unit.unwrap_or(self.unit);
        match &lane.content {
            LaneContent::Clips(clips) => {
                let mut read = clips::Reader {
                    clock: self.clock,
                    files: self.files,
                    track: track.id,
                    number: track.number,
                    items: &mut self.items,
                    envelopes: &mut self.envelopes,
                    notes,
                };
                for clip in clips {
                    read.clip(clip, unit);
                }
            }
            // Notes on the timeline itself, in no clip: one item of them all.
            LaneContent::Notes(played) if !played.is_empty() => {
                let end = played.iter().fold(0.0, |end, note| f64::max(end, note.time + note.duration));
                let mut read = clips::Reader {
                    clock: self.clock,
                    files: self.files,
                    track: track.id,
                    number: track.number,
                    items: &mut self.items,
                    envelopes: &mut self.envelopes,
                    notes,
                };
                read.clip(&clips::whole(end, unit, ClipContent::Notes(played.clone())), unit);
            }
            LaneContent::Automation(points) => self.automation(points, lane, track, notes),
            LaneContent::Notes(_) | LaneContent::Markers(_) => {}
        }
    }

    fn automation(&mut self, points: &AutomationPoints, lane: &Lane, track: &Placed<'_>, notes: &mut Notes) {
        let place = place_of(track);
        let id = track.id;
        let target = match control(points, track.source.channel.as_ref()) {
            Some(Control::Volume) => Target::Volume(id),
            Some(Control::Pan) => Target::Pan(id),
            Some(Control::Mute) => Target::Mute(id),
            // Onto its items, once they are all read.
            None if is_ride(points) => return,
            None => return notes.add(&place, What::Automation { count: 1 }),
        };
        self.envelope(target, ModeOwner::Track(id), points, lane, &place, notes);
    }

    fn master(&mut self, lane: &Lane, master: Option<&Channel>, notes: &mut Notes) {
        let LaneContent::Automation(points) = &lane.content else {
            return notes.add(&Place::Master, What::Lanes { count: 1 });
        };
        let target = match control(points, master) {
            Some(Control::Volume) => Target::MasterVolume,
            Some(Control::Pan) => Target::MasterPan,
            Some(Control::Mute) | None => return notes.add(&Place::Master, What::Automation { count: 1 }),
        };
        self.envelope(target, ModeOwner::Master, points, lane, &Place::Master, notes);
    }

    /// `points` as the envelope on `target`. They are the control's value,
    /// as [`Mode::Read`] plays them, not a trim of its fader.
    fn envelope(&mut self, target: Target, owner: ModeOwner, points: &AutomationPoints, lane: &Lane, place: &Place, notes: &mut Notes) {
        if points.points.is_empty() {
            return;
        }
        let unit = lane.time_unit.unwrap_or(self.unit);
        let pan = matches!(target, Target::Pan(_) | Target::MasterPan);
        let mute = matches!(target, Target::Mute(_));
        let read = self::points(points, |time| self.clock.seconds(time, unit), pan);
        let smooth = points
            .points
            .iter()
            .filter(|point| point.interpolation == Interpolation::Cubic)
            .count();
        notes.count(place, smooth, |count| What::SmoothCurves { count });
        let read = read
            .into_iter()
            .map(|point| Point {
                shape: if mute { Shape::Square } else { point.shape },
                ..point
            })
            .collect();
        push_envelope(&mut self.envelopes, target, read);
        if !self.modes.iter().any(|mode| mode.owner == owner) {
            self.modes.push(OwnedMode { owner, mode: Mode::Read });
        }
    }

    /// `track`'s gain lane on each of its items it moves: from the item's
    /// start, as an item's own volume envelope is.
    fn rides(&mut self, track: &Placed<'_>, lanes: &[Lane]) {
        let rides = lanes
            .iter()
            .filter(|lane| lane.track == track.source.id)
            .filter_map(|lane| match &lane.content {
                LaneContent::Automation(points) if is_ride(points) => Some((points, lane.time_unit.unwrap_or(self.unit))),
                _ => None,
            });
        for (ride, unit) in rides {
            let ride = points(ride, |time| self.clock.seconds(time, unit), false);
            for item in self.items.iter().filter(|item| item.track == track.id) {
                let own = clips::cut(&ride, item.position, item.end());
                let target = Target::ItemVolume(item.id);
                let there = self.envelopes.iter().any(|envelope| envelope.target == target.address());
                if !there && own.iter().any(|point| point.value != 1.0) {
                    push_envelope(&mut self.envelopes, target, own);
                }
            }
        }
    }
}

/// An envelope on `target`, by the next id.
pub(crate) fn push_envelope(envelopes: &mut Vec<Envelope>, target: Target, points: Vec<Point>) {
    let id = EnvelopeId(envelopes.len() as u64 + 1);
    envelopes.push(Envelope {
        points,
        ..Envelope::new(id, target.address())
    });
}

/// `points` in seconds and in our values: a gain, or a pan from −1 to 1.
pub(crate) fn points(points: &AutomationPoints, at: impl Fn(f64) -> f64, pan: bool) -> Vec<Point> {
    let value = |value: f64| match (points.unit, pan) {
        (Some(AutomationUnit::Normalized), true) => value * 2.0 - 1.0,
        (Some(AutomationUnit::Percent), true) => value / 50.0 - 1.0,
        (Some(AutomationUnit::Percent), false) => value / 100.0,
        (Some(AutomationUnit::Decibel), false) => 10f64.powf(value / 20.0),
        _ => value,
    };
    let (least, most) = if pan { (-1.0, 1.0) } else { (0.0, automation::MAX_GAIN) };
    let mut read: Vec<Point> = points
        .points
        .iter()
        .filter(|point| point.time.is_finite() && point.value.is_finite())
        .map(|point| Point {
            shape: match point.interpolation {
                Interpolation::Hold | Interpolation::Jump => Shape::Square,
                Interpolation::Linear => Shape::Linear,
                Interpolation::Cubic => Shape::SlowStartEnd,
            },
            ..Point::new(at(point.time), value(point.value).clamp(least, most))
        })
        .collect();
    read.sort_by(|a, b| a.at.total_cmp(&b.at));
    read
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::Project => write!(f, "the project"),
            Place::Master => write!(f, "the master"),
            Place::Track { track, name } => write!(f, "track {track} ({name})"),
            Place::Clip { track, at } => write!(f, "the clip on track {track} at {at:.3} s"),
        }
    }
}

impl std::fmt::Display for What {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            What::Scenes { count } => write!(f, "{count} scenes of a clip launcher"),
            What::Metadata => write!(f, "its title and credits"),
            What::Device { name } => write!(f, "{name}, which only the program it was made in has"),
            What::DeviceState { name } => write!(f, "{name}'s settings: it opens as it loads"),
            What::Automation { count } => write!(f, "{count} automation lanes: only volume, pan and mute are read"),
            What::Sends { count } => write!(f, "{count} sends or outputs to something that isn't a track here"),
            What::Lanes { count } => write!(f, "{count} lanes of no track in it"),
            What::EmptyClip => write!(f, "a clip with nothing in it"),
            What::ClipExpression { count } => write!(f, "{count} kinds of expression in it"),
            What::Media { name, why } => write!(f, "its media {name}, which couldn't be put beside it: {why}"),
            What::SmoothCurves { count } => write!(f, "{count} smooth curves, drawn as an S"),
        }
    }
}

impl std::fmt::Display for NotCarried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.place, self.what)
    }
}

#[cfg(test)]
mod tests;
