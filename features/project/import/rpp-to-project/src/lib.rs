//! Opens a REAPER project onto the new contracts.
//!
//! [`open`] reads an [`rpp::ReaperProject`] (whatever file it came from)
//! and gives back the **project's own actions** that build it from an empty
//! document: every track, in order and in its folder, with its timebase,
//! every audio item with its media reference and every MIDI item with its
//! notes and events ([`midi`]), each with its timebase, snap offset, loop,
//! pitch, fade shapes, stretch markers, take ratings and colour, the project's timebase, the tempo map, markers and regions, the sends,
//! parent sends and hardware outputs, every track's strip and the
//! master's, every effect (its id and its raw state) and every envelope
//! ([`carry`]). Opening a file is applying those actions, so the document
//! stores what any edit stores and names no file format.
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
use comping::{Comping, LaneId};
use effect_chains::Owner as Chain;
use item::{Fade, FadeShape, Item, ItemId, StretchMarker};
use project::{
    Parts, ProjectAction, ProjectState, TrackEntry,
    lanes::{OwnedComping, Owner},
};
use rpp::{
    ReaperProject, SourceType,
    types::{
        item::{ChannelMode as RppChannelMode, FadeCurveType, FadeSettings, ItemTimebase, Take},
        track::FolderState,
    },
};
use serde::Serialize;
use timebase::Timebase;
use track::{Track, TrackId};
use video_item::VideoItem;

mod carry;
mod cockos;
mod midi;
mod moved;
mod notation;
mod pro_c;
pub use pro_c::studio_compressor_settings;
mod pro_q;
/// Translate the component saved in a project, using the same checks as import.
pub fn studio_eq_settings(component: &[u8]) -> Result<Vec<(String, f64)>, &'static str> {
    pro_q::decode(component)
}
mod section;
mod take_markers;
mod words;

/// A REAPER project, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The actions that build the project from an empty document
    /// ([`ProjectState::building_actions`]). Run as one step, opening is
    /// one undo.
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

/// What isn't carried, and (in its words, [`std::fmt::Display`]) what that
/// means for what plays. Each names the feature that will hold it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// A requested substitution, including a reason when the source was kept.
    ProQ4 { slot: u64, kept: Option<String> },
    /// One of REAPER's own effects (ReaEQ, ReaComp, ReaVerbate), which only
    /// REAPER loads: why it stayed one, so nothing plays it, or what its
    /// Studio effect only comes near to.
    StockEffect {
        slot: u64,
        name: String,
        kept: Option<String>,
        near: Option<String>,
    },
    /// Envelopes on parameters of one of REAPER's effects that its Studio
    /// effect has none like: `held` where they start, or `left` out.
    StockAutomation {
        slot: u64,
        name: String,
        held: Vec<String>,
        left: Vec<String>,
    },
    /// An amp modeller, played as itself where it is installed: elsewhere
    /// Studio's own amp plays its model, without the rest of its settings.
    AmpModel {
        slot: u64,
        name: String,
        model: String,
        impulse_response: Option<String>,
    },
    /// An enabled detector asks for an external signal on disconnected pins.
    EqKeyUnmapped { slot: u64 },
    /// A unique stereo receive supplies a previously disconnected detector.
    EqKeyRecovered { slot: u64, source: u64 },
    /// A pan mode REAPER has and the mixer doesn't (`project/mixer`).
    PanMode { mode: i32 },
    /// A pan law out of the mixer's range (`project/mixer`): the project's
    /// default law is kept instead.
    PanLaw { law: f64 },
    /// A container of effects (REAPER 7's) routing more than a stereo pair
    /// inside: its effects play in the chain, in order, on the first two
    /// channels (`project/fx-chain`, to become the block system's).
    FxContainer { name: String, channels: i32 },
    /// A container mixed with what goes in, or heard for only what it
    /// changes: its effects play in the chain, in full.
    ContainerWet { name: String, wet: f64 },
    /// An effect of which only what it changes is heard (REAPER's delta).
    DeltaSolo { name: String },
    /// An envelope on REAPER's own wet or delta knob for an effect.
    KnobAutomation { name: String, knob: String },
    /// An effect run in parallel with the one before it.
    ParallelFx { name: String },
    /// A fade's curve on a shape whose bending isn't measured yet
    /// ([`FadeShape::bends`]): played at curve 0.
    FadeCurve { shape: FadeShape, curve: f64 },
    /// An effect of a format no host loads (REAPER's video processors):
    /// left out, its envelopes with it.
    NoHostFormat { name: String, effect: String },
    /// Automation items on an envelope: its own points are kept (`project/automation`).
    AutomationItems { count: usize },
    /// A parameter REAPER modulates (`<PROGRAMENV>`: an LFO, audio control
    /// or a link to another parameter): it plays at its own value, with its
    /// envelope; modulation routes are #1124's (`project/automation`). What
    /// REAPER wrote is kept with the effect, and written back.
    ParameterModulation { effect: String, parameter: String, kind: String },
    /// A master envelope of a kind the project has no target for (`project/automation`).
    Envelopes { count: usize },
    /// Receives from something that isn't a track in the file (`project/routing`).
    Receives { count: usize },
    /// Sends the routing refuses: they'd feed back (REAPER's "allow
    /// feedback in routing"), or a value is out of range (`project/routing`).
    Feedback { count: usize },
    /// The track is frozen (`project/fx-chain`).
    Frozen,
    /// A volume above what a track or an item holds (4, about +12 dB).
    GainClamped { gain: f64 },
    /// Items outside any track.
    ItemsOutsideTracks { count: usize },
    /// Effects on a take (`TAKEFX`): the item plays without them.
    TakeEffects { names: Vec<String> },
    /// Invalid backwards split, retained muted for recovery.
    RecoveredLength { length: f64 },
    /// CLICK is played by the native click instrument.
    NativeClick,
    /// Two links from the same take start together on the comp lane.
    ShadowedCompItem,
    /// Take markers, ratings of only a place or a part of a take among
    /// them: `kept` where they are, by the take, which the timeline doesn't
    /// draw yet; or left out, the item being on no lane or the take the
    /// playing one of several (`items/item`).
    TakeMarkers { count: usize, kept: bool },
    /// A part of the file that couldn't be read, and why: left out.
    Unread { part: String },
    /// A track whose media plays later or earlier (`PLAYOFFS`): in seconds,
    /// or in samples.
    PlayOffset { by: f64, samples: bool },
    /// A project played at a rate other than 1 (`PLAYRATE`).
    ProjectRate { rate: f64 },
    /// An item with no audio to play: empty, a section of another source, or no source.
    NoAudio { source: String },
    /// A video item's sound: REAPER plays a video file's sound from the
    /// item itself; here it's an audio item linked to it, which the media
    /// store can't decode from a video file yet (`items/video`).
    VideoSound,
    /// Media in a format the media store doesn't decode yet (`project/media`).
    Undecoded { format: String },
    /// A take at a rate other than its item's playing take: it plays at the item's.
    TakeRate { rate: f64 },
    /// A MIDI or video item's takes beyond the one playing: no take content for them yet.
    Takes { count: usize },
    /// More than one fixed lane plays (`LANESOLO`): the first is chosen.
    SeveralLanesPlay { count: usize },
    /// A channel mode the audio item doesn't have (reversed stereo, or a channel past the second).
    ChannelMode { mode: String },
    /// The item starts before its source and fades in: the silent start is
    /// trimmed (so it plays as REAPER plays it), and the fade in shortened by as much.
    BeforeItsSource { seconds: f64 },
    /// It plays past the end of its SECTION source (by `seconds`): REAPER
    /// stops there (or loops the section); the item plays its source on.
    PastItsSection { seconds: f64 },
    /// A reversed SECTION running to its source's end: where that is
    /// isn't known here, so it plays forward.
    ReversedToTheSourcesEnd,
    /// Its length, offset, rate or fades are outside what an item can be.
    Unplayable { length: f64 },
}

