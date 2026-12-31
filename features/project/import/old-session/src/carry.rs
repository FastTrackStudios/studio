//! Old Studio's model carried onto the project's parts, field by field.
//! The names the model keeps its enums by are old Studio's own
//! (`engine-sync/src/engine.rs` at `6985ad98f`: `mode_of`, `send_mode_of`,
//! `fade_shape`, `monitor_of`, `record_input_of`, `beat_attach_of`,
//! `envelope_ref`, `grouping_of`), cited where each is read.

use std::collections::BTreeMap;
use std::path::Path;

use audio_item::{AudioItem, ChannelMode};
use automation::{Envelope, EnvelopeId, Mode, Target};
use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
use curve::{Point, Shape};
use effect_chains::old::{EffectId, Slot};
use effect_chains::{BlockId, Owner as Chain, ParamValue};
use item::{Fade, FadeShape, Item, ItemId, KindData, KindValue, StretchMarker};
use marker::{MarkId, Marker, Marks, Region};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use mixer::{Input, MasterOutput, Monitoring, Strip};
use project::lanes::{OwnedComping, Owner};
use project::{Parts, ProjectAction, ProjectState, TrackEntry};
use routing::{Channels, Destination, MidiRoute, Send, SendId, Tap};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use timebase::Timebase;
use track::{Track, TrackId};

use crate::folder::{Found, ModelSource, RppSource};
use crate::model::{EnvelopeState, FxState, ItemState, SendState, SessionModel, TakeState, TrackState};
use crate::{Notes, OpenError, Opened, Place, What};

/// The store's project, carried: the actions that build it and what they
/// can't hold. Media paths are written from `media` (the song folder, as
/// the new session sees it).
pub(crate) fn open(found: &Found, source: &ModelSource, media: &Path) -> Opened {
    let mut notes = Notes::default();
    surroundings(source, &mut notes);
    let model = &source.model;
    let tracks = Tracks::of(model);
    let script_state = script_state(model, &tracks, &mut notes);
    project_notes(model, &mut notes);
    let mut numbers = Numbers::default();
    let mut parts = Parts {
        tempo: tempo(model),
        marks: marks(model),
        master: Strip {
            gain: gain(model.project.master.volume, &Place::Master, &mut notes),
            pan: model.project.master.pan.clamp(-1.0, 1.0),
            muted: model.project.master.muted,
            ..Strip::default()
        },
        mixing: mixer::Settings {
            master_outputs: master_outputs(&model.project.master.hw_outputs),
            ..mixer::Settings::default()
        },
        chart: song_chart::SongChart {
            text: (!model.chart.trim().is_empty()).then(|| model.chart.clone()),
            document: None,
        },
        script_state,
        ..Parts::default()
    };
    let media = Media { base: media };
    // Every effect first: an envelope names its effect by guid.
    let mut slots = BTreeMap::new();
    let master_chain = chain(
        Chain::Master,
        &model.project.master.fx,
        source,
        &mut numbers,
        &mut slots,
        &Place::Master,
        &mut notes,
    );
    parts.effects.push(master_chain);
    for (n, from) in model.tracks.iter().enumerate() {
        let id = Tracks::id(n);
        let place = tracks.place(n);
        if !from.fx.is_empty() {
            parts.effects.push(chain(
                Chain::Track(id),
                &from.fx,
                source,
                &mut numbers,
                &mut slots,
                &place,
                &mut notes,
            ));
        }
        if !from.input_fx.is_empty() {
            parts.effects.push(chain(
                Chain::Input(id),
                &from.input_fx,
                source,
                &mut numbers,
                &mut slots,
                &place,
                &mut notes,
            ));
        }
    }
    let (sends, send_ids) = sends(model, &tracks, &mut notes);
    parts.sends = sends;
    connect_ports(&mut parts, &mut numbers);
    let envelope_ids = Ids {
        slots: &slots,
        sends: &send_ids,
    };
    parts.envelopes.extend(envelopes(
        None,
        &model.project.master.envelopes,
        &envelope_ids,
        &mut numbers,
        &Place::Master,
        &mut notes,
    ));
    let mut lane_ids = BTreeMap::new();
    for (n, from) in model.tracks.iter().enumerate() {
        let id = Tracks::id(n);
        let place = tracks.place(n);
        parts.tracks.push(TrackEntry {
            track: Track {
                parent: from.parent.as_deref().and_then(|parent| tracks.find(parent)),
                ..Track::new(id, from.name.clone())
            },
            strip: strip(from, &place, &mut notes),
            look: mixer::Look {
                color: from.color.map(|color| color & 0x00ff_ffff),
                icon: None,
                notes: None,
                hidden_in_arrangement: false,
                hidden_in_mixer: !from.visible_in_mixer,
            },
            ports: mixer::TrackPorts::default(),
            timebase: None,
        });
        if !from.parent_send {
            parts.parent_send_off.push(id);
        }
        parts.envelopes.extend(envelopes(
            Some((id, n)),
            &from.envelopes,
            &envelope_ids,
            &mut numbers,
            &place,
            &mut notes,
        ));
        if let Some((comping, ids)) = lanes(from, &mut numbers, &place, &mut notes) {
            parts.compings.push(OwnedComping {
                owner: Owner::Track(id),
                comping,
            });
            lane_ids.insert(n, ids);
        }
    }
    items(model, &tracks, &lane_ids, &media, &mut numbers, &mut parts, &mut notes);
    parts.groups = groups(model, &parts.tracks);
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
        format: found.format,
        title: found.title(),
        actions: project.building_actions(),
        not_carried: notes.list,
    }
}

/// A Styx folder's REAPER project, opened by the REAPER import, its media
/// paths (relative to the song folder, where the project was) written
/// from `media`.
pub(crate) fn open_rpp(found: &Found, source: &RppSource, media: &Path) -> Result<Opened, OpenError> {
    let file = rpp::parse_project_text(&source.text).map_err(|why| OpenError::NotAReaperProject(why.to_string()))?;
    let opened = rpp_to_project::open(&file);
    let mut notes = Notes::default();
    if source.edited {
        notes.add(&Place::Project, What::StyxEdits);
    }
    for from in opened.not_carried {
        let place = match from.place {
            rpp_to_project::Place::Project => Place::Project,
            rpp_to_project::Place::Master => Place::Master,
            rpp_to_project::Place::Track { track, name } => Place::Track { track, name },
            rpp_to_project::Place::Item {
                track,
                track_name,
                item,
                at,
            } => Place::Item {
                track,
                track_name,
                item,
                at,
            },
        };
        notes.add(&place, What::Reaper { reaper: from.what });
    }
    let media = Media { base: media };
    let actions = opened
        .actions
        .into_iter()
        .map(|action| match action {
            ProjectAction::Item(item::ItemAction::AddItem { mut item }) => {
                media.rebase(&mut item.data);
                for take in &mut item.takes {
                    media.rebase(&mut take.data);
                }
                ProjectAction::Item(item::ItemAction::AddItem { item })
            }
            other => other,
        })
        .collect();
    Ok(Opened {
        format: found.format,
        title: found.title(),
        actions,
        not_carried: notes.list,
    })
}

