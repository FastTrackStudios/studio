//! What a REAPER project holds beyond tracks and items, carried onto the
//! project's parts: the tempo map, markers and regions, the master's
//! strip, each track's strip, parent send, receives and hardware outputs,
//! effect chains (each effect as its id and its raw state) and envelopes.
//! Each rule cites the old loader's where it had one
//! (`daw/standalone/src/project_loader.rs` at `6985ad98f`).

use automation::{Envelope, EnvelopeId, Mode, Target};
use curve::{Point, Shape};
use effect_chains::old::{EffectId, Slot};
use effect_chains::{BlockId, Owner as Chain};
use group::Groups;
use marker::{MarkId, Marker, Marks, Region};
use mixer::{Input, Look, MasterOutput, MidiOutput, Monitoring, PanMode, Settings, Strip};
use note_map::{NoteMap, Row};
use project::TrackEntry;
use routing::{Channels, Destination, MidiRoute, Send, SendId, Tap};
use rpp::{
    FxChainNode, FxPlugin, PluginType, ReaperProject,
    facade::{MidiDestinationChannel, MidiSourceChannel},
    plugin_state::SavedState,
    types::{
        envelope::EnvelopePointShape,
        fx_chain::FxParamEnvelope,
        track::{MonitorMode, TrackSoloState},
    },
};
use tempo_map::{TempoMap, TimeSignature};
use track::TrackId;

use crate::{Notes, Place, What, track_id};

/// The tempo map: the project's tempo and meter (`TEMPO`), and every
/// change (`TEMPOENVEX`'s points), shapes and meters with them.
pub(crate) fn tempo(file: &ReaperProject) -> TempoMap {
    let envelope = file.tempo_envelope.as_ref();
    let (bpm, signature) = match (file.properties.tempo, envelope) {
        (Some((bpm, numerator, denominator, _)), _) => (bpm, TimeSignature::new(numerator.max(1) as u32, denominator.max(1) as u32)),
        (None, Some(envelope)) => (
            envelope.default_tempo,
            TimeSignature::new(
                envelope.default_time_signature.0.max(1) as u32,
                envelope.default_time_signature.1.max(1) as u32,
            ),
        ),
        (None, None) => (120.0, TimeSignature::COMMON),
    };
    let points = envelope
        .map(|envelope| envelope.to_tempo_map().points().to_vec())
        .unwrap_or_default();
    TempoMap::from_points(bpm, signature, points)
}

/// REAPER's colour as the contracts keep one, `0xRRGGBB`. REAPER writes
/// `0x01BBGGRR`: the Windows `RGB()` order (red in the low byte) on every
/// platform, with `0x0100_0000` set when a colour was chosen; without that
/// flag (0, or the theme's) there's none, never black.
pub(crate) fn color(native: i32) -> Option<u32> {
    let native = native as u32;
    if native & 0x0100_0000 == 0 {
        return None;
    }
    let (red, green, blue) = (native & 0xff, (native >> 8) & 0xff, (native >> 16) & 0xff);
    Some(red << 16 | green << 8 | blue)
}

/// Markers and regions, with REAPER's numbers, colours and lanes,
/// numbered in time order so opening a file twice gives the same ids.
pub(crate) fn marks(file: &ReaperProject) -> Marks {
    let in_order = |list: &[rpp::MarkerRegion]| {
        let mut list: Vec<rpp::MarkerRegion> = list.to_vec();
        list.sort_by(|a, b| {
            a.position
                .total_cmp(&b.position)
                .then(
                    a.end_position
                        .unwrap_or(a.position)
                        .total_cmp(&b.end_position.unwrap_or(b.position)),
                )
                .then(a.id.cmp(&b.id))
                .then(a.name.cmp(&b.name))
        });
        list
    };
    let (markers, regions) = (in_order(&file.markers_regions.markers), in_order(&file.markers_regions.regions));
    let number = |id: i32| u32::try_from(id).ok();
    let lane = |lane: Option<i32>| lane.and_then(|lane| u32::try_from(lane).ok());
    let mut next = 0;
    let mut id = || {
        next += 1;
        MarkId(next)
    };
    let markers: Vec<Marker> = markers
        .iter()
        .map(|from| Marker {
            color: color(from.color),
            lane: lane(from.lane),
            number: number(from.id),
            ..Marker::new(id(), from.position, from.name.clone())
        })
        .collect();
    let regions: Vec<Region> = regions
        .iter()
        .map(|from| Region {
            color: color(from.color),
            lane: lane(from.lane),
            number: number(from.id),
            ..Region::new(id(), from.position, from.end_position.unwrap_or(from.position), from.name.clone())
        })
        .collect();
    let mut lanes = Vec::new();
    for lane in &file.ruler_lanes {
        let Ok(index) = usize::try_from(lane.index) else { continue };
        if index <= marker::MAX_LANES {
            if lanes.len() <= index {
                lanes.resize(index + 1, String::new());
            }
            lanes[index].clone_from(&lane.name);
        }
    }
    Marks::from_parts(markers, regions, lanes)
}

/// The master's strip: `MASTER_VOLUME`'s volume and pan, and
/// `MASTERMUTESOLO`'s lowest bit for mute.
pub(crate) fn master(file: &ReaperProject, notes: &mut Notes) -> Strip {
    let properties = &file.properties;
    let (gain, pan) = properties.master_volume.map_or((1.0, 0.0), |(gain, pan, ..)| (gain, pan));
    if gain > mixer::MAX_GAIN {
        notes.add(&Place::Master, What::GainClamped { gain });
    }
    Strip {
        gain: gain.clamp(0.0, mixer::MAX_GAIN),
        pan: pan.clamp(-1.0, 1.0),
        muted: properties.master_mute_solo.is_some_and(|bits| bits & 1 != 0),
        pan_mode: properties.master_pan_mode.and_then(PanMode::from_reaper),
        ..Strip::default()
    }
}

/// The mixer's settings: the project's pan mode (`PANMODE`) and law
/// (`PANLAW`, which the reader keeps whole: only 1, 0 dB, is carried), and
/// the master's hardware outputs (`MASTERHWOUT`, each line one: its first
/// channel, mono bit, linear gain and mute). None that names a channel: the default, outputs 1 and 2.
pub(crate) fn mixing(file: &ReaperProject) -> Settings {
    let properties = &file.properties;
    let master_outputs: Vec<MasterOutput> = properties
        .master_hw_out
        .iter()
        .filter(|&&(output, ..)| output >= 0)
        .map(|&(output, _, gain, _, mute, ..)| MasterOutput {
            outputs: channels(output).unwrap_or_default(),
            gain,
            muted: mute != 0,
        })
        .collect();
    let master_outputs = if master_outputs.is_empty() {
        Settings::default().master_outputs
    } else {
        master_outputs
    };
    Settings {
        pan_mode: properties.pan_mode.and_then(PanMode::from_reaper).unwrap_or_default(),
        pan_law: properties
            .pan_law
            .filter(|law| (mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW).contains(law))
            .unwrap_or(Settings::default().pan_law),
        master_outputs,
        ..Settings::default()
    }
}

