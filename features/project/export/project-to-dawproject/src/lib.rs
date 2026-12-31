//! Writes the project as a DAWproject file: the open exchange format other
//! DAWs read. [`write`] gives the project in the format's own terms, the
//! files that go in its archive ([`Written::bytes`] is the archive), and a
//! list of what the project holds that the format has no place for
//! ([`NotWritten`]). Nothing is dropped without an entry.
//!
//! What crosses:
//!
//! - the tempo and meter and every change of them, stepped or ramped;
//! - markers, by name and colour (a region's start: they have no length);
//! - every track in its folder, its name, colour, level, pan, mute and solo,
//!   where it goes, its sends; the master;
//! - what is heard of its audio, MIDI and video: place, length, offset, name,
//!   colour, fades, rate and stretch markers (as warps), loop, gain and pan;
//!   notes with their velocities, and controllers ([`clips`]);
//! - volume and pan envelopes, the tracks' and the master's;
//! - each track's ride of its items' volume, as one gain lane ([`rides`]);
//! - plug-ins, by format and id, a VST3 with its state ([`devices`]).
//!
//! The format holds one timeline a track, so of lanes, comps and takes only
//! what is heard crosses. Times are in seconds, but the tempo's and a MIDI
//! clip's content, which are in quarter notes. Media is named by the path the
//! project has, and isn't put in the archive.

mod clips;
mod devices;
mod lanes;
mod rides;

use automation::{Mode, ModeOwner, Target};
use interchange::dawproject::{
    Application, Arrangement, Channel, ChannelIds, ChannelRole, ContentType, DawProject, DawProjectResult, Interpolation, Marker, Send,
    TempoPoint, TimeSignaturePoint, TimeUnit, Track, Transport, serialize_with_files,
};
use mixer::Strip;
use project::ProjectState;
use routing::{Channels, Destination, Tap};
use serde::Serialize;
use tempo_map::TempoShape;
use track::TrackId;

/// What an audio file is, which the format says beside its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Media {
    pub seconds: f64,
    pub sample_rate: u32,
    pub channels: u32,
}

/// A project, written.
#[derive(Debug, Clone)]
pub struct Written {
    pub project: DawProject,
    /// The plug-ins' states, by their paths in the archive.
    pub files: Vec<(String, Vec<u8>)>,
    /// What the project holds that the format doesn't, in project order.
    pub not_written: Vec<NotWritten>,
}

impl Written {
    /// The `.dawproject` file.
    ///
    /// # Errors
    /// The archive couldn't be made.
    pub fn bytes(&self) -> DawProjectResult<Vec<u8>> {
        serialize_with_files(&self.project, &self.files)
    }
}

/// One thing in the project that the file doesn't hold: where, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotWritten {
    pub place: Place,
    pub what: What,
}

/// Where in the project something is.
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
    /// An item: its track's number, and where it starts in seconds.
    Item {
        track: usize,
        at: f64,
    },
}

/// What isn't written.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// Effects another program hasn't: Studio's own, scripts, and any chain
    /// that isn't a plain list.
    Effects { count: usize },
    /// Plug-ins written without their settings, whose state only their own
    /// host's preset files hold.
    EffectStates { count: usize },
    /// Envelopes of other parameters than a volume or a pan.
    Envelopes { count: usize },
    /// Sends out of the sound card, of MIDI, in mono, flipped, or of other
    /// channels than the first pair.
    Sends { count: usize },
    /// A track's or the master's width, dual pan, phase, trim, inputs…
    Strip,
    /// Takes, lanes and comps that aren't heard.
    Unheard { count: usize },
    /// Groups and VCAs.
    Groups { count: usize },
    /// What an edited kit or part keeps: its hits, its fills, its settings.
    Edits { hits: usize },
    /// Regions, written as markers where they start.
    Regions { count: usize },
    /// Bent tempo ramps, written straight.
    TempoCurves { count: usize },
    /// An item of a kind the format has none like (a lighting cue, a patch…).
    Kind { kind: String },
    /// An item's volume rides, which overlap another's on its track: the
    /// format has one lane a track for them, and two rides at once have no
    /// one curve.
    OverlappingRides,
    /// It plays backwards: written forwards.
    Backwards,
    /// A MIDI item's texts, keys, system messages, notation, expression by
    /// note and muted notes.
    MidiDetail { count: usize },
    /// What was asked of a vocal's notes: it plays as recorded.
    Tuning,
    /// An item's pitch, polarity, channels, the bend of its fades and
    /// stretches, or a loop of media that couldn't be measured.
    ItemSettings,
}