/// Media paths, written from the new session folder.
struct Media<'a> {
    base: &'a Path,
}

impl Media<'_> {
    /// `source` (relative to the song folder, or absolute) from the new
    /// session folder, with `/` between its parts.
    fn path(&self, source: &str) -> String {
        if Path::new(source).is_absolute() {
            return source.to_owned();
        }
        let joined = self.base.join(source);
        joined.to_string_lossy().replace('\\', "/")
    }

    /// A kind's `source` field from the new session folder.
    fn rebase(&self, data: &mut KindData) {
        if let Some(KindValue::Text(source)) = data.get_mut("source") {
            *source = self.path(source);
        }
    }
}

/// What the store and the session document hold around the project.
fn surroundings(source: &ModelSource, notes: &mut Notes) {
    let project = &Place::Project;
    if source.steps > 1 {
        notes.add(project, What::History { steps: source.steps });
    }
    if !source.branches.is_empty() {
        notes.add(
            project,
            What::Branches {
                names: source.branches.clone(),
            },
        );
    }
    if let Some(schema) = source.schema.filter(|schema| *schema < crate::doc::SCHEMA) {
        notes.add(project, What::OldSchema { schema });
    }
    if let Some(session) = &source.session
        && (session.lanes + session.items + session.rulers > 0 || !session.extensions.is_empty())
    {
        notes.add(
            project,
            What::SessionDocument {
                lanes: session.lanes,
                items: session.items,
                rulers: session.rulers,
                extensions: session.extensions.clone(),
            },
        );
    }
}

/// The section a track's own keys (`P_EXT`, which has no sections) are
/// kept in.
const TRACKS_OWN: &str = "ext";

/// What extensions wrote on the project and its tracks, as it was. What's
/// too large for a song to carry ([`script_state::allowed`]) is said.
fn script_state(model: &SessionModel, tracks: &Tracks, notes: &mut Notes) -> script_state::ScriptState {
    let mut entries = Vec::new();
    let mut keep = |track: Option<TrackId>, place: &Place, sections: &mut dyn Iterator<Item = (&str, &BTreeMap<String, String>)>| {
        let mut left = Vec::new();
        for (section, keys) in sections {
            for (key, value) in keys {
                if script_state::allowed(section, key, value).is_ok() {
                    entries.push(script_state::Entry {
                        track,
                        section: section.to_owned(),
                        key: key.clone(),
                        value: value.clone(),
                    });
                } else {
                    left.push(format!("{section}/{key}"));
                }
            }
        }
        if !left.is_empty() {
            notes.add(place, What::ExtState { sections: left });
        }
    };
    let mut project = model.project.ext.iter().map(|(section, keys)| (section.as_str(), keys));
    keep(None, &Place::Project, &mut project);
    for (n, from) in model.tracks.iter().enumerate() {
        let own = std::iter::once((TRACKS_OWN, &from.ext));
        let named = from.ext_sections.iter().map(|(section, keys)| (section.as_str(), keys));
        keep(Some(Tracks::id(n)), &tracks.place(n), &mut own.chain(named));
    }
    entries.into()
}

/// What the project as a whole holds that no part does.
fn project_notes(model: &SessionModel, notes: &mut Notes) {
    let project = &Place::Project;
    let settings = &model.project;

    if !settings.ruler_lanes.is_empty() {
        notes.add(
            project,
            What::RulerLanes {
                count: settings.ruler_lanes.len(),
            },
        );
    }
    if let Some(mode) = &settings.automation_override {
        notes.add(project, What::AutomationOverride { mode: mode.clone() });
    }
    if !settings.monitoring_fx.is_empty() {
        notes.add(
            project,
            What::MonitoringFx {
                count: settings.monitoring_fx.len(),
            },
        );
    }
    if settings.bay.is_some() {
        notes.add(project, What::MediaBay);
    }
    if (settings.playrate - 1.0).abs() > 1e-9 {
        notes.add(project, What::PlayRate { rate: settings.playrate });
    }
    if settings.record_mode != "normal" {
        notes.add(
            project,
            What::RecordMode {
                mode: settings.record_mode.clone(),
            },
        );
    }
}

/// The tracks, numbered in the model's order (a depth-first walk of the
/// tree), found by guid.
struct Tracks<'a> {
    model: &'a SessionModel,
    by_guid: BTreeMap<&'a str, usize>,
}

impl<'a> Tracks<'a> {
    fn of(model: &'a SessionModel) -> Tracks<'a> {
        let mut by_guid = BTreeMap::new();
        for (n, track) in model.tracks.iter().enumerate() {
            by_guid.entry(track.guid.as_str()).or_insert(n);
        }
        Tracks { model, by_guid }
    }

    /// The `n`th track's id (0 is the first).
    fn id(n: usize) -> TrackId {
        TrackId(n as u64 + 1)
    }

    fn index(&self, guid: &str) -> Option<usize> {
        self.by_guid.get(guid).copied()
    }

    fn find(&self, guid: &str) -> Option<TrackId> {
        self.index(guid).map(Tracks::id)
    }

    fn place(&self, n: usize) -> Place {
        Place::Track {
            track: n + 1,
            name: self.model.tracks.get(n).map(|track| track.name.clone()).unwrap_or_default(),
        }
    }
}

/// Effects, envelopes, lanes and comps are numbered as they're met.
#[derive(Default)]
struct Numbers {
    slot: u64,
    envelope: u64,
    lane: u64,
    comp: u64,
    send: u64,
}

impl Numbers {
    fn slot(&mut self) -> BlockId {
        self.slot += 1;
        BlockId(self.slot)
    }

    fn envelope(&mut self) -> EnvelopeId {
        self.envelope += 1;
        EnvelopeId(self.envelope)
    }

    fn lane(&mut self) -> LaneId {
        self.lane += 1;
        LaneId(self.lane)
    }

    fn comp(&mut self) -> CompId {
        self.comp += 1;
        CompId(self.comp)
    }