/// A track's look: its colour (`PEAKCOL`, as markers' are read), and
/// where it's shown (`SHOWINMIX`'s first field the mixer, its fourth the
/// track panel).
pub(crate) fn look(from: &rpp::Track) -> Look {
    let shown = from.show_in_mixer.as_ref();
    Look {
        color: from.peak_color.and_then(color),
        icon: None,
        notes: None,
        hidden_in_arrangement: shown.is_some_and(|shown| !shown.show_in_track_list),
        hidden_in_mixer: shown.is_some_and(|shown| !shown.show_in_mixer),
    }
}

/// The groups and VCAs: every track's `GROUP_FLAGS` (slots 1–32) and
/// `GROUP_FLAGS_HIGH` (33–64), read as the old `TrackGrouping` read them
/// (`group::from_flags`). The file holds no names the reader keeps.
pub(crate) fn groups(file: &ReaperProject, tracks: &[TrackEntry]) -> Groups {
    let flags = file.tracks.iter().enumerate().filter_map(|(n, from)| {
        if from.group_flags.is_none() && from.group_flags_high.is_none() {
            return None;
        }
        let mut flags: group::Flags = [0; group::FIELDS];
        for (field, mask) in flags.iter_mut().enumerate() {
            let low = from.group_flags.as_ref().and_then(|masks| masks.get(field)).copied().unwrap_or(0);
            let high = from
                .group_flags_high
                .as_ref()
                .and_then(|masks| masks.get(field))
                .copied()
                .unwrap_or(0);
            *mask = u128::from(low) | (u128::from(high) << 32);
        }
        Some((track_id(n), flags))
    });
    let found = group::from_flags(flags, []);
    let tracks = track::Tracks::from_tracks(tracks.iter().map(|entry| entry.track.clone()));
    Groups::from_parts(found, true, &tracks)
}

/// A track's strip: `VOLPAN`, `MUTESOLO` (`project_loader.rs:371-383`),
/// `IPHASE`, `REC`'s arm, input and monitoring, and `MIDIOUT`.
pub(crate) fn strip(from: &rpp::Track, place: &Place, notes: &mut Notes) -> Strip {
    let (gain, pan) = from.volpan.as_ref().map_or((1.0, 0.0), |volpan| (volpan.volume, volpan.pan));
    let (muted, soloed) = from.mutesolo.as_ref().map_or((false, false), |mutesolo| {
        (mutesolo.mute, !matches!(mutesolo.solo, TrackSoloState::NoSolo))
    });
    if gain > mixer::MAX_GAIN {
        notes.add(place, What::GainClamped { gain });
    }
    let record = from.record.as_ref();
    Strip {
        gain: gain.clamp(0.0, mixer::MAX_GAIN),
        pan: pan.clamp(-1.0, 1.0),
        muted,
        soloed,
        inverted: from.invert_phase,
        armed: record.is_some_and(|record| record.armed),
        monitoring: match record.map(|record| &record.monitor) {
            Some(MonitorMode::On) => Monitoring::On,
            Some(MonitorMode::Auto) => Monitoring::Auto,
            Some(MonitorMode::Off | MonitorMode::Unknown(_)) | None => Monitoring::Off,
        },
        input: record.and_then(|record| input(record.input)),
        solo_safe: from.mutesolo.as_ref().is_some_and(|mutesolo| mutesolo.solo_defeat),
        // `PANMODE`: its own; -1 or none, the project's.
        pan_mode: from.pan_mode.and_then(PanMode::from_reaper),
        width: from.width.unwrap_or(1.0).clamp(-1.0, 1.0),
        // `VOLPAN`'s fourth and fifth fields.
        dual: from.volpan.as_ref().map_or_else(mixer::DualPan::default, |volpan| mixer::DualPan {
            left: volpan.dual_left.clamp(-1.0, 1.0),
            right: volpan.dual_right.clamp(-1.0, 1.0),
        }),
        // `VOLPAN`'s third field; -1 is the project's.
        pan_law: from
            .volpan
            .as_ref()
            .map(|volpan| volpan.pan_law)
            .filter(|law| (mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW).contains(law)),
        // `MAINSEND`'s second field: which channel of its parent it lands on.
        parent_offset: from
            .master_send
            .as_ref()
            .and_then(|send| u32::try_from(send.unknown_field_2).ok())
            .map_or(0, |offset| offset.min(routing::MAX_CHANNELS - 2)),
        midi_output: from.midi_output.as_ref().and_then(|out| midi_output(out.device, out.channel)),
        // `I_RECMODE` 2: "record: disable (input monitoring only)". REAPER's
        // other modes record something (its input or its output): input.
        record: match record.map(|record| record.record_mode) {
            Some(rpp::types::track::RecordMode::DisableMonitor) => mixer::Record::MonitorOnly,
            _ => mixer::Record::Input,
        },
        ..Strip::default()
    }
}

/// The names the track's notes have. A name for a controller, or for the
/// empty string, names no note.
pub(crate) fn note_names(from: &rpp::Track) -> Option<NoteMap> {
    let rows = from.midi_note_names.iter().filter_map(|named| {
        Some(Row {
            channel: u8::try_from(named.channel).ok(),
            ..Row::named(u8::try_from(named.note_number).ok()?, named.note_name.trim())
        })
    });
    let map = note_map::names::listed("Note names", rows);
    (!map.rows.is_empty()).then_some(map)
}

/// `I_MIDIHWOUT`, as `rpp` splits it: a device below 0 is none (or one
/// REAPER can't encode); channel 0 keeps each message's own.
fn midi_output(device: i32, channel: i32) -> Option<MidiOutput> {
    let device = u8::try_from(device)
        .ok()
        .filter(|device| *device <= mixer::MAX_MIDI_OUTPUT_DEVICE)?;
    let channel = u8::try_from(channel).ok().filter(|channel| (1..=16).contains(channel));
    Some(MidiOutput { device, channel })
}

/// `I_RECINPUT`: below 0 nothing; `& 4096` MIDI (device in bits 5–10, 63
/// every one, and 31, as REAPER wrote it when it kept five bits: 5088; channel in bits 0–4, 0 every one); else audio, the input in
/// the low 10 bits.
pub(crate) fn input(field: i32) -> Option<Input> {
    let field = u32::try_from(field).ok()?;
    if field & 4096 != 0 {
        let device = (field >> 5) & 63;
        let channel = field & 31;
        return Some(Input::Midi {
            device: (!matches!(device, 31 | 63)).then_some(device as u8),
            channel: (1..=16).contains(&channel).then_some(channel as u8),
        });
    }
    // 1024: a stereo pair from this channel (2048, multichannel, isn't
    // carried: its first channel, mono).
    if field & 2048 == 0 && field & 1024 != 0 {
        return Some(Input::Stereo { channel: field & 1023 });
    }
    Some(Input::Audio { channel: field & 1023 })
}

/// A channel field as REAPER writes it: the first channel (0 is 1/2, 2 is
/// 3/4), `| 1024` for mono, more pairs above bit 10; below 0, none
/// (`channels_from_rpp`, `project_loader.rs:1980`).
fn channels(field: i32) -> Option<Channels> {
    let field = u32::try_from(field).ok()?;
    let pairs = (field >> 11) & 0x1f;
    Some(Channels {
        start: field & 0x3ff,
        count: if field & 1024 != 0 { 1 } else { 2 * pairs.max(1) },
    })
}

