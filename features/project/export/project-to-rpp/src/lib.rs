//! Writes the project as a REAPER project's text: [`write`] gives the
//! `.RPP` text and a list of what the project holds that it can't write
//! yet ([`NotWritten`]), the way the REAPER import (`rpp-to-project`) lists
//! what it can't read. Nothing is dropped without an entry.
//!
//! What's written, each as the import reads it back (so a project read from
//! a REAPER file, written, and read again is the same project):
//!
//! - the tempo and meter (`TEMPO`) and every change of them, stepped, ramped
//!   or curved (`TEMPOENVEX`);
//! - markers and regions (`MARKER`), their numbers, names, colours and lanes;
//! - the master's level, pan, mute and pan mode (`MASTER_VOLUME`,
//!   `MASTER_PANMODE`, `MASTERMUTESOLO`), the items' timebase
//!   (`TIMELOCKMODE`);
//! - every track in order, in its folder (`ISBUS`), its name, colour
//!   (`PEAKCOL`) and timebase (`BEAT`), its strip (`VOLPAN` with its pan
//!   law and dual pan, `PANMODE`, `MUTESOLO`, `IPHASE`), its arm, input,
//!   monitoring and record mode (`REC`), its MIDI output (`MIDIOUT`) and
//!   whether it sends to its parent (`MAINSEND`);
//! - every audio item on it: position, length, its source's file and
//!   offset, gain, channel mode, fades and their curves, mute, snap offset,
//!   loop, colour, group, timebase (`BEAT`), rate and pitch (`PLAYRATE`),
//!   stretch markers (`SM`), and played backwards (a `SECTION` of its
//!   source);
//! - its other takes, each with its file, offset, gain and pan (`TAKE`),
//!   while one of them plays whole; a comp of takes is written as the
//!   pieces that are heard;
//! - every MIDI item: its notes, controllers, texts, key signatures and
//!   notation, its own tempo and what it shares its notes with ([`midi`]);
//! - every video item's picture (`SOURCE VIDEO`), its own sound turned down:
//!   here a video's sound is an audio item beside it;
//! - the groups and VCAs, as each track's `GROUP_FLAGS`;
//! - its fixed lanes, the lane playing, its comps' areas, and each item's
//!   lane ([`lanes`]);
//! - its receives (`AUXRECV`) and hardware outputs (`HWOUT`), each with
//!   its envelopes ([`sends`]);
//! - its own envelopes (volume, pan, width, mute, trim, and any kept by
//!   REAPER's name), their points, shapes and state, its automation items
//!   and the pools they play, and its automation mode ([`envelopes`]);
//! - the master's volume, pan, width and trim envelopes, and an item's volume, pan and
//!   mute; an envelope timed in beats, in seconds, as REAPER keeps them all;
//! - a track's effects, its input effects and the master's, when every one
//!   of a chain is a JS effect, a VST3, a VST2, a CLAP or an Audio Unit:
//!   its `<FXCHAIN>` (`<FXCHAIN_REC>`, `<MASTERFXLIST>`), each plug-in as
//!   REAPER finds it, with its state and its parameters' envelopes
//!   ([`effects`]).
//!
//! The rest is listed: other effects, other envelopes (one timed in beats whose
//! automation items share a pool with one timed in seconds), a send REAPER's
//! lines can't hold ([`sends`]), lighting and other items of Studio's own,
//! and the other things in [`What`].

use std::fmt::Write as _;

mod effects;
mod envelopes;
mod lanes;
mod midi;
mod sends;

use audio_item::{AudioItem, ChannelMode};
use item::{Fade, FadeShape, Item};
use marker::{Marker, Region};
use midi_item::MidiItem;
use mixer::Strip;
use project::ProjectState;
use rpp::types::RppSerialize as _;
use rpp::types::time_tempo::{TempoTimeEnvelope, TempoTimePoint};
use serde::Serialize;
use tempo_map::{TempoPoint, TimeSignature};
use track::{Track, TrackId};
use video_item::VideoItem;

/// A project, written.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    /// The `.RPP` text.
    pub text: String,
    /// What the project holds that the text doesn't, in project order.
    pub not_written: Vec<NotWritten>,
}

/// One thing in the project that the text doesn't hold: where, and what.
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