    fn send(&mut self) -> SendId {
        self.send += 1;
        SendId(self.send)
    }
}

/// The tempo map: the first change's tempo and meter, and every change
/// with its meter (old Studio's tempo points: `at`, `bpm`, the meter there).
fn tempo(model: &SessionModel) -> TempoMap {
    let mut changes = model.tempo.clone();
    changes.sort_by(|a, b| a.at.total_cmp(&b.at));
    let meter = |beats: u32, unit: u32| TimeSignature::new(beats.max(1), unit.max(1));
    let (bpm, signature) = changes.first().map_or((120.0, TimeSignature::COMMON), |first| {
        (first.bpm, meter(first.beats_per_bar, first.beat_unit))
    });
    let points = changes.iter().map(|change| TempoPoint {
        signature: Some(meter(change.beats_per_bar, change.beat_unit)),
        ..TempoPoint::new(change.at, change.bpm)
    });
    TempoMap::from_points(bpm, signature, points)
}

/// Markers and regions, numbered in time order (then guid) so opening
/// twice gives the same ids, each on its ruler lane.
fn marks(model: &SessionModel) -> Marks {
    let mut markers: Vec<(&String, &crate::model::MarkerState)> = model.markers.iter().collect();
    markers.sort_by(|(a_id, a), (b_id, b)| a.at.total_cmp(&b.at).then(a_id.cmp(b_id)));
    let mut regions: Vec<(&String, &crate::model::RegionState)> = model.regions.iter().collect();
    regions.sort_by(|(a_id, a), (b_id, b)| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)).then(a_id.cmp(b_id)));
    let mut next = 0;
    let mut id = || {
        next += 1;
        MarkId(next)
    };
    let color = |color: Option<u32>| color.map(|color| color & 0x00ff_ffff);
    let markers: Vec<Marker> = markers
        .into_iter()
        .map(|(_, from)| Marker {
            color: color(from.color),
            lane: from.lane,
            ..Marker::new(id(), from.at, from.name.clone())
        })
        .collect();
    let regions: Vec<Region> = regions
        .into_iter()
        .map(|(_, from)| Region {
            color: color(from.color),
            lane: from.lane,
            ..Region::new(id(), from.start, from.end, from.name.clone())
        })
        .collect();
    Marks::from_parts(markers, regions, [])
}

/// A volume as a strip's gain, clamped to what one holds (noted when it was above).
fn gain(volume: f64, place: &Place, notes: &mut Notes) -> f64 {
    if volume > mixer::MAX_GAIN {
        notes.add(place, What::GainClamped { gain: volume });
    }
    volume.clamp(0.0, mixer::MAX_GAIN)
}

/// A track's strip: volume, pan, mute, solo, polarity, arm, monitoring
/// (`monitor_of`) and record input (`record_input_of`).
fn strip(from: &TrackState, place: &Place, notes: &mut Notes) -> Strip {
    if from.channels > 2 {
        notes.add(place, What::TrackChannels { channels: from.channels });
    }
    if !matches!(from.automation_mode.as_str(), "read" | "trim" | "") {
        notes.add(
            place,
            What::AutomationMode {
                mode: from.automation_mode.clone(),
            },
        );
    }
    Strip {
        gain: gain(from.volume, place, notes),
        pan: from.pan.clamp(-1.0, 1.0),
        muted: from.muted,
        soloed: from.soloed,
        inverted: from.phase_inverted,
        armed: from.armed,
        monitoring: match from.monitor.as_str() {
            "normal" => Monitoring::On,
            "not_when_playing" => Monitoring::Auto,
            _ => Monitoring::Off,
        },
        input: input(&from.record_input, place, notes),
        ..Strip::default()
    }
}

/// `none`, `audio:<channel>`, `midi:<device>:<channel>` (`*` every one),
/// `raw:<REAPER's I_RECINPUT>` (`record_input_name`).
fn input(name: &str, place: &Place, notes: &mut Notes) -> Option<Input> {
    let any = |part: &str| part.parse::<u8>().ok();
    let parts: Vec<&str> = name.split(':').collect();
    match parts.as_slice() {
        ["none"] | [""] => None,
        ["audio", channel] if channel.parse::<u32>().is_ok() => Some(Input::Audio {
            channel: channel.parse().unwrap_or(0),
        }),
        ["midi", device, channel] => Some(Input::Midi {
            device: any(device),
            channel: any(channel).filter(|channel| (1..=16).contains(channel)),
        }),
        ["raw", field] => match field.parse::<u32>() {
            Ok(field) if field & 4096 != 0 => {
                let (device, channel) = ((field >> 5) & 63, field & 31);
                Some(Input::Midi {
                    device: (device != 63).then_some(device as u8),
                    channel: (1..=16).contains(&channel).then_some(channel as u8),
                })
            }
            Ok(field) if field & 2048 == 0 && field & 1024 != 0 => Some(Input::Stereo { channel: field & 1023 }),
            Ok(field) => Some(Input::Audio { channel: field & 1023 }),
            Err(_) => {
                notes.add(place, What::RecordInput { input: name.to_owned() });
                None
            }
        },
        _ => {
            notes.add(place, What::RecordInput { input: name.to_owned() });
            None
        }
    }
}

/// The master's hardware outputs: each its first channel and count.
fn master_outputs(from: &[SendState]) -> Vec<MasterOutput> {
    if from.is_empty() {
        return mixer::Settings::default().master_outputs;
    }
    from.iter()
        .map(|output| MasterOutput {
            outputs: hardware(output),
            gain: output.volume.clamp(0.0, mixer::MAX_GAIN),
            muted: output.muted,
        })
        .collect()
}

/// A hardware output's channels: `dest` is the output's index, `to` its
/// first channel when set.
fn hardware(output: &SendState) -> Channels {
    let start = if output.to > 0 {
        output.to
    } else {
        output.dest.parse().unwrap_or(0)
    };
    Channels {
        start,
        count: output.to_count.clamp(1, 2),
    }
}

/// A send's channels: its first and how many (2 when it doesn't say).
fn channels(start: u32, count: u32) -> Channels {
    Channels {
        start,
        count: if count == 0 { 2 } else { count },
    }
}

/// `post_fader`, `pre_fx`, `post_fx` (`send_mode_of`).
fn tap(mode: &str) -> Tap {
    match mode {
        "pre_fx" => Tap::PreFx,
        "post_fx" => Tap::PreFader,
        _ => Tap::PostFader,
    }
}

/// `<from>><to>`, each a channel or `*` (`midi_mapping_of`).
fn midi_route(mapping: &str) -> MidiRoute {
    let (from, to) = mapping.split_once('>').unwrap_or(("*", "*"));
    let channel = |part: &str| part.parse::<u8>().ok().filter(|channel| (1..=16).contains(channel));
    MidiRoute {
        from_channel: channel(from),
        to_channel: channel(to),
    }
}