#[derive(Default)]
struct Notes {
    list: Vec<NotWritten>,
}

impl Notes {
    fn add(&mut self, place: &Place, what: What) {
        self.list.push(NotWritten {
            place: place.clone(),
            what,
        });
    }

    /// `count` of something, if there are any.
    fn count(&mut self, place: &Place, count: usize, what: impl FnOnce(usize) -> What) {
        if count > 0 {
            self.add(place, what(count));
        }
    }
}

/// The master's ids.
const MASTER: &str = "master";

/// Track `id`'s own name in the file, and its channel's.
fn track_name(id: TrackId) -> String {
    format!("track-{}", id.0)
}

fn channel_name(id: TrackId) -> String {
    format!("channel-{}", id.0)
}

/// A colour as the format has it.
fn colour(color: u32) -> String {
    format!("#{:06X}", color & 0xff_ffff)
}

/// The project as a DAWproject. `media` says what an audio file is, by the
/// path the project has; none when it can't be read.
pub fn write(project: &ProjectState, media: &dyn Fn(&str) -> Option<Media>) -> Written {
    let mut notes = Notes::default();
    let mut files = Vec::new();
    project_notes(project, &mut notes);
    let heard = project_to_rpp::heard(project);
    let project = &heard;

    let mut arrangement = Arrangement {
        id: "arrangement".into(),
        name: None,
        color: None,
        comment: None,
        time_unit: TimeUnit::Seconds,
        marker_unit: TimeUnit::Seconds,
        tempo_unit: TimeUnit::Beats,
        lanes: Vec::new(),
        markers: markers(project),
        tempo_automation: Vec::new(),
        time_sig_automation: Vec::new(),
    };
    let transport = tempo(project, &mut arrangement, &mut notes);

    let mut written: Vec<(Option<TrackId>, TrackId, Track)> = Vec::new();
    for (n, track) in project.tracks.all().iter().enumerate() {
        let place = Place::Track {
            track: n + 1,
            name: track.name.clone(),
        };
        let folder = project.tracks.all().iter().any(|other| other.parent == Some(track.id));
        let mut content = Vec::new();
        for lane in lanes::of(project, track.id, n, media, &mut notes) {
            content.extend(lane.kinds);
            arrangement.lanes.push(lane.lane);
        }
        if folder {
            content.push(ContentType::Tracks);
        }
        let strip = project.mixer.strip(track.id);
        let folder_or_master = track.parent.map_or_else(|| MASTER.to_owned() + "-channel", channel_name);
        let way_out = way_out(project, track.id);
        let output = match way_out {
            Some(send) => send.to_track_id().map(channel_name),
            None => (!project.routing.parent_send_off().contains(&track.id)).then_some(folder_or_master),
        };
        let channel = Channel {
            role: if folder { ChannelRole::Submix } else { ChannelRole::Regular },
            destination: output,
            sends: sends(project, track.id, way_out, &place, &mut notes),
            devices: devices::of(project, effect_chains::Owner::Track(track.id), &place, &mut files, &mut notes),
            ..channel(&strip, &channel_name(track.id))
        };
        strip_notes(&strip, &place, &mut notes);
        let look = project.mixer.look(track.id);
        let as_written = Track {
            id: track_name(track.id),
            name: track.name.clone(),
            color: look.color.map(colour),
            comment: look.notes.clone(),
            content_types: content,
            loaded: true,
            channel: Some(channel),
            children: Vec::new(),
        };
        written.push((track.parent, track.id, as_written));
    }
    let mut tracks = nested(None, &written);

    let master = &project.mixer.master;
    strip_notes(master, &Place::Master, &mut notes);
    arrangement.lanes.extend(lanes::of_master(project));
    tracks.push(Track {
        id: MASTER.into(),
        name: "Master".into(),
        color: None,
        comment: None,
        content_types: vec![ContentType::Audio],
        loaded: true,
        channel: Some(Channel {
            role: ChannelRole::Master,
            devices: devices::of(project, effect_chains::Owner::Master, &Place::Master, &mut files, &mut notes),
            ..channel(master, "master-channel")
        }),
        children: Vec::new(),
    });

    Written {
        project: DawProject {
            version: "1.0".into(),
            application: Some(Application {
                name: "Studio".into(),
                version: env!("CARGO_PKG_VERSION").into(),
            }),
            metadata: None,
            transport,
            tracks,
            arrangement: Some(arrangement),
            scenes: Vec::new(),
        },
        files,
        not_written: notes.list,
    }
}

