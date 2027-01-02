//! What the mixer's screens read, built from the contracts' values, and
//! every edit they make, as the contracts' actions.
//!
//! The mixer's controls were written against old Studio's wide track
//! struct (`daw_proto::Track`): a guid, an index, a name, the strip's
//! values, the folder delta, the FX counts. [`Strip`] is that row, with the
//! same field names, built by a pure function ([`strips`]) from the
//! project ([`project::ProjectState`]: tracks, mixer, routing, effect
//! chains) and the arrangement's presence and view ([`timeline::Timeline`]:
//! selection, folds). Nothing here holds a document or an engine.
//!
//! - [`strips`], [`master`]: the rows, in track order.
//! - [`visible`]: the rows a shut folder leaves showing, with their depth.
//! - [`gesture`]: what each press and drag on a strip asks for, as a
//!   [`ProjectAction`]; the screen hands it to the one `execute` it's given.
//! - [`gang`]: the same with the strip's group: who moves along, and how.
//! - [`fader`]: the fader's taper (old `daw-ui` `controls/fader.rs`).
//! - [`groups`]: which groups and VCAs a strip is in, and the list its
//!   group button opens.
//! - [`input`]: what a strip's input field says.
//! - [`sends`]: a strip's sends and receives, their gestures, and the list
//!   its sends section opens ([`list`]); [`output`] where it goes, [`modes`]
//!   its automation and pan modes, [`inserts`] the effects over it.
//!
//! A strip's colour is its track's (the mixer's look), so the track panel,
//! its items and the strip are one colour.
//!
//! **Unavailable** (the contracts can't say it yet; each is a fixed value
//! here, so the screens compile and draw it as "none"): whether it's hidden from the track panel or the mixer (always shown),
//! fixed lanes and comping, and its height and width.

pub mod views;
use mixer::{Input, Levels, Monitoring, StripId};
use project::{ProjectAction, ProjectState};
use routing::RoutingAction;
use timeline::{Pick, Timeline, TimelineAction};
use track::TrackId;

pub mod effect_rides;
pub mod entry;
pub mod fader;
pub mod faders;
pub mod gang;
pub mod gesture;
pub mod groups;
pub mod hit;
pub mod input;
pub mod inserts;
mod keying;
pub use keying::key_title;
pub mod learn;
pub mod list;
pub mod loudness;
pub mod meters;
pub mod mixes;
pub mod modes;
pub mod originals;
pub mod output;
pub mod placement;
pub mod pointer;
pub mod rack;
pub mod rides;
pub mod row_tools;
pub mod sends;
pub mod spill;
pub mod staging;
pub mod tip;
pub mod transfer;

/// The send a strip shows: where the last one made goes, and its level.
#[derive(Debug, Clone, PartialEq)]
pub struct StripSend {
    pub id: routing::SendId,
    /// The track or the outputs it goes to, by name.
    pub name: String,
    pub gain: f64,
    pub muted: bool,
    /// How many more the track sends.
    pub others: usize,
}

