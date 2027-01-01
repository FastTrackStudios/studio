//! What the arrangement draws, built from the contracts' values, and every
//! edit it makes, as the contracts' actions.
//!
//! Old Studio's arrangement (`daw-ui` `components/arrangement_view.rs`,
//! `components/tcp.rs`) read `daw_proto::Track`, `Item`, `Marker`,
//! `Region` and envelope points from a live `daw_control::Daw`. Here each
//! is a row with the old field names the view reads, built by a pure
//! function from the project ([`project::ProjectState`]) and the
//! arrangement's presence and view ([`timeline::Timeline`]):
//!
//! - tracks: the mixer's rows ([`mixer_view_model::strips`]): the track
//!   panel draws the same strip controls the mixer does;
//! - [`items`]: [`ItemRow`], each item's box (from `item`, `audio-item`);
//! - [`markers`], [`regions`]: the ruler's marks (from `marker`);
//! - [`envelope_lanes`]: each track's envelopes in their own lanes, as
//!   points in seconds and 0 to 1 (from `automation`);
//! - [`Ruler`]: the tempo the bars are spaced by (from `tempo-map`);
//! - [`gesture`]: every click and drag, as an [`Edit`].
//!
//! **Unavailable** (the contracts can't say it yet; each a fixed value so
//! the view compiles and draws it as "none"): an item's colour and name
//! (no take names; an audio item is named by its media), item content
//! previews of MIDI notes (an audio item's waveform is drawn from its
//! media's peaks: `timeline_lanes::waveform`; [`ItemPreview`] is never made),
//! envelopes drawn over the media lane (only own-lane envelopes exist),
//! automation items, takes and comping, razor areas, the grid.

use std::collections::HashMap;

use automation::{Envelope, Target};
use item::ItemId;
use marker::MarkId;
use parameters::Address;
use project::{ProjectAction, ProjectError, ProjectState};
use timeline::{Timeline, TimelineAction, TimelineError};
use track::TrackId;
use transport::{TransportAction, TransportError};

pub mod automation_items;
pub mod bindings;
pub mod by_hand;
pub mod clip_menu;
pub mod commands;
pub mod comp_reasons;
pub mod cover;
pub mod drag;
pub mod dropping;
pub mod edge;
pub mod editing_ui;
pub mod envelope;
pub mod fingers;
pub mod folds;
pub mod gesture;
pub mod hits;
pub mod kind_lanes;
pub mod kits;
pub mod level;
mod multi;
pub mod people;
pub mod pointing;
pub mod riding;
pub mod snapping;
pub mod song_lanes;
pub mod source;
pub mod stretch;
pub mod take_marks;
pub mod takes;
pub mod templates;
pub mod tools;
pub mod track_edits;

/// A time on the timeline, in seconds: old `daw_proto`'s position type,
/// kept so the moved code's `position.as_seconds()` reads as it did.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);

impl Seconds {
    pub fn as_seconds(&self) -> f64 {
        self.0
    }

    /// The old marker and region times were optional (`seconds()`); these
    /// never are.
    pub fn seconds(&self) -> Option<f64> {
        Some(self.0)
    }
}

/// A stretch of the timeline: old `daw_proto` regions' `time_range`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TimeRange {
    pub start: Seconds,
    pub end: Seconds,
}

/// One item's box on its lane: old `daw_proto::Item`'s fields the
/// arrangement reads, under their old names.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub take_marks: Vec<take_marks::TakeMark>,
    pub id: ItemId,
    /// The item as text: its id in decimal.
    pub guid: std::sync::Arc<str>,
    /// Its track, as text (the mixer rows' `guid`).
    pub track_guid: std::sync::Arc<str>,
    pub position: Seconds,
    pub length: Seconds,
    /// What it's called: an audio item by its media's file name, any other
    /// by its kind. (**Unavailable**: take names.)
    pub name: std::sync::Arc<str>,
    /// What its box says: its name.
    pub locked: bool,
    pub label: Option<std::sync::Arc<str>>,
    pub muted: bool,
    /// Picked in this person's presence.
    pub selected: bool,
    /// Explicit colour, then the patch colour, then the track.
    pub color: Option<u32>,
    /// Which kind it is: `audio`, `midi`, `cue`.
    pub kind: std::sync::Arc<str>,
    /// An audio item's media, and where in it the item starts and how fast
    /// it plays it: what its waveform is drawn from (`timeline_lanes::waveform`).
    pub media: Option<media::MediaId>,
    pub offset: Seconds,
    pub rate: f64,
    /// How its media plays under it when that isn't its offset and rate
    /// alone: stretch markers, backwards.
    pub warp: Option<std::sync::Arc<audio_item::warp::Warp>>,
    /// Its media plays again past its end.
    pub looped: bool,
    /// Its fades' lengths, seconds: drawn as shaded corners with a handle
    /// where each ends (an overlap's crossfade is the two drawn together).
    pub fade_in: f64,
    pub fade_out: f64,
    /// Its gain and its fades as they sound: what its waveform is drawn at.
    pub level: level::Level,
    /// The take lane it's on, when its track has lanes: drawn in that
    /// lane's band when they're shown, and only when it plays when not.
    pub lane: Option<comping::LaneId>,
}

impl ItemRow {
    /// Which second of its media plays when.
    #[must_use]
    pub fn plays(&self) -> audio_item::warp::Warp {
        self.warp
            .as_deref()
            .cloned()
            .unwrap_or_else(|| audio_item::warp::Warp::straight(self.offset.as_seconds(), self.rate))
    }
}

/// An item's warp, when its offset and rate don't say it all.
fn warp_of(item: &item::Item) -> Option<std::sync::Arc<audio_item::warp::Warp>> {
    (item.reversed || !item.stretch_markers.is_empty()).then(|| std::sync::Arc::new(audio_item::warp::Warp::of(item)))
}

/// What an item shows of its content: REAPER's waveform or note preview.
/// **Unavailable**: no contract offers peaks or MIDI notes yet, so
/// [`items`] never makes one and every item draws its plain block. Kept so
/// the moved drawing code compiles, and filled in when a contract does.
#[derive(Clone, PartialEq, Debug)]
pub enum ItemPreview {
    /// Peak amplitudes, 0..1, evenly spaced across the take.
    Waveform(Vec<f32>),
    /// MIDI notes, in seconds from the item start.
    Notes(Vec<NotePreview>),
    /// A MIDI item that can be engraved: its notes, and its staff (#1139).
    Score(std::sync::Arc<ScorePreview>),
    /// A lighting item's clips, each on its lane.
    Lights(lighting_item_preview::LightPreview),
}

/// A MIDI item as a staff can show it: its notes as bars (zoomed out), and
/// what its staff is engraved from (zoomed in), with a number for what it
/// holds (the same items, the same tempo map and track name: the same).
pub struct ScorePreview {
    pub notes: Vec<NotePreview>,
    pub staff: std::sync::Arc<score_items::Staff>,
    pub key: u64,
}

impl ScorePreview {
    /// `midi` on a track named `track`, an item at `position` lasting
    /// `length`, its bars on `tempo`, its notes as bars.
    pub fn of(
        midi: &midi_item::MidiItem,
        (position, length): (f64, f64),
        tempo: &tempo_map::TempoMap,
        track: &str,
        notes: Vec<NotePreview>,
    ) -> ScorePreview {
        use std::hash::{Hash as _, Hasher as _};
        let staff = score_items::Staff::of_item(midi, (position, length), tempo, track);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{staff:?}").hash(&mut hasher);
        ScorePreview {
            notes,
            staff: std::sync::Arc::new(staff),
            key: hasher.finish(),
        }
    }