/// Every track's sends to tracks, then its hardware outputs; and each
/// send's id by (track, its place in the track's sends) for the envelopes
/// (`send:<n>:…`).
fn sends(model: &SessionModel, tracks: &Tracks<'_>, notes: &mut Notes) -> (Vec<Send>, BTreeMap<(usize, usize), SendId>) {
    let mut numbers = Numbers::default();
    let mut sends = Vec::new();
    let mut ids = BTreeMap::new();
    for (n, from) in model.tracks.iter().enumerate() {
        let place = tracks.place(n);
        let mut nowhere = 0;
        for (k, send) in from.sends.iter().enumerate() {
            let Some(to) = tracks.find(&send.dest) else {
                nowhere += 1;
                continue;
            };
            if !matches!(send.automation_mode.as_str(), "read" | "trim" | "") {
                notes.add(
                    &place,
                    What::AutomationMode {
                        mode: send.automation_mode.clone(),
                    },
                );
            }
            let id = numbers.send();
            ids.insert((n, k), id);
            sends.push(Send {
                gain: send.volume,
                pan: send.pan,
                muted: send.muted,
                mono: send.mono,
                inverted: send.phase_inverted,
                tap: tap(&send.mode),
                audio: Some(channels(send.from, send.from_count)),
                midi: send.midi.as_deref().map(midi_route),
                ..Send::new(
                    id,
                    Tracks::id(n),
                    Destination::Track {
                        track: to,
                        channels: channels(send.to, send.to_count),
                    },
                )
            });
        }
        if nowhere > 0 {
            notes.add(&place, What::SendNowhere { count: nowhere });
        }
        for output in &from.hw_outputs {
            sends.push(Send {
                gain: output.volume,
                pan: output.pan,
                muted: output.muted,
                mono: output.mono,
                inverted: output.phase_inverted,
                tap: tap(&output.mode),
                audio: Some(channels(output.from, output.from_count)),
                ..Send::new(numbers.send(), Tracks::id(n), Destination::Hardware { outputs: hardware(output) })
            });
        }
    }
    (sends, ids)
}

/// An owner's effects as a signal chain of one layer, each effect a block
/// with its id, name, on/off, offline, parameter values and saved state;
/// each effect's block by its guid, for its envelopes. The state is the
/// store's blob: as text when it is UTF-8, else `base64:` and its base64.
fn chain(
    owner: Chain,
    effects: &[FxState],
    source: &ModelSource,
    numbers: &mut Numbers,
    found: &mut BTreeMap<String, BlockId>,
    place: &Place,
    notes: &mut Notes,
) -> effect_chains::OwnedChain {
    let mut slots = Vec::new();
    let mut rig = None;
    for fx in effects {
        if (matches!(fx.plugin.as_str(), "Signal Dev" | "Signal")
            || Path::new(&fx.plugin)
                .file_name()
                .is_some_and(|n| n == "Signal Dev.clap" || n == "Signal.clap"))
            && rig.is_none()
            && let Some(mut preset) = fx
                .state
                .as_ref()
                .and_then(|key| source.blobs.get(key))
                .and_then(|b| crate::legacy_signal::decode(b))
            && !preset.lanes.is_empty()
        {
            for lane in &mut preset.lanes {
                for block in &mut lane.blocks {
                    block.id = numbers.slot().text();
                    block.bypass |= !fx.enabled || preset.bypass;
                    block.unloaded |= fx.offline;
                }
            }
            preset.bypass = false;
            rig = Some((slots.len(), preset));
            continue;
        }
        let plugin = match fx.plugin.as_str() {
            "FTS Guide" | "fts.guide:click" | "fts.guide:count" | "fts.guide:guide" => "fts:guide",
            "FTS EQ" => "fts:eq",
            "FTS Comp" => "fts:comp",
            "FTS Saturate" => "fts:saturation",
            "FTS Gate" => "fts:gate",
            "FTS Reverb" => "fts:reverb",
            other => other,
        };
        if plugin_host::PluginId::parse(plugin).is_err() {
            notes.add(
                place,
                What::NoHostFormat {
                    name: fx.name.clone(),
                    effect: fx.plugin.clone(),
                },
            );
            continue;
        }
        let id = numbers.slot();
        found.insert(fx.guid.clone(), id);
        let state = fx.state.as_ref().and_then(|name| match source.blobs.get(name) {
            Some(bytes) => Some(state_text(bytes)),
            None => {
                notes.add(place, What::StateMissing { name: fx.name.clone() });
                None
            }
        });
        if !fx.config.is_empty() {
            notes.add(
                place,
                What::EffectConfig {
                    name: fx.name.clone(),
                    count: fx.config.len(),
                },
            );
        }
        slots.push(Slot {
            enabled: fx.enabled,
            offline: fx.offline,
            params: fx
                .params
                .iter()
                .map(|(index, value)| ParamValue {
                    index: *index,
                    value: *value,
                })
                .collect(),
            state,
            ..Slot::new(id, EffectId::new(plugin.to_owned()), fx.name.clone())
        });
    }
    let mut chain = effect_chains::slots::chain_of(&effect_chains::owner_name(owner), &slots).expect("checked effect IDs");
    if let Some((at, mut preset)) = rig {
        let mut before = std::mem::take(&mut chain.lanes[0].blocks);
        let after = before.split_off(at);
        let output = preset.lanes.iter().position(|l| l.to.is_none()).unwrap_or(0);
        preset.lanes[0].blocks.splice(0..0, before);
        preset.lanes[output].blocks.extend(after);
        chain = preset;
    }
    effect_chains::OwnedChain { owner, chain }
}

