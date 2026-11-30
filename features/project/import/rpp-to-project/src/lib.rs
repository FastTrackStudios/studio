//! Opens a REAPER project onto the new contracts.
//!
//! [`open`] reads an [`rpp::ReaperProject`] (whatever file it came from)
//! and gives back the **project's own actions** that build it from an empty
//! document: every track, in order and in its folder, then every audio item
//! with its media reference. Opening a file is applying those actions, so
//! the document stores what any edit stores and names no file format.
//!
//! Everything else the file holds that changes what is heard or where the
//! song's parts are, and that the contracts can't hold yet, comes back as a
//! [`NotCarried`] entry: where it is, and what it is. Nothing is dropped
//! without one. What changes neither (colours, heights, selection, window
//! positions, record settings, input FX, hardware outputs) is left out
//! without a word.
//!
//! The rules follow what the old engine's loader read from the same fields
//! (`daw/standalone/src/project_loader.rs` at `6985ad98f`), cited where each
//! is applied. Where it dropped something silently, this says so instead.

use audio_item::{AudioItem, ChannelMode};
use item::{Fade, Item, ItemId};
use project::{ProjectAction, ProjectState};
use rpp::{
    ReaperProject, SourceType,
    types::{
        item::{ChannelMode as RppChannelMode, FadeCurveType, FadeSettings, Take},
        track::{FolderState, TrackSoloState},
    },
};
use serde::Serialize;
use track::{Track, TrackId};

mod words;

/// A REAPER project, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The actions that build the project from an empty document: every
    /// track at the top level in order, then each into its folder, then
    /// every item. Run as one step, opening is one undo.
    pub actions: Vec<ProjectAction>,
    /// What the file holds that the project can't yet, in file order.
    pub not_carried: Vec<NotCarried>,
}

/// One thing in the file that the project doesn't hold: where it is, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotCarried {
    pub place: Place,
    pub what: What,
}

/// Where in the file something is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Place {
    /// The project as a whole.
    Project,
    /// The master track.
    Master,
    /// A track: its number from the top (the first is 1, as REAPER shows it) and its name.
    Track { track: usize, name: String },
    /// An item: its track's number and name, its own name, and where it starts in seconds.
    Item {
        track: usize,
        track_name: String,
        item: String,
        at: f64,
    },
}

/// Which end of an item a fade is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    In,
    Out,
}

/// What isn't carried, and (in its words, [`std::fmt::Display`]) what that
/// means for what plays. Each names the feature that will hold it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// The tempo and time signature (`project/tempo`).
    Tempo { bpm: f64, numerator: i32, denominator: i32 },
    /// Tempo or time-signature changes (`project/tempo`).
    TempoChanges { count: usize },
    /// Markers (`project/markers`).
    Markers { count: usize },
    /// Regions: the song's sections (`project/markers`).
    Regions { count: usize },
    /// A project pan mode other than stereo balance (`PANMODE 3`), the one law the mix has (`project/mixer`).
    PanMode { mode: i32 },
    /// A pan law other than the default (`project/mixer`).
    PanLaw { law: f64 },
    /// The master's volume or pan (`project/mixer`).
    MasterVolume { gain: f64, pan: f64 },
    /// The master is muted (`project/mixer`).
    MasterMuted,
    /// Effects (`project/fx-chain`): how many, and how many of them bypassed.
    Fx { count: usize, bypassed: usize },
    /// Envelopes: automation of volume, pan, mute, an effect, the play rate (`project/automation`).
    Envelopes { count: usize },
    /// Sends into this track from others (`project/routing`).
    Receives { count: usize },
    /// The track doesn't send to its folder or the master (`MAINSEND 0`; `project/routing`).
    NoParentSend,
    /// Polarity inverted (`project/mixer`).
    PolarityInverted,
    /// The track is frozen (`project/fx-chain`).
    Frozen,
    /// Fixed item lanes, comping (`take`).
    FixedLanes,
    /// A folder's own volume, pan, mute or solo (folder summing, `project/mixer`).
    FolderMix,
    /// A volume above what a track or an item holds (4, about +12 dB).
    GainClamped { gain: f64 },
    /// Items outside any track.
    ItemsOutsideTracks { count: usize },
    /// A MIDI item (`items/midi`).
    Midi,
    /// An item with no audio to play: empty, video, a section of another source, or no source.
    NoAudio { source: String },
    /// Media in a format the media store doesn't decode yet (`project/media`).
    Undecoded { format: String },
    /// More takes than the one playing (`take`).
    Takes { count: usize },
    /// A play rate other than 1 (`project/stretch-markers`).
    PlayRate { rate: f64 },
    /// A pitch shift, in semitones (`project/stretch-markers`).
    Pitch { semitones: f64 },
    /// A fade shape other than a straight line.
    FadeShape { end: End, shape: String },
    /// The take's own pan.
    TakePan { pan: f64 },
    /// A channel mode the audio item doesn't have (reversed stereo, or a channel past the second).
    ChannelMode { mode: String },
    /// Loop source: REAPER repeats the source when the item runs past its end (`items/audio`).
    LoopSource,
    /// Stretch markers (`project/stretch-markers`).
    StretchMarkers { count: usize },
    /// The item starts before its source and fades in: the silent start is
    /// trimmed (so it plays as REAPER plays it), and the fade in shortened by as much.
    BeforeItsSource { seconds: f64 },
    /// Its length, offset, rate or fades are outside what an item can be.
    Unplayable { length: f64 },
}