/// The project in `file`, as the actions that build it, and everything it
/// holds that they don't.
pub fn open(file: &ReaperProject) -> Opened {
    open_with_eq(file, false)
}

/// What a MIDI item's notation is in a REAPER file.
pub use midi::reaper_notation;

/// Media named by a path that is gone, found from the project's folder.
pub use moved::find_moved_media;

/// Open a separate Studio document with supported Pro-Q 4 inserts translated.
/// Each attempt appears in the import report. The source is only borrowed.
pub fn open_with_studio_eq(file: &ReaperProject) -> Opened {
    open_with_eq(file, true)
}

fn open_with_eq(file: &ReaperProject, studio_eq: bool) -> Opened {
    let mut notes = Notes {
        studio_eq,
        ..Notes::default()
    };
    project_notes(file, &mut notes);
    let parents = parents(&file.tracks);
    let mut numbers = carry::Numbers::over(carry::pools(file, carry::tempo(file).bpm));
    let mut parts = Parts {
        tempo: carry::tempo(file),
        marks: carry::marks(file),
        master: carry::master(file, &mut notes),
        mixing: carry::mixing(file),
        // TIMELOCKMODE: the project's timebase for items (0 time, 1 beats, 2 beats position only).
        timebase: file
            .properties
            .time_lock_mode
            .and_then(|mode| Timebase::from_reaper(mode, false))
            .unwrap_or_default(),
        ..Parts::default()
    };
    // Automation items, as their envelopes are met (an effect's too).
    let mut items = Vec::new();
    let (master_chain, master_envelopes) = carry::chain(
        Chain::Master,
        file.fx_chains
            .iter()
            .flat_map(|chain| &chain.nodes)
            .cloned()
            .collect::<Vec<_>>()
            .as_slice(),
        carry::Inputs {
            channels: 2,
            key_source: None,
            fed: false,
        },
        &mut numbers,
        &mut items,
        &Place::Master,
        &mut notes,
    );
    let mut master_chain = master_chain;
    // MASTER_FX 0: the master's effects switched off as one.
    master_chain.chain.bypass = file.properties.master_fx == Some(0);
    parts.effects.push(master_chain);
    parts.envelopes.extend(master_envelopes);
    // The sends first (their ids don't depend on anything after), so a
    // receive's envelopes can land on the send it became.
    let (sends, made_of) = carry::sends(file, &mut notes);
    let mut note_maps = Vec::new();
    parts.envelopes.extend(carry::envelopes(
        None,
        &file.envelopes,
        &carry::TrackSends::default(),
        &mut numbers,
        &Place::Master,
        &mut notes,
        &mut items,
    ));
    for (n, from) in file.tracks.iter().enumerate() {
        let id = track_id(n);
        let place = Place::Track {
            track: n + 1,
            name: from.name.clone(),
        };
        parts.tracks.push(TrackEntry {
            track: track(from, n, parents[n].map(track_id), &place, &mut notes),
            strip: carry::strip(from, &place, &mut notes),
            look: carry::look(from),
            // REAPER keeps a MIDI device's number alone.
            ports: mixer::TrackPorts::default(),
            // BEAT: -1 (or none) is the project's.
            timebase: from.beat.and_then(|mode| Timebase::from_reaper(mode, false)),
        });
        for part in &from.unread {
            notes.add(&place, What::Unread { part: part.clone() });
        }
        // Flag 1: switched off.
        if let Some((by, flags)) = from.play_offset.filter(|(by, flags)| *by != 0.0 && flags & 1 == 0) {
            notes.add(
                &place,
                What::PlayOffset {
                    by,
                    samples: flags & 2 != 0,
                },
            );
        }
        if let Some(map) = carry::note_names(from) {
            note_maps.push((note_map::MapOwner::Track(id), map));
        }
        let (lanes, lane_ids) = carry::lanes(from, &mut numbers, &place, &mut notes);
        if let Some(comping) = lanes {
            parts.compings.push(OwnedComping {
                owner: Owner::Track(id),
                comping,
            });
        }
        if let Some(chain) = &from.fx_chain {
            let mut inputs = carry::Inputs::for_track(id, from.channel_count, &sends);
            inputs.fed |= file.tracks.iter().zip(&parents).any(|(child, parent)| {
                *parent == Some(n)
                    && child
                        .master_send
                        .as_ref()
                        .is_some_and(|send| send.enabled && (send.unknown_field_2 >= 2 || child.channel_count > 2))
            });
            let (mut owned, envelopes) = carry::chain(Chain::Track(id), &chain.nodes, inputs, &mut numbers, &mut items, &place, &mut notes);
            // FX 0: the track's effects switched off as one (its chain's bypass).
            owned.chain.bypass = !from.fx_enabled;
            parts.effects.push(owned);
            parts.envelopes.extend(envelopes);
        }
        // FXCHAIN_REC: what the track records through. REAPER gives an
        // input effect no envelopes, so any read are kept as they come.
        if let Some(chain) = &from.input_fx {
            let (owned, envelopes) = carry::chain(
                Chain::Input(id),
                &chain.nodes,
                carry::Inputs {
                    channels: from.channel_count,
                    key_source: None,
                    fed: false,
                },
                &mut numbers,
                &mut items,
                &place,
                &mut notes,
            );
            parts.effects.push(owned);
            parts.envelopes.extend(envelopes);
        }
        parts.envelopes.extend(carry::envelopes(
            Some(id),
            &from.envelopes,
            made_of.get(n).unwrap_or(&carry::TrackSends::default()),
            &mut numbers,
            &place,
            &mut notes,
            &mut items,
        ));
        // AUTOMODE: the track's automation mode.
        let mode = carry::mode(match from.automation_mode {
            rpp::types::track::AutomationMode::TrimRead => 0,
            rpp::types::track::AutomationMode::Read => 1,
            rpp::types::track::AutomationMode::Touch => 2,
            rpp::types::track::AutomationMode::Write => 3,
            rpp::types::track::AutomationMode::Latch => 4,
            rpp::types::track::AutomationMode::Unknown(number) => number,
        });
        if mode != automation::Mode::TrimRead {
            parts.automation_modes.push(automation::OwnedMode {
                owner: automation::ModeOwner::Track(id),
                mode,
            });
        }
        let first_item = parts.items.len();
        for item in &from.items {
            let place = Place::Item {
                track: n + 1,
                track_name: from.name.clone(),
                item: item.name.clone(),
                at: item.position,
            };
            let next = ItemId(parts.items.len() as u64 + 1);
            // `LANE`: an index into the track's lanes, an id here.
            let lane = item
                .lane
                .and_then(|lane| usize::try_from(lane).ok())
                .and_then(|lane| lane_ids.get(lane).copied());
            let take_blocks = playing_take(item).map_or(&[][..], |take| take.extra_blocks.as_slice());
            let names = take_effects(item);
            if !names.is_empty() {
                notes.add(&place, What::TakeEffects { names: names.clone() });
            }
            let track = from;
            let shadowed = lane.is_some() && shadowed_comp_item(from, item);
            let from = item;
            let carried = if let Some(take) = playing_take(from)
                && let Some(source) = &take.source
                && matches!(&source.source_type, SourceType::Unknown(kind) if kind == "CLICK")
            {
                // AUTO follows the project grid even when a click item was
                // cut mid-beat. Its source offset is not a MIDI loop offset.
                let auto = source
                    .raw_content
                    .lines()
                    .any(|line| line.split_whitespace().take(2).eq(["AUTO", "1"]));
                let at = time::Seconds(from.position);
                let tempo = &parts.tempo;
                let start = if auto {
                    tempo.seconds_at_bar(tempo_map::BarPosition::in_bar(tempo.bar_at(at).bar, 0, 1))
                } else {
                    at
                };
                let skip = (tempo.beats_at(at).0 - tempo.beats_at(start).0).max(0.0);
                let song = guide::Song {
                    start: start.0,
                    end: from.position + from.length,
                    count_in: None,
                    sections: Vec::new(),
                };
                let options = guide::Options {
                    count: false,
                    cues: false,
                    every: player_click::Every::Beat,
                    ..Default::default()
                };
                let click = guide::items(&song, &parts.tempo, &options).into_iter().next();
                click.and_then(|mut click| {
                    if auto {
                        let tick = skip * midi_item::TICKS_PER_QUARTER as f64;
                        click.content.notes.retain(|_, note| note.start as f64 >= tick - 1e-6);
                    }
                    let tonal = tonal_click(&source.raw_content);
                    if tonal {
                        use midi_conventions::click;
                        for note in click.content.notes.values_mut() {
                            note.pitch = if note.pitch == click::ACCENT {
                                click::HIGH_TONE
                            } else {
                                click::LOW_TONE
                            };
                            note.velocity = 127;
                        }
                    }
                    let mut item = click.item(next, id);
                    item.lane = lane;
                    item.position = from.position;
                    item.length = from.length;
                    notes.add(&place, What::NativeClick);
                    if !common(from, take, &mut item, &place, &mut notes) {
                        return None;
                    }
                    if auto {
                        item.offset = skip * 60.0 / tempo.tempo_at(at);
                        item.loop_source = false;
                        item.rate = 1.0;
                    }
                    if tonal {
                        item.data.insert(midi_item::ON_OR_AFTER_BEAT.into(), item::KindValue::Flag(true));
                    }
                    Some((item, None))
                })
            } else {
                carried_item(from, next, id, lane, &mut numbers, &place, &mut notes)
            };
            if let Some((mut item, takes)) = carried {
                if shadowed && !item.muted {
                    item.muted = true;
                    notes.add(&place, What::ShadowedCompItem);
                }
                if !names.is_empty() {
                    item.data
                        .insert("unavailable_take_fx".into(), item::KindValue::Text(names.join(", ")));
                }
                take_markers::carry(from, &mut item, takes.as_ref(), &place, &mut notes);
                let rides = carry::item_envelopes(item.id, take_blocks, takes.as_ref(), &mut numbers, &place, &mut notes);
                for ride in &rides {
                    own_take(&mut item, &ride.target);
                }
                parts.envelopes.extend(rides);
                if let Some(comping) = takes {
                    parts.compings.push(OwnedComping {
                        owner: Owner::Item(item.id),
                        comping,
                    });
                }
                if lane.is_some() && !track.comp_areas.is_empty() {
                    continuous_comp_seam(track, from, &mut parts.items[first_item..], &mut item);
                }
                parts.items.push(item);
            }
        }
    }
    parts.sends = sends;
    // Automation items, on the pools the project holds (an item whose pool
    // isn't there is left out, and noted).
    let mut pools = std::mem::take(&mut numbers.pools);
    carry::pools_as_amplitudes(&mut pools, &items, &parts.envelopes);
    let kept = automation::AutomationItems::from_parts(pools, items.iter().copied());
    let lost = items.len() - kept.items().len();
    if lost > 0 {
        notes.add(&Place::Project, What::AutomationItems { count: lost });
    }
    parts.automation_items = kept;
    parts.parent_send_off = carry::parent_send_off(file);
    parts.groups = carry::groups(file, &parts.tracks);
    parts.note_maps = note_map::NoteMaps::from_maps(note_maps);
    let asked = parts.sends.len();
    let project = ProjectState::from(parts);
    if project.routing.sends().len() < asked {
        notes.add(
            &Place::Project,
            What::Feedback {
                count: asked - project.routing.sends().len(),
            },
        );
    }
    Opened {
        actions: project.building_actions(),
        not_carried: notes.list,
    }
}