/// One channel strip as the mixer draws it: old `daw_proto::Track`'s
/// fields that the strip reads, under their old names.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    /// Which strip: a track's or the master's. What every action names.
    pub id: StripId,
    /// The strip as text, the key the screens' stores and test ids use:
    /// a track's id in decimal, or `master`. (Old Studio's track guid.)
    pub guid: String,
    /// Where it is, from the top (0 is first); the master's is 0.
    pub index: u32,
    pub name: String,
    /// `0xRRGGBB`, or none (the theme's).
    pub color: Option<u32>,
    /// Its icon's name or file, or none.
    pub icon: Option<String>,
    pub muted: bool,
    pub soloed: bool,
    pub armed: bool,
    /// Picked in this person's presence.
    pub selected: bool,
    /// Volume as a gain: 1 is unity.
    pub volume: f64,
    pub edit_locked: bool,
    /// What it was said to be for ([`track::Track::kind`]).
    pub kind: Option<track::TrackKind>,
    pub volume_locked: bool,
    /// −1 hard left, 0 centre, 1 hard right.
    pub pan: f64,
    /// Polarity inverted.
    pub phase_inverted: bool,
    /// Stereo width: 1 as recorded, 0 mono, −1 swapped.
    pub width: f64,
    /// Its input trim, dB (0 on the master, which has none).
    pub trim: f64,
    /// What someone wrote about it, or none.
    pub notes: Option<String>,
    /// How its pan places the signal; `None` is the project's default.
    pub pan_mode: Option<mixer::PanMode>,
    /// Each side's place, in dual pan.
    pub dual: mixer::DualPan,
    /// Kept sounding when another track is soloed.
    /// Something of it no mix snapshot changes.
    pub recall_safe: bool,
    pub solo_safe: bool,
    /// How its automation plays and writes.
    pub automation_mode: automation::Mode,
    pub input_monitor: Monitoring,
    /// What it records from, if anything.
    pub record_input: Option<Input>,
    /// The MIDI port that input is, kept beside its number.
    pub input_port: Option<mixer::MidiPort>,
    /// Where its MIDI goes out, if anywhere, and the port that is.
    pub midi_output: Option<mixer::MidiOutput>,
    pub output_port: Option<mixer::MidiPort>,
    /// Its MIDI input, or its MIDI output, isn't on this computer now:
    /// [`input::mark_missing`] says so, where the ports are known.
    pub input_missing: bool,
    pub output_missing: bool,
    /// Whether it goes to its folder (or the master).
    pub parent_send: bool,
    /// Where it goes, by name ([`output::label`]).
    pub output: String,
    /// Its folder, as text, if it's in one.
    pub parent_guid: Option<String>,
    /// REAPER's folder delta, as old Studio carried it: how many folders
    /// open (positive) or close (negative) after this track, in track order.
    pub folder_depth: i32,
    /// Whether any track is inside it.
    pub is_folder: bool,
    /// How deep it is: 0 at the top.
    pub depth: u32,
    pub send_count: u32,
    /// The send its strip shows ([`sends::shown`]).
    pub send: Option<StripSend>,
    pub receive_count: u32,
    /// Effects on its chain, and on its input chain.
    pub fx_count: u32,
    pub input_fx_count: u32,
    /// Its take lanes (REAPER's fixed item lanes): more than one, and the
    /// track panel offers to show them.
    pub lane_count: u32,
    /// "Hits" is on its row ([`row_tools::RowTools::finds_hits`]).
    pub finds_hits: bool,
    /// "Best comp" is on its row ([`row_tools::RowTools::has_takes`]).
    pub has_takes: bool,
    /// Not sounding while something else is soloed (the `mixer` contract's
    /// solo rule): what an implied-solo strip dims by.
    pub silenced_by_solo: bool,
    /// How tall its track is drawn at a rows' zoom of 1, pixels, when
    /// not the look's height (saved with the song).
    pub height: Option<u32>,
    /// Left out of the arrangement ([`visible`] drops it) or of the mixer
    /// ([`visible_in_mixer`] drops it): `mixer::Look`'s.
    pub hidden_in_arrangement: bool,
    pub hidden_in_mixer: bool,
    /// The groups it moves with, and the VCAs it leads or follows, by slot.
    pub groups: Vec<u32>,
    pub vcas: Vec<u32>,
    pub vca_control: bool,
    pub vca_muted: bool,
}