    /// The song's chord chart, its Keyflow `text`, its item at `position`
    /// lasting `length` on a track named `track`: a Master Rhythm staff
    /// (#1139), each bar the written bar the chart plays there.
    pub fn of_chart(
        text: &str,
        (position, length): (f64, f64),
        tempo: &tempo_map::TempoMap,
        track: &str,
        notes: Vec<NotePreview>,
    ) -> Option<ScorePreview> {
        use std::hash::{Hash as _, Hasher as _};
        let layout = chart_apply::layout(text)
            .map_err(|why| tracing::error!(error = %why, "the chart's bars aren't laid out"))
            .ok()?;
        let played: Vec<(f64, usize, usize)> = layout.bars.iter().map(|bar| (bar.at, bar.section, bar.index)).collect();
        let staff = score_items::Staff::of_chart(std::sync::Arc::from(text), &played, (position, length), tempo, track);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{staff:?}").hash(&mut hasher);
        Some(ScorePreview {
            notes,
            staff: std::sync::Arc::new(staff),
            key: hasher.finish(),
        })
    }
}

impl PartialEq for ScorePreview {
    fn eq(&self, other: &ScorePreview) -> bool {
        self.key == other.key
    }
}

impl std::fmt::Debug for ScorePreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ScorePreview({:x}, {} notes)", self.key, self.notes.len())
    }
}

/// One note in a MIDI preview.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NotePreview {
    pub pitch: u8,
    /// Seconds from the item's start.
    pub start: f32,
    /// Seconds.
    pub length: f32,
}

/// A marker on the ruler: old `daw_proto::Marker`'s fields by name.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerRow {
    pub id: MarkId,
    pub position: Seconds,
    pub name: String,
    pub color: Option<u32>,
    pub selected: bool,
}

/// A region on the ruler: old `daw_proto::Region`'s fields by name.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionRow {
    pub id: MarkId,
    pub time_range: TimeRange,
    pub name: String,
    pub color: Option<u32>,
    pub selected: bool,
}

/// One envelope's points, ready to draw: old arrangement's
/// `EnvelopePreview`.
#[derive(Clone, PartialEq, Debug)]
pub struct EnvelopePreview {
    /// Its name, which also decides its colour (volume green, pan amber).
    pub name: String,
    /// `(time in seconds, value 0..1)`, in time order.
    pub points: Vec<(f32, f32)>,
    /// The line as it's heard, between the points too, as straight pieces
    /// ([`drawn_curve`]).
    pub curve: Vec<(f32, f32)>,
}

/// An envelope in its own lane under its track: old arrangement's
/// `EnvelopeLaneView`.
#[derive(Clone, PartialEq, Debug)]
pub struct EnvelopeLaneView {
    pub over_media: bool,
    /// Indices into the preview, derived from live point ids after drafting.
    pub selected: std::collections::BTreeSet<usize>,
    /// The points that aren't somebody's own, by their place in the preview:
    /// a leveler's, a plug-in's, an agent's or a section move's.
    pub authored: std::collections::BTreeSet<usize>,
    pub gain: bool,
    pub id: automation::EnvelopeId,
    pub envelope: EnvelopePreview,
    /// The value under the hand while the lane is dragged; else empty.
    pub readout: String,
    /// A ride is written on it.
    pub armed: bool,
    pub bypassed: bool,
    /// The lane's height, in pixels.
    pub height: f32,
    /// The automation items on it, each with its curve as it plays
    /// (`automation::flatten`), in lane values.
    pub automation_items: Vec<AutomationItemView>,
}

/// An automation item on an envelope lane: where it is, whether its pool
/// has other items, and its curve as it plays (`(seconds, lane value)`).
#[derive(Clone, PartialEq, Debug)]
pub struct AutomationItemView {
    pub muted: bool,
    pub handles: Vec<(usize, f64, f64)>,
    pub name: String,
    pub start: f32,
    pub length: f32,
    pub pooled: bool,
    pub points: Vec<(f32, f32)>,
}

/// The height an envelope lane is drawn at when nobody has set one: REAPER's
/// `envcp_min_height`.
pub const ENVELOPE_LANE_MIN_H: f32 = 27.0;

/// The item as text.
pub fn item_guid(id: ItemId) -> String {
    id.0.to_string()
}

/// The item a key names, if it names one.
pub fn item_of(guid: &str) -> Option<ItemId> {
    guid.parse().ok().map(ItemId)
}

/// The track a key names, if it names one (not the master).
pub fn track_of(guid: &str) -> Option<TrackId> {
    match mixer_view_model::id_of(guid)? {
        mixer::StripId::Track(track) => Some(track),
        mixer::StripId::Master(_) => None,
    }
}

/// What an item is called: an audio item by its media's file name (the
/// last part of its path, without the extension), any other by its kind.
pub fn item_name(item: &item::Item) -> String {
    item_name_in(item, &show::ShowDocument::default())
}

/// The rating of the take an item is, on its track's lane; none on no lane.
#[must_use]
pub fn rating_of(item: &item::Item) -> Option<item::Rating> {
    item.take(item.lane?)?.rating
}

/// `name` with the item's rating before it: its stars, or ✗ for a take
/// turned down.
fn starred(item: &item::Item, name: String) -> String {
    match rating_of(item) {
        Some(item::Rating::Up(stars)) => format!("{} {name}", "\u{2605}".repeat(usize::from(stars))),
        Some(item::Rating::Down) => format!("\u{2717} {name}"),
        None => name,
    }
}

/// [`item_name`] with the show at hand: a lighting item playing a cue is
/// named by the cue's name.
pub fn item_name_in(item: &item::Item, show: &show::ShowDocument) -> String {
    if !item.name.is_empty() {
        return item.name.clone();
    }
    match audio_item::AudioItem::from_data(&item.data) {
        Some(audio) if item.kind == audio_item::KIND => {
            let file = audio.source.0.rsplit(['/', '\\']).next().unwrap_or(&audio.source.0);
            file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned()
        }
        _ if item.kind == lighting_item::KIND => lighting_item_preview::name(item, show),
        _ => item.kind.clone(),
    }
}

/// Each track's loaded Signal profile (its Signal fx's state read as one):
/// what its patch change items are named and coloured by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rigs {
    profiles: std::collections::BTreeMap<track::TrackId, signal_performance::Profile>,
    /// The programs tracks name, for what knows only their numbers.
    programs: note_map::NoteMaps,
}

/// The Signal profiles `project`'s tracks hold, by track, and the programs
/// they name.
#[must_use]
pub fn rigs(project: &ProjectState) -> Rigs {
    let profiles = project
        .effects
        .chains()
        .iter()
        .filter_map(|owned| {
            let effect_chains::Owner::Track(track) = owned.owner else {
                return None;
            };
            let profile = owned.chain.lanes.iter().flat_map(|lane| &lane.blocks).find_map(|block| {
                let signal = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == "rig");
                let profile: signal_performance::Profile = serde_json::from_str(block.state.as_deref().filter(|_| signal)?).ok()?;
                profile.validate().ok().map(|()| profile)
            })?;
            Some((track, profile))
        })
        .collect();
    Rigs {
        profiles,
        programs: project.note_maps.clone(),
    }
}

/// A patch change item as drawn: the name and colour of the patch its
/// sound resolves to on its track's rig, else its sound in no colour of
/// its own.
#[must_use]
pub fn patch_look(item: &item::Item, rigs: &Rigs) -> Option<(String, Option<u32>)> {
    let change = patch_change::PatchChange::from_data(&item.data).filter(|_| item.kind == patch_change::KIND)?;
    let resolved = rigs
        .profiles
        .get(&item.track)
        .and_then(|profile| patch_change::resolve_in_profile(profile, &change.sound));
    if let Some((_, name, colour)) = resolved {
        return Some((name, u32::from_str_radix(colour.trim_start_matches('#'), 16).ok()));
    }
    let program = rigs.programs.programs(item.track).iter().find(|each| each.name == change.sound);
    let colour = program
        .and_then(|program| program.colour)
        .map(|[red, green, blue]| u32::from_be_bytes([0, red, green, blue]));
    Some((change.sound, colour))
}

