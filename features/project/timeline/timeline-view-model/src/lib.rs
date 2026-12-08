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
//! media's peaks: [`waveform`]; [`ItemPreview`] is never made),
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

pub mod bindings;
pub mod commands;
pub mod drag;
pub mod editing_ui;
pub mod envelope;
pub mod folds;
pub mod gesture;
pub mod hits;
pub mod people;
pub mod song_lanes;
pub mod templates;
pub mod tools;
pub mod waveform;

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
    pub label: Option<std::sync::Arc<str>>,
    pub muted: bool,
    /// Picked in this person's presence.
    pub selected: bool,
    /// **Unavailable**: items have no colour yet. Always `None`.
    pub color: Option<u32>,
    /// Which kind it is: `audio`, `midi`, `cue`.
    pub kind: std::sync::Arc<str>,
    /// An audio item's media, and where in it the item starts and how fast
    /// it plays it: what its waveform is drawn from ([`waveform`]).
    pub media: Option<media::MediaId>,
    pub offset: Seconds,
    pub rate: f64,
    /// Its fades' lengths, seconds: drawn as shaded corners with a handle
    /// where each ends (an overlap's crossfade is the two drawn together).
    pub fade_in: f64,
    pub fade_out: f64,
    /// The take lane it's on, when its track has lanes: drawn in that
    /// lane's band when they're shown, and only when it plays when not.
    pub lane: Option<comping::LaneId>,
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
    Lights(LightPreview),
}

/// A lighting item's inner timeline as its box draws it.
#[derive(Clone, PartialEq, Debug)]
pub struct LightPreview {
    /// Its lanes' names, top to bottom.
    pub lanes: Vec<String>,
    pub clips: Vec<LightClip>,
}

/// One clip of a lighting item: what it plays, by name, in its cue's
/// colour, on its lane, with its fades; in seconds from the item's start.
#[derive(Clone, PartialEq, Debug)]
pub struct LightClip {
    pub lane: usize,
    pub start: f32,
    pub length: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub name: String,
    /// The cue's colour in its list (CSS), when it has one.
    pub colour: Option<String>,
    pub intensity: f32,
    pub muted: bool,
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
}