/// The tracks in folder `parent` (none: at the top), each with those in it,
/// in their order.
fn nested(parent: Option<TrackId>, tracks: &[(Option<TrackId>, TrackId, Track)]) -> Vec<Track> {
    let inside = tracks.iter().filter(|(folder, ..)| *folder == parent);
    inside
        .map(|(_, id, track)| Track {
            children: nested(Some(*id), tracks),
            ..track.clone()
        })
        .collect()
}

/// A strip as a channel named `id`: its level, pan, mute and solo.
fn channel(strip: &Strip, id: &str) -> Channel {
    Channel {
        id: id.into(),
        volume: strip.gain,
        pan: strip.pan,
        muted: strip.muted,
        solo: strip.soloed,
        ids: ChannelIds {
            volume: Some(format!("{id}-volume")),
            pan: Some(format!("{id}-pan")),
            mute: Some(format!("{id}-mute")),
        },
        ..Channel::default()
    }
}

/// What a strip has that a channel hasn't.
fn strip_notes(strip: &Strip, place: &Place, notes: &mut Notes) {
    let written = Strip {
        gain: strip.gain,
        pan: strip.pan,
        muted: strip.muted,
        soloed: strip.soloed,
        ..Strip::default()
    };
    if *strip != written {
        notes.add(place, What::Strip);
    }
}

/// The send that is track `from`'s way out in place of its folder or the
/// master, when it passes its sound on as it is: a channel's destination.
fn way_out(project: &ProjectState, from: TrackId) -> Option<&routing::Send> {
    let off = project.routing.parent_send_off().contains(&from);
    let mut out = project
        .routing
        .sends()
        .iter()
        .filter(|send| off && send.from == from && send.output == Some(true));
    let send = out.next()?;
    let to = send.to_track_id()?;
    let as_it_is = routing::Send {
        output: Some(true),
        ..routing::Send::to_track(send.id, from, to)
    };
    (*send == as_it_is && out.next().is_none()).then_some(send)
}

fn sends(project: &ProjectState, from: TrackId, way_out: Option<&routing::Send>, place: &Place, notes: &mut Notes) -> Vec<Send> {
    let pair = Channels { start: 0, count: 2 };
    let mut unlike = 0;
    let mut out = Vec::new();
    for send in project.routing.sends().iter().filter(|send| send.from == from) {
        if way_out.is_some_and(|out| out.id == send.id) {
            continue;
        }
        let plain = !send.mono && !send.inverted && send.midi.is_none() && send.audio == Some(pair);
        let Destination::Track { track, channels } = send.to else {
            unlike += 1;
            continue;
        };
        if !plain || channels != pair {
            unlike += 1;
        }
        if send.audio.is_some() {
            out.push(Send {
                destination: channel_name(track),
                volume: send.gain,
                pan: send.pan,
                enabled: !send.muted,
                pre_fader: send.tap != Tap::PostFader,
            });
        }
    }
    notes.count(place, unlike, |count| What::Sends { count });
    out
}

/// The tempo and meter at the start, and their changes into `arrangement`,
/// placed in quarter notes.
fn tempo(project: &ProjectState, arrangement: &mut Arrangement, notes: &mut Notes) -> Transport {
    let map = &project.tempo;
    let start = time::Seconds(0.0);
    let meter = |signature: tempo_map::TimeSignature| {
        let number = |n: u32| u8::try_from(n).unwrap_or(u8::MAX);
        (number(signature.numerator), number(signature.denominator))
    };
    let (numerator, denominator) = meter(map.signature_at(start));
    let at_start = TempoPoint {
        time: 0.0,
        bpm: map.tempo_at(start),
        interpolation: Interpolation::Hold,
    };
    let points = map.points();
    if points.first().is_some_and(|first| first.at > 0.0) {
        arrangement.tempo_automation.push(at_start);
    }
    for point in points {
        let time = map.beats_at(time::Seconds(point.at)).0;
        arrangement.tempo_automation.push(TempoPoint {
            time,
            bpm: point.bpm,
            interpolation: match point.shape {
                TempoShape::Hold => Interpolation::Hold,
                TempoShape::Linear | TempoShape::Bezier => Interpolation::Linear,
            },
        });
        if let Some(signature) = point.signature {
            let (numerator, denominator) = meter(signature);
            arrangement.time_sig_automation.push(TimeSignaturePoint {
                time,
                numerator,
                denominator,
            });
        }
    }
    let bent = points
        .iter()
        .filter(|point| point.shape == TempoShape::Bezier && point.tension != 0.0)
        .count();
    notes.count(&Place::Project, bent, |count| What::TempoCurves { count });
    Transport {
        tempo: at_start.bpm,
        numerator,
        denominator,
    }
}