/// Every track's receives as sends from their sources (`AUXRECV`, read as
/// `project_loader.rs:1280-1300` did), then every hardware output
/// (`HWOUT`). A receive whose source isn't a track is noted. Also, for each
/// track, the sends its receives and hardware outputs became, so their
/// envelopes land on them.
pub(crate) fn sends(file: &ReaperProject, notes: &mut Notes) -> (Vec<Send>, Vec<TrackSends>) {
    let mut sends = Vec::new();
    let mut made_of: Vec<TrackSends> = Vec::new();
    let mut next = 0;
    let mut id = || {
        next += 1;
        SendId(next)
    };
    for (n, track) in file.tracks.iter().enumerate() {
        let place = Place::Track {
            track: n + 1,
            name: track.name.clone(),
        };
        let mut unroutable = 0;
        let mut made = Vec::new();
        for receive in &track.receives {
            let source = usize::try_from(receive.source_track_index)
                .ok()
                .filter(|source| *source < file.tracks.len());
            let Some(source) = source else {
                unroutable += 1;
                made.push(None);
                continue;
            };
            let send = id();
            made.push(Some(send));
            let mapping = receive.midi_channel_mapping();
            sends.push(Send {
                gain: receive.volume,
                pan: receive.pan,
                muted: receive.mute,
                mono: receive.mono_sum,
                inverted: receive.invert_polarity,
                tap: Tap::from_reaper(receive.mode),
                audio: channels(receive.source_audio_channels),
                midi: (receive.midi_channels >= 0 && receive.midi_channels & 0x1f != 31).then_some(MidiRoute {
                    from_channel: match mapping.source {
                        MidiSourceChannel::Channel(channel) => Some(channel),
                        MidiSourceChannel::All => None,
                    },
                    to_channel: match mapping.destination {
                        MidiDestinationChannel::Channel(channel) => Some(channel),
                        MidiDestinationChannel::Original => None,
                    },
                }),
                ..Send::new(
                    send,
                    track_id(source),
                    Destination::Track {
                        track: track_id(n),
                        channels: channels(receive.dest_audio_channels).unwrap_or_default(),
                    },
                )
            });
        }
        if unroutable > 0 {
            notes.add(&place, What::Receives { count: unroutable });
        }
        let mut outputs = Vec::new();
        for output in &track.hardware_outputs {
            let send = id();
            outputs.push(send);
            sends.push(Send {
                gain: output.volume,
                pan: output.pan,
                muted: output.mute,
                inverted: output.invert_polarity,
                tap: Tap::from_reaper(output.send_mode),
                audio: channels(output.send_source_channel),
                ..Send::new(
                    send,
                    track_id(n),
                    Destination::Hardware {
                        outputs: channels(output.output_index).unwrap_or_default(),
                    },
                )
            });
        }
        made_of.push(TrackSends { receives: made, outputs });
    }
    (sends, made_of)
}

/// The sends one track's lines became: each of its receives (`AUXRECV`,
/// by place; none for one that isn't carried) and each of its hardware
/// outputs (`HWOUT`, by place).
#[derive(Default)]
pub(crate) struct TrackSends {
    pub(crate) receives: Vec<Option<SendId>>,
    pub(crate) outputs: Vec<SendId>,
}

/// The tracks whose parent send is off (`MAINSEND 0`).
pub(crate) fn parent_send_off(file: &ReaperProject) -> Vec<TrackId> {
    file.tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.master_send.as_ref().is_some_and(|send| !send.enabled))
        .map(|(n, _)| track_id(n))
        .collect()
}

/// Effect ids and envelopes are numbered as they're met.
#[derive(Default)]
pub(crate) struct Numbers {
    /// The project's automation items' pools.
    pub(crate) pools: Vec<automation::Pool>,
    slot: u64,
    envelope: u64,
    lane: u64,
    comp: u64,
}

impl Numbers {
    /// A project whose automation items hold these pools.
    pub(crate) fn over(pools: Vec<automation::Pool>) -> Self {
        Self { pools, ..Self::default() }
    }

    pub(crate) fn lane(&mut self) -> comping::LaneId {
        self.lane += 1;
        comping::LaneId(self.lane)
    }

    fn comp(&mut self) -> comping::CompId {
        self.comp += 1;
        comping::CompId(self.comp)
    }

    fn slot(&mut self) -> BlockId {
        self.slot += 1;
        BlockId(self.slot)
    }

    fn envelope(&mut self) -> EnvelopeId {
        self.envelope += 1;
        EnvelopeId(self.envelope)
    }
}

/// An effect's id, as the host will find it: its format and its file
/// (`vst3:Pro-Q 3.vst3`, `js:utility/volume`).
fn effect_id(plugin: &FxPlugin) -> EffectId {
    let format = match &plugin.plugin_type {
        PluginType::Vst => "vst",
        PluginType::Vst3 => "vst3",
        PluginType::Au => "au",
        PluginType::Js => "js",
        PluginType::Clap => "clap",
        PluginType::Video => "video",
        PluginType::Other(other) => other.as_str(),
    };
    // A VST3 is found by its class id (REAPER's header names it); one
    // whose header doesn't, by its file as before.
    if let Some(class) = plugin.vst3_class_id() {
        return EffectId::new(format!("vst3:{class}"));
    }
    let file = if plugin.file.is_empty() { &plugin.name } else { &plugin.file };
    EffectId::new(format!("{}:{file}", format.to_lowercase()))
}

/// What a slot keeps of a plug-in's state: a VST3's or a CLAP's own bytes
/// as its host loads them, a JS effect's sliders and `@serialize` data as
/// a JSFX preset (`plugin_host::State::jsfx`), a VST2's chunk (what the VST3 that stands in
/// for it is given, converted: `plugin_host::stand_in`), base64
/// (`signal::Block::state`); anything else REAPER's text of it, as it was.
fn slot_state(plugin: &FxPlugin) -> Option<String> {
    use base64::Engine as _;
    let own = match plugin.saved_state() {
        Some(SavedState::Vst3 { component, controller }) => Some(plugin_host::State::vst3(&component, &controller).0),
        Some(SavedState::Clap(stream) | SavedState::Vst2(stream)) => Some(stream),
        Some(SavedState::Js { sliders, serialized }) => Some(plugin_host::State::jsfx(&sliders, &serialized).0),
        None => None,
    };
    if let Some(bytes) = own {
        return Some(base64::engine::general_purpose::STANDARD.encode(bytes));
    }
    let text = if plugin.raw_block.is_empty() {
        plugin.state_data.join("\n")
    } else {
        plugin.raw_block.clone()
    };
    (!text.is_empty()).then_some(text)
}

/// Only recover a disconnected detector when one live stereo receive
/// unambiguously supplies the track's second pair.
#[derive(Default)]
pub(crate) struct Inputs {
    pub channels: u32,
    pub key_source: Option<TrackId>,
    /// Whether anything goes into its channels 3 and up: a send, however
    /// low (an envelope can raise it), or a track in its folder.
    pub fed: bool,
}