impl Strip {
    /// A track's strip at unity, centred, nothing pressed, in no folder:
    /// old `daw_proto::Track::new`, for a test or a design sheet that
    /// draws a strip with no project behind it.
    pub fn new(track: TrackId, index: u32, name: impl Into<String>) -> Strip {
        let defaults = mixer::Strip::default();
        Strip {
            id: track.into(),
            guid: guid_of(track.into()),
            index,
            name: name.into(),
            color: None,
            icon: None,
            muted: defaults.muted,
            soloed: defaults.soloed,
            armed: defaults.armed,
            selected: false,
            volume: defaults.gain,
            edit_locked: false,
            kind: None,
            volume_locked: false,
            pan: defaults.pan,
            phase_inverted: defaults.inverted,
            width: defaults.width,
            trim: defaults.trim,
            notes: None,
            pan_mode: defaults.pan_mode,
            dual: defaults.dual,
            recall_safe: false,
            solo_safe: defaults.solo_safe,
            automation_mode: automation::Mode::default(),
            input_monitor: defaults.monitoring,
            record_input: defaults.input,
            input_port: None,
            midi_output: defaults.midi_output,
            output_port: None,
            input_missing: false,
            output_missing: false,
            parent_send: true,
            output: "Master".to_owned(),
            parent_guid: None,
            folder_depth: 0,
            is_folder: false,
            depth: 0,
            send_count: 0,
            send: None,
            receive_count: 0,
            fx_count: 0,
            input_fx_count: 0,
            lane_count: 0,
            finds_hits: false,
            has_takes: false,
            silenced_by_solo: false,
            height: None,
            hidden_in_arrangement: false,
            hidden_in_mixer: false,
            groups: Vec::new(),
            vcas: Vec::new(),
            vca_control: false,
            vca_muted: false,
        }
    }
}

impl Strip {
    /// A track's strip, not the master's.
    #[must_use]
    pub fn is_track(&self) -> bool {
        matches!(self.id, StripId::Track(_))
    }
}

/// The text a strip is keyed by: a track's id in decimal, the master's `master`.
pub fn guid_of(id: StripId) -> String {
    match id {
        StripId::Track(track) => track.0.to_string(),
        StripId::Master(_) => "master".to_owned(),
    }
}

/// The strip a key names, if it names one: the inverse of [`guid_of`].
pub fn id_of(guid: &str) -> Option<StripId> {
    if guid == "master" {
        return Some(StripId::MASTER);
    }
    guid.parse().ok().map(|id| StripId::Track(TrackId(id)))
}

/// How deep `track` is: how many folders it's inside.
fn depth_of(tracks: &track::Tracks, track: TrackId) -> u32 {
    let mut depth = 0;
    let mut at = tracks.get(track).and_then(|track| track.parent);
    // `Tracks` keeps folders a tree, so this ends; the bound is for safety.
    while let Some(parent) = at.filter(|_| (depth as usize) < tracks.len()) {
        depth += 1;
        at = tracks.get(parent).and_then(|track| track.parent);
    }
    depth
}

/// Case-insensitive substring or wildcard match for track selection and visibility.
pub fn matches_track_name(name: &str, pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return true;
    }
    let name = name.to_lowercase();
    let pattern = pattern.to_lowercase();
    if !pattern.contains(['*', '?']) {
        return name.contains(&pattern);
    }
    // A star can consume another character or none. A question mark
    // consumes one Unicode character. No recursive backtracking.
    let name: Vec<_> = name.chars().collect();
    let mut matched = vec![false; name.len() + 1];
    matched[0] = true;
    for token in pattern.chars() {
        if token == '*' {
            for i in 1..matched.len() {
                matched[i] |= matched[i - 1];
            }
        } else {
            for i in (1..matched.len()).rev() {
                matched[i] = matched[i - 1] && (token == '?' || token == name[i - 1]);
            }
            matched[0] = false;
        }
    }
    matched[name.len()]
}

/// The same rows are available to keyboard navigation as to the panel.
pub fn arrangement_visible(project: &ProjectState, timeline: Option<&Timeline>, track: &track::Track) -> bool {
    let saved = timeline
        .and_then(|t| t.view.visibility.as_ref())
        .filter(|v| v.tracks.contains(&track.id));
    saved.map_or_else(
        || !project.mixer.look(track.id).hidden_in_arrangement,
        |v| v.arrangement.contains(&track.id),
    ) && timeline.is_none_or(|t| matches_track_name(&track.name, &t.view.track_filter))
}

/// Whether no mix snapshot changes some part of `strip`.
fn is_recall_safe(project: &ProjectState, strip: StripId) -> bool {
    project.snapshots.safes().iter().any(|safe| safe.strip == strip)
}