/// The `n`th track from the top (0 is the first).
fn track_id(n: usize) -> TrackId {
    TrackId(n as u64 + 1)
}

#[derive(Default)]
struct Notes {
    studio_eq: bool,
    list: Vec<NotCarried>,
}

impl Notes {
    fn add(&mut self, place: &Place, what: What) {
        self.list.push(NotCarried {
            place: place.clone(),
            what,
        });
    }
}

/// What the project as a whole and its master hold.
fn project_notes(file: &ReaperProject, notes: &mut Notes) {
    let properties = &file.properties;
    for mode in [properties.pan_mode, file.properties.master_pan_mode].into_iter().flatten() {
        if mixer::PanMode::from_reaper(mode).is_none() && mode >= 0 {
            notes.add(&Place::Project, What::PanMode { mode });
        }
    }
    // In range it's the mixer's (carry::mixing); out of it, noted.
    if let Some(law) = properties
        .pan_law
        .filter(|law| !(mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW).contains(law))
    {
        notes.add(&Place::Project, What::PanLaw { law });
    }
    for part in &file.unread {
        notes.add(&Place::Project, What::Unread { part: part.clone() });
    }
    if let Some((rate, ..)) = properties.play_rate.filter(|(rate, ..)| (rate - 1.0).abs() > 1e-6) {
        notes.add(&Place::Project, What::ProjectRate { rate });
    }
    if !file.items.is_empty() {
        notes.add(&Place::Project, What::ItemsOutsideTracks { count: file.items.len() });
    }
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

/// A track: its name, in its folder. Its strip, sends, effects and
/// envelopes are [`carry`]'s; what's noted here is what none of them holds.
fn track(from: &rpp::Track, n: usize, parent: Option<TrackId>, place: &Place, notes: &mut Notes) -> Track {
    // -1 is "the project's"; in range it's carried onto the strip.
    if let Some(law) = from
        .volpan
        .as_ref()
        .map(|volpan| volpan.pan_law)
        .filter(|law| *law >= 0.0 && !(mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW).contains(law))
    {
        notes.add(place, What::PanLaw { law });
    }
    if from.freeze.is_some() {
        notes.add(place, What::Frozen);
    }
    Track {
        parent,
        ..Track::new(track_id(n), from.name.clone())
    }
}

/// The names of the effects on `item`'s takes.
fn take_effects(item: &rpp::Item) -> Vec<String> {
    item.takes
        .iter()
        .flat_map(|take| &take.extra_blocks)
        .filter(|block| block.trim_start().starts_with("<TAKEFX"))
        .flat_map(|block| block.lines().map(str::trim))
        .filter_map(|line| {
            let (format, rest) = line.strip_prefix('<')?.split_once(' ')?;
            if !matches!(format, "VST" | "AU" | "CLAP" | "JS" | "DX" | "LV2" | "VIDEO_EFFECT") {
                return None;
            }
            let name = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next(),
                None => rest.split_whitespace().next(),
            };
            Some(name.unwrap_or(format).to_owned())
        })
        .collect()
}