/// The project in `file`, as the actions that build it, and everything it
/// holds that they don't.
pub fn open(file: &ReaperProject) -> Opened {
    let mut notes = Notes::default();
    project_notes(file, &mut notes);
    let parents = parents(&file.tracks);
    let mut tracks = Vec::new();
    let mut items = Vec::new();
    for (n, from) in file.tracks.iter().enumerate() {
        let id = track_id(n);
        let is_folder = parents.contains(&Some(n));
        tracks.push(track(from, n, parents[n].map(track_id), is_folder, &mut notes));
        for item in &from.items {
            let place = Place::Item {
                track: n + 1,
                track_name: from.name.clone(),
                item: item.name.clone(),
                at: item.position,
            };
            let next = ItemId(items.len() as u64 + 1);
            if let Some(item) = audio_item(item, next, id, &place, &mut notes) {
                items.push(item);
            }
        }
    }
    Opened {
        actions: ProjectState::from_parts(tracks, items).building_actions(),
        not_carried: notes.list,
    }
}

/// The `n`th track from the top (0 is the first).
fn track_id(n: usize) -> TrackId {
    TrackId(n as u64 + 1)
}

#[derive(Default)]
struct Notes {
    list: Vec<NotCarried>,
}

impl Notes {
    fn add(&mut self, place: &Place, what: What) {
        self.list.push(NotCarried { place: place.clone(), what });
    }
}