/// Each lighting item's clips, by the item's key: what its box draws
/// (`lighting_item_preview::preview`, on the song's tempo map and in the
/// show's colours).
pub fn light_previews(project: &ProjectState) -> HashMap<String, ItemPreview> {
    light_previews_of(project, project.items.all().iter())
}

fn light_previews_of<'a>(project: &ProjectState, items: impl Iterator<Item = &'a item::Item>) -> HashMap<String, ItemPreview> {
    let colours = lighting_item_preview::ShowColours::of(&project.show);
    // A clip that goes with a recording is drawn where that is, as it plays.
    let around = lighting_item::Around {
        items: &project.items,
        tempo: &project.tempo,
        lists: &project.show.lists,
    };
    items
        .filter_map(|item| {
            Some((
                item_guid(item.id),
                ItemPreview::Lights(lighting_item_preview::preview(
                    &lighting_item::resolved(item, around),
                    &project.show,
                    &project.tempo,
                    &colours,
                )?),
            ))
        })
        .collect()
}

/// The items picked in `timeline`, to look each of a big song's up in.
fn picked(timeline: Option<&Timeline>) -> rustc_hash::FxHashSet<ItemId> {
    timeline
        .map(|timeline| timeline.presence.items.iter().copied().collect())
        .unwrap_or_default()
}

fn clip_label(item: &item::Item, locked: bool, name: &std::sync::Arc<str>) -> std::sync::Arc<str> {
    let badge = match (locked, item.notes.is_empty()) {
        (false, true) => return name.clone(),
        (true, true) => "Locked",
        (false, false) => "Note",
        (true, false) => "Locked · Note",
    };
    format!("{badge} · {name}").into()
}

/// Every item's box, in the project's order, selection from the timeline.
pub fn items(project: &ProjectState, timeline: Option<&Timeline>) -> Vec<ItemRow> {
    let rigs = rigs(project);
    let picked = picked(timeline);
    project
        .items
        .all()
        .iter()
        .map(|item| {
            let patch = patch_look(item, &rigs);
            let colour = item.color.or_else(|| patch.as_ref().and_then(|(_, colour)| *colour));
            let audio = (item.kind == audio_item::KIND)
                .then(|| audio_item::AudioItem::from_data(&item.data))
                .flatten();
            let name: std::sync::Arc<str> = starred(
                item,
                patch
                    .filter(|_| item.name.is_empty())
                    .map_or_else(|| item_name_in(item, &project.show), |(name, _)| name),
            )
            .into();
            ItemRow {
                id: item.id,
                guid: item_guid(item.id).into(),
                track_guid: mixer_view_model::guid_of(item.track.into()).into(),
                position: Seconds(item.position),
                length: Seconds(item.length),
                locked: item.locked,
                label: Some(clip_label(item, item.locked, &name)),
                name,
                muted: item.muted,
                selected: picked.contains(&item.id),
                color: colour,
                kind: item.kind.as_str().into(),
                media: audio.as_ref().map(|audio| audio.source.clone()),
                offset: Seconds(item.offset),
                rate: item.rate,
                warp: warp_of(item),
                looped: item.loop_source,
                take_marks: take_marks::shown(project, item),
                fade_in: item.fade_in.seconds,
                fade_out: item.fade_out.seconds,
                level: level::Level::of(item, audio.map(|audio| audio.gain)),
                lane: item.lane,
            }
        })
        .collect()
}

/// Every marker, in time order.
pub fn markers(project: &ProjectState, timeline: Option<&Timeline>) -> Vec<MarkerRow> {
    let selected = |id: MarkId| timeline.is_some_and(|timeline| timeline.presence.marks.contains(&id));
    project
        .marks
        .markers()
        .iter()
        .filter(|marker| timeline.is_none_or(|timeline| timeline.view.shows_mark_on(marker.lane)))
        .map(|marker| MarkerRow {
            id: marker.id,
            position: Seconds(marker.at),
            name: marker.name.clone(),
            color: marker.color,
            selected: selected(marker.id),
        })
        .collect()
}

/// Every region, in time order.
pub fn regions(project: &ProjectState, timeline: Option<&Timeline>) -> Vec<RegionRow> {
    let selected = |id: MarkId| timeline.is_some_and(|timeline| timeline.presence.marks.contains(&id));
    project
        .marks
        .regions()
        .iter()
        .filter(|region| timeline.is_none_or(|timeline| timeline.view.shows_mark_on(region.lane)))
        .map(|region| RegionRow {
            id: region.id,
            time_range: TimeRange {
                start: Seconds(region.start),
                end: Seconds(region.end),
            },
            name: region.name.clone(),
            color: region.color,
            selected: selected(region.id),
        })
        .collect()
}

/// The macro knob `address` is of a track's or the master's chain, by its
/// name; none for anything else.
fn macro_name(project: &ProjectState, address: &Address) -> Option<String> {
    let owner = match address.holder {
        parameters::Holder::Track(track) => effect_chains::Owner::Track(TrackId(track)),
        parameters::Holder::Master => effect_chains::Owner::Master,
        _ => return None,
    };
    let number = parameters::names::macro_number(&address.parameter)?;
    let knob = project.effects.chain(owner)?.macros.get(usize::from(number) - 1)?;
    Some(knob.name.clone())
}

/// What an envelope is called on its lane.
pub fn envelope_name(project: &ProjectState, address: &Address) -> String {
    if let (parameters::Holder::Slot(id), parameters::ParameterId::Name(key)) = (address.holder, &address.parameter)
        && let Some((_, _, block)) = project.effects.block(id)
    {
        return format!("{} / {}", mixer_view_model::inserts::block_name(block), key.replace('_', " "));
    }
    if address.holder == parameters::Holder::Master && is_mute(address) {
        return "Mute".into();
    }
    if let Some(knob) = macro_name(project, address) {
        return knob;
    }
    let Some(target) = Target::from_address(address) else {
        return alloc_name(address);
    };
    match &target {
        Target::Volume(_) | Target::MasterVolume => "Volume".to_owned(),
        Target::VolumePreFx(_) => "Volume (Pre-FX)".to_owned(),
        Target::Pan(_) => "Pan".to_owned(),
        Target::MasterPan => "Balance".to_owned(),
        Target::PanPreFx(_) => "Pan (Pre-FX)".to_owned(),
        Target::Width(_) => "Width".to_owned(),
        Target::WidthPreFx(_) => "Width (Pre-FX)".to_owned(),
        Target::Mute(_) => "Mute".to_owned(),
        Target::SendVolume(send) => sent(project, *send, "Volume"),
        Target::SendPan(send) => sent(project, *send, "Pan"),
        Target::SendMute(send) => sent(project, *send, "Mute"),
        Target::ItemVolume(_) => "Item Volume".to_owned(),
        Target::ItemPan(_) => "Item Pan".to_owned(),
        Target::ItemMute(_) => "Item Mute".to_owned(),
        Target::ItemPitch(_) => "Item Pitch".to_owned(),
        Target::TakeVolume { .. } => "Take Volume".to_owned(),
        Target::Parameter { slot, index } => {
            let effect = project.effects.block(slot.0).map(|(_, _, block)| block.name.as_str());
            match (effect, *index) {
                (effect, automation::SLOT_BYPASS) => format!("{} / Bypass", effect.unwrap_or("Effect")),
                (Some(effect), index) => format!("{effect} / {}", index.saturating_add(1)),
                (None, index) => format!("Parameter {}", index.saturating_add(1)),
            }
        }
        Target::Other { name, .. } => name.clone(),
    }
}