/// What isn't written yet.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// Effects (`FXCHAIN`), on a track, its input, an item or the master.
    Effects { count: usize },
    /// Envelopes (automation).
    Envelopes { count: usize },
    /// Sends and hardware outputs REAPER's `AUXRECV` and `HWOUT` lines
    /// can't hold (an odd run of channels, a hardware output in mono or
    /// with MIDI).
    Sends { count: usize },
    /// The master's strip past its level, pan, mute and pan mode (its
    /// solo, phase, width…).
    MasterStrip,
    /// A track's trim or width (its strip's, not its envelopes'), its
    /// timebase stretched at tempo changes, its automation mode, or what a
    /// note name has but its words (its colour, its group).
    TrackSettings,
    /// A track's fixed lanes and comps REAPER's lines can't hold
    /// ([`lanes`]).
    Lanes,
    /// Groups with something `GROUP_FLAGS` has no place for: a name, being
    /// switched off, a balanced volume.
    Groups { count: usize },
    /// What an edited kit or part keeps: its hits, its fills, its settings.
    Edits { hits: usize },
    /// An item of a kind REAPER has none like (a lighting cue, a patch…).
    Kind { kind: String },
    /// An item's takes beyond the one playing, comped or played backwards:
    /// what is heard is written.
    Takes { count: usize },
    /// A MIDI item's expression by note, and the shapes between its
    /// controllers (written as the messages they pass through).
    MidiDetail { expressions: usize, shapes: usize },
    /// A video item's crop, opacity, fit, turn or fade colour.
    Picture,
    /// What was asked of a vocal's notes: REAPER plays it as recorded.
    Tuning,
    /// An item's timebase stretched at tempo changes, its lane, its notes,
    /// what its stretching looks after, or its loop or stretch markers while it plays backwards.
    ItemSettings,
    /// A track's order isn't one REAPER can hold: a folder's tracks must
    /// come right after it.
    FolderOrder,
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
}

/// How a file written here begins; saved by REAPER, it begins with REAPER's own version.
const WRITTEN_HERE: &str = "<REAPER_PROJECT 0.1 \"7.0/studio\"";

/// The project as it is heard, with nothing left to choose between: every
/// kit playing its edit, placed snapshots as the rides they are, and every
/// item, lane and comp made what it plays ([`lanes`]). What [`write`] writes,
/// and any other format with one timeline a track.
#[must_use]
pub fn heard(project: &ProjectState) -> ProjectState {
    let project = &*lanes::not_compared(project);
    let rides = project.placed_as_rides();
    let project = rides.as_ref().unwrap_or(project);
    lanes::laid_out(&envelopes::in_seconds(project)).into_owned()
}

/// The project as a REAPER project's text, and what it can't hold.
pub fn write(project: &ProjectState) -> Written {
    let mut notes = Notes::default();
    takes_notes(project, &mut notes);
    let project = &*lanes::not_compared(project);
    // REAPER has no snapshots placed in a song: what they do is automation.
    let rides = project.placed_as_rides();
    let project = rides.as_ref().unwrap_or(project);
    let kept = &*envelopes::in_seconds(project);
    let project = &*lanes::laid_out(kept);
    let mut text = format!("{WRITTEN_HERE} 0\n  SAMPLERATE 48000 0 0\n");
    // The mixer's pan law and mode. REAPER reads a pan mode only with its
    // law's flags (`PANLAWFLAGS`), which the import doesn't keep: 3, what
    // REAPER gives a new project. Without the pair a REAPER render of the
    // written file and of the file it came from differ (a project REAPER
    // saved, rendered by REAPER both ways: exact with them).
    let _ = writeln!(
        text,
        "  PANLAW {}\n  PANMODE {}\n  PANLAWFLAGS 3",
        project.mixer.pan_law,
        project.mixer.pan_mode.to_reaper()
    );
    // The master's level, pan and mute, and its pan mode with its law's
    // flags (as the project's: REAPER reads the one with the other).
    let master = &project.mixer.master;
    let _ = writeln!(text, "  MASTER_VOLUME {} {} -1 -1 1", master.gain, master.pan);
    if let Some(mode) = master.pan_mode {
        let _ = writeln!(text, "  MASTER_PANMODE {}\n  MASTER_PANLAWFLAGS 3", mode.to_reaper());
    }
    if master.muted {
        text.push_str("  MASTERMUTESOLO 1\n");
    }
    // The items' timebase where neither they nor their track say.
    let _ = writeln!(text, "  TIMELOCKMODE {}", project.timebases.project.to_reaper().0);
    tempo(project, &mut text);
    marks(project, &mut text);
    let bpm = project.tempo.tempo_at(time::Seconds(0.0));
    text.push_str(&envelopes::pools(project, bpm));
    project_notes(kept, project, &mut notes);
    let tracks = project.tracks.all();
    let mut instances = 0;
    for envelope in project.automation.envelopes() {
        if let Some(name) = envelopes::master_chunk_of(envelope) {
            text.push_str(&envelopes::chunk(project, envelope, name, &mut instances, bpm, "  "));
        }
    }
    if let Some(Ok(chain)) = effects::master_chain(project, &mut instances) {
        text.push_str(&chain);
    }
    let depths = depths(tracks);
    let rides = envelopes::item_chunks(project);
    let grouped = group::to_flags(project.groups.all().filter(|(_, group)| group.enabled));
    for (n, track) in tracks.iter().enumerate() {
        let place = Place::Track {
            track: n + 1,
            name: track.name.clone(),
        };
        let next = tracks.get(n + 1);
        // REAPER's folders are nested by order: the next track is in this
        // one, or in one of the folders this one is in, or at the top.
        let parent_of = |id: TrackId| tracks.iter().find(|track| track.id == id).and_then(|track| track.parent);
        let mut open = vec![track.id];
        while let Some(parent) = open.last().copied().and_then(parent_of) {
            open.push(parent);
        }
        if next.is_some_and(|next| next.parent.is_some_and(|parent| !open.contains(&parent))) {
            notes.add(&place, What::FolderOrder);
        }
        write_track(
            &Song {
                project,
                kept,
                rides: &rides,
                grouped: &grouped,
            },
            n,
            track,
            next,
            &depths,
            &mut text,
            &place,
            &mut notes,
            &mut instances,
        );
    }
    text.push_str(">\n");
    Written {
        text,
        not_written: notes.list,
    }
}