/// Port-mode instances shared hit detection in the old host. Reuse each
/// audio sidechain and send the matching trigger's MIDI to the sample strip.
fn connect_ports(parts: &mut Parts, numbers: &mut Numbers) {
    let mut ports = BTreeMap::new();
    for (index, fx) in parts.effects.iter().enumerate() {
        if let Chain::Track(id) = fx.owner
            && let [layer] = fx.chain.lanes.as_slice()
            && let Some(trigger) = &layer.trigger
        {
            ports.insert(layer.name.clone(), (id, index, trigger.threshold_db));
        }
    }
    let mut next = parts.sends.iter().map(|s| s.id.0).max().unwrap_or_default();
    let mut triggers = BTreeMap::new();
    let mut destinations = std::collections::BTreeSet::new();
    for fx in &mut parts.effects {
        let Chain::Track(id) = fx.owner else { continue };
        for block in fx.chain.lanes.iter_mut().flat_map(|l| &mut l.blocks) {
            let Some(&(from, index, threshold)) = block.key.as_ref().and_then(|k| ports.get(k)) else {
                continue;
            };
            match block.kind.processor().id.as_str() {
                "gate"
                    if parts.sends.iter().any(|s| {
                        s.from == from && matches!(s.to, Destination::Track { track, channels } if track == id && channels.start == 2)
                    }) =>
                {
                    block.key = Some("sidechain".into());
                    block.phase = None;
                }
                "drum"
                    if let Some(asset) = &block.asset
                        && Path::new(&asset.path).extension().is_some_and(|ext| ext == "signalengine") =>
                {
                    let mut sampler = signal::Block::signal(&block.id, "sampler")
                        .param("gain", block.params.get("level").copied().unwrap_or_default() as f32);
                    sampler.state = Some(asset.path.clone());
                    sampler.name = block.name.clone();
                    sampler.bypass = block.bypass;
                    sampler.unloaded = block.unloaded;
                    let mut trigger = signal::Block::signal(numbers.slot().text(), "drum-trigger").param("threshold", threshold);
                    for (key, to) in [("note", "note"), ("dynamics", "dynamics"), ("velocity", "vel_max")] {
                        if let Some(value) = block.params.get(key) {
                            trigger.params.insert(to.into(), *value);
                        }
                    }
                    triggers.insert(index, trigger);
                    *block = sampler;
                    destinations.insert((from, id));
                }
                _ => {}
            }
        }
    }
    // A remote hit in a port preset becomes a local MIDI-only layer.
    // Match the trigger note emitted for the corresponding sample.
    for fx in &mut parts.effects {
        let Chain::Track(id) = fx.owner else { continue };
        let keys = fx.chain.outside_keys().into_iter().map(str::to_owned).collect::<Vec<_>>();
        for name in keys {
            let Some(&(from, index, threshold_db)) = ports.get(&name) else {
                continue;
            };
            let Some(trigger) = triggers.get(&index) else { continue };
            let note = trigger.params.get("note").map_or(36, |n| *n as u8);
            fx.chain.lanes.push(signal::Layer {
                name,
                trigger: Some(signal::Trigger {
                    threshold_db,
                    note: Some(note),
                }),
                ..Default::default()
            });
            destinations.insert((from, id));
        }
        if fx.chain.lanes.len() > 1 {
            for block in fx.chain.lanes.iter_mut().flat_map(|l| &mut l.blocks) {
                // Signal calls the legacy saturator drive inside a layered preset.
                if block.name == "FTS Saturate" && block.kind.processor().id == "saturation" {
                    block.kind = signal::BlockKind::Signal("drive".into());
                }
            }
        }
    }
    for (from, to) in destinations {
        next += 1;
        let mut send = Send::to_track(SendId(next), from, to);
        send.audio = None;
        send.midi = Some(MidiRoute::default());
        parts.sends.push(send);
    }
    for (index, trigger) in triggers {
        let layer = &mut parts.effects[index].chain.lanes[0];
        layer.trigger = None;
        layer.blocks.push(trigger);
    }
}

/// A saved state as a block keeps one: text as it is, other bytes as
/// `base64:` and their base64.
pub(crate) fn state_text(bytes: &[u8]) -> String {
    use base64::Engine as _;
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.starts_with("base64:") => text.to_owned(),
        _ => format!("base64:{}", base64::engine::general_purpose::STANDARD.encode(bytes)),
    }
}

/// What envelope keys find: effects by guid, sends by (track, place).
struct Ids<'a> {
    slots: &'a BTreeMap<String, BlockId>,
    sends: &'a BTreeMap<(usize, usize), SendId>,
}

/// An envelope key's target (`envelope_ref`): on a track (`owner`, with
/// its place in the model) or the master (`None`).
fn target(key: &str, owner: Option<(TrackId, usize)>, ids: &Ids<'_>) -> Option<Target> {
    if let Some(rest) = key.strip_prefix("fx:") {
        let (fx, param) = rest.rsplit_once(':')?;
        return Some(Target::Parameter {
            slot: *ids.slots.get(fx)?,
            index: param.parse().ok()?,
        });
    }
    if let Some(rest) = key.strip_prefix("send:") {
        let (n, kind) = rest.split_once(':')?;
        let (_, track) = owner?;
        let send = *ids.sends.get(&(track, n.parse().ok()?))?;
        return Some(match kind {
            "pan" => Target::SendPan(send),
            "mute" => Target::SendMute(send),
            _ => Target::SendVolume(send),
        });
    }
    Some(match (owner, key) {
        (Some((track, _)), "volume") => Target::Volume(track),
        (Some((track, _)), "volume_prefx") => Target::VolumePreFx(track),
        (Some((track, _)), "pan") => Target::Pan(track),
        (Some((track, _)), "pan_prefx") => Target::PanPreFx(track),
        (Some((track, _)), "width") => Target::Width(track),
        (Some((track, _)), "width_prefx") => Target::WidthPreFx(track),
        (Some((track, _)), "mute") => Target::Mute(track),
        (Some((track, _)), named) if named.starts_with("named:") => Target::Other {
            track,
            name: named.trim_start_matches("named:").to_owned(),
        },
        (None, "volume" | "volume_prefx") => Target::MasterVolume,
        (None, "pan" | "pan_prefx") => Target::MasterPan,
        _ => return None,
    })
}

/// An envelope mode by name (`mode_of`).
fn mode(name: &str) -> Mode {
    match name {
        "read" => Mode::Read,
        "touch" => Mode::Touch,
        "write" => Mode::Write,
        "latch" => Mode::Latch,
        "latch_preview" => Mode::LatchPreview,
        "off" => Mode::Off,
        _ => Mode::TrimRead,
    }
}

/// A track's (or the master's) envelopes, in key order. Each point's shape
/// is REAPER's number (`shape_number`). A mute envelope's value is turned
/// over, as the REAPER import turns it: the engine's 1 plays.
fn envelopes(
    owner: Option<(TrackId, usize)>,
    from: &BTreeMap<String, EnvelopeState>,
    ids: &Ids<'_>,
    numbers: &mut Numbers,
    place: &Place,
    notes: &mut Notes,
) -> Vec<Envelope> {
    let mut out = Vec::new();
    for (key, envelope) in from {
        let Some(target) = target(key, owner, ids) else {
            notes.add(place, What::Envelope { key: key.clone() });
            continue;
        };
        if !envelope.items.is_empty() {
            notes.add(
                place,
                What::AutomationItems {
                    count: envelope.items.len(),
                },
            );
        }
        let mute = matches!(target, Target::Mute(_) | Target::SendMute(_));
        out.push(Envelope {
            points: envelope
                .points
                .iter()
                .map(|point| Point {
                    at: point.at,
                    value: if mute { 1.0 - point.value.clamp(0.0, 1.0) } else { point.value },
                    shape: Shape::from_reaper(i32::from(point.shape)),
                    tension: point.tension,
                })
                .collect(),
            // Old Studio's mode was the envelope's: folded into its
            // track's (`off` bypasses the envelope instead).
            saved_mode: Some(mode(&envelope.mode)),
            visible: envelope.visible,
            armed: envelope.armed,
            height: (envelope.own_lane && envelope.lane_height > 0).then_some(envelope.lane_height),
            ..Envelope::new(numbers.envelope(), target)
        });
    }
    out
}