/// A send's `what`, by where it goes (`Verb / Volume`).
fn sent(project: &ProjectState, send: routing::SendId, what: &str) -> String {
    let to = project.routing.send(send).and_then(routing::Send::to_track_id);
    let name = to.and_then(|track| project.tracks.get(track)).map(|track| track.name.as_str());
    format!("{} / {what}", name.unwrap_or("Send"))
}

/// Where `value` sits in the lane, 0 at the bottom and 1 at the top: a
/// volume uses four fifths of the lane for silence to unity, with headroom above. Any
/// other over its range.
pub fn lane_value(address: &Address, value: f64) -> f64 {
    if is_mute(address) {
        return if value > 0.5 { 1. } else { 0. };
    }
    if automation::edits::is_gain(address) {
        let gain = value.clamp(0., automation::MAX_GAIN);
        return if gain <= 1. {
            0.8 * gain
        } else {
            0.8 + 0.2 * gain.ln() / automation::MAX_GAIN.ln()
        };
    }
    let Some(target) = Target::from_address(address) else {
        return value.clamp(0.0, 1.0);
    };
    match &target {
        Target::Other { .. } => value.clamp(0.0, 1.0),
        _ => {
            let (low, high) = target.range();
            ((value - low) / (high - low)).clamp(0.0, 1.0)
        }
    }
}

/// An envelope's points, ready to draw.
pub fn envelope_preview(project: &ProjectState, envelope: &Envelope) -> EnvelopePreview {
    EnvelopePreview {
        name: envelope_name(project, &envelope.target),
        points: envelope
            .points
            .iter()
            .map(|point| {
                let at = envelope::seconds_of(project, envelope, point.at);
                (at as f32, lane_value(&envelope.target, point.value) as f32)
            })
            .collect(),
        curve: drawn_curve(project, envelope),
    }
}

/// How many straight pieces a segment as tall as its lane is drawn on.
const PIECES: f64 = 24.0;

/// What `envelope` plays, its automation items with it, as straight pieces
/// up its lane: between two points a gain isn't a straight line on the
/// lane scale, a stepped segment is a step and a curved one curved.
fn drawn_curve(project: &ProjectState, envelope: &Envelope) -> Vec<(f32, f32)> {
    let points = automation::flatten(envelope, &project.automation_items);
    let lane = |value: f64| lane_value(&envelope.target, value);
    let place = |at: f64, value: f64| (envelope::seconds_of(project, envelope, at) as f32, lane(value) as f32);
    let gain = automation::edits::is_gain(&envelope.target);
    let mute = is_mute(&envelope.target);
    let mut out = Vec::with_capacity(points.len());
    for (n, point) in points.iter().enumerate() {
        out.push(place(point.at, point.value));
        let Some(next) = points.get(n + 1).filter(|next| next.at > point.at) else {
            continue;
        };
        if mute || point.shape == curve::Shape::Square {
            out.push(place(next.at, point.value));
            continue;
        }
        let up = lane(next.value) - lane(point.value);
        let linear = point.shape == curve::Shape::Linear;
        let pieces = if linear && !gain {
            1
        } else {
            (up.abs() * PIECES).ceil().clamp(1.0, PIECES) as u32
        };
        for piece in 1..pieces {
            let part = f64::from(piece) / f64::from(pieces);
            // A gain's line gets steep near silence: its pieces are as tall
            // as each other, not as long.
            let along = if linear && envelope.scaling == curve::Scaling::Amplitude {
                (value_at_lane(&envelope.target, lane(point.value) + up * part) - point.value) / (next.value - point.value)
            } else {
                part
            };
            let at = point.at + (next.at - point.at) * along.clamp(0.0, 1.0);
            if let Some(value) = automation::value_between(envelope.scaling, point, next, at) {
                out.push(place(at, value));
            }
        }
    }
    out
}

/// The automation items on `envelope`, as its lane draws them: each from
/// its start for its length, named by its pool, pooled when another item
/// plays the same pool, its curve the envelope's played curve over it
/// (`automation::flatten`: what is drawn is what is heard).
fn automation_item_views(project: &ProjectState, envelope: &Envelope) -> Vec<AutomationItemView> {
    let items = &project.automation_items;
    let played = automation::flatten(envelope, items);
    items
        .on(envelope.id)
        .map(|item| {
            let end = item.at + item.length;
            let seconds = |at: f64| envelope::seconds_of(project, envelope, at);
            let mut points: Vec<(f32, f32)> = played
                .iter()
                .filter(|point| point.at >= item.at && point.at <= end)
                .map(|point| (seconds(point.at) as f32, lane_value(&envelope.target, point.value) as f32))
                .collect();
            for at in [item.at, end] {
                if !played.iter().any(|point| point.at == at) {
                    let value = curve::value_at(&played, at).unwrap_or_else(|| automation::neutral(&envelope.target));
                    points.push((seconds(at) as f32, lane_value(&envelope.target, value) as f32));
                }
            }
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            AutomationItemView {
                name: format!(
                    "{}Pool {}{}{}",
                    if item.muted { "Bypassed · " } else { "" },
                    item.pool.0,
                    if item.loops { " ↻" } else { "" },
                    if item.rate != 1. {
                        format!(" ×{:.2}", item.rate)
                    } else {
                        String::new()
                    }
                ),
                muted: item.muted,
                handles: automation_items::handles(project, envelope, item),
                start: seconds(item.at) as f32,
                length: (seconds(end) - seconds(item.at)) as f32,
                pooled: items.items().iter().filter(|other| other.pool == item.pool).count() > 1,
                points,
            }
        })
        .collect()
}

/// Each track's envelopes shown in their own lanes, by the track's key:
/// what the arrangement interleaves under each track.
/// The one being dragged is drawn as `draft` has it.
pub fn envelope_lanes(project: &ProjectState, draft: Option<&envelope::Draft>) -> HashMap<String, Vec<EnvelopeLaneView>> {
    let mut lanes: HashMap<String, Vec<EnvelopeLaneView>> = HashMap::new();
    for envelope in project.automation.envelopes().iter().filter(|envelope| envelope.visible) {
        let Some(track) = envelope::lane_track(project, envelope) else {
            continue;
        };
        let drafted = draft.filter(|draft| draft.envelope.id == envelope.id);
        lanes
            .entry(mixer_view_model::guid_of(track))
            .or_default()
            .push(drafted.map_or_else(|| lane_view(project, envelope, ""), |draft| drafted_lane(project, draft)));
    }
    lanes
}

fn drafted_lane(project: &ProjectState, draft: &envelope::Draft) -> EnvelopeLaneView {
    if let Some(items) = &draft.items {
        let mut shown = project.clone();
        shown.automation_items = items.clone();
        return lane_view(&shown, &draft.envelope, &draft.readout);
    }
    lane_view(project, &draft.envelope, &draft.readout)
}

fn lane_view(project: &ProjectState, envelope: &Envelope, readout: &str) -> EnvelopeLaneView {
    EnvelopeLaneView {
        selected: Default::default(),
        authored: envelope
            .point_ids
            .iter()
            .enumerate()
            .filter_map(|(index, id)| envelope.authors.contains_key(id).then_some(index))
            .collect(),
        over_media: envelope.placement == automation::Placement::OverMedia,
        gain: automation::edits::is_gain(&envelope.target),
        id: envelope.id,
        envelope: envelope_preview(project, envelope),
        readout: readout.to_owned(),
        armed: envelope.armed,
        bypassed: envelope.bypassed,
        height: envelope.height.map_or(64.0, |height| height as f32),
        automation_items: automation_item_views(project, envelope),
    }
}

/// [`envelope_lanes`], kept while what they're made from is unchanged: a
/// scroll, a fader or a drag on one lane works no other lane out again.
#[derive(Default)]
pub struct LanesMemo {
    kept: Option<(ProjectState, HashMap<String, Vec<EnvelopeLaneView>>)>,
    made: u64,
}