impl Inputs {
    pub fn for_track(id: TrackId, channels: u32, sends: &[Send]) -> Self {
        let mut sources = sends.iter().filter(|send| {
            send.from != id
                && send.audio.is_some()
                && !send.muted
                && send.gain > 0.0
                && matches!(send.to, Destination::Track { track, channels } if track == id && channels.start >= 2)
        });
        let first = sources.next();
        let fed = sends.iter().any(|send| {
            !send.muted
                && send.audio.is_some()
                && matches!(send.to, Destination::Track { track, channels } if track == id && channels.start >= 2)
        });
        let key_source = first
            .filter(|send| {
                matches!(
                    send.to,
                    Destination::Track {
                        channels: Channels { start: 2, count: 2 },
                        ..
                    }
                ) && sources.next().is_none()
            })
            .map(|send| send.from);
        Self { channels, key_source, fed }
    }
}

/// A chain's effects as a signal chain of one layer (REAPER's is one
/// effect after another), and their parameter envelopes. Each block's
/// state is the plugin's block as REAPER wrote it, raw. A container
/// (REAPER 7's), an effect run in parallel with the one before, and an
/// effect of a format no host loads (`video`) are noted.
///
/// A JS effect, REAPER's own included, is the JSFX itself, hosted
/// (`jsfx-host`) with its sliders and `@serialize` data as its state: no
/// Signal block stands in for one (a Signal `gain` in single precision is
/// not REAPER's volume JSFX in double).
pub(crate) fn chain(
    chain: Chain,
    nodes: &[FxChainNode],
    inputs: Inputs,
    numbers: &mut Numbers,
    items: &mut Vec<automation::AutomationItem>,
    place: &Place,
    notes: &mut Notes,
) -> (effect_chains::OwnedChain, Vec<Envelope>) {
    let mut slots = Vec::new();
    let mut envelopes = Vec::new();
    // Blocks played as Studio's own (a Pro-Q as the Studio EQ, REAPER's own
    // effects), and their values by name.
    let mut named = Vec::new();
    // Plug-ins whose sidechain hears the track's channels 3 and up.
    // Each keyed block, and the channels (from 3, 1-based) its sidechain reads, when known.
    let mut keyed: Vec<(BlockId, Option<(u32, u32)>)> = Vec::new();
    // Each amp modeller's model: what Studio's own amp plays where the
    // plug-in isn't.
    let mut models: Vec<(BlockId, String)> = Vec::new();
    // On a track wider than a pair, each plug-in's pins as REAPER named them.
    let mut pinned: Vec<(BlockId, signal::Pins)> = Vec::new();
    // Each block's parameter modulation, as REAPER wrote it: kept to write back.
    let mut modulated: Vec<(BlockId, String)> = Vec::new();
    // Whether the track's channels 3 and up carry anything here: an effect
    // before can write them too.
    let mut fed = inputs.fed;
    for (plugin, in_bypassed, carried) in flattened(nodes, inputs.channels, place, notes) {
        let fed_here = fed;
        fed |= carried > 2
            && plugin
                .pin_maps()
                .is_some_and(|pins| pins.outputs.iter().any(|(_, channels)| channels >> 2 != 0));
        if plugin.parallel {
            notes.add(place, What::ParallelFx { name: plugin.name.clone() });
        }
        let effect = effect_id(plugin);
        if plugin_host::PluginId::parse(&effect.0).is_err() {
            notes.add(
                place,
                What::NoHostFormat {
                    name: plugin.name.clone(),
                    effect: effect.0,
                },
            );
            continue;
        }
        let id = numbers.slot();
        let replacement = notes.studio_eq && crate::pro_q::matches(plugin);
        let values = replacement.then(|| crate::pro_q::translate(plugin)).and_then(|result| {
            notes.add(
                place,
                What::ProQ4 {
                    slot: id.0,
                    kept: result.as_ref().err().map(|why| why.to_string()),
                },
            );
            result.ok()
        });
        let native = values.is_some();
        // REAPER's own effects, which only REAPER loads, as Studio's: always.
        let stock = crate::cockos::Stock::of(plugin).and_then(|stock| {
            let mut converted = stock.convert(plugin, &curves(plugin, &numbers.pools), &numbers.pools);
            if let Ok(converted) = &mut converted {
                if converted.keyed && !(fed_here && hears_a_key(plugin, carried)) {
                    let near = converted.near.get_or_insert_default();
                    if !near.is_empty() {
                        near.push_str("; ");
                    }
                    near.push_str("nothing is sent to its key input");
                }
                if !(converted.held.is_empty() && converted.left.is_empty()) {
                    notes.add(
                        place,
                        What::StockAutomation {
                            slot: id.0,
                            name: plugin.name.clone(),
                            held: std::mem::take(&mut converted.held),
                            left: std::mem::take(&mut converted.left),
                        },
                    );
                }
            }
            let (kept, near) = match &converted {
                Ok(converted) => (None, converted.near.clone()),
                Err(why) => (Some((*why).to_owned()), None),
            };
            if kept.is_some() || near.is_some() {
                notes.add(
                    place,
                    What::StockEffect {
                        slot: id.0,
                        name: plugin.name.clone(),
                        kept,
                        near,
                    },
                );
            }
            Some((stock, converted.ok()?))
        });
        if crate::cockos::is_reapers(plugin) {
            notes.add(
                place,
                What::StockEffect {
                    slot: id.0,
                    name: plugin.name.clone(),
                    kept: Some("Studio has none like it".to_owned()),
                    near: None,
                },
            );
        }
        let moved = stock.is_some();
        let default_name = match &stock {
            Some((stock, _)) => stock.shown(),
            None if native => "Studio EQ",
            None => &plugin.name,
        };
        // A CLAP whose pin overrides feed its sidechain from channels 3 and
        // up hears a key whatever it is (the Coco mix's BGVs folder: a CLAP
        // Pro-Q 4 keyed by the lead vocal), not only when it's replaced.
        let mut routed = hears_a_key(plugin, carried) || crate::pro_q::clap_key(plugin, carried);
        let (effect, state) = if let Some(values) = values {
            if !routed && crate::pro_q::uses_key(&values) {
                if let Some(source) = inputs.key_source.filter(|_| carried >= 4) {
                    routed = true;
                    notes.add(
                        place,
                        What::EqKeyRecovered {
                            slot: id.0,
                            source: source.0,
                        },
                    );
                } else {
                    notes.add(place, What::EqKeyUnmapped { slot: id.0 });
                }
            }
            named.push((id, values));
            (EffectId::new("fts:eq"), None)
        } else if let Some((stock, converted)) = stock {
            // Its pins are there whether or not its detector hears them.
            routed &= converted.keyed;
            named.push((id, converted.values));
            for lane in converted.lanes {
                envelopes.push(Envelope {
                    points: lane.points,
                    bypassed: lane.bypassed,
                    visible: plugin.param_envelopes.iter().any(|from| from.visible),
                    ..Envelope::new(
                        numbers.envelope(),
                        Target::Parameter {
                            slot: id,
                            index: lane.index,
                        },
                    )
                });
            }
            (EffectId::new(stock.effect()), Some(converted.state))
        } else {
            (effect, slot_state(plugin))
        };
        if routed {
            keyed.push((id, key_channels(plugin, carried)));
        }
        if let Some(files) = amp_files(plugin) {
            notes.add(
                place,
                What::AmpModel {
                    slot: id.0,
                    name: plugin.name.clone(),
                    model: files.model.clone(),
                    impulse_response: files.impulse_response,
                },
            );
            models.push((id, files.model));
        }
        if carried > 2
            && let Some(maps) = plugin.pin_maps()
        {
            pinned.push((
                id,
                signal::Pins {
                    inputs: maps.inputs,
                    outputs: maps.outputs,
                },
            ));
        }
        // REAPER's bypass envelope on the FX (`<n>:bypass`), playing: it
        // decides when the FX is bypassed, over its bypass button.
        let bypass_automated = plugin
            .param_envelopes
            .iter()
            .any(|envelope| envelope.active && is_bypass(&envelope.param));
        slots.push(Slot {
            enabled: (bypass_automated || !plugin.bypassed) && !in_bypassed,
            offline: plugin.offline,
            wet: plugin.wet.map_or(1.0, |knob| knob.wet.clamp(0.0, 1.0)),
            state,
            ..Slot::new(id, effect, plugin.custom_name.as_deref().unwrap_or(default_name))
        });
        if plugin.wet.is_some_and(|knob| knob.delta) {
            notes.add(place, What::DeltaSolo { name: plugin.name.clone() });
        }
        // REAPER's own wet and delta aren't parameters of the effect. (One
        // played as Studio's says so among its own.)
        for from in plugin.param_envelopes.iter().filter(|from| from.active && !moved) {
            let knob = from.param.name.as_deref().unwrap_or_default();
            if ["wet", "delta"].contains(&knob) {
                notes.add(
                    place,
                    What::KnobAutomation {
                        name: plugin.name.clone(),
                        knob: knob.to_owned(),
                    },
                );
            }
        }
        if !plugin.modulations.is_empty() {
            let lines = plugin.modulations.iter().flat_map(|modulation| &modulation.lines);
            modulated.push((id, lines.map(String::as_str).collect::<Vec<_>>().join("\n")));
        }
        for modulation in &plugin.modulations {
            if let Some(kind) = modulation.kind() {
                let parameter = modulation.param.name.as_deref().map_or_else(
                    || modulation.param.index.to_string(),
                    |name| name.trim_start_matches('_').replace('_', " "),
                );
                notes.add(
                    place,
                    What::ParameterModulation {
                        effect: plugin.name.clone(),
                        parameter,
                        kind,
                    },
                );
            }
        }
        for from in &plugin.param_envelopes {
            // On an effect of REAPER's they became its Studio effect's above.
            if moved && !is_bypass(&from.param) {
                continue;
            }
            // Its automation items, on it: a pool's points run 0 to 1 along
            // the envelope's range, as ours do.
            let envelope = numbers.envelope();
            carry_items(&from.automation_items, envelope, items);
            envelopes.push(Envelope {
                points: points_of(from),
                // A `<PARMENV>` keeps no mode (its header's second field is
                // the range's bottom): the track's is the track's own.
                range: Some(range_of(from)),
                bypassed: !from.active,
                visible: from.visible,
                armed: from.armed,
                ..Envelope::new(
                    envelope,
                    Target::Parameter {
                        slot: id,
                        index: if is_bypass(&from.param) {
                            automation::SLOT_BYPASS
                        } else if native {
                            crate::pro_q::OUTPUT_INDEX
                        } else {
                            from.param.index
                        },
                    },
                )
            });
        }
    }
    let mut owned = effect_chains::OwnedChain {
        owner: chain,
        chain: effect_chains::slots::chain_of(&effect_chains::owner_name(chain), &slots).expect("every effect id was parsed above"),
    };
    // A track wider than a pair: its chain runs over its channels, each
    // plug-in on the pins REAPER gave it.
    if inputs.channels > 2 {
        let width = u16::try_from(inputs.channels).unwrap_or(u16::MAX);
        (owned.chain.inputs, owned.chain.outputs) = (width, width);
    }
    for block in owned.chain.lanes.iter_mut().flat_map(|layer| &mut layer.blocks) {
        if let Some((_, pins)) = pinned.iter().find(|(id, _)| block.id == id.0.to_string()) {
            block.pins = Some(pins.clone());
        }
        if let Some((_, model)) = models.iter().find(|(id, _)| block.id == id.0.to_string()) {
            let amp = signal::Block::signal(block.id.clone(), "nam").asset(signal::AssetRef::path(model));
            block.fallback = Some(Box::new(amp));
        }
        if let Some((_, lines)) = modulated.iter().find(|(id, _)| block.id == id.0.to_string()) {
            block.texts.insert(rpp::original::MODULATION.into(), lines.clone());
        }
        if let Some((_, channels)) = keyed.iter().find(|(id, _)| block.id == id.0.to_string()) {
            block.key = Some(match channels {
                Some((first, last)) => format!("{SIDECHAIN}:{first}-{last}"),
                None => SIDECHAIN.into(),
            });
        }
    }
    for (id, values) in named {
        let block = owned
            .chain
            .lanes
            .iter_mut()
            .flat_map(|layer| &mut layer.blocks)
            .find(|block| block.id == id.0.to_string());
        if let Some(block) = block {
            block.params.extend(values);
        }
    }
    (owned, envelopes)
}