/// What the project as a whole and its master hold.
fn project_notes(file: &ReaperProject, notes: &mut Notes) {
    let properties = &file.properties;
    if let Some((bpm, numerator, denominator, _)) = properties.tempo {
        notes.add(&Place::Project, What::Tempo { bpm, numerator, denominator });
    }
    if let Some(changes) = file.tempo_envelope.as_ref().filter(|tempo| !tempo.points.is_empty()) {
        notes.add(&Place::Project, What::TempoChanges { count: changes.points.len() });
    }
    let marks = &file.markers_regions;
    if !marks.markers.is_empty() {
        notes.add(&Place::Project, What::Markers { count: marks.markers.len() });
    }
    if !marks.regions.is_empty() {
        notes.add(&Place::Project, What::Regions { count: marks.regions.len() });
    }
    if let Some(mode) = properties.pan_mode.filter(|mode| *mode != 3) {
        notes.add(&Place::Project, What::PanMode { mode });
    }
    if let Some(law) = properties.pan_law.filter(|law| *law != 1) {
        notes.add(&Place::Project, What::PanLaw { law: f64::from(law) });
    }
    if !file.items.is_empty() {
        notes.add(&Place::Project, What::ItemsOutsideTracks { count: file.items.len() });
    }
    if let Some((gain, pan, ..)) = properties.master_volume.filter(|(gain, pan, ..)| *gain != 1.0 || *pan != 0.0) {
        notes.add(&Place::Master, What::MasterVolume { gain, pan });
    }
    // MASTERMUTESOLO is a bit field; its lowest bit is mute.
    if properties.master_mute_solo.is_some_and(|bits| bits & 1 != 0) {
        notes.add(&Place::Master, What::MasterMuted);
    }
    let (count, bypassed) = fx_count(file.fx_chains.iter());
    if count > 0 {
        notes.add(&Place::Master, What::Fx { count, bypassed });
    }
    if !file.envelopes.is_empty() {
        notes.add(&Place::Master, What::Envelopes { count: file.envelopes.len() });
    }
}

/// How many effects the chains hold, and how many of them are bypassed.
fn fx_count<'a>(chains: impl Iterator<Item = &'a rpp::FxChain>) -> (usize, usize) {
    chains.flat_map(|chain| &chain.nodes).fold((0, 0), |(count, bypassed), node| {
        let off = match node {
            rpp::FxChainNode::Plugin(plugin) => plugin.bypassed,
            rpp::FxChainNode::Container(container) => container.bypassed,
        };
        (count + 1, bypassed + usize::from(off))
    })
}

/// Each track's folder, as the number of the folder track (0 is the first).
///
/// `ISBUS`'s second field is how the folder depth changes after the track:
/// a folder track opens one, the last track in a folder closes one or more
/// (`ISBUS 2 -3`), and REAPER also writes `ISBUS 0 -1` for a last track.
/// The old loader's rule, `project_loader.rs:384-406` and
/// `resolve_folder_parents`, `:935-952`.
pub fn parents(tracks: &[rpp::Track]) -> Vec<Option<usize>> {
    let mut open: Vec<usize> = Vec::new();
    let mut parents = Vec::with_capacity(tracks.len());
    for (n, track) in tracks.iter().enumerate() {
        parents.push(open.last().copied());
        let change = track.folder.as_ref().map_or(0, |folder| match folder.folder_state {
            FolderState::FolderParent => 1,
            FolderState::LastInFolder => folder.indentation.min(-1),
            _ if folder.indentation < 0 => folder.indentation,
            FolderState::Regular | FolderState::Unknown(_) => 0,
        });
        if change > 0 {
            open.push(n);
        }
        for _ in 0..change.min(0).unsigned_abs() {
            open.pop();
        }
    }
    parents
}

/// A track: its name, volume, pan, mute and solo (`project_loader.rs:371-383`),
/// in its folder.
fn track(from: &rpp::Track, n: usize, parent: Option<TrackId>, is_folder: bool, notes: &mut Notes) -> Track {
    let place = Place::Track {
        track: n + 1,
        name: from.name.clone(),
    };
    let (gain, pan) = from.volpan.as_ref().map_or((1.0, 0.0), |volpan| (volpan.volume, volpan.pan));
    let (muted, soloed) = from.mutesolo.as_ref().map_or((false, false), |mutesolo| {
        (mutesolo.mute, !matches!(mutesolo.solo, TrackSoloState::NoSolo))
    });
    if gain > track::MAX_GAIN {
        notes.add(&place, What::GainClamped { gain });
    }
    // -1 is "the project's".
    if let Some(law) = from.volpan.as_ref().map(|volpan| volpan.pan_law).filter(|law| *law >= 0.0) {
        notes.add(&place, What::PanLaw { law });
    }
    if is_folder && (gain != 1.0 || pan != 0.0 || muted || soloed) {
        notes.add(&place, What::FolderMix);
    }
    if from.master_send.as_ref().is_some_and(|send| !send.enabled) {
        notes.add(&place, What::NoParentSend);
    }
    if !from.receives.is_empty() {
        notes.add(&place, What::Receives { count: from.receives.len() });
    }
    if from.invert_phase {
        notes.add(&place, What::PolarityInverted);
    }
    let (count, bypassed) = fx_count(from.fx_chain.iter());
    if count > 0 {
        notes.add(&place, What::Fx { count, bypassed });
    }
    if !from.envelopes.is_empty() {
        notes.add(&place, What::Envelopes { count: from.envelopes.len() });
    }
    if from.freeze.is_some() {
        notes.add(&place, What::Frozen);
    }
    if from.fixed_lanes.is_some() {
        notes.add(&place, What::FixedLanes);
    }
    Track {
        parent,
        gain: gain.clamp(0.0, track::MAX_GAIN),
        pan: pan.clamp(-1.0, 1.0),
        muted,
        soloed,
        ..Track::new(track_id(n), from.name.clone())
    }
}