/// The item's playing take: the one marked `TAKE SEL`, or the first.
fn playing_take(item: &rpp::Item) -> Option<&Take> {
    item.takes.iter().find(|take| take.is_selected).or(item.takes.first())
}

/// The take `ride` is on made one of `item`'s own: the take that plays is
/// the item itself, and a take's ride needs its take there.
fn own_take(item: &mut Item, ride: &parameters::Address) {
    let Some(automation::Target::TakeVolume { lane, .. }) = automation::Target::from_address(ride) else {
        return;
    };
    if let Err(at) = item.takes.binary_search_by_key(&lane, |take| take.lane) {
        item.takes.insert(at, item::Take::new(lane, item.offset, item.data.clone()));
    }
}

/// An audio, MIDI or video item from a REAPER item, and the comping of its takes
/// when it has more than one; or `None` (with a note) when it isn't one
/// the project can hold.
fn carried_item(
    from: &rpp::Item,
    id: ItemId,
    track: TrackId,
    lane: Option<LaneId>,
    numbers: &mut carry::Numbers,
    place: &Place,
    notes: &mut Notes,
) -> Option<(Item, Option<Comping>)> {
    let take = playing_take(from);
    let Some(source) = take.and_then(|take| take.source.as_ref()) else {
        notes.add(place, What::NoAudio { source: "none".into() });
        return None;
    };
    let take = take.expect("a source is a take's");
    match &source.source_type {
        SourceType::Wave | SourceType::OfflineWave => {}
        format @ (SourceType::Flac | SourceType::Mp3 | SourceType::Vorbis) => {
            notes.add(
                place,
                What::Undecoded {
                    format: format!("{format:?}"),
                },
            );
        }
        SourceType::Midi => {
            // A MIDI item's other takes: no MIDI take content yet.
            if from.takes.len() > 1 {
                notes.add(place, What::Takes { count: from.takes.len() });
            }
            let content = source.midi_data.as_ref().map(midi::content).unwrap_or_default();
            let mut item = Item {
                ruler: midi::ruler(source.midi_data.as_ref()),
                lane,
                ..content.item(id, track, from.position, from.length)
            };
            if let Some(pool) = source
                .midi_data
                .as_ref()
                .and_then(|m| m.pooled_evts_guid.as_ref())
                .filter(|p| !p.is_empty())
            {
                item.data.insert(midi_item::POOL.into(), item::KindValue::Text(pool.clone()));
            }
            return common(from, take, &mut item, place, notes).then_some((item, None));
        }
        // Picture only: a video item, with what the file is found by a decoder later.
        SourceType::Video => {
            notes.add(place, What::VideoSound);
            // A video item's other takes: no video take content yet.
            if from.takes.len() > 1 {
                notes.add(place, What::Takes { count: from.takes.len() });
            }
            let mut item = Item {
                lane,
                ..VideoItem::new(source.file_path.clone()).item(id, track, from.position, from.length)
            };
            return common(from, take, &mut item, place, notes).then_some((item, None));
        }
        SourceType::Section => match section::read(&source.raw_content) {
            Some((_, inner)) if matches!(SourceType::from(inner.as_str()), SourceType::Wave | SourceType::OfflineWave) => {}
            Some((_, inner))
                if matches!(
                    SourceType::from(inner.as_str()),
                    SourceType::Flac | SourceType::Mp3 | SourceType::Vorbis
                ) =>
            {
                notes.add(place, What::Undecoded { format: inner });
            }
            _ => {
                notes.add(place, What::NoAudio { source: "Section".into() });
                return None;
            }
        },
        other @ (SourceType::Empty | SourceType::Unknown(_)) => {
            notes.add(
                place,
                What::NoAudio {
                    source: format!("{other:?}"),
                },
            );
            return None;
        }
    }
    let audio = AudioItem {
        gain: take_gain(from, take, place, notes),
        pan: take_pan(take),
        channels: channel_mode(&take.channel_mode, place, notes),
        ..AudioItem::new(source.file_path.clone())
    };
    let mut item = Item {
        lane,
        ..audio.item(id, track, from.position, from.length)
    };
    audio_item::set_inverted(&mut item.data, take_inverted(from, take));
    if !common(from, take, &mut item, place, notes) {
        return None;
    }
    // Every take: a lane of the item's own comping each, the playing one
    // chosen; the others' content kept by lane (`TAKE`, `TAKE SEL`),
    // moved as the playing take's was when it started before its source
    // (not by where its own section of its source starts: that's its alone).
    let moved = item.offset - take.slip_offset;
    if source.source_type == SourceType::Section
        && let Some((section, _)) = section::read(&source.raw_content)
    {
        cut_by(&section, take, &mut item, place, notes);
    }
    let mut takes = None;
    if from.takes.len() > 1 {
        let mut lanes = Vec::new();
        let mut chosen = None;
        for (n, other) in from.takes.iter().enumerate() {
            let lane = numbers.lane();
            let name = if other.name.is_empty() {
                format!("Take {}", n + 1)
            } else {
                other.name.clone()
            };
            lanes.push(comping::Lane::new(lane, name));
            if std::ptr::eq(other, take) {
                chosen = Some(lane);
                continue;
            }
            // A take that isn't audio plays nothing: no fields.
            let content = other.source.is_some().then(|| audio_take(from, other, place, notes)).flatten();
            if let Some((_, other_rate)) = content.as_ref().filter(|(_, other_rate)| *other_rate != item.rate) {
                notes.add(place, What::TakeRate { rate: *other_rate });
            }
            let data = content.map(|(data, _)| data).unwrap_or_default();
            item.takes
                .push(item::Take::new(lane, other.slip_offset.max(0.0) + moved.max(0.0), data));
        }
        takes = Some(Comping::from_parts(lanes, None, [], chosen.map(comping::Choice::Lane)));
    }
    Some((item, takes))
}