/// An envelope in its own lane under its track: old arrangement's
/// `EnvelopeLaneView`.
#[derive(Clone, PartialEq, Debug)]
pub struct EnvelopeLaneView {
    pub id: automation::EnvelopeId,
    pub envelope: EnvelopePreview,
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

/// [`item_name`] with the show at hand: a lighting item playing a cue is
/// named by the cue's name.
pub fn item_name_in(item: &item::Item, show: &show::ShowDocument) -> String {
    match audio_item::AudioItem::from_data(&item.data) {
        Some(audio) if item.kind == audio_item::KIND => {
            let file = audio.source.0.rsplit(['/', '\\']).next().unwrap_or(&audio.source.0);
            file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned()
        }
        _ if item.kind == lighting_item::KIND => lighting_name(item, show),
        _ => item.kind.clone(),
    }
}

/// Each track's loaded Signal profile (its Signal fx's state read as one):
/// what its patch change items are named and coloured by.
pub type Rigs = std::collections::BTreeMap<track::TrackId, signal_performance::Profile>;

/// The Signal profiles `project`'s tracks hold, by track.
#[must_use]
pub fn rigs(project: &ProjectState) -> Rigs {
    project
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
        .collect()
}

/// A patch change item as drawn: the name and colour of the patch its
/// sound resolves to on its track's rig, else its sound in no colour of
/// its own.
#[must_use]
pub fn patch_look(item: &item::Item, rigs: &Rigs) -> Option<(String, Option<u32>)> {
    let change = patch_change::PatchChange::from_data(&item.data).filter(|_| item.kind == patch_change::KIND)?;
    let resolved = rigs
        .get(&item.track)
        .and_then(|profile| patch_change::resolve_in_profile(profile, &change.sound));
    Some(match resolved {
        Some((_, name, colour)) => (name, u32::from_str_radix(colour.trim_start_matches('#'), 16).ok()),
        None => (change.sound, None),
    })
}

/// A lighting item by what it plays: its first clip's scene, cue, look or
/// effect, and how many others it plays (`Chorus · Wash +2`); `Lighting`
/// for one that plays nothing yet.
fn lighting_name(item: &item::Item, show: &show::ShowDocument) -> String {
    use lighting_item::{ClipContent, LightingItem};
    let Some(lights) = LightingItem::from_data(&item.data) else {
        return "Lighting".to_owned();
    };
    let mut clips: Vec<&lighting_item::Clip> = lights.clips.values().collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
    let mut names: Vec<String> = Vec::new();
    for clip in clips {
        let name = match &clip.content {
            ClipContent::Preset { name, .. } => name.clone(),
            ClipContent::Look { look } => look.clone(),
            ClipContent::Effect { effect, .. } => effect.clone(),
            ClipContent::Cue { list, cue } => show
                .cue(*list, *cue)
                .map_or_else(|| format!("cue {}", cue.0), |cue| cue.name.clone()),
            ClipContent::Item { item } => format!("item {}", item.0),
            ClipContent::Press { entry } => entry.clone(),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "Lighting".to_owned(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

/// The show's colours, read once for a frame of faces: what a scene's
/// swatch is coloured by. Its typed palettes first (#868), then the
/// library's colour pool as its JSON has it
/// (`light_colour::Palettes`: `colors` of `name`, `red`, `green`, `blue`;
/// `splits` of `name` and `colors`, each a name or a colour), and the
/// profile's named colours where the pool has none of the name.
struct ShowColours {
    colours: HashMap<String, [f64; 3]>,
    /// Each split's first colour, as its entry has it.
    splits: HashMap<String, serde_json::Value>,
    scenes: HashMap<String, lighting_item::Palettes>,
}

impl ShowColours {
    fn of(show: &show::ShowDocument) -> ShowColours {
        let rgb = |c: &serde_json::Value| Some([c.get("red")?.as_f64()?, c.get("green")?.as_f64()?, c.get("blue")?.as_f64()?]);
        let mut colours = HashMap::new();
        let mut splits = HashMap::new();
        // The show's typed palettes first, as the evaluator lays them (#868):
        // a colour, a split by its first colour's name, and the scheme in
        // use's slots under their own names.
        let mut typed = |name: &str, body: &palette::Body| match body {
            palette::Body::Colour(c) => drop(colours.insert(name.to_owned(), [f64::from(c.red), f64::from(c.green), f64::from(c.blue)])),
            palette::Body::Split(split) => {
                if let Some(first) = split.colours.first() {
                    splits.insert(name.to_owned(), serde_json::Value::String(first.clone()));
                }
            }
            _ => {}
        };
        for entry in &show.palettes.palettes {
            typed(&entry.name, &entry.body);
        }
        if let Some(scheme) = show.palettes.scheme.as_deref().and_then(|name| show.palettes.scheme_named(name)) {
            for (slot, named) in &scheme.slots {
                if let Some(entry) = show.palettes.get(palette::PaletteKind::Colour, named) {
                    typed(slot, &entry.body);
                }
            }
        }
        if let Some(pool) = show
            .library
            .palettes
            .as_ref()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json.0).ok())
        {
            for colour in pool.get("colors").and_then(serde_json::Value::as_array).into_iter().flatten() {
                if let (Some(name), Some(rgb)) = (colour.get("name").and_then(serde_json::Value::as_str), rgb(colour)) {
                    colours.entry(name.to_owned()).or_insert(rgb);
                }
            }
            for split in pool.get("splits").and_then(serde_json::Value::as_array).into_iter().flatten() {
                if let (Some(name), Some(first)) = (
                    split.get("name").and_then(serde_json::Value::as_str),
                    split.get("colors").and_then(|c| c.get(0)),
                ) {
                    splits.entry(name.to_owned()).or_insert_with(|| first.clone());
                }
            }
        }
        for json in &show.library.colours {
            if let Ok(colour) = serde_json::from_str::<serde_json::Value>(&json.0)
                && let (Some(name), Some(rgb)) = (colour.get("name").and_then(serde_json::Value::as_str), rgb(&colour))
            {
                colours.entry(name.to_owned()).or_insert(rgb);
            }
        }
        let scenes = show
            .library
            .scenes
            .iter()
            .filter_map(|(name, json)| Some((name.clone(), serde_json::from_str(&json.0).ok()?)))
            .collect();
        ShowColours { colours, splits, scenes }
    }

    /// A set clip's palettes: its own, or the library scene it names.
    fn set<'a>(&'a self, name: &str, own: &'a lighting_item::Palettes) -> Option<&'a lighting_item::Palettes> {
        if own.is_empty() { self.scenes.get(name) } else { Some(own) }
    }

    /// A colour or split by name as CSS: a split by its first colour.
    fn css(&self, name: &str) -> Option<String> {
        let rgb = self.colours.get(name).copied().or_else(|| {
            let first = self.splits.get(name)?;
            match first {
                serde_json::Value::String(named) => self.colours.get(named).copied(),
                inline => Some([
                    inline.get("red")?.as_f64()?,
                    inline.get("green")?.as_f64()?,
                    inline.get("blue")?.as_f64()?,
                ]),
            }
        })?;
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Some(format!("#{:02x}{:02x}{:02x}", byte(rgb[0]), byte(rgb[1]), byte(rgb[2])))
    }
}

/// Each lighting item's clips, by the item's key: what its box draws, its
/// clips' beats turned into seconds on the song's tempo map (so they move
/// with the music), each named by what it plays (a cue by its name and in
/// its colour).
pub fn light_previews(project: &ProjectState) -> HashMap<String, ItemPreview> {
    use lighting_item::{ClipContent, LightingItem, PresetKind};
    let colours = ShowColours::of(&project.show);
    project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .filter_map(|item| {
            let lights = LightingItem::from_data(&item.data)?;
            // Where the content starts and how fast it runs, as playback
            // has them (`LightingItem::visit`): a start trimmed, a slip, the
            // second half of a split or a rate change moves the clips here
            // as it moves what plays.
            let origin = project.tempo.beats_at(time::Seconds(item.position - item.offset)).0;
            let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
            let seconds = |beats: f64| (project.tempo.seconds_at(time::Beats(origin + beats / rate)).0 - item.position) as f32;
            let lanes: Vec<String> = lights.lanes.iter().map(|lane| lane.name.clone()).collect();
            let clips = lights
                .clips
                .values()
                .filter_map(|clip| {
                    let lane = lights.lanes.iter().position(|lane| lane.id == clip.lane)?;
                    // A scene's level dims its swatch as it dims the stage.
                    let mut level = 1.0_f64;
                    let (name, colour) = match &clip.content {
                        ClipContent::Cue { list, cue } => match project.show.cue(*list, *cue) {
                            Some(found) => (
                                found.name.clone(),
                                found.appearance.as_ref().map(|a| a.color.clone()).filter(|c| !c.is_empty()),
                            ),
                            None => (format!("cue {} (gone)", cue.0), None),
                        },
                        ClipContent::Look { look } => (look.clone(), None),
                        ClipContent::Effect { effect, .. } => (effect.clone(), None),
                        ClipContent::Preset {
                            kind: PresetKind::Set,
                            name,
                            palettes,
                        } => {
                            let set = colours.set(name, palettes);
                            level = set.and_then(|set| set.level).unwrap_or(1.0);
                            (
                                name.clone(),
                                set.and_then(|set| set.colour.as_deref()).and_then(|colour| colours.css(colour)),
                            )
                        }
                        ClipContent::Preset {
                            kind: PresetKind::Colour,
                            name,
                            ..
                        } => (name.clone(), colours.css(name)),
                        ClipContent::Preset { name, .. } => (name.clone(), None),
                        ClipContent::Item { item } => (format!("item {}", item.0), None),
                        ClipContent::Press { entry } => (entry.clone(), colours.css(entry)),
                    };
                    let start = seconds(clip.start);
                    Some(LightClip {
                        lane,
                        start,
                        length: seconds(clip.start + clip.length) - start,
                        fade_in: seconds(clip.start + clip.fade_in) - start,
                        fade_out: seconds(clip.start + clip.length) - seconds(clip.start + clip.length - clip.fade_out),
                        name,
                        colour,
                        intensity: (clip.intensity * level) as f32,
                        muted: clip.muted,
                    })
                })
                // What the item's box shows: clips trimmed away aren't drawn.
                .filter(|clip| f64::from(clip.start) < item.length && clip.start + clip.length > 0.0)
                .collect();
            Some((item_guid(item.id), ItemPreview::Lights(LightPreview { lanes, clips })))
        })
        .collect()
}

/// Every item's box, in the project's order, selection from the timeline.
pub fn items(project: &ProjectState, timeline: Option<&Timeline>) -> Vec<ItemRow> {
    let rigs = rigs(project);
    project
        .items
        .all()
        .iter()
        .map(|item| {
            let patch = patch_look(item, &rigs);
            let colour = patch.as_ref().and_then(|(_, colour)| *colour);
            let name: std::sync::Arc<str> = patch.map_or_else(|| item_name_in(item, &project.show), |(name, _)| name).into();
            ItemRow {
                id: item.id,
                guid: item_guid(item.id).into(),
                track_guid: mixer_view_model::guid_of(item.track.into()).into(),
                position: Seconds(item.position),
                length: Seconds(item.length),
                label: Some(name.clone()),
                name,
                muted: item.muted,
                selected: timeline.is_some_and(|timeline| timeline.presence.items.contains(&item.id)),
                color: colour,
                kind: item.kind.as_str().into(),
                media: audio_item::AudioItem::from_data(&item.data)
                    .filter(|_| item.kind == audio_item::KIND)
                    .map(|audio| audio.source),
                offset: Seconds(item.offset),
                rate: item.rate,
                fade_in: item.fade_in.seconds,
                fade_out: item.fade_out.seconds,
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

/// What an envelope is called on its lane.
pub fn envelope_name(project: &ProjectState, address: &Address) -> String {
    let Some(target) = Target::from_address(address) else {
        return alloc_name(address);
    };
    match &target {
        Target::Volume(_) | Target::MasterVolume => "Volume".to_owned(),
        Target::VolumePreFx(_) => "Volume (Pre-FX)".to_owned(),
        Target::Pan(_) | Target::MasterPan => "Pan".to_owned(),
        Target::PanPreFx(_) => "Pan (Pre-FX)".to_owned(),
        Target::Width(_) => "Width".to_owned(),
        Target::WidthPreFx(_) => "Width (Pre-FX)".to_owned(),
        Target::Mute(_) => "Mute".to_owned(),
        Target::SendVolume(_) => "Send Volume".to_owned(),
        Target::SendPan(_) => "Send Pan".to_owned(),
        Target::SendMute(_) => "Send Mute".to_owned(),
        Target::ItemVolume(_) => "Item Volume".to_owned(),
        Target::ItemPan(_) => "Item Pan".to_owned(),
        Target::ItemMute(_) => "Item Mute".to_owned(),
        Target::ItemPitch(_) => "Item Pitch".to_owned(),
        Target::TakeVolume { .. } => "Take Volume".to_owned(),
        Target::Parameter { slot, index } => match project.effects.block(slot.0) {
            Some((_, _, block)) => format!("{} / {}", block.name, index + 1),
            None => format!("Parameter {}", index + 1),
        },
        Target::Other { name, .. } => name.clone(),
    }
}

/// Where `value` sits in the lane, 0 at the bottom and 1 at the top: a
/// volume on the fader's taper (as REAPER draws a volume envelope), any
/// other over its range.
pub fn lane_value(address: &Address, value: f64) -> f64 {
    let Some(target) = Target::from_address(address) else {
        return value.clamp(0.0, 1.0);
    };
    match &target {
        Target::Volume(_)
        | Target::VolumePreFx(_)
        | Target::SendVolume(_)
        | Target::ItemVolume(_)
        | Target::TakeVolume { .. }
        | Target::MasterVolume => mixer_view_model::fader::position(value),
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
            .map(|point| (point.at as f32, lane_value(&envelope.target, point.value) as f32))
            .collect(),
    }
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
            let mut points: Vec<(f32, f32)> = played
                .iter()
                .filter(|point| point.at >= item.at && point.at <= end)
                .map(|point| (point.at as f32, lane_value(&envelope.target, point.value) as f32))
                .collect();
            for at in [item.at, end] {
                if !points.iter().any(|(t, _)| f64::from(*t) == at) {
                    let value = curve::value_at(&played, at).unwrap_or_else(|| automation::neutral(&envelope.target));
                    points.push((at as f32, lane_value(&envelope.target, value) as f32));
                }
            }
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            AutomationItemView {
                name: format!("Pool {}", item.pool.0),
                start: item.at as f32,
                length: item.length as f32,
                pooled: items.items().iter().filter(|other| other.pool == item.pool).count() > 1,
                points,
            }
        })
        .collect()
}

/// Each track's envelopes shown in their own lanes, by the track's key:
/// what the arrangement interleaves under each track.
pub fn envelope_lanes(project: &ProjectState) -> HashMap<String, Vec<EnvelopeLaneView>> {
    let mut lanes: HashMap<String, Vec<EnvelopeLaneView>> = HashMap::new();
    for envelope in project.automation.envelopes().iter().filter(|envelope| envelope.visible) {
        let track = match Target::from_address(&envelope.target) {
            Some(Target::Parameter { slot, .. }) => match project.effects.block(slot.0) {
                Some((effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track), ..)) => Some(track),
                _ => None,
            },
            _ => automation::track_of(&envelope.target),
        };
        let Some(track) = track else { continue };
        lanes
            .entry(mixer_view_model::guid_of(track.into()))
            .or_default()
            .push(EnvelopeLaneView {
                id: envelope.id,
                envelope: envelope_preview(project, envelope),
                height: envelope.height.map_or(ENVELOPE_LANE_MIN_H, |height| height as f32),
                automation_items: automation_item_views(project, envelope),
            });
    }
    lanes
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
}

impl From<mixer_view_model::Edit> for Edit {
    fn from(edit: mixer_view_model::Edit) -> Edit {
        match edit {
            mixer_view_model::Edit::Project(action) => Edit::Project(action),
            mixer_view_model::Edit::Timeline(action) => Edit::Timeline(action),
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
}

impl From<mixer_view_model::Refusal> for Refusal {
    fn from(refusal: mixer_view_model::Refusal) -> Refusal {
        match refusal {
            mixer_view_model::Refusal::Project(error) => Refusal::Project(error),
            mixer_view_model::Refusal::Timeline(error) => Refusal::Timeline(error),
        }
    }
}

/// A refusal of a mixer edit, as the mixer's controls report it. A mixer
/// edit is the project's or the timeline's, never the transport's.
pub fn mixer_refusal(refusal: Refusal) -> mixer_view_model::Refusal {
    match refusal {
        Refusal::Project(error) => mixer_view_model::Refusal::Project(error),
        Refusal::Timeline(error) => mixer_view_model::Refusal::Timeline(error),
        Refusal::Transport(error) => unreachable!("a mixer edit is never the transport's, yet it was refused: {error}"),
        Refusal::NoEngine => unreachable!("a mixer edit is never asked of the engine"),
    }
}

#[cfg(test)]
mod tests;

/// A lane's name for a parameter no `Target` names: its holder and parameter.
fn alloc_name(address: &Address) -> String {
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
    let lane = lane.clamp(0.0, 1.0);
    let Some(target) = Target::from_address(address) else { return lane };
    match &target {
        Target::Volume(_)
        | Target::VolumePreFx(_)
        | Target::SendVolume(_)
        | Target::ItemVolume(_)
        | Target::TakeVolume { .. }
        | Target::MasterVolume => mixer_view_model::fader::gain(lane),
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
        .filter(|track| !project.comping(project::lanes::Owner::Track(*track)).lanes().is_empty())
        .collect()
}

/// What [`items`] and [`note_previews`] make of each item's fields (its
/// name, its media, its key, its notes), kept while the item's fields are
/// the ones it was made from (shared, not written since): an edit to one
/// item of 25,000 reads that one item's fields again, not all of them.
#[derive(Default)]
pub struct ItemsMemo {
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

/// What one item's fields made.
struct Memo {
    data: item::KindData,
    kind: std::sync::Arc<str>,
    name: std::sync::Arc<str>,
    guid: std::sync::Arc<str>,
    /// Whether it's the song's chord chart.
    chart: bool,
    media: Option<media::MediaId>,
    /// A MIDI item's notes in ticks: start, length, pitch.
    notes: Option<std::rc::Rc<Vec<(i64, i64, u8)>>>,
    /// A MIDI item's content, decoded once.
    midi: Option<std::rc::Rc<midi_item::MidiItem>>,
    /// Which making of the item's fields this is: the same while they are.
    serial: u64,
    /// Its own colour, when its kind gives one (a patch change: its patch's).
    colour: Option<u32>,
}

impl Memo {
    fn of(item: &item::Item, serial: u64, show: &show::ShowDocument, rigs: &Rigs) -> Memo {
        let patch = patch_look(item, rigs);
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
            name: patch
                .as_ref()
                .map_or_else(|| item_name_in(item, show), |(name, _)| name.clone())
                .into(),
            guid: item_guid(item.id).into(),
            colour: patch.and_then(|(_, colour)| colour),
            chart: midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart),
            media: audio_item::AudioItem::from_data(&item.data)
                .filter(|_| item.kind == audio_item::KIND)
                .map(|audio| audio.source),
            notes,
            midi,
            serial,
        }
    }
}

impl ItemsMemo {
    /// The memo of each of `project`'s items, made again for those whose
    /// fields changed; the rest of what was kept let go.
    fn update(&mut self, project: &ProjectState) {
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
        if rig_states != self.rig_states {
            self.rig_states = rig_states;
            self.rigs = rigs(project);
            self.kept.retain(|_, memo| *memo.kind != *patch_change::KIND);
        }
        let show = &project.show;
        let rigs = &self.rigs;
        for item in items {
            let made = match self.kept.get_mut(&item.id) {
                Some(memo) if memo.data.shares(&item.data) && *memo.kind == *item.kind => continue,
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
        }
        if self.kept.len() != items.len() {
            let here: rustc_hash::FxHashSet<ItemId> = items.iter().map(|item| item.id).collect();
            self.kept.retain(|id, _| here.contains(id));
            let kept: std::collections::HashSet<&str> = self.kept.values().map(|memo| &*memo.guid).collect();
            std::sync::Arc::make_mut(&mut self.serials).retain(|guid, _| kept.contains(&**guid));
        }
    }

    /// An item's name, as its row has it (call after [`ItemsMemo::items`]).
    #[must_use]
    pub fn name_of(&self, id: ItemId) -> Option<std::sync::Arc<str>> {
        self.kept.get(&id).map(|memo| memo.name.clone())
    }

    /// [`items`], each item's fields read only when they changed.
    pub fn items(&mut self, project: &ProjectState, timeline: Option<&Timeline>) -> Vec<ItemRow> {
        self.update(project);
        let (kept, tracks) = (&self.kept, &mut self.tracks);
        project
            .items
            .all()
            .iter()
            .map(|item| {
                let memo = &kept[&item.id];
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
                    label: Some(memo.name.clone()),
                    name: memo.name.clone(),
                    muted: item.muted,
                    selected: timeline.is_some_and(|timeline| timeline.presence.items.contains(&item.id)),
                    color: memo.colour,
                    kind: memo.kind.clone(),
                    media: memo.media.clone(),
                    offset: Seconds(item.offset),
                    rate: item.rate,
                    fade_in: item.fade_in.seconds,
                    fade_out: item.fade_out.seconds,
                    lane: item.lane,
                }
            })
            .collect()
    }

    /// The song's chord chart's item, if it has one (each item's role read
    /// only when its fields changed: call after [`ItemsMemo::items`]).
    #[must_use]
    pub fn chart_item<'a>(&self, project: &'a ProjectState) -> Option<&'a item::Item> {
        project
            .items
            .all()
            .iter()
            .find(|item| self.kept.get(&item.id).is_some_and(|memo| memo.chart))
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
        project
            .items
            .all()
            .iter()
            .filter_map(|item| {
                let memo = self.kept.get(&item.id)?;
                let notes = memo.notes.as_ref()?;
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
                Some((memo.guid.clone(), preview(project, item, midi, notes)))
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
        let untouched = memo.kept[&ItemId(2)].notes.clone().expect("notes");
        // One item's notes written: that one read again, the other kept.
        let edited = project
            .apply(&project::ProjectAction::Item(item::ItemAction::SetItemData {
                id: ItemId(1),
                data: midi(&[(0, 72)]),
            }))
            .expect("applies");
        assert_eq!(memo.items(&edited, None), items(&edited, None));
        assert_eq!(
            keyed(memo.note_previews(&edited)),
            note_previews(&edited),
            "the written notes, as a fresh read has them"
        );
        assert!(
            std::rc::Rc::ptr_eq(&untouched, memo.kept[&ItemId(2)].notes.as_ref().expect("notes")),
            "the item not written wasn't read again"
        );
    }
}