/// The model and impulse response `plugin` plays, when it's the NAM
/// plug-in with a model in it.
fn amp_files(plugin: &FxPlugin) -> Option<nam_plugin_chunk::NamedFiles> {
    match plugin.saved_state()? {
        SavedState::Vst3 { component, .. } => nam_plugin_chunk::named_files(&component),
        SavedState::Clap(state) | SavedState::Vst2(state) => nam_plugin_chunk::named_files(&state),
        SavedState::Js { .. } => None,
    }
}

/// REAPER's own bypass of an FX, as its envelope names it (`951:bypass`:
/// past the plug-in's parameters, named `bypass`): the slot's bypass, not
/// a parameter of its effect.
pub(crate) fn is_bypass(param: &rpp::types::fx_chain::FxParamRef) -> bool {
    param.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case("bypass"))
}

/// The range `from`'s points are over: they're in its parameter's own units
/// (an Audio Unit's cutoff in hertz), over the range its header gives. Ours
/// run 0 to 1 over it, and the range is kept to write them back.
fn range_of(from: &FxParamEnvelope) -> automation::ParameterRange {
    automation::ParameterRange {
        minimum: from.minimum,
        maximum: from.maximum,
        default: from.default_value,
    }
}

/// `from`'s points, 0 to 1 over its range:
/// `PT time value shape [time signature] [selected] [unknown] [tension]`.
fn points_of(from: &FxParamEnvelope) -> Vec<Point> {
    let range = range_of(from);
    from.points
        .iter()
        .map(|point| Point {
            shape: Shape::from_reaper(point.flags.first().map_or(0, |shape| *shape as i32)),
            tension: point.flags.get(4).copied().unwrap_or(0.0),
            ..Point::new(point.time, range.normalize(point.value))
        })
        .collect()
}