/// The item's content through its take's SECTION source: from the
/// section's start, and reversed when it says (`section.rs`, unverified
/// against a REAPER file). A reversed section plays backwards from its
/// end, the take's offset counted from there: the item's content is the
/// section's end less that offset, back over the item's length × rate,
/// which the item holds as an offset from where its reversed run ends
/// (`audio-item-player`'s warp mirrors over the item).
fn cut_by(section: &section::Section, take: &Take, item: &mut Item, place: &Place, notes: &mut Notes) {
    let played = item.length * item.rate;
    if !section.reversed() {
        item.offset = section.start + take.slip_offset;
        let past = take.slip_offset + played - section.length;
        if section.length > 0.0 && past > 1e-9 {
            notes.add(place, What::PastItsSection { seconds: past });
        }
        return;
    }
    if section.length <= 0.0 {
        item.offset = section.start + take.slip_offset;
        notes.add(place, What::ReversedToTheSourcesEnd);
        return;
    }
    item.reversed = true;
    item.offset = section.start + section.length - take.slip_offset - played;
    if item.offset < section.start - 1e-9 {
        notes.add(
            place,
            What::PastItsSection {
                seconds: section.start - item.offset,
            },
        );
    }
}

/// What every kind of item takes from a REAPER item and its playing take:
/// rate, pitch, offset, fades, mute, timebase, snap offset, loop, colour
/// and stretch markers. `false` (with a note) when the item can't be one.
fn common(from: &rpp::Item, take: &Take, item: &mut Item, place: &Place, notes: &mut Notes) -> bool {
    item.rate = take_rate(take, place, notes);
    if let Some(playrate) = &take.playrate {
        item.pitch = playrate.pitch_adjust;
        item.preserve_pitch = playrate.preserve_pitch;
    }
    item.offset = take.slip_offset;
    item.fade_in = fade(from.fade_in.as_ref());
    item.fade_out = fade(from.fade_out.as_ref());
    for bent in [item.fade_in, item.fade_out] {
        if bent.seconds > 0.0 && bent.curve != 0.0 && !bent.shape.bends(bent.curve) {
            notes.add(
                place,
                What::FadeCurve {
                    shape: bent.shape,
                    curve: bent.curve,
                },
            );
        }
    }
    item.muted = from.mute.as_ref().is_some_and(|mute| mute.muted);
    // BEAT: -1 (or none) is the track's.
    item.timebase = from.beat.and_then(|beat| {
        let mode = match beat {
            ItemTimebase::ProjectDefault => -1,
            ItemTimebase::Time => 0,
            ItemTimebase::Beats => 1,
            ItemTimebase::BeatsPositionOnly => 2,
            ItemTimebase::Unknown(mode) => mode,
        };
        Timebase::from_reaper(mode, false)
    });
    // A backwards split has no playable interval. Preserve its source and
    // position, muted, with the magnitude as an editable recovery span.
    if item.length.is_finite() && item.length < 0.0 {
        notes.add(place, What::RecoveredLength { length: item.length });
        item.length = -item.length;
        item.muted = true;
    }
    item.snap_offset = from.snap_offset.clamp(0.0, item.length.max(0.0));
    item.loop_source = from.loop_source;
    item.group = from.group.and_then(|group| u32::try_from(group).ok()).filter(|group| *group > 0);
    item.color = from.color.and_then(carry::color).or_else(|| take.take_color.and_then(carry::color));
    item.stretch_markers = take
        .stretch_markers
        .iter()
        .map(|marker| StretchMarker {
            slope: marker.rate.unwrap_or(0.0).clamp(-1.0, 1.0),
            ..StretchMarker::new(marker.position, marker.source_position)
        })
        .collect();
    if item.offset < 0.0 {
        before_its_source(item, place, notes);
    }
    fit_fades(item);
    if !item.is_valid() {
        notes.add(place, What::Unplayable { length: from.length });
        return false;
    }
    true
}