impl LanesMemo {
    /// The lanes, `draft`'s as it has it, and the number of the last time
    /// they were made (the same number, the same lanes but for the draft's).
    pub fn lanes(&mut self, project: &ProjectState, draft: Option<&envelope::Draft>) -> (HashMap<String, Vec<EnvelopeLaneView>>, u64) {
        let same = |was: &ProjectState| {
            was.automation == project.automation
                && was.automation_items == project.automation_items
                && was.tempo == project.tempo
                && was.tracks == project.tracks
                && was.routing == project.routing
                && was.effects == project.effects
        };
        if !self.kept.as_ref().is_some_and(|(was, _)| same(was)) {
            let from = ProjectState {
                automation: project.automation.clone(),
                automation_items: project.automation_items.clone(),
                tempo: project.tempo.clone(),
                tracks: project.tracks.clone(),
                routing: project.routing.clone(),
                effects: project.effects.clone(),
                ..ProjectState::default()
            };
            self.kept = Some((from, envelope_lanes(project, None)));
            self.made += 1;
        }
        let mut lanes = self.kept.as_ref().map(|(_, lanes)| lanes.clone()).unwrap_or_default();
        if let Some(draft) = draft {
            let held = lanes.values_mut().flatten().find(|lane| lane.id == draft.envelope.id);
            if let Some(lane) = held {
                *lane = drafted_lane(project, draft);
            }
        }
        (lanes, self.made)
    }
}

/// What the ruler is spaced by: the song's tempo (the tempo map's first),
/// and its beats to a bar. (The moved ruler spaces bars by one stride; a
/// tempo map with changes is drawn at its first tempo, as old Studio's
/// was.)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ruler {
    pub bpm: f64,
    pub beats_per_bar: u32,
}

/// The ruler for `project`'s tempo map.
pub fn ruler(project: &ProjectState) -> Ruler {
    Ruler {
        bpm: project.tempo.bpm,
        beats_per_bar: project.tempo.signature.numerator,
    }
}

/// An edit the arrangement asks for: of the project (the document, one
/// undo step), of the timeline (presence or view, never undone), or of the
/// transport.
#[allow(
    clippy::large_enum_variant,
    reason = "one a gesture, handed on at once: a project action is large (704 bytes since rewrite 2b1f4a8ce), boxing it would only move the copy"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Project(ProjectAction),
    /// Several project actions as one step, all or none, one undo: what a
    /// gesture that touches several items asks for (a razor move splits and
    /// moves them).
    Together(Vec<ProjectAction>),
    /// Asked of the engine, in order, on its own copy of the project: what
    /// listens to the audio (hits found, a best comp proposed, quantising).
    Engine(Vec<editing_ui::EngineAsk>),
    Timeline(TimelineAction),
    Transport(TransportAction),
    /// An effect's or a chain's settings saved as a preset, or loaded: the
    /// engine's, which keeps them.
    Preset(signal::PresetAction),
}

impl From<mixer_view_model::Edit> for Edit {
    fn from(edit: mixer_view_model::Edit) -> Edit {
        match edit {
            mixer_view_model::Edit::Project(action) => Edit::Project(action),
            mixer_view_model::Edit::Together(actions) => Edit::Together(actions),
            mixer_view_model::Edit::Timeline(action) => Edit::Timeline(action),
            mixer_view_model::Edit::Preset(action) => Edit::Preset(action),
        }
    }
}

impl From<TimelineAction> for Edit {
    fn from(action: TimelineAction) -> Edit {
        Edit::Timeline(action)
    }
}

impl From<TransportAction> for Edit {
    fn from(action: TransportAction) -> Edit {
        Edit::Transport(action)
    }
}

impl From<ProjectAction> for Edit {
    fn from(action: ProjectAction) -> Edit {
        Edit::Project(action)
    }
}

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refusal {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Timeline(#[from] TimelineError),
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// What only the engine does (it listens to the audio) asked where
    /// there's no engine.
    #[error("there's no engine here to do that")]
    NoEngine,
    /// Refused by what ran it, in its words.
    #[error("{0}")]
    Said(String),
}

impl From<mixer_view_model::Refusal> for Refusal {
    fn from(refusal: mixer_view_model::Refusal) -> Refusal {
        match refusal {
            mixer_view_model::Refusal::Project(error) => Refusal::Project(error),
            mixer_view_model::Refusal::Timeline(error) => Refusal::Timeline(error),
            mixer_view_model::Refusal::Said(why) => Refusal::Said(why),
        }
    }
}

/// A refusal of a mixer edit, as the mixer's controls report it. A mixer
/// edit is the project's or the timeline's, never the transport's.
pub fn mixer_refusal(refusal: Refusal) -> mixer_view_model::Refusal {
    match refusal {
        Refusal::Project(error) => mixer_view_model::Refusal::Project(error),
        Refusal::Timeline(error) => mixer_view_model::Refusal::Timeline(error),
        Refusal::Said(why) => mixer_view_model::Refusal::Said(why),
        Refusal::Transport(error) => unreachable!("a mixer edit is never the transport's, yet it was refused: {error}"),
        Refusal::NoEngine => unreachable!("a mixer edit is never asked of the engine"),
    }
}

#[cfg(test)]
mod tests;

/// A lane's name for a parameter no `Target` names: its holder and parameter.
fn alloc_name(address: &Address) -> String {
    if address.parameter == parameters::ParameterId::Name(parameters::strip::TRIM_VOLUME.into()) {
        return "Trim volume".into();
    }
    format!("{:?} {:?}", address.holder, address.parameter)
}

/// Every pointer gesture the arrangement does today, by name, with its
/// binding in words: what the showcase's interactions page is generated
/// from (beside the mouse map's contexts), so a gesture without a clip is a
/// visible gap. `drag.rs` and `gesture.rs` are the gestures themselves.
pub const GESTURES: &[(&str, &str)] = &[
    ("item move", "drag an item's body"),
    ("item move to another track", "drag an item's body onto another track's lane"),
    ("item trim start", "drag within 6 px of an item's left edge"),
    ("item trim end", "drag within 6 px of an item's right edge"),
    ("item select", "click an item"),
    ("item add to selection", "ctrl+click an item"),
    ("time selection", "drag on empty lane space"),
    ("comp swipe", "drag on a take lane of a track whose lanes are shown"),
    ("seek", "click the ruler"),
    ("zoom about the pointer", "ctrl+wheel over the lanes"),
    ("split at the edit cursor", "s, with items selected"),
    ("envelope lane resize", "drag an envelope lane's bottom edge"),
];

/// The value an envelope lane's height `lane` (0 at the foot, 1 at the
/// top) stands for: [`lane_value`] the other way.
pub fn value_at_lane(address: &Address, lane: f64) -> f64 {
    if is_mute(address) {
        return if lane > 0.5 { 1. } else { 0. };
    }
    let lane = lane.clamp(0.0, 1.0);
    if automation::edits::is_gain(address) {
        return if lane <= 0.8 {
            lane / 0.8
        } else {
            automation::MAX_GAIN.powf((lane - 0.8) / 0.2)
        };
    }
    let Some(target) = Target::from_address(address) else { return lane };
    match &target {
        Target::Other { .. } => lane,
        _ => {
            let (low, high) = target.range();
            low + lane * (high - low)
        }
    }
}

/// Each MIDI item's notes, by the item's key: what its box draws (a note
/// roll), in seconds from the item's start, at the tempo where the item
/// starts (a tempo change inside an item isn't followed yet).
pub fn note_previews(project: &ProjectState) -> HashMap<String, ItemPreview> {
    project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == midi_item::KIND)
        .filter_map(|item| {
            let midi = midi_item::MidiItem::from_data(&item.data)?;
            let seconds_a_tick = 60.0 / project.tempo.tempo_at(time::Seconds(item.position)).max(1.0) / midi_item::TICKS_PER_QUARTER as f64;
            let notes = midi
                .notes
                .values()
                .map(|note| NotePreview {
                    pitch: note.pitch,
                    start: (note.start as f64 * seconds_a_tick) as f32,
                    length: (note.length as f64 * seconds_a_tick) as f32,
                })
                .filter(|note| f64::from(note.start) < item.length)
                .collect();
            Some((item_guid(item.id), preview(project, item, &midi, notes)))
        })
        .collect()
}