/// Mixer strips and the arrangement's per-window visibility.

pub fn strips(project: &ProjectState, timeline: Option<&Timeline>) -> Vec<Strip> {
    let tracks = project.tracks.all();
    let passes = project.solo_mix().passes(&project.tracks, &project.routing);
    let depths: Vec<u32> = tracks.iter().map(|track| depth_of(&project.tracks, track.id)).collect();
    let tools = row_tools::RowTools::of(project);
    tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let strip = project.mixer.strip(track.id);
            let visibility = timeline
                .and_then(|timeline| timeline.view.visibility.as_ref())
                .filter(|view| view.tracks.contains(&track.id));
            let look = project.mixer.look(track.id);
            let next_depth = depths.get(index + 1).copied().unwrap_or(0);
            let input_chain = block_count(project, effect_chains::Owner::Input(track.id));
            let (groups, vcas) = groups::slots(project, track.id);
            Strip {
                id: track.id.into(),
                guid: guid_of(track.id.into()),
                index: index as u32,
                name: track.name.clone(),
                color: project.mixer.look(track.id).color,
                icon: project.mixer.look(track.id).icon,
                muted: strip.muted,
                soloed: strip.soloed,
                armed: strip.armed,
                selected: timeline.is_some_and(|timeline| timeline.presence.tracks.contains(&track.id)),
                edit_locked: track.edit_locked,
                kind: track.kind,
                volume_locked: strip.volume_locked,
                volume: strip.gain,
                pan: strip.pan,
                phase_inverted: strip.inverted,
                width: strip.width,
                trim: strip.trim,
                notes: project.mixer.look(track.id).notes,
                pan_mode: strip.pan_mode,
                dual: strip.dual,
                recall_safe: is_recall_safe(project, track.id.into()),
                solo_safe: strip.solo_safe,
                automation_mode: modes::mode_of(project, track.id.into()),
                input_monitor: strip.monitoring,
                record_input: strip.input,
                input_port: project.mixer.ports(track.id).input.clone(),
                midi_output: strip.midi_output,
                output_port: project.mixer.ports(track.id).output.clone(),
                input_missing: false,
                output_missing: false,
                parent_send: project.routing.parent_send(track.id),
                output: output::label(project, track.id),
                parent_guid: track.parent.map(|parent| guid_of(parent.into())),
                folder_depth: next_depth as i32 - depths[index] as i32,
                is_folder: tracks.iter().any(|other| other.parent == Some(track.id)),
                depth: depths[index],
                send_count: project.routing.sends_from(track.id).count() as u32,
                send: sends::shown(project, track.id),
                receive_count: project.routing.receives(track.id).count() as u32,
                fx_count: block_count(project, effect_chains::Owner::Track(track.id)) as u32,
                input_fx_count: input_chain as u32,
                lane_count: project.comping(project::lanes::Owner::Track(track.id)).lanes().len() as u32,
                finds_hits: tools.finds_hits(track.id),
                has_takes: tools.has_takes(track.id),
                silenced_by_solo: passes.as_ref().is_some_and(|passes| passes[index] == mixer::Pass::Off),
                height: track.height,
                hidden_in_arrangement: !arrangement_visible(project, timeline, track),
                hidden_in_mixer: visibility.map_or(look.hidden_in_mixer, |v| !v.mixer.contains(&track.id)),
                groups,
                vca_control: project.vca_control(track.id),
                vca_muted: !vcas.is_empty() && project.vca_muted(track.id),
                vcas,
            }
        })
        .collect()
}