/// A track's fixed lanes: each with an id, named as the model names them
/// (an unnamed one by its number); the comp areas as comps, one per comp
/// lane, named as that lane; the record lane; and the choice: the first
/// lane that plays (`play_mask`), the rest noted. Gives the comping and
/// each lane index's id, for the items' `fixed_lane`.
fn lanes(from: &TrackState, numbers: &mut Numbers, place: &Place, notes: &mut Notes) -> Option<(Comping, Vec<LaneId>)> {
    let count = from.lanes.count;
    if count == 0 {
        return None;
    }
    let ids: Vec<LaneId> = (0..count).map(|_| numbers.lane()).collect();
    let name = |n: u32| {
        from.lanes
            .names
            .get(n as usize)
            .filter(|name| !name.is_empty())
            .cloned()
            .unwrap_or_else(|| (n + 1).to_string())
    };
    let lane = |n: u32| ids.get(n as usize).copied();
    let lanes: Vec<Lane> = ids.iter().zip(0..).map(|(id, n)| Lane::new(*id, name(n))).collect();
    let mut by_comp: BTreeMap<u32, Vec<Area>> = BTreeMap::new();
    for area in &from.comping.areas {
        let Some(source) = lane(area.source_lane) else { continue };
        by_comp.entry(area.comp_lane).or_default().push(Area {
            start: area.start,
            end: area.end,
            lane: source,
            fade_in: area.fade_in,
            fade_out: area.fade_out,
        });
    }
    let comps: Vec<Comp> = by_comp
        .into_iter()
        .map(|(comp_lane, areas)| Comp {
            areas,
            ..Comp::new(numbers.comp(), name(comp_lane))
        })
        .collect();
    let playing: Vec<u32> = (0..count.min(64)).filter(|n| from.lanes.play_mask & (1 << n) != 0).collect();
    if playing.len() > 1 {
        notes.add(place, What::SeveralLanesPlay { count: playing.len() });
    }
    let choice = playing.first().and_then(|n| lane(*n)).map(Choice::Lane);
    let record = from.comping.record_lane.and_then(lane);
    Some((Comping::from_parts(lanes, record, comps, choice), ids))
}

/// The groups: every track's masks by family (`grouping_of`), as REAPER's
/// `GROUP_FLAGS` fields (1-based; `group::from_flags`).
fn groups(model: &SessionModel, tracks: &[TrackEntry]) -> group::Groups {
    const FIELDS: [(&str, usize); 25] = [
        ("volume_lead", 1),
        ("volume_follow", 2),
        ("pan_lead", 3),
        ("pan_follow", 4),
        ("mute_lead", 5),
        ("mute_follow", 6),
        ("solo_lead", 7),
        ("solo_follow", 8),
        ("recarm_lead", 9),
        ("recarm_follow", 10),
        ("polarity_lead", 11),
        ("polarity_follow", 12),
        ("automode_lead", 13),
        ("automode_follow", 14),
        ("volume_reverse", 15),
        ("pan_reverse", 16),
        ("no_lead_when_follow", 17),
        ("width_reverse", 18),
        ("width_lead", 19),
        ("width_follow", 20),
        ("vca_lead", 21),
        ("vca_follow", 22),
        ("vca_prefx_follow", 23),
        ("media_edit_lead", 24),
        ("media_edit_follow", 25),
    ];
    let flags = model
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| !track.grouping.is_empty())
        .map(|(n, track)| {
            let mut flags: group::Flags = [0; group::FIELDS];
            for (name, field) in FIELDS {
                if let (Some(mask), Some(slot)) = (track.grouping.get(name), flags.get_mut(field - 1)) {
                    *slot = *mask;
                }
            }
            (Tracks::id(n), flags)
        });
    let found = group::from_flags(flags, []);
    let all = track::Tracks::from_tracks(tracks.iter().map(|entry| entry.track.clone()));
    group::Groups::from_parts(found, true, &all)
}

/// Every item, in track order then by position (then guid), numbered so.
fn items(
    model: &SessionModel,
    tracks: &Tracks<'_>,
    lane_ids: &BTreeMap<usize, Vec<LaneId>>,
    media: &Media<'_>,
    numbers: &mut Numbers,
    parts: &mut Parts,
    notes: &mut Notes,
) {
    let mut ordered: Vec<(usize, &String, &ItemState)> = Vec::new();
    let mut outside = 0;
    for (guid, item) in &model.items {
        match tracks.index(&item.track) {
            Some(n) => ordered.push((n, guid, item)),
            None => outside += 1,
        }
    }
    if outside > 0 {
        notes.add(&Place::Project, What::ItemsOutsideTracks { count: outside });
    }
    ordered.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.position.total_cmp(&b.2.position)).then(a.1.cmp(b.1)));
    let mut marks = BTreeMap::<&str, Vec<_>>::new();
    for marker in model.take_markers.values() {
        marks.entry(&marker.source).or_default().push(marker);
    }
    let mut kept = std::collections::BTreeSet::new();
    for (n, guid, from) in ordered {
        let track = &model.tracks[n];
        let place = Place::Item {
            track: n + 1,
            track_name: track.name.clone(),
            item: from.take.name.clone(),
            at: from.position,
        };
        let id = ItemId(parts.items.len() as u64 + 1);
        let lane = from
            .fixed_lane
            .and_then(|lane| lane_ids.get(&n).and_then(|ids| ids.get(lane as usize)).copied());
        if let Some((mut item, takes)) = carried_item(from, id, Tracks::id(n), lane, media, numbers, &place, notes) {
            for (index, take) in from.takes().into_iter().enumerate() {
                let own = takes.as_ref().and_then(|c| c.lanes().get(index)).map(|l| l.id);
                if !take.volume.is_empty() {
                    let target = own.map_or(Target::ItemVolume(id), |lane| Target::TakeVolume { item: id, lane });
                    if item.kind == audio_item::KIND
                        && take
                            .volume
                            .iter()
                            .all(|p| p.at.is_finite() && (0.0..=automation::MAX_GAIN).contains(&p.value))
                    {
                        let mut ride = Envelope::new(numbers.envelope(), target);
                        ride.points = take.volume.iter().map(|p| Point::new(p.at, p.value)).collect();
                        ride.points.sort_by(|a, b| a.at.total_cmp(&b.at));
                        parts.envelopes.push(ride);
                    } else {
                        notes.add(&place, What::TakeVolume { points: take.volume.len() });
                    }
                }
                let Some(lane) = own.or(item.lane) else { continue };
                let local = format!("take:{guid}:{index}");
                let source = take.source.as_deref().unwrap_or_default();
                let mut markers = Vec::new();
                for marker in [source, &local].into_iter().filter_map(|s| marks.get(s)).flatten() {
                    // A recording can be cut into thousands of items. Attach only
                    // the part of its marker list that overlaps this slice.
                    if marker.end.unwrap_or(marker.at) < take.start_offset || marker.at >= take.start_offset + item.length * item.rate {
                        continue;
                    }
                    markers.push(item::TakeMarker {
                        id: item::TakeMarkerId(markers.len() as u64 + 1),
                        at: marker.at,
                        length: marker.end.map(|end| (end - marker.at).max(0.0)),
                        color: marker.color,
                        name: marker.name.clone(),
                    });
                    if marker.hit.is_none() && marker.note.is_empty() {
                        kept.insert((&marker.source, &marker.id));
                    }
                }
                if !markers.is_empty() {
                    markers.sort_by(|a, b| a.at.total_cmp(&b.at));
                    if let Some(t) = item.takes.iter_mut().find(|t| t.lane == lane) {
                        t.markers = markers;
                    } else {
                        let mut t = item::Take::new(lane, item.offset, item.data.clone());
                        t.markers = markers;
                        item.takes.push(t);
                    }
                }
            }
            if let Some(comping) = takes {
                parts.compings.push(OwnedComping {
                    owner: Owner::Item(item.id),
                    comping,
                });
            }
            parts.items.push(item);
        }
    }
    let count = model.take_markers.len() - kept.len();
    if count > 0 {
        notes.add(&Place::Project, What::TakeMarkers { count });
    }
}