/// The item's playing take: the one marked `TAKE SEL`, or the first.
fn playing_take(item: &rpp::Item) -> Option<&Take> {
    item.takes.iter().find(|take| take.is_selected).or(item.takes.first())
}

/// An audio item from a REAPER item, or `None` (with a note) when it isn't
/// one the project can hold.
fn audio_item(from: &rpp::Item, id: ItemId, track: TrackId, place: &Place, notes: &mut Notes) -> Option<Item> {
    if from.takes.len() > 1 {
        notes.add(place, What::Takes { count: from.takes.len() });
    }
    let take = playing_take(from);
    let Some(source) = take.and_then(|take| take.source.as_ref()) else {
        notes.add(place, What::NoAudio { source: "none".into() });
        return None;
    };
    let take = take.expect("a source is a take's");
    match &source.source_type {
        SourceType::Wave | SourceType::OfflineWave => {}
        format @ (SourceType::Flac | SourceType::Mp3 | SourceType::Vorbis) => {
            notes.add(place, What::Undecoded { format: format!("{format:?}") });
        }
        SourceType::Midi => {
            notes.add(place, What::Midi);
            return None;
        }
        other @ (SourceType::Empty | SourceType::Video | SourceType::Section | SourceType::Unknown(_)) => {
            notes.add(place, What::NoAudio { source: format!("{other:?}") });
            return None;
        }
    }
    let audio = AudioItem {
        gain: take_gain(from, take, place, notes),
        channels: channel_mode(&take.channel_mode, place, notes),
        ..AudioItem::new(source.file_path.clone())
    };
    let mut item = Item {
        rate: take_rate(take, place, notes),
        offset: take.slip_offset,
        fade_in: fade(from.fade_in.as_ref(), End::In, place, notes),
        fade_out: fade(from.fade_out.as_ref(), End::Out, place, notes),
        muted: from.mute.as_ref().is_some_and(|mute| mute.muted),
        ..audio.item(id, track, from.position, from.length)
    };
    if item.offset < 0.0 {
        before_its_source(&mut item, place, notes);
    }
    if from.loop_source {
        notes.add(place, What::LoopSource);
    }
    if !take.stretch_markers.is_empty() {
        notes.add(place, What::StretchMarkers { count: take.stretch_markers.len() });
    }
    let envelopes = take.extra_blocks.iter().filter(|block| is_envelope(block)).count();
    if envelopes > 0 {
        notes.add(place, What::Envelopes { count: envelopes });
    }
    if !item.is_valid() {
        notes.add(place, What::Unplayable { length: from.length });
        return None;
    }
    Some(item)
}

/// A take's own envelope block: `<VOLENV`, `<PANENV`, `<MUTEENV`, `<PITCHENV`.
fn is_envelope(block: &str) -> bool {
    block
        .trim_start()
        .strip_prefix('<')
        .and_then(|rest| rest.split_whitespace().next())
        .is_some_and(|name| name.ends_with("ENV"))
}