/// The master's strip.
pub fn master(project: &ProjectState) -> Strip {
    let strip = project.mixer.master;
    Strip {
        id: StripId::MASTER,
        guid: guid_of(StripId::MASTER),
        index: 0,
        name: "MASTER".to_owned(),
        color: None,
        icon: None,
        muted: strip.muted,
        soloed: false,
        armed: false,
        selected: false,
        edit_locked: false,
        kind: None,
        volume_locked: strip.volume_locked,
        volume: strip.gain,
        pan: strip.pan,
        phase_inverted: strip.inverted,
        width: strip.width,
        trim: 0.0,
        notes: None,
        pan_mode: strip.pan_mode,
        dual: strip.dual,
        recall_safe: is_recall_safe(project, StripId::MASTER),
        solo_safe: false,
        automation_mode: modes::mode_of(project, StripId::MASTER),
        input_monitor: Monitoring::Off,
        record_input: None,
        input_port: None,
        midi_output: None,
        output_port: None,
        input_missing: false,
        output_missing: false,
        parent_send: true,
        output: String::new(),
        parent_guid: None,
        folder_depth: 0,
        is_folder: false,
        depth: 0,
        send_count: 0,
        send: None,
        receive_count: 0,
        fx_count: block_count(project, effect_chains::Owner::Master) as u32,
        input_fx_count: 0,
        lane_count: 0,
        finds_hits: false,
        has_takes: false,
        silenced_by_solo: false,
        height: None,
        hidden_in_arrangement: false,
        hidden_in_mixer: false,
        groups: Vec::new(),
        vcas: Vec::new(),
        vca_control: false,
        vca_muted: false,
    }
}

/// The tracks the arrangement shows when `folded` folders are shut, in
/// order, with how deep each is: [`shown`] with those left out of the
/// arrangement (`Look::hidden_in_arrangement`) gone too.
pub fn visible(strips: &[Strip], folded: &[TrackId]) -> (Vec<Strip>, Vec<u32>) {
    shown(strips, folded, |strip| strip.hidden_in_arrangement)
}

/// The strips the mixer shows when `folded` folders are shut, in order,
/// with how deep each is: [`shown`] with those left out of the mixer
/// (`Look::hidden_in_mixer`) gone too.
pub fn visible_in_mixer(strips: &[Strip], folded: &[TrackId]) -> (Vec<Strip>, Vec<u32>) {
    shown(strips, folded, |strip| strip.hidden_in_mixer)
}

/// The strips shown when `folded` folders are shut, in order, with how
/// deep each is, leaving out those `left_out` says. A shut folder's own
/// strip stays; what's inside it, however deep, goes. (Old
/// `daw_view::folders::FolderState::visible`, on parents rather than
/// REAPER's deltas.)
fn shown(strips: &[Strip], folded: &[TrackId], left_out: impl Fn(&Strip) -> bool) -> (Vec<Strip>, Vec<u32>) {
    let shut: Vec<String> = folded.iter().map(|track| guid_of((*track).into())).collect();
    let parent = |guid: &str| {
        strips
            .iter()
            .find(|strip| strip.guid == guid)
            .and_then(|strip| strip.parent_guid.clone())
    };
    let hidden = |strip: &Strip| {
        let mut at = strip.parent_guid.clone();
        for _ in 0..strips.len() {
            match at {
                Some(folder) if shut.contains(&folder) => return true,
                Some(folder) => at = parent(&folder),
                None => return false,
            }
        }
        false
    };
    strips
        .iter()
        .filter(|strip| !hidden(strip) && !left_out(strip))
        .map(|strip| (strip.clone(), strip.depth))
        .unzip()
}

/// What a click on a folder's fold button asks of the timeline.
pub fn fold(strip: &Strip, timeline: &Timeline) -> Option<TimelineAction> {
    let StripId::Track(track) = strip.id else { return None };
    strip.is_folder.then(|| TimelineAction::FoldTrack {
        track,
        folded: !timeline.view.is_folded(track),
    })
}

/// What a plain click on a strip's name asks of the timeline: this track
/// selected and nothing else; with the modifier, added to the selection.
pub fn select(strip: &Strip, add: bool) -> Option<TimelineAction> {
    let StripId::Track(track) = strip.id else { return None };
    Some(TimelineAction::SelectTracks {
        tracks: vec![track],
        how: if add { Pick::Toggle } else { Pick::Only },
    })
}