/// The envelopes on `plugin`'s parameters, their automation items
/// (on the project's `pools`) played into them.
fn curves(plugin: &FxPlugin, pools: &[automation::Pool]) -> Vec<crate::cockos::Curve> {
    plugin
        .param_envelopes
        .iter()
        .filter(|from| !is_bypass(&from.param))
        .map(|from| {
            let id = EnvelopeId(1);
            let target = Target::Parameter {
                slot: BlockId(1),
                index: from.param.index,
            };
            let mut envelope = Envelope {
                points: points_of(from),
                bypassed: !from.active,
                ..Envelope::new(id, target)
            };
            if !from.automation_items.is_empty() {
                let mut items = Vec::new();
                carry_items(&from.automation_items, id, &mut items);
                let items = automation::AutomationItems::from_parts(pools.iter().cloned(), items);
                envelope.points = automation::flatten(&envelope, &items);
            }
            crate::cockos::Curve {
                index: from.param.index,
                name: from.param.name.as_deref().map_or_else(
                    || format!("parameter {}", from.param.index),
                    |name| name.trim_start_matches('_').replace('_', " "),
                ),
                envelope,
                range: range_of(from),
            }
        })
        .filter(|curve| !curve.envelope.points.is_empty())
        .collect()
}

/// What a block whose sidechain hears its track's channels 3 and up says
/// it listens to (`signal::Block::key`): a send into those channels keys it.
/// `sidechain:5-6` when its pins say which (1-based): a send into channels
/// it doesn't read doesn't key it.
const SIDECHAIN: &str = "sidechain";

/// The channels, from 3 on and 1-based, that `plugin`'s sidechain pins (past
/// its first two) read, of the `carried` that reach it: the lowest and the
/// highest. `None` when its pins don't say (a CLAP, a JS). The Coco mix's
/// Bass folder (6 channels) has one Pro-MB reading 3–4 and one reading 5–6,
/// where the vocal folder's key lands: only the second ducks.
fn key_channels(plugin: &FxPlugin, carried: u32) -> Option<(u32, u32)> {
    if let Some((first, last)) = crate::pro_q::clap_key_channels(plugin, carried) {
        return Some((first + 1, last + 1));
    }
    let pins = plugin.input_pins()?;
    let read: Vec<u32> = (2..carried.min(64))
        .filter(|&channel| pins.iter().skip(2).any(|pin| pin & (1 << channel) != 0))
        .collect();
    Some((read.first()? + 1, read.last()? + 1))
}

/// Whether REAPER feeds `plugin`'s sidechain from its track's channels 3
/// and up: a pin past its first two mapped (its header's pin maps) to one
/// of those channels, of the `carried` that reach it.
fn hears_a_key(plugin: &FxPlugin, carried: u32) -> bool {
    let key_channels = (2..carried.min(64)).fold(0u64, |mask, channel| mask | 1 << channel);
    plugin
        .input_pins()
        .is_some_and(|pins| pins.iter().skip(2).any(|pin| pin & key_channels != 0))
}

/// REAPER's automation mode number (0 trim/read … 4 latch, 5 latch preview).
/// Every plug-in in `nodes`, in the order it plays: a container's in its
/// place (REAPER 7's containers run their effects one after another, as a
/// chain does), each with whether a container around it is bypassed. A
/// container whose channels aren't a plain stereo pair is played on its
/// first two, said so.
///
/// With each, how many of the track's channels reach it (`carried`, the
/// track's own count at the top): a container passes in only as many as
/// its input pins (`CONTAINER_CFG`'s second number), on the same channels.
fn flattened<'a>(nodes: &'a [FxChainNode], carried: u32, place: &Place, notes: &mut Notes) -> Vec<(&'a FxPlugin, bool, u32)> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            FxChainNode::Plugin(plugin) => out.push((plugin, false, carried)),
            FxChainNode::Container(container) => {
                if let Some([_, channels, ..]) = container.container_cfg
                    && channels > 2
                {
                    notes.add(
                        place,
                        What::FxContainer {
                            name: container.name.clone(),
                            channels,
                        },
                    );
                }
                if container.parallel {
                    notes.add(
                        place,
                        What::ParallelFx {
                            name: container.name.clone(),
                        },
                    );
                }
                let mut off = container.bypassed || container.offline;
                if let Some(wet) = container.wet.filter(|wet| wet.wet < 1.0 || wet.delta) {
                    // Nothing of it heard is as good as off.
                    if wet.wet <= 0.0 && !wet.delta {
                        off = true;
                    } else {
                        notes.add(
                            place,
                            What::ContainerWet {
                                name: container.name.clone(),
                                wet: wet.wet,
                            },
                        );
                    }
                }
                let inside = container
                    .container_cfg
                    .map_or(carried, |[_, pins, ..]| carried.min(u32::try_from(pins).unwrap_or(0)));
                out.extend(
                    flattened(&container.children, inside, place, notes)
                        .into_iter()
                        .map(|(plugin, inner, carried)| (plugin, inner || off, carried)),
                );
            }
        }
    }
    out
}

pub(crate) fn mode(number: i32) -> Mode {
    match number {
        1 => Mode::Read,
        2 => Mode::Touch,
        3 => Mode::Write,
        4 => Mode::Latch,
        5 => Mode::LatchPreview,
        _ => Mode::TrimRead,
    }
}

/// A point's value in an envelope named `name` (REAPER's chunk), as the
/// project holds it: a mute's turned over (REAPER's 1 plays, ours mutes),
/// a pan's too (REAPER's pan envelopes put 1 hard left, the knob's -1:
/// a REAPER 7 render of a pan envelope at 0.4 is the knob at -0.4).
fn carried_value(name: &str, value: f64) -> f64 {
    match name {
        "MUTEENV" | "MUTEENV2" | "AUXMUTEENV" | "HWMUTEENV" => 1.0 - value.clamp(0.0, 1.0),
        "PANENV" | "PANENV2" | "AUXPANENV" | "HWPANENV" | "MASTERPANENV" | "MASTERPANENV2" => -value,
        _ => value,
    }
}