/// What a take plays as audio: the audio kind's fields for it (its
/// source, the item's gain × its own, its channel mode) and its rate; none
/// (with a note) when it isn't audio.
fn audio_take(from: &rpp::Item, take: &Take, place: &Place, notes: &mut Notes) -> Option<(item::KindData, f64)> {
    let source = take.source.as_ref()?;
    match &source.source_type {
        SourceType::Wave | SourceType::OfflineWave => {}
        format @ (SourceType::Flac | SourceType::Mp3 | SourceType::Vorbis) => {
            notes.add(
                place,
                What::Undecoded {
                    format: format!("{format:?}"),
                },
            );
        }
        // A MIDI take of an audio item plays no audio.
        SourceType::Midi => {
            notes.add(place, What::NoAudio { source: "Midi".into() });
            return None;
        }
        other @ (SourceType::Empty | SourceType::Video | SourceType::Section | SourceType::Unknown(_)) => {
            notes.add(
                place,
                What::NoAudio {
                    source: format!("{other:?}"),
                },
            );
            return None;
        }
    }
    let audio = AudioItem {
        gain: take_gain(from, take, place, notes),
        pan: take_pan(take),
        channels: channel_mode(&take.channel_mode, place, notes),
        ..AudioItem::new(source.file_path.clone())
    };
    let mut data = audio.item(ItemId(0), TrackId(0), 0.0, 1.0).data;
    audio_item::set_inverted(&mut data, take_inverted(from, take));
    Some((data, take_rate(take, place, notes)))
}