/// Like the track panel, Shift adds the visible range from the last plain or Ctrl click.
pub fn select_name(track: TrackId, range: bool, toggle: bool, anchor: Option<TrackId>, shown: &[TrackId]) -> (TimelineAction, TrackId) {
    let index = |id| shown.iter().position(|&t| t == id);
    if range
        && let Some(start) = anchor
        && let (Some(a), Some(b)) = (index(start), index(track))
    {
        return (
            TimelineAction::SelectTracks {
                tracks: shown[a.min(b)..=a.max(b)].to_vec(),
                how: Pick::Add,
            },
            start,
        );
    }
    (
        TimelineAction::SelectTracks {
            tracks: vec![track],
            how: if toggle { Pick::Toggle } else { Pick::Only },
        },
        track,
    )
}

/// A meter reading for each strip, by key, from the engine's measurement:
/// what the screens' meters read.
pub fn levels_by_guid(levels: &[(StripId, Levels)]) -> Vec<(String, Levels)> {
    levels.iter().map(|(id, levels)| (guid_of(*id), *levels)).collect()
}

/// A strip's volume as dB, as the readout under it prints it: `-inf` at
/// silence, one decimal otherwise.
pub fn db_label(gain: f64) -> String {
    let db = if gain > 0.0 { 20.0 * gain.log10() } else { -100.0 };
    if db > -100.0 { format!("{db:.1}") } else { "-inf".to_owned() }
}

impl From<RoutingAction> for Edit {
    fn from(action: RoutingAction) -> Edit {
        Edit::Project(action.into())
    }
}

/// An edit a strip asks for: of the project (the document, one undo step),
/// or of the arrangement's timeline (presence or view, never undone).
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Edit {
    Project(ProjectAction),
    /// Several project actions as one step, all or none, one undo.
    Together(Vec<ProjectAction>),
    Timeline(TimelineAction),
    /// An effect's or a chain's settings saved as a preset, or loaded.
    Preset(signal::PresetAction),
}