/// A MIDI item's preview: its notes as bars, and its staff when it's music
/// to engrave (not the song's chord chart, which the chart lane shows).
fn preview(project: &ProjectState, item: &item::Item, midi: &midi_item::MidiItem, notes: Vec<NotePreview>) -> ItemPreview {
    let track = project.tracks.get(item.track).map_or("", |track| track.name.as_str());
    let role = midi_conventions::Role::of(&item.data);
    // The whole chart, on its folder: a Master Rhythm staff from its text.
    if role == Some(midi_conventions::Role::ChartPart)
        && let Some(item::KindValue::Text(text)) = item.data.get(midi_conventions::chart::SOURCE)
    {
        return match ScorePreview::of_chart(text, (item.position, item.length), &project.tempo, track, notes.clone()) {
            Some(score) => ItemPreview::Score(std::sync::Arc::new(score)),
            None => ItemPreview::Notes(notes),
        };
    }
    // The chart's own item, its chords part: the chord tones alone (its
    // lines are the Melodies' and the Bass's).
    if role == Some(midi_conventions::Role::Chart) {
        let mut chords = midi.clone();
        chords.notes.retain(|_, note| note.channel == 0);
        let ids: std::collections::HashSet<_> = chords.notes.keys().copied().collect();
        chords.notation.retain(|id, _| ids.contains(id));
        // Cues are the instruments' tracks' and the folder's chart's.
        chords.events.retain(|_, event| !matches!(&event.body, midi_item::Body::Notation { notation } if notation.values.first().map(String::as_str) == Some("cue")));
        if chords.notes.is_empty() {
            return ItemPreview::Notes(notes);
        }
        return ItemPreview::Score(std::sync::Arc::new(ScorePreview::of(
            &chords,
            (item.position, item.length),
            &project.tempo,
            track,
            notes,
        )));
    }
    // No notes and nothing written at a place (an instrument's cues are words): its bars.
    if midi.notes.is_empty()
        && !midi
            .events
            .values()
            .any(|event| matches!(event.body, midi_item::Body::Notation { .. }))
    {
        return ItemPreview::Notes(notes);
    }
    ItemPreview::Score(std::sync::Arc::new(ScorePreview::of(
        midi,
        (item.position, item.length),
        &project.tempo,
        track,
        notes,
    )))
}

/// The tracks whose lanes are drawn: those the view shows lanes for (old
/// Studio's `show_lanes`, toggled from a track's head), each with a lane.
pub fn lanes_shown(project: &ProjectState, view: &timeline::View) -> Vec<track::TrackId> {
    view.lanes_shown
        .iter()
        .copied()
        .filter(|track| !folds::stack(project, &view.folded, *track).lanes().is_empty())
        .collect()
}

/// What [`items`] and [`note_previews`] make of each item's fields (its
/// name, its media, its key, its notes), kept while the item's fields are
/// the ones it was made from (shared, not written since): an edit to one
/// item of 25,000 reads that one item's fields again, not all of them.
#[derive(Default)]
pub struct ItemsMemo {
    previous: Option<item::Items>,
    /// Every item's row with none picked, as last asked for, and the take
    /// lanes its take markers were placed by.
    rows: Vec<ItemRow>,
    rows_lanes: project::lanes::Compings,
    /// Each row's own gain, in dB ([`ItemsMemo::gains_db`]).
    gains: Vec<Option<f64>>,
    /// The items with notes, the lighting items and the song's charts: what
    /// few items a view looks for, kept so it needn't look at every one.
    noted: std::collections::BTreeSet<ItemId>,
    lit: std::collections::BTreeSet<ItemId>,
    charts: std::collections::BTreeSet<ItemId>,
    /// The shut folders' lanes.
    folds: folds::Folds,
    #[cfg(test)]
    visited: usize,
    scores: HashMap<ItemId, Engraved>,
    score_tempo: Option<tempo_map::TempoMap>,
    kept: rustc_hash::FxHashMap<ItemId, Memo>,
    /// The show's cue lists' key, as the kept lighting items were named by:
    /// named again when a cue is renamed.
    lists: u64,
    /// Each track's key, made once.
    tracks: rustc_hash::FxHashMap<track::TrackId, std::sync::Arc<str>>,
    /// The tracks' Signal fx states' key, and the profiles read from them:
    /// a patch renamed or recoloured names its items again.
    rig_states: u64,
    rigs: Rigs,
    /// The serial the next memo made gets.
    next: u64,
    /// Each item's serial by its key, kept up to date as memos are made:
    /// shared with whoever has the last, copied only when one changes.
    serials: std::sync::Arc<HashMap<std::sync::Arc<str>, u64>>,
    /// The fixtures, the patch and the show last seen (the rest of the
    /// project left out), and their key.
    lighting: Option<(ProjectState, u64)>,
}

/// The staff depends on the content, placement, track name and tempo.
/// Keep the expensive engraving only, never another copy of the song.
struct Engraved {
    serial: u64,
    start: f64,
    length: f64,
    track: String,
    score: std::sync::Arc<ScorePreview>,
}

/// What one item's fields made.
struct Memo {
    custom_name: String,
    data: item::KindData,
    kind: std::sync::Arc<str>,
    name: std::sync::Arc<str>,
    guid: std::sync::Arc<str>,
    /// Whether it's the song's chord chart.
    chart: bool,
    media: Option<media::MediaId>,
    /// An audio item's own gain.
    gain: Option<f64>,
    /// A MIDI item's notes in ticks: start, length, pitch.
    notes: Option<std::rc::Rc<Vec<(i64, i64, u8)>>>,
    /// A MIDI item's content, decoded once.
    midi: Option<std::rc::Rc<midi_item::MidiItem>>,
    /// Which making of the item's fields this is: the same while they are.
    serial: u64,
    /// Its own colour, when its kind gives one (a patch change: its patch's).
    colour: Option<u32>,
    /// Its take's rating, as its name was made with.
    rating: Option<item::Rating>,
}

impl Memo {
    fn of(item: &item::Item, serial: u64, show: &show::ShowDocument, rigs: &Rigs) -> Memo {
        let patch = patch_look(item, rigs);
        let audio = (item.kind == audio_item::KIND)
            .then(|| audio_item::AudioItem::from_data(&item.data))
            .flatten();
        let midi = (item.kind == midi_item::KIND)
            .then(|| midi_item::MidiItem::from_data(&item.data))
            .flatten()
            .map(std::rc::Rc::new);
        let notes = midi
            .as_ref()
            .map(|midi| std::rc::Rc::new(midi.notes.values().map(|note| (note.start, note.length, note.pitch)).collect()));
        Memo {
            data: item.data.clone(),
            kind: item.kind.as_str().into(),
            name: starred(
                item,
                patch
                    .as_ref()
                    .filter(|_| item.name.is_empty())
                    .map_or_else(|| item_name_in(item, show), |(name, _)| name.clone()),
            )
            .into(),
            custom_name: item.name.clone(),
            rating: rating_of(item),
            guid: item_guid(item.id).into(),
            colour: patch.and_then(|(_, colour)| colour),
            chart: midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart),
            gain: audio.as_ref().map(|audio| audio.gain),
            media: audio.map(|audio| audio.source),
            notes,
            midi,
            serial,
        }
    }
}