fn markers(project: &ProjectState) -> Vec<Marker> {
    let marker = |time: f64, name: &str, color: Option<u32>| Marker {
        time,
        name: name.to_owned(),
        color: color.map(colour),
        comment: None,
    };
    let mut markers: Vec<Marker> = project
        .marks
        .markers()
        .iter()
        .map(|mark| marker(mark.at, &mark.name, mark.color))
        .chain(
            project
                .marks
                .regions()
                .iter()
                .map(|region| marker(region.start, &region.name, region.color)),
        )
        .collect();
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    markers
}

/// What the project as a whole holds that isn't written.
fn project_notes(project: &ProjectState, notes: &mut Notes) {
    let place = Place::Project;
    let others = |owner: effect_chains::Owner| !matches!(owner, effect_chains::Owner::Track(_) | effect_chains::Owner::Master);
    let effects = project.effects.chains().iter().filter(|owned| others(owned.owner));
    let effects = effects.map(|owned| devices::blocks(&owned.chain)).sum();
    notes.count(&place, effects, |count| What::Effects { count });
    let envelopes = project
        .automation
        .envelopes()
        .iter()
        .filter(|envelope| {
            !project.plays(envelope)
                || !matches!(
                    Target::from_address(&envelope.target),
                    Some(
                        Target::Volume(_)
                            | Target::Pan(_)
                            | Target::MasterVolume
                            | Target::MasterPan
                            | Target::ItemVolume(_)
                            | Target::TakeVolume { .. }
                    )
                )
        })
        .count();
    notes.count(&place, envelopes, |count| What::Envelopes { count });
    notes.count(&place, unheard(project), |count| What::Unheard { count });
    notes.count(&place, project.groups.all().count(), |count| What::Groups { count });
    if !project.editing.groups().is_empty() {
        let hits = project.editing.groups().iter().map(|group| group.events.len()).sum();
        notes.add(&place, What::Edits { hits });
    }
    notes.count(&place, project.marks.regions().len(), |count| What::Regions { count });
}

/// How many lanes and takes nothing plays, and comps.
fn unheard(project: &ProjectState) -> usize {
    project
        .compings
        .all()
        .iter()
        .map(|owned| {
            let choices = owned.comping.lanes().len() + owned.comping.comps().len();
            choices.saturating_sub(1)
        })
        .sum()
}

/// Whether track `track`'s fader trims its envelopes, rather than they
/// standing in for it.
fn trims(project: &ProjectState, owner: ModeOwner) -> bool {
    project.automation.mode_of(owner) == Mode::TrimRead
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::Project => write!(f, "the project"),
            Place::Master => write!(f, "the master"),
            Place::Track { track, name } => write!(f, "track {track} ({name})"),
            Place::Item { track, at } => write!(f, "the item on track {track} at {at:.3} s"),
        }
    }
}

impl std::fmt::Display for What {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            What::Effects { count } => write!(f, "{count} effects no other program has"),
            What::EffectStates { count } => write!(f, "the settings of {count} plug-ins, which are named without them"),
            What::Envelopes { count } => write!(f, "{count} envelopes: only volume and pan cross"),
            What::Sends { count } => write!(f, "{count} sends' hardware outputs, MIDI, channels, mono or polarity"),
            What::Strip => write!(f, "its width, phase, trim, inputs or pan mode"),
            What::Unheard { count } => write!(f, "{count} takes, lanes and comps besides what is heard"),
            What::Groups { count } => write!(f, "{count} groups and VCAs"),
            What::Edits { hits } => write!(f, "the hits found ({hits}) and fills an edit is made from"),
            What::Regions { count } => write!(f, "how long {count} regions are: each is a marker at its start"),
            What::TempoCurves { count } => write!(f, "the bend of {count} tempo ramps: they are straight"),
            What::Kind { kind } => write!(f, "a {kind} item: the format has none like it"),
            What::OverlappingRides => write!(f, "its items' volume rides, which overlap"),
            What::Backwards => write!(f, "that it plays backwards: it is written forwards"),
            What::MidiDetail { count } => write!(f, "{count} texts, keys, notations, expressions or muted notes of its MIDI"),
            What::Tuning => write!(f, "its tuning: it plays as it was sung"),
            What::ItemSettings => write!(f, "its pitch, polarity, channels, loop, or the bend of its fades or stretches"),
        }
    }
}

impl std::fmt::Display for NotWritten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.place, self.what)
    }
}

#[cfg(test)]
mod tests;