/// The item's volume × its take's (`VOLPAN`, `TAKEVOLPAN`): the old loader's
/// `item.volume` and take `volume` (`project_loader.rs:540`, `:905`), which
/// its mix multiplies (`render/item_mix.rs:29`).
fn take_gain(from: &rpp::Item, take: &Take, place: &Place, notes: &mut Notes) -> f64 {
    let item_gain = from.volpan.as_ref().map_or(1.0, |volpan| volpan.item_trim);
    let take_gain = take.volpan.as_ref().map_or(1.0, |volpan| volpan.take_volume);
    let gain = (item_gain * take_gain).abs();
    if gain > audio_item::MAX_GAIN {
        notes.add(place, What::GainClamped { gain });
    }
    gain.min(audio_item::MAX_GAIN)
}

/// Whether the take's polarity is flipped: REAPER keeps it as a volume below 0.
fn take_inverted(from: &rpp::Item, take: &Take) -> bool {
    let below = |volume: Option<f64>| volume.is_some_and(|volume| volume < 0.0);
    below(from.volpan.as_ref().map(|volpan| volpan.item_trim)) != below(take.volpan.as_ref().map(|volpan| volpan.take_volume))
}

/// The take's pan (`TAKEVOLPAN`'s second field), −1 left … 1 right: the
/// audio item's own, played through the mixer's balance as REAPER plays a
/// take's pan (a REAPER 7 render of a take at −0.3 kept its left side and
/// turned its right down to 0.7, −3.10 dB).
fn take_pan(take: &Take) -> f64 {
    take.volpan.as_ref().map_or(0.0, |volpan| volpan.take_pan.clamp(-1.0, 1.0))
}