/// What every track is written from.
struct Song<'p> {
    /// The project as REAPER plays it ([`lanes::laid_out`]).
    project: &'p ProjectState,
    /// The project before that, with every item's own takes.
    kept: &'p ProjectState,
    rides: &'p envelopes::ItemChunks<'p>,
    grouped: &'p std::collections::BTreeMap<TrackId, group::Flags>,
}

/// How deep each track is: 0 at the top, 1 in a folder…
fn depths(tracks: &[Track]) -> std::collections::BTreeMap<TrackId, usize> {
    let mut depths = std::collections::BTreeMap::new();
    for track in tracks {
        let depth = track
            .parent
            .and_then(|parent| depths.get(&parent).map(|depth| depth + 1))
            .unwrap_or(0);
        depths.insert(track.id, depth);
    }
    depths
}

/// `text` in REAPER's quotes: double, else single, else backticks.
fn quoted(text: &str) -> String {
    if !text.contains('"') {
        format!("\"{text}\"")
    } else if !text.contains('\'') {
        format!("'{text}'")
    } else {
        format!("`{}`", text.replace('`', "'"))
    }
}

/// A timebase as REAPER's `BEAT` holds one (0 time, 1 beats, 2 beats
/// position only), if it can: auto-stretch is a setting of its own the
/// import doesn't read.
fn beat(timebase: timebase::Timebase) -> Option<i32> {
    let (mode, stretch) = timebase.to_reaper();
    (!stretch).then_some(mode)
}

/// A track's input as REAPER's `I_RECINPUT` (`REC`'s second field): none
/// below 0, a mono input by its number, a pair `| 1024`, MIDI `| 4096`
/// with its device in bits 5–10 (63 every one) and channel in bits 0–4 (0
/// every one).
fn record_input(input: Option<mixer::Input>) -> i64 {
    match input {
        None => -1,
        Some(mixer::Input::Audio { channel }) => i64::from(channel & 1023),
        Some(mixer::Input::Stereo { channel }) => i64::from(1024 | (channel & 1023)),
        Some(mixer::Input::Midi { device, channel }) => {
            i64::from(4096 | u32::from(device.unwrap_or(63)) << 5 | u32::from(channel.unwrap_or(0)))
        }
    }
}