/// An item from the model's, and the comping of its takes when it has
/// more than one; or `None` (noted) when the project can't hold it.
#[allow(
    clippy::too_many_arguments,
    reason = "the REAPER import's shape: the item, where it goes, and the notebook"
)]
fn carried_item(
    from: &ItemState,
    id: ItemId,
    track: TrackId,
    lane: Option<LaneId>,
    media: &Media<'_>,
    numbers: &mut Numbers,
    place: &Place,
    notes: &mut Notes,
) -> Option<(Item, Option<Comping>)> {
    let take = &from.take;
    let takes = from.takes();
    let mut item = match kind(take) {
        Kind::Midi => {
            if takes.len() > 1 {
                notes.add(place, What::Takes { count: takes.len() });
            }
            midi(take, place, notes).item(id, track, from.position, from.length)
        }
        Kind::Video(source) => {
            notes.add(place, What::VideoSound);
            if takes.len() > 1 {
                notes.add(place, What::Takes { count: takes.len() });
            }
            video_item::VideoItem::new(media.path(source)).item(id, track, from.position, from.length)
        }
        Kind::Audio(source) => audio(from, take, source, media, place, notes).item(id, track, from.position, from.length),
        Kind::Nothing(_) if take.source_type == "unknown" && take.source.is_none() && !take.name.is_empty() => {
            notes.add(place, What::MissingSource);
            let mut empty = midi(take, place, notes).item(id, track, from.position, from.length);
            empty.data.insert("missing_source".into(), KindValue::Text(take.name.clone()));
            empty
        }
        Kind::Nothing(what) => {
            notes.add(place, What::NoAudio { source: what });
            return None;
        }
    };
    item.lane = lane;
    common(from, take, &mut item, place, notes);
    if !item.is_valid() {
        notes.add(place, What::Unplayable { length: from.length });
        return None;
    }
    // An audio item's takes: a lane of the item's own comping each, the
    // playing one chosen; the others' content kept by lane.
    let mut comping = None;
    if item.kind == audio_item::KIND && takes.len() > 1 {
        let mut lanes = Vec::new();
        let mut chosen = None;
        for (n, other) in takes.iter().enumerate() {
            let lane = numbers.lane();
            let name = if other.name.is_empty() {
                format!("Take {}", n + 1)
            } else {
                other.name.clone()
            };
            lanes.push(Lane::new(lane, name));
            if std::ptr::eq(*other, take) {
                chosen = Some(lane);
                continue;
            }
            let data = match kind(other) {
                Kind::Audio(source) => {
                    audio(from, other, source, media, place, notes)
                        .item(ItemId(0), TrackId(0), 0.0, 1.0)
                        .data
                }
                Kind::Midi | Kind::Video(_) | Kind::Nothing(_) => {
                    notes.add(place, What::TakeNotAudio { take: other.name.clone() });
                    KindData::new()
                }
            };
            take_notes(other, place, notes);
            item.takes.push(item::Take::new(lane, other.start_offset, data));
        }
        comping = Some(Comping::from_parts(lanes, None, [], chosen.map(Choice::Lane)));
    }
    Some((item, comping))
}

/// What a take is (`source_type_of`; a MIDI take by its flag).
enum Kind<'a> {
    Audio(&'a str),
    Midi,
    Video(&'a str),
    Nothing(String),
}

fn kind(take: &TakeState) -> Kind<'_> {
    if take.midi || take.source_type == "midi" {
        return Kind::Midi;
    }
    match (take.source_type.as_str(), take.source.as_deref()) {
        ("video", Some(source)) => Kind::Video(source),
        ("audio" | "", Some(source)) => Kind::Audio(source),
        (kind, _) => Kind::Nothing(if kind.is_empty() { "none".into() } else { kind.to_owned() }),
    }
}

/// An audio take as an audio item's fields: its source, the item's volume
/// × its own gain, its channel mode (0 normal, 2 mono, 3 left, 4 right;
/// 1, reversed, noted).
fn audio(from: &ItemState, take: &TakeState, source: &str, media: &Media<'_>, place: &Place, notes: &mut Notes) -> AudioItem {
    let gain = from.volume * take.gain;
    if gain > audio_item::MAX_GAIN {
        notes.add(place, What::GainClamped { gain });
    }
    AudioItem {
        gain: gain.clamp(0.0, audio_item::MAX_GAIN),
        channels: match take.channel_mode {
            0 => ChannelMode::Normal,
            2 => ChannelMode::Mono,
            3 => ChannelMode::Left,
            4 => ChannelMode::Right,
            other => {
                notes.add(place, What::ChannelMode { mode: other });
                ChannelMode::Normal
            }
        },
        ..AudioItem::new(media.path(source))
    }
}