/// The item's volume × its take's (`VOLPAN`, `TAKEVOLPAN`): the old loader's
/// `item.volume` and take `volume` (`project_loader.rs:540`, `:905`), which
/// its mix multiplies (`render/item_mix.rs:29`).
fn take_gain(from: &rpp::Item, take: &Take, place: &Place, notes: &mut Notes) -> f64 {
    let item_gain = from.volpan.as_ref().map_or(1.0, |volpan| volpan.item_trim);
    let (take_gain, pan) = take.volpan.as_ref().map_or((1.0, 0.0), |volpan| (volpan.take_volume, volpan.take_pan));
    if pan != 0.0 {
        notes.add(place, What::TakePan { pan });
    }
    let gain = item_gain * take_gain;
    if gain > audio_item::MAX_GAIN {
        notes.add(place, What::GainClamped { gain });
    }
    gain.clamp(0.0, audio_item::MAX_GAIN)
}

/// `CHANMODE`, as the audio item's channel mode (`render/item_mix.rs:127-154`
/// plays 2 as both channels averaged, 3 and 4 as one channel to both sides).
fn channel_mode(mode: &RppChannelMode, place: &Place, notes: &mut Notes) -> ChannelMode {
    match mode {
        RppChannelMode::Normal => ChannelMode::Normal,
        RppChannelMode::MonoDownmix => ChannelMode::Mono,
        RppChannelMode::MonoLeft => ChannelMode::Left,
        RppChannelMode::MonoRight => ChannelMode::Right,
        other @ (RppChannelMode::ReverseStereo
        | RppChannelMode::MonoChannel(_)
        | RppChannelMode::StereChannel(_)
        | RppChannelMode::Unknown(_)) => {
            notes.add(place, What::ChannelMode { mode: format!("{other:?}") });
            ChannelMode::Normal
        }
    }
}

/// The take's play rate, held by the item (the player leaves such an item
/// silent until stretching is built). Its pitch is noted: the old loader
/// dropped it (`project_loader.rs:907`, `pitch: 0.0`).
fn take_rate(take: &Take, place: &Place, notes: &mut Notes) -> f64 {
    let Some(playrate) = &take.playrate else { return 1.0 };
    if playrate.rate != 1.0 {
        notes.add(place, What::PlayRate { rate: playrate.rate });
    }
    if playrate.pitch_adjust != 0.0 {
        notes.add(place, What::Pitch {
            semitones: playrate.pitch_adjust,
        });
    }
    playrate.rate
}

/// A fade's length, as a straight line. Another shape is noted; the old
/// loader swapped the two it had no curve for (`project_loader.rs:848-859`).
fn fade(fade: Option<&FadeSettings>, end: End, place: &Place, notes: &mut Notes) -> Fade {
    let Some(fade) = fade.filter(|fade| fade.time > 0.0) else {
        return Fade::NONE;
    };
    if fade.curve_type != FadeCurveType::Linear {
        notes.add(place, What::FadeShape {
            end,
            shape: format!("{:?}", fade.curve_type),
        });
    }
    Fade::linear(fade.time)
}

/// An item that starts before its source (a negative `SOFFS`) is silent
/// until the source starts, in REAPER. Trimmed to where it does, it plays
/// the same. The old loader moved the source to the item's start instead
/// (`project_loader.rs:924`, `slip_offset.max(0.0)`), which isn't copied.
fn before_its_source(item: &mut Item, place: &Place, notes: &mut Notes) {
    let silent = -item.offset / item.rate;
    item.position += silent;
    item.length -= silent;
    item.offset = 0.0;
    if item.fade_in.seconds > 0.0 {
        notes.add(place, What::BeforeItsSource { seconds: silent });
        item.fade_in.seconds = (item.fade_in.seconds - silent).max(0.0);
    }
}

#[cfg(test)]
mod tests;