/// A colour as REAPER writes one: `0x01BBGGRR`.
fn native(color: u32) -> i64 {
    let (red, green, blue) = ((color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff);
    i64::from(0x0100_0000 | blue << 16 | green << 8 | red)
}

/// The tempo and meter at the start (`TEMPO`), and the tempo map's points
/// (`TEMPOENVEX`), each with its shape, its curve's tension and its meter.
/// Every map REAPER saves starts with a point at 0, so one whose first
/// change comes later is given one, holding the tempo until it.
fn tempo(project: &ProjectState, text: &mut String) {
    let map = &project.tempo;
    let at_start = time::Seconds(0.0);
    let (bpm, signature) = (map.tempo_at(at_start), map.signature_at(at_start));
    let _ = writeln!(text, "  TEMPO {bpm} {} {} 0", signature.numerator, signature.denominator);
    let start = map
        .points()
        .first()
        .filter(|first| first.at > 0.0)
        .map(|_| TempoPoint::new(0.0, bpm));
    let mut envelope = TempoTimeEnvelope::new(bpm, meter_of(signature));
    for point in start.iter().chain(map.points()) {
        envelope.add_point(TempoTimePoint {
            position: point.at,
            tempo: point.bpm,
            shape: point.shape.to_reaper(),
            time_signature_encoded: point.signature.map(|signature| {
                // Both fit: the tempo map keeps no meter that doesn't.
                let half = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
                TempoTimePoint::encoded_time_signature(half(signature.numerator), half(signature.denominator))
            }),
            // REAPER's flag on every point it saves with a meter.
            unknown1: i32::from(point.signature.is_some()),
            bezier_tension: point.tension,
            ..TempoTimePoint::default()
        });
    }
    envelope.write_rpp(text, "  ");
}

/// A meter as REAPER's numbers: its beats, and the note one is.
fn meter_of(signature: TimeSignature) -> (i32, i32) {
    let number = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    (number(signature.numerator), number(signature.denominator))
}

fn marks(project: &ProjectState, text: &mut String) {
    for (index, name) in project.marks.lanes().iter().enumerate().filter(|(_, name)| !name.is_empty()) {
        let flags = if name.eq_ignore_ascii_case("sections") { 8 } else { 0 };
        let _ = writeln!(text, "  RULERLANE {index} {flags} {} 0 -1", quoted(name));
    }
    let mut number = 0;
    let mut next = |given: Option<u32>| {
        number += 1;
        given.unwrap_or(number)
    };
    let tail = |color: Option<u32>, lane: Option<u32>| {
        format!(
            "{} 1 B {{00000000-0000-0000-0000-000000000000}} 0{}",
            color.map_or(0, native),
            lane.map(|n| format!(" {n}")).unwrap_or_default()
        )
    };
    for Marker {
        at,
        name,
        color,
        lane,
        number: given,
        ..
    } in project.marks.markers()
    {
        let _ = writeln!(text, "  MARKER {} {at} {} 0 {}", next(*given), quoted(name), tail(*color, *lane));
    }
    for Region {
        start,
        end,
        name,
        color,
        lane,
        number: given,
        ..
    } in project.marks.regions()
    {
        let number = next(*given);
        let _ = writeln!(text, "  MARKER {number} {start} {} 1 {}", quoted(name), tail(*color, *lane));
        let _ = writeln!(text, "  MARKER {number} {end} \"\" 1");
    }
}

/// The items with takes that aren't written: comped, or played backwards.
fn takes_notes(project: &ProjectState, notes: &mut Notes) {
    for (n, track) in project.tracks.all().iter().enumerate() {
        for item in project.items.on(track.id).filter(|item| item.kind == audio_item::KIND) {
            if lanes::takes(project, item.id).is_some() {
                continue;
            }
            let comped = project.compings.get(project::lanes::Owner::Item(item.id)).is_some();
            // On its track's lane, its take there is the one written.
            let written = item.lane.and_then(|lane| item.take(lane)).is_some();
            let others = item.takes.len() - usize::from(written);
            if others > 0 || comped {
                let place = Place::Item {
                    track: n + 1,
                    at: item.position,
                };
                notes.add(&place, What::Takes { count: others });
            }
        }
    }
}

/// What the project as a whole holds that isn't written: `kept`'s, before
/// it was laid out as `project` (an item cut into pieces has its rides on
/// each, and a take's are gone).
fn project_notes(kept: &ProjectState, project: &ProjectState, notes: &mut Notes) {
    let place = Place::Project;
    let effects = effects::unwritten(kept);
    if effects > 0 {
        notes.add(&place, What::Effects { count: effects });
    }
    // What a track's own envelopes aren't (`envelopes::chunk_of`).
    let rides = lanes::Rides::of(kept);
    let unwritten = kept
        .automation
        .envelopes()
        .iter()
        .filter(|envelope| {
            sends::chunk_of(kept, envelope).is_none()
                && envelopes::master_chunk_of(envelope).is_none()
                && !effects::parameter_written(kept, envelope)
                && !rides.written_as_the_items(kept, envelope)
                && !envelopes::item_chunk_of(envelope).is_some_and(|(item, _)| item_written(kept, item))
                && !kept
                    .tracks
                    .all()
                    .iter()
                    .any(|track| envelopes::chunk_of(track.id, envelope).is_some())
        })
        .count();
    if unwritten > 0 {
        notes.add(&place, What::Envelopes { count: unwritten });
    }
    let sends = project
        .routing
        .sends()
        .iter()
        .filter(|send| !sends::writable(project, send))
        .count();
    if sends > 0 {
        notes.add(&place, What::Sends { count: sends });
    }
    let master = &project.mixer.master;
    let written = Strip {
        gain: master.gain,
        pan: master.pan,
        muted: master.muted,
        pan_mode: master.pan_mode,
        ..Strip::default()
    };
    if *master != written {
        notes.add(&Place::Master, What::MasterStrip);
    }
    // An item's takes are listed with it; a track's lanes are written
    // when REAPER's lines can hold them ([`lanes`]).
    if project.compings.all().iter().any(|owned| match owned.owner {
        project::lanes::Owner::Item(_) => false,
        project::lanes::Owner::Track(track) => lanes::unwritten(project, track),
    }) {
        notes.add(&place, What::Lanes);
    }
    let kept_in_flags = |id: group::GroupId, one: &group::Group| {
        let back = group::from_flags(group::to_flags([(id, one)]), []);
        back.iter().any(|(other, back)| *other == id && back == one)
    };
    let groups = project.groups.all().filter(|(id, one)| !kept_in_flags(*id, one)).count();
    if groups > 0 {
        notes.add(&place, What::Groups { count: groups });
    }
    let hits = project.editing.groups().iter().map(|group| group.events.len()).sum();
    if !project.editing.groups().is_empty() {
        notes.add(&place, What::Edits { hits });
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "a track's place among the others, where it's written, and the count its automation items are numbered by"
)]
fn write_track(
    song: &Song<'_>,
    n: usize,
    track: &Track,
    next: Option<&Track>,
    depths: &std::collections::BTreeMap<TrackId, usize>,
    text: &mut String,
    place: &Place,
    notes: &mut Notes,
    instances: &mut i32,
) {
    let project = song.project;
    let depth = depths.get(&track.id).copied().unwrap_or(0);
    let next_depth = next.and_then(|next| depths.get(&next.id).copied()).unwrap_or(0);
    // A folder opens when the next track is in this one; folders close
    // when the next is shallower (or there's none).
    let folder = if next.is_some_and(|next| next.parent == Some(track.id)) {
        "1 1".to_owned()
    } else if next_depth < depth {
        format!("2 -{}", depth - next_depth)
    } else {
        "0 0".to_owned()
    };
    let strip = project.mixer.strip(track.id);
    let _ = writeln!(text, "  <TRACK\n    NAME {}", quoted(&track.name));
    let look = project.mixer.look(track.id);
    if let Some(color) = look.color {
        let _ = writeln!(text, "    PEAKCOL {}", native(color));
    }
    let timebase = project.timebases.track(track.id);
    if let Some(mode) = timebase.and_then(beat) {
        let _ = writeln!(text, "    BEAT {mode}");
    }
    if let Some(mode) = strip.pan_mode {
        let _ = writeln!(text, "    PANMODE {}", mode.to_reaper());
    }
    let _ = writeln!(
        text,
        "    VOLPAN {} {} {} {} {}",
        strip.gain,
        strip.pan,
        strip.pan_law.unwrap_or(-1.0),
        strip.dual.left,
        strip.dual.right
    );
    let _ = writeln!(
        text,
        "    MUTESOLO {} {} {}",
        u8::from(strip.muted),
        if strip.soloed { 2 } else { 0 },
        u8::from(strip.solo_safe)
    );
    if strip.inverted {
        text.push_str("    IPHASE 1\n");
    }
    if let Some(flags) = song.grouped.get(&track.id) {
        text.push_str(&group_flags(flags));
    }
    let _ = writeln!(text, "    ISBUS {folder}");
    if let Some(channels) = effects::channels(project, track.id) {
        let _ = writeln!(text, "    NCHAN {channels}");
    }
    // `REC`: armed, input, monitoring (0 off, 1 on, 2 auto), record mode
    // (0 its input, 2 monitoring only), then REAPER's own defaults.
    let monitoring = match strip.monitoring {
        mixer::Monitoring::Off => 0,
        mixer::Monitoring::On => 1,
        mixer::Monitoring::Auto => 2,
    };
    let record = match strip.record {
        mixer::Record::Input => 0,
        mixer::Record::MonitorOnly => 2,
    };
    let _ = writeln!(
        text,
        "    REC {} {} {monitoring} {record} 0 0 0 0",
        u8::from(strip.armed),
        record_input(strip.input)
    );
    // `MIDIOUT`: the device × 32 + its channel (0 each message's own); -1 none.
    let midi_output = strip
        .midi_output
        .map_or(-1, |out| i32::from(out.device) * 32 + i32::from(out.channel.unwrap_or(0)));
    let _ = writeln!(text, "    MIDIOUT {midi_output} -1");
    let names = project.note_maps.get(note_map::MapOwner::Track(track.id));
    if let Some(map) = names {
        text.push_str(&note_names(map));
        if map.rows.iter().any(|row| {
            *row != note_map::Row {
                channel: row.channel,
                ..note_map::Row::named(row.pitch, row.name.clone())
            }
        }) {
            notes.add(place, What::TrackSettings);
        }
    }
    text.push_str(&lanes::header(project, track.id));
    let parent_send = !project.routing.parent_send_off().contains(&track.id);
    let _ = writeln!(text, "    MAINSEND {} {}", u8::from(parent_send), strip.parent_offset);
    let written = Strip {
        trim: Strip::default().trim,
        width: Strip::default().width,
        ..strip
    };
    if strip != written || timebase.is_some_and(|timebase| beat(timebase).is_none()) {
        notes.add(place, What::TrackSettings);
    }
    match envelopes::automode(project.automation.mode_of(automation::ModeOwner::Track(track.id))) {
        Some(0) => {}
        Some(mode) => {
            let _ = writeln!(text, "    AUTOMODE {mode}");
        }
        None => notes.add(place, What::TrackSettings),
    }
    let bpm = project.tempo.tempo_at(time::Seconds(0.0));
    sends::write(project, track.id, text, instances, bpm);
    for envelope in project.automation.envelopes() {
        if let Some(name) = envelopes::chunk_of(track.id, envelope) {
            text.push_str(&envelopes::chunk(project, envelope, &name, instances, bpm, "    "));
        }
    }
    if let Some(Ok(chain)) = effects::chain(project, track.id, instances) {
        text.push_str(&chain);
    }
    if let Some(Ok(chain)) = effects::input_chain(project, track.id, instances) {
        text.push_str(&chain);
    }
    text.push_str(&lanes::areas(project, track.id));
    for item in project.items.all().iter().filter(|item| item.track == track.id) {
        write_item(item, song, n, text, notes, instances);
    }
    text.push_str("  >\n");
}

/// The names a track's notes have, a line each: its channel (-1: any), the
/// note and the name. Of rows on one note, told apart by a controller, the
/// first is its name.
fn note_names(map: &note_map::NoteMap) -> String {
    let mut said = std::collections::BTreeSet::new();
    let mut text = String::from("    <MIDINOTENAMES\n");
    for row in map.rows.iter().filter(|row| said.insert((row.channel, row.pitch))) {
        let channel = row.channel.map_or(-1, i32::from);
        let _ = writeln!(text, "      {channel} {0} {1} 0 {0}", row.pitch, quoted(&row.name));
    }
    text.push_str("    >\n");
    text
}

/// A track's groups, as REAPER's masks (`GROUP_FLAGS` for groups 1 to 32,
/// `GROUP_FLAGS_HIGH` to 64): one a field, up to the last that says anything.
fn group_flags(flags: &group::Flags) -> String {
    let mut text = String::new();
    for (name, shift) in [("GROUP_FLAGS", 0), ("GROUP_FLAGS_HIGH", 32)] {
        let masks: Vec<u32> = flags.iter().map(|mask| ((mask >> shift) & u128::from(u32::MAX)) as u32).collect();
        if let Some(last) = masks.iter().rposition(|mask| *mask != 0) {
            let said: Vec<String> = masks[..=last].iter().map(u32::to_string).collect();
            let _ = writeln!(text, "    {name} {}", said.join(" "));
        }
    }
    text
}

/// A fade: its shape, its length, no automatic crossfade and, bent, its
/// curve (the sixth field, as REAPER keeps it).
fn fade(fade: &Fade) -> String {
    let shape = fade.shape.to_reaper();
    let bent = if fade.curve == 0.0 {
        String::new()
    } else {
        format!(" 0 0 {}", fade.curve)
    };
    format!("{shape} {} 0{bent}", fade.seconds)
}

/// A take's rating, as REAPER keeps one (a marker named for it, over what
/// the item plays), and its markers (`TKM`: where in its source, its name,
/// its colour and how far it reaches). The item plays it from `from`.
fn take_markers(item: &Item, take: &item::Take, from: f64) -> String {
    // Import keeps the original ranges as well as their overall rating.
    // Only synthesize a rank if the ranges don't already say it.
    let covered = |rating| {
        let end = from + item.length * item.rate;
        let seconds: f64 = take
            .markers
            .iter()
            .filter(|mark| item::Rating::from_marker_name(&mark.name) == Some(rating))
            .filter_map(|mark| Some(((mark.at + mark.length?).min(end) - mark.at.max(from)).max(0.0)))
            .sum();
        seconds > (end - from) / 2.0
    };
    let rating = take.rating.filter(|rating| !covered(*rating)).map(|rating| {
        format!(
            "      TKM {from} {} 0 {}\n",
            quoted(&rating.to_marker_name()),
            item.length * item.rate
        )
    });
    let markers = take.markers.iter().map(|marker| {
        format!(
            "      TKM {} {} {}{}\n",
            marker.at,
            quoted(&marker.name),
            marker.color.map_or(0, native),
            marker.length.map_or_else(String::new, |length| format!(" {length}"))
        )
    });
    rating.into_iter().chain(markers).collect()
}

/// Whether item `id` is an audio item, whose envelopes are written with it.
fn item_written(project: &ProjectState, id: item::ItemId) -> bool {
    project
        .items
        .get(id)
        .is_some_and(|item| item.kind == audio_item::KIND && AudioItem::from_data(&item.data).is_some())
}

/// What an item plays, when REAPER has a source for it.
enum Content {
    Audio(AudioItem),
    Midi(MidiItem),
    Video(VideoItem),
}

fn content(item: &Item) -> Option<Content> {
    match item.kind.as_str() {
        audio_item::KIND => AudioItem::from_data(&item.data).map(Content::Audio),
        midi_item::KIND => MidiItem::from_data(&item.data).map(Content::Midi),
        video_item::KIND => VideoItem::from_data(&item.data).map(Content::Video),
        _ => None,
    }
}

/// A file's own name, out of its path.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `CHANMODE`, when it isn't each channel to its own side.
fn channel_mode(mode: ChannelMode) -> String {
    let number = match mode {
        ChannelMode::Normal => return String::new(),
        ChannelMode::Mono => 2,
        ChannelMode::Left => 3,
        ChannelMode::Right => 4,
    };
    format!("      CHANMODE {number}\n")
}

/// How every take of `item` plays: `PLAYRATE` (the rate, whether its pitch
/// is kept, the pitch in semitones, then REAPER's defaults: the project's
/// pitch shifter) and its stretch markers.
fn playing(item: &Item) -> String {
    let mut text = format!(
        "      PLAYRATE {} {} {} -1 0 0.0025\n",
        item.rate,
        u8::from(item.preserve_pitch),
        item.pitch
    );
    for marker in &item.stretch_markers {
        let _ = write!(text, "      SM {} {}", marker.position, marker.source);
        if marker.slope != 0.0 {
            let _ = write!(text, " {}", marker.slope);
        }
        text.push('\n');
    }
    text
}

/// An audio file as a source; `backwards`, the stretch of it the item plays
/// (from where, how long), as a section turned round.
fn wave(file: &str, backwards: Option<(f64, f64)>) -> String {
    match backwards {
        None => format!("      <SOURCE WAVE\n        FILE {}\n      >\n", quoted(file)),
        Some((start, length)) => format!(
            "      <SOURCE SECTION\n        LENGTH {length}\n        MODE 2\n        STARTPOS {start}\n        OVERLAP 0\n        <SOURCE WAVE\n          FILE {}\n        >\n      >\n",
            quoted(file)
        ),
    }
}

/// An item's envelopes, its playing take's in REAPER, timed from its start.
fn item_envelopes(song: &Song<'_>, item: &Item, instances: &mut i32) -> String {
    let bpm = song.project.tempo.tempo_at(time::Seconds(0.0));
    let rides = song.rides.get(&item.id).into_iter().flatten();
    rides
        .map(|(name, envelope)| envelopes::chunk(song.project, envelope, name, instances, bpm, "      "))
        .collect()
}

/// `item`'s takes, each on a `TAKE` of its own (the first is the item's
/// lines themselves), the one that plays marked, its envelopes with it.
fn takes(song: &Song<'_>, item: &Item, takes: &lanes::Takes<'_>, instances: &mut i32) -> String {
    let mut text = String::new();
    for (n, lane) in takes.lanes.iter().enumerate() {
        let plays = lane.id == takes.playing;
        let (offset, data) = takes.item.content(lane.id);
        let audio = AudioItem::from_data(data);
        if n > 0 || audio.is_none() {
            text.push_str(match (&audio, plays) {
                (None, _) => "      TAKE NULL\n",
                (Some(_), true) => "      TAKE SEL\n",
                (Some(_), false) => "      TAKE\n",
            });
        }
        let _ = writeln!(text, "      NAME {}", quoted(&lane.name));
        let Some(audio) = audio else { continue };
        // A flipped polarity is a take's volume below 0.
        let gain = if audio_item::inverted(data) { -audio.gain } else { audio.gain };
        let line = if n == 0 { "VOLPAN 1" } else { "TAKEVOLPAN" };
        let _ = writeln!(text, "      {line} {} {gain} -1", audio.pan);
        if offset != 0.0 {
            let _ = writeln!(text, "      SOFFS {offset}");
        }
        text.push_str(&playing(item));
        text.push_str(&channel_mode(audio.channels));
        let take = takes.item.take(lane.id);
        // The import keeps the playing one's colour with what it plays.
        let color = match data.get("take_color") {
            Some(item::KindValue::Number(color)) => Some(*color as u32),
            _ => take.and_then(|take| take.color),
        };
        if let Some(color) = color {
            let _ = writeln!(text, "      TAKECOLOR {} B", native(color));
        }
        if let Some(take) = take {
            text.push_str(&take_markers(item, take, offset));
        }
        text.push_str(&wave(&audio.source.0, None));
        if plays {
            text.push_str(&item_envelopes(song, item, instances));
        }
    }
    text
}

fn write_item(item: &Item, song: &Song<'_>, n: usize, text: &mut String, notes: &mut Notes, instances: &mut i32) {
    let project = song.project;
    let place = Place::Item {
        track: n + 1,
        at: item.position,
    };
    let Some(content) = content(item) else {
        notes.add(&place, What::Kind { kind: item.kind.clone() });
        return;
    };
    let _ = writeln!(text, "    <ITEM\n      POSITION {}\n      LENGTH {}", item.position, item.length);
    if item.snap_offset != 0.0 {
        let _ = writeln!(text, "      SNAPOFFS {}", item.snap_offset);
    }
    if item.loop_source {
        text.push_str("      LOOP 1\n");
    }
    if let Some(mode) = item.timebase.and_then(beat) {
        let _ = writeln!(text, "      BEAT {mode}");
    }
    let lane = item.lane.map(|lane| lanes::item_place(project, item.track, lane));
    if let Some(Some(place)) = &lane {
        text.push_str(place);
    }
    if let Some(color) = item.color {
        let _ = writeln!(text, "      COLOR {} R", native(color));
    }
    if let Some(group) = item.group {
        let _ = writeln!(text, "      GROUP {group}");
    }
    if item.fade_in.seconds > 0.0 || item.fade_in.shape != FadeShape::Linear {
        let _ = writeln!(text, "      FADEIN {}", fade(&item.fade_in));
    }
    if item.fade_out.seconds > 0.0 || item.fade_out.shape != FadeShape::Linear {
        let _ = writeln!(text, "      FADEOUT {}", fade(&item.fade_out));
    }
    if item.muted {
        text.push_str("      MUTE 1 0\n");
    }
    let named = |file: &str| {
        let name = if item.name.is_empty() { file_name(file) } else { &item.name };
        format!("      NAME {}\n", quoted(name))
    };
    let from = if item.offset == 0.0 {
        String::new()
    } else {
        format!("      SOFFS {}\n", item.offset)
    };
    // Its other takes, while one of them plays whole; else what is heard.
    let stacked = lanes::takes(song.kept, item.id);
    match (&content, &stacked) {
        (Content::Audio(_), Some(of)) => text.push_str(&takes(song, item, of, instances)),
        (Content::Audio(audio), None) => {
            let inverted = audio_item::inverted(&item.data);
            if audio.gain != 1.0 || audio.pan != 0.0 || inverted {
                // A flipped polarity is a take's volume below 0.
                let take = if inverted { -1 } else { 1 };
                let _ = writeln!(text, "      VOLPAN {} {} {take} -1", audio.gain, audio.pan);
            }
            text.push_str(&named(&audio.source.0));
            // Backwards, the section starts where the item's content does.
            let backwards = item.reversed.then_some((item.offset, item.length * item.rate));
            if backwards.is_none() {
                text.push_str(&from);
            }
            text.push_str(&playing(item));
            text.push_str(&channel_mode(audio.channels));
            // On its track's lane, its rating and its markers are that take's.
            if let Some(take) = item.lane.and_then(|lane| item.take(lane)) {
                text.push_str(&take_markers(item, take, item.offset));
            }
            text.push_str(&wave(&audio.source.0, backwards));
            text.push_str(&item_envelopes(song, item, instances));
        }
        (Content::Midi(content), _) => {
            text.push_str(&named(""));
            text.push_str(&from);
            text.push_str(&playing(item));
            let pool = match item.data.get(midi_item::POOL) {
                Some(item::KindValue::Text(pool)) => Some(pool.as_str()),
                _ => None,
            };
            text.push_str(&midi::source(content, item.ruler, pool));
            let (expressions, shapes) = midi::unwritten(content);
            if expressions + shapes > 0 {
                notes.add(&place, What::MidiDetail { expressions, shapes });
            }
        }
        (Content::Video(video), _) => {
            // Its picture alone: its sound is the audio item beside it.
            text.push_str("      VOLPAN 1 0 0 -1\n");
            text.push_str(&named(&video.source.0));
            text.push_str(&from);
            text.push_str(&playing(item));
            let _ = writeln!(text, "      <SOURCE VIDEO\n        FILE {}\n      >", quoted(&video.source.0));
            let plain = VideoItem {
                info: video.info,
                audio: video.audio,
                ..VideoItem::new(video.source.0.clone())
            };
            if *video != plain {
                notes.add(&place, What::Picture);
            }
        }
    }
    text.push_str("    >\n");
    if vocal_tuning::Tuning::from_data(&item.data).is_some_and(|tuning| tuning.is_heard()) {
        notes.add(&place, What::Tuning);
    }
    // Only an audio item's section says it plays backwards, and a section
    // starts over at its own ends, not its source's.
    let turned = item.reversed
        && (!matches!(content, Content::Audio(_)) || stacked.is_some() || item.loop_source || !item.stretch_markers.is_empty());
    let unusual = turned
        || item.timebase.is_some_and(|timebase| beat(timebase).is_none())
        || lane.is_some_and(|place| place.is_none())
        || !item.notes.is_empty()
        || audio_item::stretch_mode(&item.data) != audio_item::StretchMode::default()
        || matches!(&content, Content::Audio(audio) if audio.guide.is_some())
        || item.data.get(midi_item::ON_OR_AFTER_BEAT) == Some(&item::KindValue::Flag(true));
    if unusual {
        notes.add(&place, What::ItemSettings);
    }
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
            What::Effects { count } => write!(f, "{count} effects"),
            What::Envelopes { count } => write!(f, "{count} envelopes"),
            What::Sends { count } => write!(f, "{count} sends and hardware outputs"),
            What::MasterStrip => write!(f, "the master's solo, phase, width or input"),
            What::TrackSettings => write!(
                f,
                "its trim or width, its timebase stretched at tempo changes, or its automation mode"
            ),
            What::Lanes => write!(f, "fixed lanes and comps"),
            What::Groups { count } => write!(f, "{count} groups' names, or that they are off or balanced"),
            What::Edits { hits } => write!(f, "the hits found ({hits}) and fills an edit is made from"),
            What::Kind { kind } => write!(f, "a {kind} item: REAPER has none like it"),
            What::MidiDetail { expressions, shapes } => write!(
                f,
                "its expression by note ({expressions}); the shapes between its controllers ({shapes}) are written as steps"
            ),
            What::Picture => write!(f, "its crop, opacity, fit, turn or fade colour"),
            What::Takes { count } => write!(f, "its takes ({count} besides what is heard)"),
            What::Tuning => write!(f, "its tuning: it plays as it was sung"),
            What::ItemSettings => write!(
                f,
                "its timebase stretched at tempo changes, its lane, its notes, how it is stretched, or how it loops backwards"
            ),
            What::FolderOrder => write!(f, "a folder whose tracks don't follow it"),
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