/// Why an edit was refused: the project's reason or the timeline's.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refusal {
    #[error(transparent)]
    Project(#[from] project::ProjectError),
    #[error(transparent)]
    Timeline(#[from] timeline::TimelineError),
    /// Refused by what ran it, in its words.
    #[error("{0}")]
    Said(String),
}

/// One effect in a chain, as the strip's FX stack lists it: old
/// `daw_proto::Fx`'s fields the stack reads, under their old names.
#[derive(Debug, Clone, PartialEq)]
pub struct FxRow {
    /// The slot, as text: its id in decimal.
    pub guid: String,
    pub slot: effect_chains::BlockId,
    /// Which effect: its format and id (`clap:com.fasttrackstudio.eq`),
    /// what a registry of embedded GUIs looks it up by.
    pub plugin_name: String,
    /// The name shown on it.
    pub name: String,
    pub enabled: bool,
    /// Why its key does nothing ([`effect_keying::faults`]): it listens to
    /// one nothing feeds, or is fed one it doesn't listen to.
    pub key_problem: Option<String>,
}

/// The effects on `chain`: every block of its signal chain, layer by
/// layer, in order, but those ours took the place of ([`originals`]).
pub fn fx_rows(project: &ProjectState, chain: effect_chains::Owner) -> Vec<FxRow> {
    let kept = originals::keeps(project, chain);
    let faults = effect_keying::faults(project, chain);
    let Some(chain) = project.effects.chain(chain) else {
        return Vec::new();
    };
    chain
        .lanes
        .iter()
        .flat_map(|layer| &layer.blocks)
        .filter(|block| !kept.contains(&block.id))
        .map(|block| {
            let plugin_name = block.kind.processor().to_string();
            // A project's block ids are numbers (effect-chains' rule).
            let slot = effect_chains::BlockId(block.id.parse().unwrap_or_default());
            FxRow {
                guid: block.id.clone(),
                slot,
                key_problem: faults.iter().find(|fault| fault.slot == slot.0).map(ToString::to_string),
                name: inserts::block_name(block),
                plugin_name,
                enabled: !chain.bypass && !block.bypass,
            }
        })
        .collect()
}

/// `name`, or `name 2` and on when a track has it.
fn fresh_name(project: &ProjectState, name: &str) -> String {
    let taken = |name: &str| project.tracks.all().iter().any(|track| track.name == name);
    let numbered = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// How many effects `chain` holds, in every layer.
fn block_count(project: &ProjectState, chain: effect_chains::Owner) -> usize {
    project
        .effects
        .chain(chain)
        .map_or(0, |chain| chain.lanes.iter().map(|layer| layer.blocks.len()).sum())
}

impl From<mixer::MixerAction> for Edit {
    fn from(action: mixer::MixerAction) -> Edit {
        Edit::Project(action.into())
    }
}

impl From<track::TrackAction> for Edit {
    fn from(action: track::TrackAction) -> Edit {
        Edit::Project(action.into())
    }
}

impl From<TimelineAction> for Edit {
    fn from(action: TimelineAction) -> Edit {
        Edit::Timeline(action)
    }
}

pub mod passes;
#[cfg(test)]
mod tests;

/// What a track's icon shows: a glyph on a tile in its colour (Logic's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Audio,
    Instrument,
    Folder,
    Vocals,
    Drums,
    Guitar,
    Lighting,
    Video,
    Bus,
}

impl IconKind {
    /// Its number in the row page (`row.icon_kind`).
    #[must_use]
    pub fn number(self) -> f64 {
        match self {
            IconKind::Audio => 0.0,
            IconKind::Instrument => 1.0,
            IconKind::Folder => 2.0,
            IconKind::Vocals => 3.0,
            IconKind::Drums => 4.0,
            IconKind::Guitar => 5.0,
            IconKind::Lighting => 6.0,
            IconKind::Video => 7.0,
            IconKind::Bus => 8.0,
        }
    }
}

/// `track`'s icon, as Logic picks one: a folder's; else what its own icon
/// or its name says (a vocal, drums, a guitar or bass, keys or a synth);
/// else an instrument for a MIDI track or one recording MIDI, audio for the rest.
#[must_use]
pub fn icon_kind(track: &Strip) -> IconKind {
    // Said to be one of these: no name says it better, only an icon of its own.
    if track.icon.is_none() && !track.is_folder {
        match track.kind {
            Some(track::TrackKind::Lighting) => return IconKind::Lighting,
            Some(track::TrackKind::Video) => return IconKind::Video,
            Some(track::TrackKind::Bus) => return IconKind::Bus,
            Some(track::TrackKind::Audio | track::TrackKind::Midi | track::TrackKind::Folder | track::TrackKind::Mixed) | None => {}
        }
    }
    icon_said(
        track.is_folder || track.kind == Some(track::TrackKind::Folder),
        track.icon.as_deref().unwrap_or(""),
        &track.name,
        track.kind == Some(track::TrackKind::Midi) || matches!(track.record_input, Some(mixer::Input::Midi { .. })),
    )
}

/// [`icon_kind`] from what it reads: whether it's a folder, its own icon's
/// name, its name, and whether it records MIDI.
#[must_use]
pub fn icon_said(folder: bool, icon: &str, name: &str, midi: bool) -> IconKind {
    if folder {
        return IconKind::Folder;
    }
    match icon {
        "Vocals" => return IconKind::Vocals,
        "Drums" => return IconKind::Drums,
        "Guitar" => return IconKind::Guitar,
        "Keys" => return IconKind::Instrument,
        _ => {}
    }
    let said = format!("{icon} {name}").to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if says(&["vox", "vocal", "voice", "bgv", "choir", "lead vo", "sing"]) {
        IconKind::Vocals
    } else if says(&["drum", "kick", "snare", "tom", "hat", "cymbal", "overhead", "perc", "kit"]) {
        IconKind::Drums
    } else if says(&["guitar", "gtr", "bass"]) {
        IconKind::Guitar
    } else if says(&["key", "piano", "synth", "pad", "organ", "rhodes", "wurli", "midi", "instrument"]) || midi {
        IconKind::Instrument
    } else {
        IconKind::Audio
    }
}