impl ItemsMemo {
    /// The memo of each of `project`'s items, made again for those whose
    /// fields changed; the rest of what was kept let go. Gives the items
    /// changed since the last look, or none when any of them may have.
    fn update(&mut self, project: &ProjectState) -> Option<Vec<ItemId>> {
        // In place: an item's memo made again only when its fields changed,
        // and the memos of items gone let go (none, mostly: then nothing's
        // looked for).
        let items = project.items.all();
        // A lighting item is named by the cues it plays: their names changed,
        // its memo is made again.
        let lists = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", project.show.lists).hash(&mut hasher);
            hasher.finish()
        };
        if lists != self.lists {
            self.previous = None;
            self.lists = lists;
            self.kept.retain(|_, memo| *memo.kind != *lighting_item::KIND);
        }
        // A patch change item is named by its rig's patch: a rig's profile
        // changed (a patch renamed, recoloured), its memo is made again.
        let rig_states = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for owned in project.effects.chains() {
                for block in owned.chain.lanes.iter().flat_map(|lane| &lane.blocks) {
                    if matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == "rig") {
                        block.state.hash(&mut hasher);
                    }
                }
            }
            hasher.finish()
        };
        if rig_states != self.rig_states || self.rigs.programs != project.note_maps {
            self.previous = None;
            self.rig_states = rig_states;
            self.rigs = rigs(project);
            self.kept.retain(|_, memo| *memo.kind != *patch_change::KIND);
        }
        let delta = self.previous.as_ref().map(|old| project.items.changed_since(old).into_owned());
        if let Some(ids) = &delta {
            for &id in ids.iter() {
                if project.items.get(id).is_none()
                    && let Some(old) = self.kept.remove(&id)
                {
                    std::sync::Arc::make_mut(&mut self.serials).remove(&old.guid);
                    self.scores.remove(&id);
                    for few in [&mut self.noted, &mut self.lit, &mut self.charts] {
                        few.remove(&id);
                    }
                }
            }
        }
        let show = &project.show;
        let rigs = &self.rigs;
        let full = items.iter().take(if delta.is_none() { items.len() } else { 0 });
        let touched = delta.as_deref().unwrap_or_default().iter().filter_map(|id| project.items.get(*id));
        #[cfg(test)]
        {
            self.visited = 0;
        }
        for item in full.chain(touched) {
            #[cfg(test)]
            {
                self.visited += 1;
            }
            let made = match self.kept.get_mut(&item.id) {
                Some(memo)
                    if memo.data.shares(&item.data)
                        && *memo.kind == *item.kind
                        && memo.rating == rating_of(item)
                        && memo.custom_name == item.name =>
                {
                    continue;
                }
                Some(memo) => {
                    self.next += 1;
                    *memo = Memo::of(item, self.next, show, rigs);
                    memo
                }
                None => {
                    self.next += 1;
                    self.kept.entry(item.id).or_insert(Memo::of(item, self.next, show, rigs))
                }
            };
            std::sync::Arc::make_mut(&mut self.serials).insert(made.guid.clone(), made.serial);
            for (few, is_one) in [
                (&mut self.noted, made.notes.is_some()),
                (&mut self.lit, *made.kind == *lighting_item::KIND),
                (&mut self.charts, made.chart),
            ] {
                if is_one {
                    few.insert(item.id);
                } else {
                    few.remove(&item.id);
                }
            }
        }
        self.previous = Some(project.items.clone());
        if self.kept.len() != items.len() {
            let here: rustc_hash::FxHashSet<ItemId> = items.iter().map(|item| item.id).collect();
            self.kept.retain(|id, _| here.contains(id));
            for few in [&mut self.noted, &mut self.lit, &mut self.charts] {
                few.retain(|id| here.contains(id));
            }
            let kept: std::collections::HashSet<&str> = self.kept.values().map(|memo| &*memo.guid).collect();
            std::sync::Arc::make_mut(&mut self.serials).retain(|guid, _| kept.contains(&**guid));
        }
        delta
    }

    /// An item's name, as its row has it (call after [`ItemsMemo::items`]).
    #[must_use]
    pub fn name_of(&self, id: ItemId) -> Option<std::sync::Arc<str>> {
        self.kept.get(&id).map(|memo| memo.name.clone())
    }

    /// The gain shown to other editors, from the same decoded data as
    /// the row. A move changes the position without changing the sound.
    #[must_use]
    pub fn gain_db(&self, id: ItemId) -> Option<f64> {
        self.kept.get(&id)?.gain.map(drag::gain::to_db)
    }

    /// [`ItemsMemo::gain_db`] of every item, in the rows' order (call after
    /// [`ItemsMemo::items`]).
    #[must_use]
    pub fn gains_db(&self) -> &[Option<f64>] {
        &self.gains
    }

    /// [`items`], each item's fields read only when they changed.
    pub fn items(&mut self, project: &ProjectState, timeline: Option<&Timeline>) -> Vec<ItemRow> {
        let changed = self.update(project);
        // In id order, as the items are: the changed ones put in place. One
        // added or removed, or any take lane changed, makes them all again.
        let held = std::mem::take(&mut self.rows);
        let in_place = |rows: &[ItemRow], id: ItemId| rows.binary_search_by_key(&id, |row| row.id).ok();
        self.rows = match changed {
            Some(ids)
                if held.len() == project.items.all().len()
                    && self.rows_lanes == project.compings
                    && ids
                        .iter()
                        .all(|id| project.items.get(*id).is_some() && in_place(&held, *id).is_some()) =>
            {
                let mut rows = held;
                for item in ids.iter().filter_map(|id| project.items.get(*id)) {
                    if let Some(at) = in_place(&rows, item.id) {
                        rows[at] = self.row(project, item);
                        self.gains[at] = self.gain_db(item.id);
                    }
                }
                rows
            }
            _ => {
                self.rows_lanes = project.compings.clone();
                self.gains = project.items.all().iter().map(|item| self.gain_db(item.id)).collect();
                project.items.all().iter().map(|item| self.row(project, item)).collect()
            }
        };
        let mut rows = self.rows.clone();
        let picked = picked(timeline);
        if !picked.is_empty() {
            for row in &mut rows {
                row.selected = picked.contains(&row.id);
            }
        }
        rows
    }

    /// One item's row, not picked.
    fn row(&mut self, project: &ProjectState, item: &item::Item) -> ItemRow {
        let (memo, tracks) = (&self.kept[&item.id], &mut self.tracks);
        let track_guid = tracks
            .entry(item.track)
            .or_insert_with(|| mixer_view_model::guid_of(item.track.into()).into())
            .clone();
        ItemRow {
            id: item.id,
            guid: memo.guid.clone(),
            track_guid,
            position: Seconds(item.position),
            length: Seconds(item.length),
            locked: item.locked,
            label: Some(clip_label(item, item.locked, &memo.name)),
            name: memo.name.clone(),
            muted: item.muted,
            selected: false,
            color: item.color.or(memo.colour),
            kind: memo.kind.clone(),
            media: memo.media.clone(),
            offset: Seconds(item.offset),
            rate: item.rate,
            warp: warp_of(item),
            looped: item.loop_source,
            take_marks: take_marks::shown(project, item),
            fade_in: item.fade_in.seconds,
            fade_out: item.fade_out.seconds,
            level: level::Level::of(item, memo.gain),
            lane: item.lane,
        }
    }

    /// The shut folders' lanes ([`folds::spans`], [`folds::rows`]), each made
    /// again only when something in it changed.
    pub fn folded(&mut self, project: &ProjectState, shut: &[TrackId]) -> (Vec<folds::Span>, Vec<ItemRow>) {
        self.folds.of(project, shut)
    }

    /// Each shut folder's serial: the same while nothing in it changed
    /// (call after [`ItemsMemo::folded`]).
    #[must_use]
    pub fn folder_serials(&self) -> rustc_hash::FxHashMap<TrackId, u64> {
        self.folds.serials()
    }

    /// The track whose take lanes `track`'s row shows (call after
    /// [`ItemsMemo::folded`]).
    #[must_use]
    pub fn lanes_from(&self, track: TrackId) -> TrackId {
        self.folds.source(track)
    }

    /// The song's chord chart's item, if it has one (each item's role read
    /// only when its fields changed: call after [`ItemsMemo::items`]).
    #[must_use]
    pub fn chart_item<'a>(&self, project: &'a ProjectState) -> Option<&'a item::Item> {
        self.charts.iter().find_map(|id| project.items.get(*id))
    }

    /// [`light_previews`] (call after [`ItemsMemo::items`]).
    #[must_use]
    pub fn light_previews(&self, project: &ProjectState) -> HashMap<String, ItemPreview> {
        light_previews_of(project, self.lit.iter().filter_map(|id| project.items.get(*id)))
    }

    /// A key of the project's fixtures, patch and show (what lighting items'
    /// pictures are drawn from besides the items): compared with the last
    /// seen (about 11 µs on Out of the Black), worked out again only when
    /// one changed (about 0.4 ms).
    pub fn lighting_parts(&mut self, project: &ProjectState) -> u64 {
        if let Some((seen, key)) = &self.lighting
            && seen.fixtures == project.fixtures
            && seen.patch == project.patch
            && seen.show == project.show
        {
            return *key;
        }
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}{:?}{:?}", project.fixtures, project.patch, project.show).hash(&mut hasher);
        let key = hasher.finish();
        let seen = ProjectState {
            fixtures: project.fixtures.clone(),
            patch: project.patch.clone(),
            show: project.show.clone(),
            ..ProjectState::default()
        };
        self.lighting = Some((seen, key));
        key
    }

    /// Each item's serial, by its key: the same while its fields are (what
    /// a view keeps what it drew of an item by, past what its row says).
    #[must_use]
    pub fn serials(&self) -> std::sync::Arc<HashMap<std::sync::Arc<str>, u64>> {
        self.serials.clone()
    }

    /// [`note_previews`], each MIDI item's notes decoded only when they
    /// changed (call after [`ItemsMemo::items`], which reads them).
    pub fn note_previews(&mut self, project: &ProjectState) -> HashMap<std::sync::Arc<str>, ItemPreview> {
        if self.score_tempo.as_ref() != Some(&project.tempo) {
            self.scores.clear();
            self.score_tempo = Some(project.tempo.clone());
        }
        self.scores
            .retain(|id, old| self.kept.get(id).is_some_and(|memo| memo.serial == old.serial));
        self.noted
            .iter()
            .filter_map(|id| {
                let item = project.items.get(*id)?;
                let memo = self.kept.get(&item.id)?;
                let notes = memo.notes.as_ref()?;
                let track = project.tracks.get(item.track).map_or("", |t| t.name.as_str());
                if let Some(old) = self.scores.get(&item.id)
                    && old.start == item.position
                    && old.length == item.length
                    && old.track == track
                {
                    return Some((memo.guid.clone(), ItemPreview::Score(old.score.clone())));
                }
                let seconds_a_tick =
                    60.0 / project.tempo.tempo_at(time::Seconds(item.position)).max(1.0) / midi_item::TICKS_PER_QUARTER as f64;
                let notes = notes
                    .iter()
                    .map(|(start, length, pitch)| NotePreview {
                        pitch: *pitch,
                        start: (*start as f64 * seconds_a_tick) as f32,
                        length: (*length as f64 * seconds_a_tick) as f32,
                    })
                    .filter(|note| f64::from(note.start) < item.length)
                    .collect();
                let midi = memo.midi.as_ref()?;
                let made = preview(project, item, midi, notes);
                if let ItemPreview::Score(score) = &made {
                    self.scores.insert(
                        item.id,
                        Engraved {
                            serial: memo.serial,
                            start: item.position,
                            length: item.length,
                            track: track.to_owned(),
                            score: score.clone(),
                        },
                    );
                }
                Some((memo.guid.clone(), made))
            })
            .collect()
    }
}