/// A track's (or the master's) envelopes, by REAPER's chunk name
/// (`convert_track_envelope`, `project_loader.rs:1096`): volume and pan
/// before and after the effects, width, mute (its value turned over:
/// REAPER's 1 plays); any other kind kept by name. A track envelope has
/// no mode of its own in the file: one that plays is trim/read.
pub(crate) fn envelopes(
    owner: Option<TrackId>,
    from: &[rpp::Envelope],
    sends: &TrackSends,
    numbers: &mut Numbers,
    place: &Place,
    notes: &mut Notes,
    items: &mut Vec<automation::AutomationItem>,
) -> Vec<Envelope> {
    let mut envelopes = Vec::new();
    for envelope in from {
        let name = envelope.envelope_type.as_str();
        // A send's envelope, on the send its receive (or hardware output)
        // became.
        let send = envelope
            .receive
            .and_then(|receive| sends.receives.get(receive).copied().flatten())
            .or_else(|| envelope.hardware_output.and_then(|output| sends.outputs.get(output).copied()));
        let target: parameters::Address = match (owner, name, send) {
            (Some(_), "AUXVOLENV" | "HWVOLENV", Some(send)) => Target::SendVolume(send).address(),
            (Some(_), "AUXPANENV" | "HWPANENV", Some(send)) => Target::SendPan(send).address(),
            (Some(_), "AUXMUTEENV" | "HWMUTEENV", Some(send)) => Target::SendMute(send).address(),
            // REAPER writes a strip's trim volume envelope as `VOLENV3`.
            (Some(track), "VOLENV3" | "TRIMVOLENV", _) => {
                parameters::Address::new(parameters::Holder::Track(track.0), parameters::strip::TRIM_VOLUME)
            }
            (None, "MASTERVOLENV3" | "VOLENV3" | "TRIMVOLENV", _) => {
                parameters::Address::new(parameters::Holder::Master, parameters::strip::TRIM_VOLUME)
            }
            (None, "MASTERWIDTHENV2" | "WIDTHENV2", _) => parameters::Address::new(parameters::Holder::Master, parameters::strip::WIDTH),
            // The master has no envelopes before its effects here: REAPER's
            // stands in for the one after them only when it's alone.
            (None, "MASTERVOLENV" | "VOLENV", _) if from.iter().any(|other| is_after(other, "VOLENV2")) => {
                notes.add(place, What::Envelopes { count: 1 });
                continue;
            }
            (None, "MASTERPANENV" | "PANENV", _) if from.iter().any(|other| is_after(other, "PANENV2")) => {
                notes.add(place, What::Envelopes { count: 1 });
                continue;
            }
            _ => match legacy_target(owner, name) {
                Some(target) => target.address(),
                None => {
                    notes.add(place, What::Envelopes { count: 1 });
                    continue;
                }
            },
        };
        let id = numbers.envelope();
        carry_items(&envelope.automation_items, id, items);
        let default_shape = Shape::from_reaper(envelope.default_shape);
        envelopes.push(Envelope {
            points: envelope
                .points
                .iter()
                .map(|point| Point {
                    at: point.position,
                    value: carried_value(name, point.value),
                    shape: match point.shape {
                        EnvelopePointShape::Default => default_shape,
                        shape => Shape::from_reaper(shape as i32),
                    },
                    tension: point.bezier_tension.unwrap_or(0.0),
                })
                .collect(),
            bypassed: !envelope.active,
            visible: envelope.visible,
            armed: envelope.armed,
            default_shape,
            scaling: scaling(envelope.fader_scaled),
            height: u32::try_from(envelope.lane_height).ok().filter(|height| *height > 0),
            ..Envelope::new(id, target)
        });
    }
    envelopes
}

/// Whether `envelope` is the master's `name` (`MASTERVOLENV2` for `VOLENV2`).
fn is_after(envelope: &rpp::Envelope, name: &str) -> bool {
    envelope.envelope_type.strip_prefix("MASTER").unwrap_or(&envelope.envelope_type) == name
}

/// The automation items an envelope's `POOLEDENVINST` lines place, on
/// envelope `envelope`, each of its project pool (`<POOLEDENV>` by id).
/// REAPER's baseline is the curve's centre (0.5 leaves it as it is); ours
/// is where its bottom sits, so ours is REAPER's less half the amplitude.
/// (Read from REAPER's file format; not yet checked against a file REAPER
/// itself saved with items levelled.)
/// An item's playing take's envelopes (REAPER keeps them in the take,
/// timed from the item's start, as an item's are here): volume, pan and
/// mute on the item's own targets. One of another kind (pitch, a plug-in's)
/// is noted. Of an item with several takes the volume is the playing take's
/// own ride; its pan and mute, which would play over every take here, are
/// noted.
pub(crate) fn item_envelopes(
    item: item::ItemId,
    blocks: &[String],
    takes: Option<&comping::Comping>,
    numbers: &mut Numbers,
    place: &Place,
    notes: &mut Notes,
) -> Vec<Envelope> {
    let playing = takes.and_then(|takes| match takes.active() {
        Some(comping::Choice::Lane(lane)) => Some(lane),
        _ => None,
    });
    let mut envelopes = Vec::new();
    for block in blocks {
        let Some(name) = block.trim_start().strip_prefix('<').and_then(|rest| rest.split_whitespace().next()) else {
            continue;
        };
        if !name.ends_with("ENV") {
            continue;
        }
        let target = match name {
            "VOLENV" if takes.is_some() => playing.map(|lane| Target::TakeVolume { item, lane }),
            _ if takes.is_some() => None,
            "VOLENV" => Some(Target::ItemVolume(item)),
            "PANENV" => Some(Target::ItemPan(item)),
            "MUTEENV" => Some(Target::ItemMute(item)),
            _ => None,
        };
        let (Some(target), Ok((points, ..))) = (target, rpp::Envelope::parse_envelope_content(block)) else {
            notes.add(place, What::Envelopes { count: 1 });
            continue;
        };
        // ACT 0: switched off; DEFSHAPE: the shape a point without its own takes.
        let field = |key: &str| {
            block
                .lines()
                .map(str::trim)
                .find_map(|line| line.strip_prefix(key)?.split_whitespace().next()?.parse::<i32>().ok())
        };
        let default_shape = Shape::from_reaper(field("DEFSHAPE ").unwrap_or(0));
        envelopes.push(Envelope {
            points: points
                .iter()
                .map(|point| Point {
                    at: point.position,
                    value: carried_value(name, point.value),
                    shape: match point.shape {
                        EnvelopePointShape::Default => default_shape,
                        shape => Shape::from_reaper(shape as i32),
                    },
                    tension: point.bezier_tension.unwrap_or(0.0),
                })
                .collect(),
            bypassed: field("ACT ") == Some(0),
            default_shape,
            scaling: scaling(name == "VOLENV" && field("VOLTYPE ") == Some(1)),
            ..Envelope::new(numbers.envelope(), target.address())
        });
    }
    envelopes
}

/// How a volume envelope's points are joined: along the fader where
/// REAPER's `VOLTYPE 1` says so (its default for volume), else in amplitude.
fn scaling(fader_scaled: bool) -> curve::Scaling {
    if fader_scaled {
        curve::Scaling::Fader
    } else {
        curve::Scaling::Amplitude
    }
}

pub(crate) fn carry_items(
    from: &[rpp::types::envelope::AutomationItem],
    envelope: EnvelopeId,
    items: &mut Vec<automation::AutomationItem>,
) {
    for item in from {
        let id = automation::AutomationItemId(items.len() as u64 + 1);
        let pool = automation::PoolId(u64::try_from(item.pool_index).unwrap_or(0));
        items.push(automation::AutomationItem {
            offset: item.start_offset.max(0.0),
            loops: item.loop_enabled,
            rate: if item.play_rate > 0.0 { item.play_rate } else { 1.0 },
            baseline: (item.baseline - item.amplitude / 2.0).clamp(0.0, 1.0),
            amplitude: item.amplitude.clamp(-1.0, 1.0),
            muted: item.muted,
            transition: if item.transition_time.is_finite() {
                item.transition_time.max(0.0)
            } else {
                0.0
            },
            ..automation::AutomationItem::new(id, envelope, pool, item.position, item.length)
        });
    }
}