/// A MIDI take's notes and channel messages, from quarter notes (the
/// model's, as `daw_proto`'s `start_ppq`) to ticks.
fn midi(take: &TakeState, place: &Place, notes: &mut Notes) -> MidiItem {
    let ticks = |quarters: f64| (quarters * TICKS_PER_QUARTER as f64).round() as i64;
    let mut content = MidiItem::new();
    for (n, note) in take.notes.iter().enumerate() {
        content.notes.insert(
            NoteId(n as u64 + 1),
            Note {
                channel: note.channel & 0x0f,
                muted: note.muted,
                ..Note::new(
                    ticks(note.start).max(0),
                    ticks(note.length).max(1),
                    note.pitch & 0x7f,
                    note.velocity.clamp(1, 127),
                )
            },
        );
    }
    let events = &take.midi_events;
    let channel = |at: f64, channel: u8, message| Event {
        at: ticks(at).max(0),
        body: Body::Channel {
            channel: channel & 0x0f,
            message,
            shape: CurveShape::Square,
        },
    };
    let mut list: Vec<Event> = Vec::new();
    list.extend(events.ccs.iter().map(|cc| {
        channel(
            cc.at,
            cc.channel,
            Message::Controller {
                controller: cc.controller & 0x7f,
                value: cc.value & 0x7f,
            },
        )
    }));
    list.extend(events.pitch_bends.iter().map(|bend| {
        channel(
            bend.at,
            bend.channel,
            Message::PitchBend {
                value: bend.value.clamp(-8192, 8191),
            },
        )
    }));
    list.extend(events.program_changes.iter().map(|program| {
        channel(
            program.at,
            program.channel,
            Message::Program {
                program: program.program & 0x7f,
            },
        )
    }));
    list.extend(events.channel_pressures.iter().map(|pressure| {
        channel(
            pressure.at,
            pressure.channel,
            Message::ChannelPressure {
                pressure: pressure.pressure & 0x7f,
            },
        )
    }));
    list.extend(events.poly_pressures.iter().map(|pressure| {
        channel(
            pressure.at,
            pressure.channel,
            Message::PolyPressure {
                note: pressure.note & 0x7f,
                pressure: pressure.pressure & 0x7f,
            },
        )
    }));
    let mut left = events.note_expressions.len();
    for sysex in &events.sysex {
        if sysex.data.first() == Some(&0xf0) && sysex.data.last() == Some(&0xf7) {
            list.push(Event {
                at: ticks(sysex.at).max(0),
                body: Body::Sysex { bytes: sysex.data.clone() },
            });
        } else {
            left += 1;
        }
    }
    if left > 0 {
        notes.add(place, What::MidiEvents { count: left });
    }
    list.sort_by_key(|event| event.at);
    for (n, event) in list.into_iter().enumerate() {
        content.events.insert(EventId(n as u64 + 1), event);
    }
    content
}

/// What every kind takes from the model's item and its playing take:
/// offset, rate, pitch, fades (`fade_shape`), mute, lock, timebase
/// (`beat_attach_of`), snap offset, loop, group, colour, label and stretch
/// markers.
fn common(from: &ItemState, take: &TakeState, item: &mut Item, place: &Place, notes: &mut Notes) {
    item.offset = take.start_offset;
    item.rate = take.playrate;
    item.pitch = take.pitch;
    item.preserve_pitch = take.preserve_pitch;
    item.fade_in = fade(from.fade_in, &from.fade_in_shape);
    item.fade_out = fade(from.fade_out, &from.fade_out_shape);
    item.keep_overlapping_fades();
    item.muted = from.muted;
    item.locked = from.locked;
    item.timebase = match from.timing.beat_attach.as_str() {
        "beats" => Some(Timebase::Beats),
        "beats_position" => Some(Timebase::BeatsPosition),
        _ => None,
    };
    item.snap_offset = from.snap_offset.clamp(0.0, item.length.max(0.0));
    item.loop_source = from.loop_source;
    item.group = from.timing.group.filter(|group| *group > 0);
    item.color = from.color.map(|color| color & 0x00ff_ffff);
    item.notes.clone_from(&from.label);
    item.stretch_markers = take
        .stretch
        .iter()
        .map(|marker| StretchMarker {
            slope: marker.slope.clamp(-1.0, 1.0),
            ..StretchMarker::new(marker.at, marker.source)
        })
        .collect();
    if from.timing.auto_stretch {
        notes.add(place, What::AutoStretch);
    }
    // Old Studio's item start offset is its playing take's, lifted onto
    // the item for drawing (`daw-proto` `item/item.rs:84` at `6985ad98f`),
    // and that is carried as the item's offset: only one that differs from
    // its take's is something left out (Unbreakable reported 25,399 that
    // didn't).
    let lifted = from.timing.start_offset;
    if lifted != 0.0 && (lifted - take.start_offset).abs() > 1e-9 {
        notes.add(
            place,
            What::StartOffset {
                seconds: from.timing.start_offset,
            },
        );
    }
    take_notes(take, place, notes);
}

/// What a take holds beyond its content.
fn take_notes(take: &TakeState, place: &Place, notes: &mut Notes) {
    if take.color.is_some() {
        notes.add(place, What::TakeColor);
    }

    if !take.envelopes.is_empty() {
        notes.add(
            place,
            What::TakeEnvelopes {
                kinds: take.envelopes.keys().cloned().collect(),
            },
        );
    }
    if take.stretch_mode != 0 {
        notes.add(place, What::StretchMode { mode: take.stretch_mode });
    }
}

/// A fade, its shape by name.
fn fade(seconds: f64, shape: &str) -> Fade {
    Fade {
        seconds: seconds.max(0.0),
        shape: match shape {
            "fast_start" => FadeShape::FastStart,
            "fast_end" => FadeShape::FastEnd,
            "fast_start_steep" => FadeShape::FastStartSteep,
            "fast_end_steep" => FadeShape::FastEndSteep,
            "slow_start_end" => FadeShape::SlowStartEnd,
            "slow_start_end_steep" => FadeShape::SlowStartEndSteep,
            _ => FadeShape::Linear,
        },
        curve: 0.0,
    }
}

#[test]
fn a_sample_port_gets_midi_from_its_own_trigger() {
    let mut parts = Parts::default();
    let mut chain = signal::Chain::serial("Trigger", vec![]);
    chain.lanes[0].name = "Trigger".into();
    chain.lanes[0].trigger = Some(signal::Trigger {
        threshold_db: -27.,
        note: None,
    });
    parts.effects.push(effect_chains::OwnedChain {
        owner: Chain::Track(TrackId(1)),
        chain,
    });
    let mut drum = signal::Block::signal("10", "drum").param("note", 41.);
    drum.key = Some("Trigger".into());
    drum.asset = Some(signal::AssetRef {
        path: "Kick.signalengine".into(),
        blake3: None,
    });
    parts.effects.push(effect_chains::OwnedChain {
        owner: Chain::Track(TrackId(2)),
        chain: signal::Chain::serial("Sample", vec![drum]),
    });
    let mut duck = signal::Block::signal("11", "dyn_eq");
    duck.key = Some("Trigger".into());
    parts.effects.push(effect_chains::OwnedChain {
        owner: Chain::Track(TrackId(3)),
        chain: signal::Chain::serial("Rooms", vec![duck]),
    });
    connect_ports(&mut parts, &mut Numbers::default());
    assert_eq!(parts.sends.len(), 2);
    assert_eq!(parts.effects[2].chain.lanes[1].trigger.as_ref().unwrap().note, Some(41));
    let send = &parts.sends[0];
    assert_eq!(send.from, TrackId(1));
    assert!(send.audio.is_none() && send.midi.is_some());
    assert!(parts.effects[0].chain.lanes[0].trigger.is_none());
    assert_eq!(parts.effects[0].chain.lanes[0].blocks[0].params["threshold"], -27.);
    assert_eq!(
        parts.effects[1].chain.lanes[0].blocks[0].state.as_deref(),
        Some("Kick.signalengine")
    );
}