#[cfg(test)]
mod memo_tests {
    use super::*;

    fn midi(notes: &[(i64, u8)]) -> item::KindData {
        let mut content = midi_item::MidiItem::new();
        content.length = 3840;
        for (n, (start, pitch)) in notes.iter().enumerate() {
            content
                .notes
                .insert(midi_item::NoteId(n as u64 + 1), midi_item::Note::new(*start, 240, *pitch, 100));
        }
        content.write_into(&item::KindData::new())
    }

    #[test]
    fn the_memo_makes_what_a_fresh_read_makes_and_reads_only_the_items_that_changed() {
        let track = track::TrackId(1);
        let piano = item::Item {
            data: midi(&[(0, 60), (480, 64)]),
            ..item::Item::new(ItemId(1), track, midi_item::KIND, 0.0, 4.0)
        };
        let other = item::Item {
            data: midi(&[(0, 48)]),
            ..item::Item::new(ItemId(2), track, midi_item::KIND, 4.0, 4.0)
        };
        let project = ProjectState::from_parts([track::Track::new(track, "Keys")], [piano, other]);
        let mut memo = ItemsMemo::default();
        assert_eq!(memo.items(&project, None), items(&project, None));
        let keyed = |previews: HashMap<std::sync::Arc<str>, ItemPreview>| {
            previews
                .into_iter()
                .map(|(key, preview)| (key.to_string(), preview))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(keyed(memo.note_previews(&project)), note_previews(&project));
        let staff = memo.scores[&ItemId(2)].score.clone();
        let untouched = memo.kept[&ItemId(2)].notes.clone().expect("notes");
        // One item's notes written: that one read again, the other kept.
        let mut edited = project
            .apply(&project::ProjectAction::Item(item::ItemAction::SetItemData {
                id: ItemId(1),
                data: midi(&[(0, 72)]),
            }))
            .expect("applies");
        edited.items.publish_changes(&project.items, vec![ItemId(1)]);
        assert_eq!(memo.items(&edited, None), items(&edited, None));
        assert_eq!(memo.visited, 1);
        assert_eq!(memo.items(&edited, None), items(&edited, None));
        assert_eq!(memo.visited, 0);
        assert_eq!(
            keyed(memo.note_previews(&edited)),
            note_previews(&edited),
            "the written notes, as a fresh read has them"
        );
        assert!(std::sync::Arc::ptr_eq(&staff, &memo.scores[&ItemId(2)].score));
        let mut moved = edited.clone();
        moved.items.update_one(ItemId(2), |old| {
            Some(item::Item {
                position: 8.,
                ..old.clone()
            })
        });
        assert_eq!(memo.items(&moved, None), items(&moved, None));
        assert_eq!(keyed(memo.note_previews(&moved)), note_previews(&moved));
        assert!(!std::sync::Arc::ptr_eq(&staff, &memo.scores[&ItemId(2)].score));
        assert!(
            std::rc::Rc::ptr_eq(&untouched, memo.kept[&ItemId(2)].notes.as_ref().expect("notes")),
            "the item not written wasn't read again"
        );
    }
}

fn is_mute(address: &Address) -> bool {
    use parameters::{Holder, ParameterId, strip};
    matches!(
        address.holder,
        Holder::Track(_) | Holder::Master | Holder::Send(_) | Holder::Item(_)
    ) && matches!(&address.parameter,ParameterId::Name(name) if name==strip::MUTE)
}

#[test]
fn master_mute_has_two_positions() {
    let address = envelope::mute_address(mixer::StripId::MASTER);
    for (height, expected) in [(0.2, 0.), (0.5, 0.), (0.6, 1.)] {
        assert_eq!(value_at_lane(&address, height), expected);
        assert_eq!(lane_value(&address, height), expected);
    }
}

pub use song_structure::contents;