/// REAPER reads straight through a linked cut within one take. The
/// cached comp copies can have mismatched curves that would boost it.
fn continuous_comp_seam(track: &rpp::Track, from: &rpp::Item, previous: &mut [Item], right: &mut Item) {
    let overlap = right.fade_in.seconds;
    if overlap <= 0.0 || right.muted || !right.data.contains_key(audio_item::SOURCE) {
        return;
    }
    let linked = track.comp_areas.windows(2).any(|pair| {
        let (a, b) = (&pair[0], &pair[1]);
        Some(b.comp_lane) == from.lane
            && a.comp_lane == b.comp_lane
            && b.source_lane != b.comp_lane
            && b.fade_in == overlap
            && a.fade_out == overlap
            && a.source_lane == b.source_lane
            && a.start < b.start
            && b.start == right.position
            && (a.end - b.start - overlap).abs() < 1e-9
    });
    if !linked {
        return;
    }
    if let Some(left) = previous.iter_mut().rev().find(|left| {
        left.lane == right.lane
            && !left.muted
            && left.rate == right.rate
            && left.data.get(audio_item::SOURCE) == right.data.get(audio_item::SOURCE)
            && (left.position + left.length - right.position - overlap).abs() < 1e-9
            && (left.offset + (right.position - left.position) * left.rate - right.offset).abs() < 1e-9
            && left.fade_out.seconds == overlap
    }) {
        left.fade_out = Fade::linear(overlap);
        right.fade_in = Fade::linear(overlap);
    }
}

/// When two links from the same lane begin together, REAPER does not
/// play the long comp copy behind the shorter link. Keep it recoverable
/// with Unmute. Ordinary overlaps and the source lane still play.
fn shadowed_comp_item(track: &rpp::Track, item: &rpp::Item) -> bool {
    let mut links = track
        .comp_areas
        .iter()
        .filter(|area| Some(area.comp_lane) == item.lane && area.start == item.position && area.end > area.start);
    let Some(first) = links.next() else { return false };
    links.any(|other| {
        other.source_lane == first.source_lane && first.end < other.end && (item.position + item.length - other.end).abs() < 1e-9
    })
}

/// The standard A6/A5 pair. A custom sample or a different sound keeps
/// the ordinary guide click and its import notice.
fn tonal_click(source: &str) -> bool {
    let mut frequency = false;
    let mut level = false;
    for line in source.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("FREQ") => frequency = fields.eq(["1760", "880", "1"]),
            Some("VOL") => level = fields.eq(["0.5", "0.25"]),
            Some("SAMPLES") if fields.any(|file| file != "\"\"") => return false,
            Some("PATTERNSTR") if fields.next() != Some("ABBB") => return false,
            _ => {}
        }
    }
    frequency && level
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
            notes.add(
                place,
                What::ChannelMode {
                    mode: format!("{other:?}"),
                },
            );
            ChannelMode::Normal
        }
    }
}

/// The take's play rate, held by the item and played (`audio-item-player`:
/// varispeed, or the phase vocoder when its pitch is kept). Its pitch is
/// carried too: the old loader dropped it (`project_loader.rs:907`,
/// `pitch: 0.0`).
fn take_rate(take: &Take, _place: &Place, _notes: &mut Notes) -> f64 {
    take.playrate.as_ref().map_or(1.0, |playrate| playrate.rate)
}

/// A fade: its length, its shape (`FADEIN`'s first field, REAPER's item
/// fade shape number; `1.1`, which REAPER writes on automatic crossfades,
/// is equal power) and its curve (the sixth field, `D_FADEINDIR`), which
/// bends it as [`FadeShape::bent`] says.
fn fade(fade: Option<&FadeSettings>) -> Fade {
    let Some(fade) = fade else { return Fade::NONE };
    // An automatic crossfade's length (field 3) is what plays when there
    // is one; the manual length (field 2) otherwise.
    let time = if fade.auto_time > 0.0 { fade.auto_time } else { fade.time };
    if time.is_nan() || time <= 0.0 {
        return Fade::NONE;
    }
    let number = match fade.curve_type {
        FadeCurveType::Linear => 0,
        FadeCurveType::Square => 1,
        FadeCurveType::SlowStartEnd => 2,
        FadeCurveType::FastStart => 3,
        FadeCurveType::FastEnd => 4,
        FadeCurveType::Bezier => 5,
        FadeCurveType::Unknown(number) => number,
    };
    let tenth = if fade.shape_tenth { 0.1 } else { 0.0 };
    Fade {
        shape: FadeShape::from_reaper(f64::from(number) + tenth),
        curve: if fade.curve.is_finite() { fade.curve.clamp(-1.0, 1.0) } else { 0.0 },
        ..Fade::linear(time)
    }
}

/// Fades longer than their item, as REAPER plays them (measured from its
/// renders): the fade in up to the item's length, the fade out over what
/// the fade in leaves. REAPER keeps the longer lengths in the file; an
/// item here holds what plays.
fn fit_fades(item: &mut Item) {
    if item.length.is_finite() && item.length > 0.0 {
        item.fade_in.seconds = item.fade_in.seconds.min(item.length);
        item.fade_out.seconds = item.fade_out.seconds.min(item.length - item.fade_in.seconds);
    }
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