/// A pool's values as the envelopes its items sit on hold them. REAPER
/// keeps a pool's points as positions 0 to 1 along the envelope's range;
/// on a fader-scaled volume envelope that's the fader from -inf to +6 dB
/// (REAPER 7: 0.8 plays 0.8327, 0.2 plays 0.0099, a fader position of
/// 0.8 × 852.77 of 1000), so they're turned into the gains every other
/// point of such an envelope holds. A pool on any other envelope (or on
/// envelopes of different kinds) is kept as it is: not measured yet.
pub(crate) fn pools_as_amplitudes(pools: &mut [automation::Pool], items: &[automation::AutomationItem], envelopes: &[Envelope]) {
    let top = curve::gain_fader(2.0);
    for pool in pools {
        let mut on = items
            .iter()
            .filter(|item| item.pool == pool.id)
            .filter_map(|item| envelopes.iter().find(|envelope| envelope.id == item.envelope));
        let faded_volume = |envelope: &Envelope| {
            envelope.scaling == curve::Scaling::Fader
                && envelope.target.parameter == parameters::ParameterId::Name(parameters::strip::VOLUME.into())
        };
        let Some(first) = on.next() else { continue };
        if !faded_volume(first) || !on.all(faded_volume) {
            continue;
        }
        for point in &mut pool.points {
            point.value = curve::fader_gain(point.value.clamp(0.0, 1.0) * top);
        }
    }
}

/// The project's pools (`<POOLEDENV>`), as automation pools by their id,
/// their times in seconds: REAPER keeps
/// them in quarter notes, read at the project's tempo `bpm` (a pool whose
/// items sit where the tempo has changed plays at that tempo here).
pub(crate) fn pools(file: &ReaperProject, bpm: f64) -> Vec<automation::Pool> {
    let seconds = |quarters: f64| if bpm > 0.0 { quarters * 60.0 / bpm } else { quarters };
    file.pooled_envelopes
        .iter()
        .map(|pool| automation::Pool {
            id: automation::PoolId(u64::try_from(pool.id).unwrap_or(0)),
            length: seconds(pool.source_length),
            points: pool
                .points
                .iter()
                .map(|point| Point {
                    at: seconds(point.position),
                    value: point.value,
                    shape: match point.shape {
                        EnvelopePointShape::Default => Shape::Linear,
                        shape => Shape::from_reaper(shape as i32),
                    },
                    tension: point.bezier_tension.unwrap_or(0.0),
                })
                .collect(),
        })
        .collect()
}

/// A track's (or the master's) envelope REAPER names, by its chunk's name:
/// the strip's own, or kept by name.
fn legacy_target(owner: Option<TrackId>, name: &str) -> Option<Target> {
    Some(match (owner, name) {
        (Some(track), "VOLENV2") => Target::Volume(track),
        (Some(track), "VOLENV") => Target::VolumePreFx(track),
        (Some(track), "PANENV2") => Target::Pan(track),
        (Some(track), "PANENV") => Target::PanPreFx(track),
        (Some(track), "WIDTHENV2") => Target::Width(track),
        (Some(track), "WIDTHENV") => Target::WidthPreFx(track),
        (Some(track), "MUTEENV" | "MUTEENV2") => Target::Mute(track),
        (Some(track), _) => Target::Other {
            track,
            name: name.to_string(),
        },
        // REAPER saves the master's as `MASTERVOLENV2`, `MASTERPANENV2`
        // (a file it saved: rpp's tests/fixtures/envelopes); the bare
        // names are what earlier readers kept.
        (None, "MASTERVOLENV2" | "MASTERVOLENV" | "VOLENV2" | "VOLENV") => Target::MasterVolume,
        (None, "MASTERPANENV2" | "MASTERPANENV" | "PANENV2" | "PANENV") => Target::MasterPan,
        (None, _) => return None,
    })
}

/// A track's fixed lanes (REAPER 7): its lanes, each with an id of its
/// own, named as `LANENAME` has them (an unnamed lane by its number, as
/// REAPER shows it); `LINKEDLANE`'s areas as comps, one per comp lane,
/// named as that lane; `LANEREC`'s record lane; and the choice: the lane
/// `LANESOLO` plays. REAPER's comp lane holds the items it cut and
/// crossfaded itself, so choosing that lane sounds as REAPER does, and the
/// comp beside it stays editable. Several playing lanes can't be one
/// choice: the first is chosen and the rest noted. Gives the comping and
/// each lane index's id, for the items' `LANE`.
pub(crate) fn lanes(
    from: &rpp::Track,
    numbers: &mut Numbers,
    place: &Place,
    notes: &mut Notes,
) -> (Option<comping::Comping>, Vec<comping::LaneId>) {
    use comping::{Area, Choice, Comp, Comping, Lane};
    let state = from.fixed_lane_state();
    if state.lane_count == 0 {
        return (None, Vec::new());
    }
    let ids: Vec<comping::LaneId> = (0..state.lane_count).map(|_| numbers.lane()).collect();
    let name = |n: usize| state.lane_names.get(n).cloned().unwrap_or_else(|| (n + 1).to_string());
    let lanes = ids.iter().enumerate().map(|(n, id)| Lane::new(*id, name(n)));
    let lane = |n: u32| ids.get(n as usize).copied();
    let comping = from.lane_comping();
    let comps: Vec<Comp> = comping
        .comps(&state.lane_names)
        .into_iter()
        .map(|comp| Comp {
            areas: comp
                .areas
                .iter()
                .filter_map(|area| {
                    Some(Area {
                        start: area.start.as_seconds(),
                        end: area.end.as_seconds(),
                        lane: lane(area.source_lane)?,
                        fade_in: area.fade_in.as_seconds(),
                        fade_out: area.fade_out.as_seconds(),
                    })
                })
                .collect(),
            ..Comp::new(numbers.comp(), name(comp.lane as usize))
        })
        .collect();
    let playing: Vec<usize> = (0..state.lane_count.min(64) as usize)
        .filter(|n| state.lane_play_mask & (1 << n) != 0)
        .collect();
    if playing.len() > 1 {
        notes.add(place, What::SeveralLanesPlay { count: playing.len() });
    }
    let choice = playing.first().and_then(|n| lane(*n as u32)).map(Choice::Lane);
    let record = comping.record_lane.and_then(lane);
    (Some(Comping::from_parts(lanes, record, comps, choice)), ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_flagged_colour_field_is_a_colour() {
        assert_eq!(color(16_576), None);
        assert_eq!(color(0), None);
        assert_eq!(color(-12_566_400), Some(0x80_40_40));
        assert_eq!(color(25_184_576), Some(0x40_49_80));
    }

    #[test]
    fn a_receive_lands_on_the_channels_it_names() {
        let at = |field| channels(field).map(|c| (c.start, c.count));
        assert_eq!(at(0), Some((0, 2)));
        assert_eq!(at(2), Some((2, 2)));
        assert_eq!(at(1024 | 3), Some((3, 1)));
        assert_eq!(at(-1), None, "no sound sent");
    }
}
