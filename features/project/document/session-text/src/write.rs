//! The project as text: one line per thing, fields at their defaults left
//! out, every list in the order the project keeps it. Same project, same
//! bytes.

use std::fmt::Write as _;

use automation::{Envelope, EnvelopeTime, Placement, Target};
use comping::{Area, Choice, Comp, Lane};
use curve::{Point, Shape};
use effect_chains::old::Slot;
use effect_chains::{Owner as Chain, ParamValue};
use group::{Family, Group, GroupId, Member};
use item::{Fade, FadeShape, Item, ItemId, KindData, KindValue, Rating, StretchMarker, Take, TakeMarker};
use marker::{Marker, Region};
use mix_snapshot::{Category, FxMix, Panning, Snapshot, SnapshotId, StripMix};
use mixer::{DualPan, Input, Look, MasterOutput, MidiOutput, MidiPort, Monitoring, Record, Settings, Strip, TrackPorts};
use project::{
    Parts, ProjectState, TrackEntry,
    lanes::{OwnedComping, Owner},
};
use recording::{ClickWhen, InputQuantize, LanePolicy, MidiMerge, PostRoll, PreRoll, RecordMode, RecordingSettings};
use routing::{Channels, Destination, MidiRoute, Send, Tap};
use tempo_map::{TempoPoint, TempoShape, TimeSignature};
use timebase::{BeatPlace, Ruler};
use track::Track;

use crate::{VERSION, mirror, words::Word};

/// One `{field value, …}` line being built.
struct Line(Vec<String>);

impl Line {
    fn new() -> Line {
        Line(Vec::new())
    }

    fn field(&mut self, name: &str, value: impl Into<String>) -> &mut Line {
        self.0.push(format!("{name} {}", value.into()));
        self
    }

    /// The field, unless `value` is what a missing field reads as.
    fn unless<T: PartialEq>(&mut self, name: &str, value: T, default: T, show: impl FnOnce(T) -> String) -> &mut Line {
        if value != default {
            self.field(name, show(value));
        }
        self
    }

    fn done(&self) -> String {
        format!("{{{}}}", self.0.join(", "))
    }
}

/// A number exactly: Rust's shortest form that reads back as the same
/// `f64`, never with an exponent.
pub fn number(value: f64) -> String {
    format!("{value}")
}

/// A gain in dB when the dB reads back as exactly this gain (unity is
/// `0dB`), the fewest digits that do; otherwise the exact factor, a plain
/// number.
pub fn gain(value: f64) -> String {
    if value == 0.0 {
        return "-infdB".into();
    }
    if value > 0.0 && value.is_finite() {
        let db = 20.0 * value.log10();
        for digits in 0..=17 {
            let text = format!("{db:.digits$}");
            if text.parse::<f64>().is_ok_and(|db| crate::read::from_db(db) == value) {
                return format!("{}dB", tidy(&text));
            }
        }
    }
    number(value)
}

/// `-0.50` as `-0.5`, `3.0` as `3`, `-0` as `0`.
fn tidy(text: &str) -> String {
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    };
    if text == "-0" { "0".into() } else { text.into() }
}

/// Text, bare when it can be (letters, digits, `_ . - : +`, and `#` only
/// first, never `r#`, which would start a raw string), quoted otherwise.
pub fn text(value: &str) -> String {
    let bare = !value.is_empty()
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "_.-:+#".contains(c))
        && !value[1..].contains('#')
        && !matches!(value, "true" | "false");
    if bare { value.into() } else { quoted(value) }
}

/// Text always in quotes: an item's own text values, so they never read
/// back as a number or a flag.
pub fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32); // writing to a String never fails
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn flag(value: bool) -> String {
    if value { "true".into() } else { "false".into() }
}

fn signature(signature: TimeSignature) -> String {
    format!("{}/{}", signature.numerator, signature.denominator)
}

fn color(color: u32) -> String {
    format!("#{color:06x}")
}

fn channels(channels: Channels) -> String {
    format!("{{start {}, count {}}}", channels.start, channels.count)
}

/// `@track(3)`, `@master`: which chain.
pub fn chain(chain: Chain) -> String {
    match chain {
        Chain::Track(track) => format!("@track({})", track.0),
        Chain::Input(track) => format!("@input({})", track.0),
        Chain::Item(item) => format!("@item({})", item.0),
        Chain::Master => "@master".into(),
        Chain::Monitoring => "@monitoring".into(),
        Chain::Mastering => "@mastering".into(),
    }
}

/// `@volume(3)`, `@parameter(1 3)`: what an envelope moves.
pub fn target(address: &parameters::Address) -> String {
    let Some(target) = Target::from_address(address) else {
        return format!("@address{}", mirror::json(&mirror::form(address)));
    };
    match &target {
        Target::Volume(track) => format!("@volume({})", track.0),
        Target::VolumePreFx(track) => format!("@volume-pre-fx({})", track.0),
        Target::Pan(track) => format!("@pan({})", track.0),
        Target::PanPreFx(track) => format!("@pan-pre-fx({})", track.0),
        Target::Width(track) => format!("@width({})", track.0),
        Target::WidthPreFx(track) => format!("@width-pre-fx({})", track.0),
        Target::Mute(track) => format!("@mute({})", track.0),
        Target::SendVolume(send) => format!("@send-volume({})", send.0),
        Target::SendPan(send) => format!("@send-pan({})", send.0),
        Target::SendMute(send) => format!("@send-mute({})", send.0),
        Target::ItemVolume(item) => format!("@item-volume({})", item.0),
        Target::ItemPan(item) => format!("@item-pan({})", item.0),
        Target::ItemMute(item) => format!("@item-mute({})", item.0),
        Target::ItemPitch(item) => format!("@item-pitch({})", item.0),
        Target::TakeVolume { item, lane } => format!("@take-volume({} {})", item.0, lane.0),
        Target::MasterVolume => "@master-volume".into(),
        Target::MasterPan => "@master-pan".into(),
        Target::Parameter { slot, index } => format!("@parameter({} {index})", slot.0),
        Target::Other { track, name } => format!("@other({} {})", track.0, quoted(name)),
    }
}

/// A strip's fields, at their defaults left out. A track's arm, monitoring,
/// input and MIDI output only on a track's, each with the MIDI port kept
/// beside its device's number (`ports`).
fn strip(line: &mut Line, strip: &Strip, ports: &TrackPorts) {
    let TrackPorts {
        input: input_port,
        output: output_port,
    } = ports;
    let Strip {
        gain: level,
        pan,
        muted,
        soloed,
        inverted,
        armed,
        monitoring,
        input,
        volume_locked,
        locked_level: at,
        trim,
        width,
        pan_mode,
        pan_law,
        dual,
        solo_safe,
        parent_offset,
        midi_output,
        record,
    } = *strip;
    line.unless("gain", level, 1.0, gain)
        .unless("pan", pan, 0.0, number)
        .unless("mute", muted, false, flag)
        .unless("solo", soloed, false, flag)
        .unless("invert", inverted, false, flag)
        .unless("arm", armed, false, flag)
        .unless("monitor", monitoring, Monitoring::Off, |monitoring| monitoring.word().into())
        .unless("record", record, Record::Input, |record| record.word().into())
        .unless("input", input, None, |input| match input {
            Some(Input::Audio { channel }) => format!("@audio({channel})"),
            Some(Input::Stereo { channel }) => format!("@stereo({channel})"),
            Some(Input::Midi { device, channel }) => {
                let mut midi = Line::new();
                midi.unless("device", device, None, |device| device.map_or_else(String::new, |d| d.to_string()));
                port(&mut midi, input_port.as_ref());
                midi.unless("channel", channel, None, |channel| {
                    channel.map_or_else(String::new, |c| c.to_string())
                });
                format!("@midi{}", midi.done())
            }
            None => unreachable!("only written when it isn't the default"),
        })
        .unless("volume-locked", volume_locked, false, flag)
        .unless("locked-level", at, None, |level| {
            level.map_or_else(String::new, |level| locked_level(&level))
        })
        .unless("trim", trim, 0.0, number)
        .unless("width", width, 1.0, number)
        .unless("pan-mode", pan_mode, None, |mode| {
            mode.map_or_else(String::new, |mode| mode.word().into())
        })
        .unless("pan-law", pan_law, None, |law| law.map_or_else(String::new, number))
        .unless("dual-pan", dual, DualPan::default(), |DualPan { left, right }| {
            format!("({} {})", number(left), number(right))
        })
        .unless("solo-safe", solo_safe, false, flag)
        .unless("parent-offset", parent_offset, 0, |offset| offset.to_string())
        .unless("midi-out", midi_output, None, |output| {
            let MidiOutput { device, channel } = output.expect("only written when it isn't the default");
            let mut out = Line::new();
            out.field("device", device.to_string());
            port(&mut out, output_port.as_ref());
            out.unless("channel", channel, None, |channel| {
                channel.map_or_else(String::new, |c| c.to_string())
            });
            out.done()
        });
}

/// The port beside a MIDI device's number: its id and its name.
fn port(line: &mut Line, port: Option<&MidiPort>) {
    let Some(MidiPort { id, name }) = port else { return };
    line.unless("port", id.as_str(), "", quoted)
        .unless("name", name.as_str(), "", quoted);
}

// Every value below is taken apart field by field, with no `..`: a field
// added to any of them is a compile error here until the text writes it
// (and `read.rs` reads it). See the README's "Adding a kind of state".

fn track(entry: &TrackEntry, parent_send: bool) -> String {
    let TrackEntry {
        track:
            Track {
                id,
                name,
                parent,
                height,
                edit_locked,
                kind,
            },
        strip: track_strip,
        look:
            Look {
                color: shade,
                icon,
                notes,
                hidden_in_arrangement,
                hidden_in_mixer,
            },
        ports,
        timebase,
    } = entry;
    let mut line = Line::new();
    line.field("id", id.0.to_string()).field("name", text(name));
    line.unless("parent", *parent, None, |parent| {
        parent.map_or_else(String::new, |p| p.0.to_string())
    });
    strip(&mut line, track_strip, ports);
    line.unless("parent-send", parent_send, true, flag)
        .unless("color", *shade, None, |shade| shade.map_or_else(String::new, color))
        .unless("icon", icon.as_deref(), None, |icon| icon.map_or_else(String::new, quoted))
        .unless("notes", notes.as_deref(), None, |notes| notes.map_or_else(String::new, quoted))
        .unless("hidden-in-arrangement", *hidden_in_arrangement, false, flag)
        .unless("hidden-in-mixer", *hidden_in_mixer, false, flag)
        .unless("timebase", *timebase, None, |timebase| {
            timebase.map_or_else(String::new, |timebase| timebase.word().into())
        })
        .unless("edit-lock", *edit_locked, false, flag)
        .unless("track-kind", *kind, None, |kind| {
            kind.map_or_else(String::new, |kind| kind.word().into())
        })
        .unless("height", *height, None, |height| height.map_or_else(String::new, |h| h.to_string()));
    line.done()
}

fn output(output: &MasterOutput) -> String {
    let MasterOutput {
        outputs: Channels { start, count },
        gain: level,
        muted,
    } = *output;
    let mut line = Line::new();
    line.field("start", start.to_string()).field("count", count.to_string());
    line.unless("gain", level, 1.0, gain).unless("mute", muted, false, flag);
    line.done()
}

/// The mixer's settings and whether groups gang, at their defaults left out.
fn mixing_line(settings: &Settings, ganging: bool) -> String {
    let Settings {
        pan_mode,
        pan_law,
        solo_mode,
        exclusive_solo,
        master_outputs,
        track_views,
        reference,
    } = settings;
    let default = Settings::default();
    let mut line = Line::new();
    line.unless("pan-mode", *pan_mode, default.pan_mode, |mode| mode.word().into())
        .unless("pan-law", *pan_law, default.pan_law, number)
        .unless("solo-mode", *solo_mode, default.solo_mode, |mode| mode.word().into())
        .unless("exclusive-solo", *exclusive_solo, default.exclusive_solo, flag);
    if *master_outputs != default.master_outputs {
        line.field(
            "outputs",
            format!("({})", master_outputs.iter().map(output).collect::<Vec<_>>().join(" ")),
        );
    }
    if !track_views.is_empty() {
        line.field("track-views", mirror::json(&mirror::form(track_views)));
    }
    if let Some(track) = reference {
        line.field("reference", track.0.to_string());
    }
    line.unless("ganging", ganging, true, flag);
    line.done()
}

/// `(volume pan)`: a set of words.
fn words<W: Word>(set: impl IntoIterator<Item = W>) -> String {
    format!("({})", set.into_iter().map(|word| word.word()).collect::<Vec<_>>().join(" "))
}

/// One group slot: its name, whether it gangs, what it links, its members
/// (role, the families where theirs differs, modifiers).
fn group(id: GroupId, group: &Group) -> String {
    let Group {
        name,
        enabled,
        linked,
        members,
    } = group;
    let mut line = Line::new();
    line.field("id", id.0.to_string())
        .unless("name", name.as_str(), "", text)
        .unless("on", *enabled, true, flag);
    if *linked != Family::gang() {
        line.field("linked", words(linked.iter().copied()));
    }
    let members: Vec<String> = members
        .iter()
        .map(|(track, member)| {
            let Member { role, except, modifiers } = member;
            let mut entry = Line::new();
            entry.field("track", track.0.to_string()).field("role", role.word());
            if !except.is_empty() {
                let pairs: Vec<String> = except
                    .iter()
                    .map(|(family, role)| format!("({} {})", family.word(), role.map_or("none", |role| role.word())))
                    .collect();
                entry.field("except", format!("({})", pairs.join(" ")));
            }
            if !modifiers.is_empty() {
                entry.field("modifiers", words(modifiers.iter().copied()));
            }
            entry.done()
        })
        .collect();
    line.field("members", format!("({})", members.join(" ")));
    line.done()
}

/// `{target -23, measured -23, tolerance 0.1}`: the level a fader is locked at.
fn locked_level(level: &mixer::LockedLevel) -> String {
    let mut line = Line::new();
    line.field("target", number(level.target_lufs))
        .field("measured", number(level.measured_lufs))
        .unless("tolerance", level.tolerance_lu, mixer::LEVEL_TOLERANCE, number);
    line.done()
}

fn strip_mix(mix: &StripMix) -> String {
    let StripMix {
        gain: level,
        pan,
        width,
        muted,
        soloed,
        inverted,
        volume_locked,
        locked_level: at,
        trim,
        panning,
    } = *mix;
    let mut line = Line::new();
    line.field("gain", gain(level))
        .unless("volume-locked", volume_locked, false, flag)
        .unless("locked-level", at, None, |level| {
            level.map_or_else(String::new, |level| locked_level(&level))
        })
        .field("pan", number(pan))
        .field("width", number(width))
        .field("mute", flag(muted))
        .field("solo", flag(soloed))
        .field("invert", flag(inverted));
    if let Some(trim) = trim {
        line.field("trim", number(trim));
    }
    if let Some(Panning { mode, law, dual }) = panning {
        let mut panning = Line::new();
        panning
            .unless("mode", mode, None, |mode| mode.map_or_else(String::new, |mode| mode.word().into()))
            .unless("law", law, None, |law| law.map_or_else(String::new, number))
            .unless("dual", dual, DualPan::default(), |DualPan { left, right }| {
                format!("({} {})", number(left), number(right))
            });
        line.field("panning", panning.done());
    }
    line.done()
}

/// One mix snapshot, whole: what it covers and what it keeps of each strip,
/// send and effect.
fn snapshot(id: SnapshotId, snapshot: &Snapshot, head: bool) -> String {
    let Snapshot {
        rides,
        name,
        scope,
        only,
        master,
        strips,
        sends,
        fx,
        parents_off,
        chains_off,
        parent,
        placed,
    } = snapshot;
    let mut line = Line::new();
    line.field("id", id.0.to_string()).field("name", text(name));
    line.unless("head", head, false, flag).unless("parent", *parent, None, |parent| {
        parent.map_or_else(String::new, |p| p.0.to_string())
    });
    if let Some(scope) = scope {
        line.field(
            "scope",
            format!("({})", scope.iter().map(|track| track.0.to_string()).collect::<Vec<_>>().join(" ")),
        );
    }
    if let Some(rides) = rides {
        line.field("rides", crate::value_text(rides));
    }
    if !placed.is_empty() {
        line.field("placed", crate::value_text(placed));
    }
    if *only != Category::all() {
        line.field("only", words(only.iter().copied()));
    }
    if let Some(master) = master {
        line.field("master", strip_mix(master));
    }
    let strips: Vec<String> = strips
        .iter()
        .map(|(track, mix)| format!("{{track {}, mix {}}}", track.0, strip_mix(mix)))
        .collect();
    line.field("strips", format!("({})", strips.join(" ")));
    if !sends.is_empty() {
        line.field("sends", format!("({})", sends.iter().map(send).collect::<Vec<_>>().join(" ")));
    }
    if let Some(off) = parents_off {
        let tracks: Vec<String> = off.iter().map(|track| track.0.to_string()).collect();
        line.field("parents-off", format!("({})", tracks.join(" ")));
    }
    if let Some(off) = chains_off {
        let chains: Vec<String> = off.iter().map(|on| chain(*on)).collect();
        line.field("chains-off", format!("({})", chains.join(" ")));
    }
    if !fx.is_empty() {
        let effects: Vec<String> = fx
            .iter()
            .map(|(slot, mix)| {
                let FxMix {
                    chain: on,
                    name,
                    enabled,
                    params,
                    state,
                    processor,
                    algorithm,
                    wet,
                } = mix;
                let mut entry = Line::new();
                entry
                    .field("slot", slot.0.to_string())
                    .field("chain", chain(*on))
                    .field("name", quoted(name))
                    .field("on", flag(*enabled))
                    .field(
                        "params",
                        format!(
                            "({})",
                            params
                                .iter()
                                .map(|(key, value)| keyed_param(key, *value))
                                .collect::<Vec<_>>()
                                .join(" ")
                        ),
                    );
                entry
                    .unless("state", state.as_deref(), None, |state| state.map_or_else(String::new, quoted))
                    .unless("effect", processor.as_deref(), None, |id| id.map_or_else(String::new, quoted))
                    .unless("algorithm", algorithm.as_deref(), None, |id| id.map_or_else(String::new, quoted))
                    .unless("wet", *wet, None, |wet| wet.map_or_else(String::new, number));
                entry.done()
            })
            .collect();
        line.field("fx", format!("({})", effects.join(" ")));
    }
    line.done()
}

/// A block's value by key: a numbered parameter's key bare, a named one's quoted.
fn keyed_param(key: &str, value: f64) -> String {
    match key.parse::<u32>() {
        Ok(index) if index.to_string() == key => format!("({index} {})", number(value)),
        _ => format!("({} {})", quoted(key), number(value)),
    }
}

fn param(param: &ParamValue) -> String {
    let ParamValue { index, value } = *param;
    format!("({index} {})", number(value))
}

fn data(values: &KindData) -> String {
    let mut data = Line::new();
    // What a shared document says of a chart joined in it is its own, never a file's.
    for (name, value) in values.iter().filter(|(name, _)| *name != midi_conventions::chart::MERGED) {
        data.field(
            &text(name),
            match value {
                KindValue::Flag(value) => flag(*value),
                KindValue::Number(value) => number(*value),
                KindValue::Text(value) => quoted(value),
            },
        );
    }
    data.done()
}

/// A fade's length, and its shape and curve where they aren't linear and 0.
fn fade(line: &mut Line, end: &str, fade: Fade) {
    let Fade { seconds, shape, curve } = fade;
    line.unless(end, seconds, 0.0, number)
        .unless(&format!("{end}-shape"), shape, FadeShape::Linear, |shape| shape.word().into())
        .unless(&format!("{end}-curve"), curve, 0.0, number);
}

/// `(position source [slope])`.
fn stretch_marker(marker: &StretchMarker) -> String {
    let StretchMarker { position, source, slope } = *marker;
    if slope == 0.0 {
        format!("({} {})", number(position), number(source))
    } else {
        format!("({} {} {})", number(position), number(source), number(slope))
    }
}

/// What an item's content is measured in: `time`, `project`, or `@own{bpm 90, signature 6/8}`.
pub fn ruler(ruler: Ruler) -> String {
    match ruler {
        Ruler::Time => "time".into(),
        Ruler::Project => "project".into(),
        Ruler::Own { bpm, signature: meter } => format!("@own{{bpm {}, signature {}}}", number(bpm), signature(meter)),
    }
}

/// An item's own line; its takes are lines of their own (`takes`).
fn item(item: &Item) -> String {
    let Item {
        id,
        track,
        kind,
        position,
        length,
        offset,
        rate,
        fade_in,
        fade_out,
        muted,
        data: values,
        lane,
        takes: _written_in_takes,
        timebase,
        beats,
        ruler: measured,
        snap_offset,
        locked,
        group,
        loop_source,
        reversed,
        pitch,
        preserve_pitch,
        stretch_markers,
        color: shade,
        name,
        notes,
    } = item;
    let mut line = Line::new();
    line.field("id", id.0.to_string())
        .field("track", track.0.to_string())
        .field("kind", text(kind))
        .field("at", number(*position))
        .field("length", number(*length))
        .unless("offset", *offset, 0.0, number)
        .unless("rate", *rate, 1.0, number);
    fade(&mut line, "fade-in", *fade_in);
    fade(&mut line, "fade-out", *fade_out);
    line.unless("mute", *muted, false, flag)
        .unless("lane", *lane, None, |lane| lane.map_or_else(String::new, |lane| lane.0.to_string()))
        .unless("timebase", *timebase, None, |timebase| {
            timebase.map_or_else(String::new, |timebase| timebase.word().into())
        })
        .unless("beats", *beats, None, |beats| {
            beats.map_or_else(String::new, |BeatPlace { position, length }| {
                format!("{{at {}, length {}}}", number(position), number(length))
            })
        })
        .unless("ruler", *measured, Ruler::Time, ruler)
        .unless("snap", *snap_offset, 0.0, number)
        .unless("lock", *locked, false, flag)
        .unless("group", *group, None, |group| {
            group.map_or_else(String::new, |group| group.to_string())
        })
        .unless("loop", *loop_source, false, flag)
        .unless("reverse", *reversed, false, flag)
        .unless("pitch", *pitch, 0.0, number)
        .unless("preserve-pitch", *preserve_pitch, true, flag);
    if !stretch_markers.is_empty() {
        line.field(
            "stretch",
            format!("({})", stretch_markers.iter().map(stretch_marker).collect::<Vec<_>>().join(" ")),
        );
    }
    line.unless("color", *shade, None, |shade| shade.map_or_else(String::new, color))
        .unless("name", name.as_str(), "", quoted)
        .unless("notes", notes.as_str(), "", quoted);
    if !values.is_empty() {
        line.field("data", data(values));
    }
    line.done()
}

pub fn rating(rating: Rating) -> String {
    match rating {
        Rating::Up(stars) => stars.to_string(),
        Rating::Down => "down".into(),
    }
}

/// One take of an item: which item and lane, where its content starts
/// (content seconds), its kind's own values, its rating and its marks.
fn take(of: ItemId, take: &Take) -> String {
    let Take {
        color: tint,
        lane,
        offset,
        data: values,
        rating: rated,
        markers,
    } = take;
    let mut line = Line::new();
    line.field("item", of.0.to_string())
        .field("lane", lane.0.to_string())
        .field("offset", number(*offset));
    if !values.is_empty() {
        line.field("data", data(values));
    }
    line.unless("color", *tint, None, |c| c.map_or_else(String::new, color));
    line.unless("rating", *rated, None, |r| r.map_or_else(String::new, rating));
    if !markers.is_empty() {
        let marks: Vec<String> = markers
            .iter()
            .map(|marker| {
                let TakeMarker {
                    length,
                    id,
                    at,
                    name,
                    color: shade,
                } = marker;
                let mut mark = Line::new();
                mark.field("id", id.0.to_string())
                    .field("at", number(*at))
                    .unless("length", *length, None, |l| l.map_or_else(String::new, number))
                    .unless("name", name.as_str(), "", text)
                    .unless("color", *shade, None, |shade| shade.map_or_else(String::new, color));
                mark.done()
            })
            .collect();
        line.field("markers", format!("({})", marks.join(" ")));
    }
    line.done()
}

/// `@track(1)` or `@item(10)`: who has the lanes.
pub fn owner(owner: Owner) -> String {
    match owner {
        Owner::Track(track) => format!("@track({})", track.0),
        Owner::Item(item) => format!("@item({})", item.0),
    }
}

fn area(area: &Area) -> String {
    let Area {
        start,
        end,
        lane,
        fade_in,
        fade_out,
    } = *area;
    let mut parts = vec![number(start), number(end), lane.0.to_string()];
    if fade_in != 0.0 || fade_out != 0.0 {
        parts.push(number(fade_in));
        parts.push(number(fade_out));
    }
    format!("({})", parts.join(" "))
}

/// One owner's comping: its lanes in order, its record lane, its comps and
/// what plays (the choice: a lane auditioned over it is nobody's change to
/// keep). Times are the owner's: project seconds on a track, content
/// seconds in an item.
fn comping(owned: &OwnedComping) -> String {
    let OwnedComping { owner: who, comping } = owned;
    let mut line = Line::new();
    line.field("owner", owner(*who));
    let lanes: Vec<String> = comping
        .lanes()
        .iter()
        .map(|lane| {
            let Lane { id, name } = lane;
            if name.is_empty() {
                format!("({})", id.0)
            } else {
                format!("({} {})", id.0, quoted(name))
            }
        })
        .collect();
    line.field("lanes", format!("({})", lanes.join(" ")));
    line.unless("record", comping.record_lane(), None, |lane| {
        lane.map_or_else(String::new, |lane| lane.0.to_string())
    });
    if !comping.comps().is_empty() {
        let comps: Vec<String> = comping
            .comps()
            .iter()
            .map(|comp| {
                let Comp { id, name, areas } = comp;
                let mut entry = Line::new();
                entry.field("id", id.0.to_string()).unless("name", name.as_str(), "", text);
                entry.field("areas", format!("({})", areas.iter().map(area).collect::<Vec<_>>().join(" ")));
                entry.done()
            })
            .collect();
        line.field("comps", format!("({})", comps.join(" ")));
    }
    line.unless("play", comping.choice(), None, |choice| match choice {
        Some(Choice::Lane(lane)) => format!("@lane({})", lane.0),
        Some(Choice::Comp(comp)) => format!("@comp({})", comp.0),
        None => unreachable!("only written when something plays"),
    });
    line.done()
}

/// How the project records, at its defaults left out: the mode (and its
/// span, project seconds), where takes go, the pre-roll (measures, whether
/// it's on when that isn't what its length says, count-in), the post-roll
/// (the same) and the hand offset (frames).
fn recording_line(settings: &RecordingSettings) -> String {
    let RecordingSettings {
        mode,
        lanes,
        pre_roll: PreRoll { on, measures, count_in },
        post_roll: PostRoll {
            on: post_on,
            measures: post_measures,
        },
        offset_frames,
        midi_merge,
        input_quantize,
        click,
    } = *settings;
    let mut line = Line::new();
    match mode {
        RecordMode::Normal => {}
        RecordMode::Punch { start, end } => {
            line.field("mode", "punch").field("start", number(start)).field("end", number(end));
        }
        RecordMode::Loop { start, end } => {
            line.field("mode", "loop").field("start", number(start)).field("end", number(end));
        }
    }
    line.unless("lanes", lanes, LanePolicy::LowestFree, |lanes| lanes.word().into())
        .unless("pre-roll", measures, 0.0, number)
        .unless("pre-roll-on", on, measures > 0.0, flag)
        .unless("count-in", count_in, false, flag)
        .unless("post-roll", post_measures, 0.0, number)
        .unless("post-roll-on", post_on, post_measures > 0.0, flag)
        .unless("offset", offset_frames, 0, |frames| frames.to_string())
        .unless("click", click, ClickWhen::Always, |when| when.word().into())
        .unless("midi", midi_merge, MidiMerge::NewTake, |merge| merge.word().into());
    if let Some(InputQuantize { grid, swing, strength }) = input_quantize {
        line.field("quantize", grid.to_string());
        line.unless("quantize-swing", swing, 0.0, number)
            .unless("quantize-strength", strength, 1.0, number);
    }
    line.done()
}

fn tempo_point(point: &TempoPoint) -> String {
    let TempoPoint {
        at,
        bpm,
        signature: signed,
        shape,
        tension,
    } = *point;
    let mut line = Line::new();
    line.field("at", number(at)).field("bpm", number(bpm));
    line.unless("signature", signed, None, |s| s.map_or_else(String::new, signature))
        .unless("shape", shape, TempoShape::Hold, |shape| shape.word().into())
        .unless("tension", tension, 0.0, number);
    line.done()
}

fn marker(marker: &Marker) -> String {
    let Marker {
        id,
        at,
        name,
        color: shade,
        lane,
        number: numbered,
    } = marker;
    let mut line = Line::new();
    line.field("id", id.0.to_string()).field("at", number(*at));
    marks(&mut line, name, *shade, *lane, *numbered);
    line.done()
}

fn region(region: &Region) -> String {
    let Region {
        id,
        start,
        end,
        name,
        color: shade,
        lane,
        number: numbered,
    } = region;
    let mut line = Line::new();
    line.field("id", id.0.to_string())
        .field("start", number(*start))
        .field("end", number(*end));
    marks(&mut line, name, *shade, *lane, *numbered);
    line.done()
}

fn marks(line: &mut Line, name: &str, shade: Option<u32>, lane: Option<u32>, numbered: Option<u32>) {
    line.unless("name", name, "", text)
        .unless("color", shade, None, |shade| shade.map_or_else(String::new, color))
        .unless("lane", lane, None, |lane| lane.map_or_else(String::new, |lane| lane.to_string()))
        .unless("number", numbered, None, |n| n.map_or_else(String::new, |n| n.to_string()));
}

fn send(send: &Send) -> String {
    let Send {
        id,
        from,
        to,
        gain: level,
        pan,
        muted,
        mono,
        inverted,
        tap,
        audio,
        midi,
        output,
    } = send;
    let mut line = Line::new();
    line.field("id", id.0.to_string()).field("from", from.0.to_string());
    line.field(
        "to",
        match *to {
            Destination::Track { track, channels: to } if to == Channels::STEREO => format!("@track({})", track.0),
            Destination::Track { track, channels: to } => format!("@track{{id {}, channels {}}}", track.0, channels(to)),
            Destination::Hardware { outputs } => format!("@hardware{}", channels(outputs)),
        },
    );
    line.unless("output", *output, None, |output| flag(output.unwrap_or_default()))
        .unless("gain", *level, 1.0, gain)
        .unless("pan", *pan, 0.0, number)
        .unless("mute", *muted, false, flag)
        .unless("mono", *mono, false, flag)
        .unless("invert", *inverted, false, flag)
        .unless("tap", *tap, Tap::PostFader, |tap| tap.word().into())
        .unless("audio", *audio, Some(Channels::STEREO), |audio| {
            audio.map_or_else(|| "@none".into(), channels)
        })
        .unless("midi", *midi, None, |midi| {
            let MidiRoute { from_channel, to_channel } = midi.unwrap_or_default();
            let mut route = Line::new();
            route
                .unless("from", from_channel, None, |c| c.map_or_else(String::new, |c| c.to_string()))
                .unless("to", to_channel, None, |c| c.map_or_else(String::new, |c| c.to_string()));
            route.done()
        });
    line.done()
}

fn effect(chain_of: Chain, slot: &Slot) -> String {
    let Slot {
        id,
        effect: kind,
        name,
        enabled,
        offline,
        wet,
        params,
        state,
    } = slot;
    let mut line = Line::new();
    line.field("id", id.0.to_string())
        .field("chain", chain(chain_of))
        .field("effect", text(&kind.0))
        .unless("name", name.as_str(), "", text)
        .unless("on", *enabled, true, flag)
        .unless("offline", *offline, false, flag)
        .unless("wet", *wet, 1.0, number);
    if !params.is_empty() {
        let params: Vec<String> = params.iter().map(param).collect();
        line.field("params", format!("({})", params.join(" ")));
    }
    line.unless("state", state.as_deref(), None, |state| state.map_or_else(String::new, quoted));
    line.done()
}

fn point(point: &Point) -> String {
    let Point { at, value, shape, tension } = *point;
    let mut parts = vec![number(at), number(value)];
    if shape != Shape::Linear || tension != 0.0 {
        parts.push(shape.word().into());
    }
    if tension != 0.0 {
        parts.push(number(tension));
    }
    format!("({})", parts.join(" "))
}

/// A track's (or the master's) automation mode: `{owner @track(1), mode latch}`.
fn automation_mode(owned: &automation::OwnedMode) -> String {
    let automation::OwnedMode { owner, mode } = *owned;
    let owner = match owner {
        automation::ModeOwner::Track(track) => format!("@track({})", track.0),
        automation::ModeOwner::Master => "@master".into(),
    };
    let mut line = Line::new();
    line.field("owner", owner).field("mode", mode.word());
    line.done()
}

fn envelope(envelope: &Envelope) -> String {
    let Envelope {
        id,
        target: moved,
        points,
        point_ids,
        time,
        bypassed,
        default_shape,
        scaling,
        visible,
        placement,
        armed,
        height,
        colour,
        order,
        authors,
        // Read from old texts only, and folded into the track's mode.
        saved_mode: _,
        range,
    } = envelope;
    // Ids are written only when they aren't 1, 2, 3… in time order.
    let numbered = point_ids.iter().enumerate().all(|(n, id)| id.0 == n as u64 + 1);
    let mut line = Line::new();
    line.field("id", id.0.to_string())
        .field("target", target(moved))
        .unless("time", *time, EnvelopeTime::Seconds, |time| time.word().into())
        .unless("bypass", *bypassed, false, flag)
        .unless("default-shape", *default_shape, Shape::Linear, |shape| shape.word().into())
        .unless("scaling", *scaling, curve::Scaling::Amplitude, |scaling| scaling.word().into())
        .unless("visible", *visible, false, flag)
        .unless("placement", *placement, Placement::Lane, |placement| placement.word().into())
        .unless("arm", *armed, false, flag)
        .unless("height", *height, None, |h| h.map_or_else(String::new, |h| h.to_string()))
        .unless("colour", *colour, None, |c| c.map_or_else(String::new, |c| c.to_string()))
        .unless("order", *order, 0, |order| order.to_string());
    // A plug-in parameter's own range and default: (10 23760 11885).
    if let Some(automation::ParameterRange { minimum, maximum, default }) = *range {
        line.field("range", format!("({} {} {})", number(minimum), number(maximum), number(default)));
    }
    if !numbered {
        let ids: Vec<String> = point_ids.iter().map(|id| id.0.to_string()).collect();
        line.field("point-ids", format!("({})", ids.join(" ")));
    }
    // Who wrote the points that aren't the user's: (5 leveler) (6 plugin 7) (8 agent "name").
    if !authors.is_empty() {
        let written: Vec<String> = authors
            .iter()
            .map(|(point, author)| match author {
                automation::Author::User => format!("({} user)", point.0),
                automation::Author::Leveler => format!("({} leveler)", point.0),
                automation::Author::Sections => format!("({} sections)", point.0),
                automation::Author::Plugin(block) => format!("({} plugin {block})", point.0),
                automation::Author::Agent(name) => format!("({} agent {})", point.0, text(name)),
            })
            .collect();
        line.field("authors", format!("({})", written.join(" ")));
    }
    let points: Vec<String> = points.iter().map(point).collect();
    line.field("points", format!("({})", points.join(" ")));
    line.done()
}

/// An edit group's own line: everything but its events and zones (their
/// own lines), as its serde form (`mirror`).
fn edit_group(group: &editing::EditGroup) -> String {
    let mut form = mirror::form(group);
    let fields = form.as_object_mut().expect("a group is an object");
    fields.remove("events");
    fields.remove("zones");
    mirror::json(&form)
}

/// An event's or a zone's line: its serde form, with its group's id.
fn in_group(group: editing::EditGroupId, value: &impl serde::Serialize) -> String {
    let mut form = mirror::form(value);
    form.as_object_mut()
        .expect("an event or zone is an object")
        .insert("group".into(), group.0.into());
    mirror::json(&form)
}

/// A patched fixture's line: its serde form with the fixture's own fields
/// (`chan`, `fixture_type`, `mode`, `name`) on the line itself.
fn patched(patched: &patch::Patched) -> String {
    let mut form = mirror::form(patched);
    let fields = form.as_object_mut().expect("a patched fixture is an object");
    if let Some(serde_json::Value::Object(fixture)) = fields.remove("fixture") {
        fields.extend(fixture);
    }
    mirror::json(&form)
}

/// A value's serde form without `drop`'s fields, and without fields that
/// are empty text (which read back as their default).
fn mirrored_without(value: &impl serde::Serialize, drop: &[&str]) -> String {
    let mut form = mirror::form(value);
    let fields = form.as_object_mut().expect("an object");
    fields.retain(|key, value| !drop.contains(&key.as_str()) && value.as_str() != Some(""));
    mirror::json(&form)
}

/// A cue's line: its serde form, with its list's id.
fn cue(list: show::CueListId, cue: &show::Cue) -> String {
    let mut form = mirror::form(cue);
    form.as_object_mut()
        .expect("a cue is an object")
        .insert("list".into(), list.0.into());
    mirror::json(&form)
}

/// A `name (` … `)` list, one entry per line.
fn list(out: &mut String, name: &str, lines: impl IntoIterator<Item = String>) {
    let lines: Vec<String> = lines.into_iter().collect();
    if lines.is_empty() {
        let _ = writeln!(out, "{name} ()"); // writing to a String never fails
        return;
    }
    let _ = writeln!(out, "{name} (");
    for line in lines {
        let _ = writeln!(out, "    {line}");
    }
    let _ = writeln!(out, ")");
}

/// The project as session text: every part of [`Parts`], each in its
/// section. (`Parts` is taken apart with no `..`, so a new part doesn't
/// compile until it has a section.) An item whose track is gone plays
/// nowhere and isn't in it: the text would be refused when it's read.
pub fn to_text(project: &ProjectState) -> String {
    let Parts {
        tracks,
        items,
        tempo,
        marks,
        sends,
        parent_send_off,
        master,
        effects,
        // The same flat chains as slots: `effects` is what's written.
        fx: _,
        envelopes,
        automation_modes,
        leave_points,
        ears,
        compings,
        recording,
        mixing,
        groups,
        snapshots,
        timebase,
        editing,
        fixtures,
        patch,
        show,
        track_marks,
        points_of_interest,
        mix_variants,
        comp_holds,
        key,
        chart,
        safety,
        levelers,
        automation_items,
        live_tracks,
        note_maps,
        declared,
        seek_preroll,
        midi_chase,
        song_tracks,
        comments,
        script_state,
        clip_grid,
    } = Parts::from(project.in_place().into_owned());
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// A Studio session. Edit it and import it: what changed is applied as one undo step."
    );
    let _ = writeln!(out, "version {VERSION}");
    let _ = writeln!(out, "tempo {{bpm {}, signature {}}}", number(tempo.bpm), signature(tempo.signature));
    list(&mut out, "tempo-changes", tempo.points().iter().map(tempo_point));
    let _ = writeln!(out, "timebase {}", timebase.word());
    let _ = writeln!(out, "recording {}", recording_line(&recording));
    let mut master_line = Line::new();
    strip(&mut master_line, &master, &TrackPorts::default());
    let _ = writeln!(out, "master {}", master_line.done());
    let _ = writeln!(out, "mixing {}", mixing_line(&mixing, groups.ganging));
    list(
        &mut out,
        "tracks",
        tracks.iter().map(|entry| track(entry, !parent_send_off.contains(&entry.track.id))),
    );
    list(&mut out, "items", items.iter().map(item));
    list(&mut out, "takes", items.iter().flat_map(|i| i.takes.iter().map(|t| take(i.id, t))));
    list(&mut out, "comping", compings.iter().map(comping));
    list(&mut out, "markers", marks.markers().iter().map(marker));
    list(&mut out, "regions", marks.regions().iter().map(region));
    let _ = writeln!(
        out,
        "ruler-lanes ({})",
        marks.lanes().iter().map(|lane| quoted(lane)).collect::<Vec<_>>().join(" ")
    );
    list(&mut out, "sends", sends.iter().map(send));
    let (flat, layered) = effect_lines(&effects);
    list(&mut out, "effects", flat);
    // Only when there's one: a session of flat chains reads as before chains.
    if !layered.is_empty() {
        list(&mut out, "signal-chains", layered);
    }
    list(&mut out, "envelopes", envelopes.iter().map(envelope));
    list(&mut out, "automation-modes", automation_modes.iter().map(automation_mode));
    list(&mut out, "groups", groups.all().map(|(id, slot)| group(id, slot)));
    list(&mut out, "editing", editing.groups().iter().map(edit_group));
    list(
        &mut out,
        "edit-events",
        editing
            .groups()
            .iter()
            .flat_map(|group| group.events.iter().map(|event| in_group(group.id, event))),
    );
    list(
        &mut out,
        "edit-zones",
        editing
            .groups()
            .iter()
            .flat_map(|group| group.zones.iter().map(|zone| in_group(group.id, zone))),
    );
    list(
        &mut out,
        "mix-snapshots",
        snapshots.all().map(|(id, kept)| snapshot(id, kept, snapshots.head == Some(id))),
    );
    list(&mut out, "recall-safes", snapshots.safes().iter().map(crate::value_text));
    list(&mut out, "fixture-types", fixtures.types().map(|t| mirror::json(&mirror::form(t))));
    let _ = writeln!(out, "patch {}", mirrored_without(&patch, &["fixtures", "groups", "focus_points"]));
    list(&mut out, "fixtures", patch.fixtures().map(patched));
    list(
        &mut out,
        "fixture-groups",
        patch.groups().iter().map(|g| mirror::json(&mirror::form(g))),
    );
    list(
        &mut out,
        "focus-points",
        patch.focus_points().iter().map(|p| mirror::json(&mirror::form(p))),
    );
    let _ = writeln!(out, "show {}", mirrored_without(&show, &["lists"]));
    list(&mut out, "cue-lists", show.lists.iter().map(|l| mirrored_without(l, &["cues"])));
    list(
        &mut out,
        "cues",
        show.lists.iter().flat_map(|l| l.cues.iter().map(|c| cue(l.id, c))),
    );
    list(
        &mut out,
        "track-regions",
        track_marks
            .tracks()
            .flat_map(|(track, marks)| marks.regions.iter().map(move |r| on_track(track, r))),
    );
    list(
        &mut out,
        "track-markers",
        track_marks
            .tracks()
            .flat_map(|(track, marks)| marks.markers.iter().map(move |m| on_track(track, m))),
    );
    list(
        &mut out,
        "points-of-interest",
        points_of_interest.points().iter().map(|p| mirror::json(&mirror::exact_form(p))),
    );
    // Left out when there are none: an older Session refuses a section it
    // doesn't know, and a song nobody commented on should still open there.
    if !comments.is_empty() {
        list(
            &mut out,
            "comments",
            comments.all().iter().map(|comment| mirror::json(&mirror::exact_form(comment))),
        );
    }
    if !script_state.is_empty() {
        list(
            &mut out,
            "script-state",
            script_state.all().map(|entry| mirror::json(&mirror::exact_form(&entry))),
        );
    }
    if !clip_grid.is_empty() {
        list(
            &mut out,
            "clip-grid",
            clip_grid.entries().map(|entry| mirror::json(&mirror::exact_form(&entry))),
        );
    }
    list(
        &mut out,
        "mix-variants",
        mix_variants
            .all()
            .map(|(id, group)| variant_group(id, group, mix_variants.active == Some(id))),
    );
    list(
        &mut out,
        "comp-holds",
        comp_holds
            .iter()
            .map(|(group, holds)| with(mirror::exact_form(holds), "group", group.0)),
    );
    list(
        &mut out,
        "key-changes",
        key.changes().iter().map(|change| mirror::json(&mirror::exact_form(change))),
    );
    if let Some(text) = &chart.text {
        let _ = writeln!(out, "chart {}", chart_text(text));
    }
    // The chart as typed data: its header, then each section (a region of
    // the song, by id) a line with its bars and chords, each fact a field.
    if let Some(document) = &chart.document {
        let _ = writeln!(out, "chart-header {}", mirror::json(&mirror::exact_form(&document.header)));
        list(
            &mut out,
            "chart-sections",
            document.sections.iter().map(|section| mirror::json(&mirror::exact_form(section))),
        );
        // What linked sections share, a content a line.
        if !document.contents.is_empty() {
            list(
                &mut out,
                "chart-contents",
                document.contents.iter().map(|content| mirror::json(&mirror::exact_form(content))),
            );
        }
    }
    // Only when it isn't the default: a session with none reads as before.
    if safety != light_safety::SafetyRules::default() {
        let _ = writeln!(out, "light-safety {}", mirror::json(&mirror::exact_form(&safety)));
    }
    // The lighting check's declared findings, when there are any.
    if declared != show::Declarations::default() {
        let _ = writeln!(out, "lighting-declared {}", mirror::json(&mirror::exact_form(&declared)));
    }
    // The seek pre-roll, when it isn't the default.
    if !ears.is_empty() {
        let _ = writeln!(out, "ears {}", mirror::json(&mirror::exact_form(&ears)));
    }
    if leave_points {
        let _ = writeln!(out, "leave-points true");
    }
    if song_tracks != project::SongTracks::default() {
        let _ = writeln!(out, "song-tracks {}", mirror::json(&mirror::exact_form(&song_tracks)));
    }
    if seek_preroll != project::SeekPreroll::default() {
        let _ = writeln!(out, "seek-preroll {}", mirror::json(&mirror::exact_form(&seek_preroll)));
    }
    if midi_chase != midi_item::Chase::default() {
        let _ = writeln!(out, "midi-chase {}", mirror::json(&mirror::exact_form(&midi_chase)));
    }
    list(
        &mut out,
        "levelers",
        levelers.tracks().map(|(track, leveler)| on_track(track, leveler)),
    );
    list(
        &mut out,
        "automation-pools",
        automation_items.pools().iter().map(|p| mirror::json(&mirror::exact_form(p))),
    );
    list(
        &mut out,
        "automation-items",
        automation_items.items().iter().map(|i| mirror::json(&mirror::exact_form(i))),
    );
    let live: Vec<String> = live_tracks.tracks().map(|track| track.0.to_string()).collect();
    let _ = writeln!(out, "live-tracks ({})", live.join(" "));
    // Left out when there are none, as the comments are.
    if note_maps.all().next().is_some() {
        list(
            &mut out,
            "note-names",
            note_maps.all().map(|(owner, map)| match owner {
                note_map::MapOwner::Track(track) => with(mirror::exact_form(map), "track", track.0),
                note_map::MapOwner::Item(item) => with(mirror::exact_form(map), "item", item.0),
            }),
        );
    }
    out
}

/// A value on a track, as a line: its form with its `track`.
fn on_track<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq>(track: track::TrackId, value: &T) -> String {
    with(mirror::exact_form(value), "track", track.0)
}

/// A form with one more field (what the line hangs on), as a line.
fn with(mut form: serde_json::Value, key: &str, id: u64) -> String {
    form.as_object_mut().expect("an object").insert(key.into(), id.into());
    mirror::json(&form)
}

/// A variant group's line: its id, whether it's the active group, and
/// everything else but an audition in progress (put back on open, so never
/// written).
fn variant_group(id: mix_variants::VariantGroupId, group: &mix_variants::VariantGroup, active: bool) -> String {
    let mut group = group.clone();
    group.audition = None;
    let mut form = mirror::exact_form(&group);
    let fields = form.as_object_mut().expect("a group is an object");
    fields.remove("audition");
    fields.insert("id".into(), id.0.into());
    if active {
        fields.insert("active".into(), true.into());
    }
    mirror::json(&form)
}

/// The chart as a heredoc when it's lines (ending with a newline, as a
/// heredoc's text does) and reads back exactly so, quoted otherwise.
fn chart_text(text: &str) -> String {
    let heredoc = format!("<<CHART\n{text}CHART");
    let reads_back = |written: &str| {
        let Ok(root) = styx_tree::parse(&format!("chart {written}\n")) else {
            return false;
        };
        let Some(styx_tree::Payload::Object(object)) = &root.payload else {
            return false;
        };
        object.entries.first().and_then(|entry| match &entry.value.payload {
            Some(styx_tree::Payload::Scalar(scalar)) => Some(scalar.text == text),
            _ => None,
        }) == Some(true)
    };
    if text.ends_with('\n') && !text.lines().any(|line| line == "CHART") && reads_back(&heredoc) {
        heredoc
    } else {
        quoted(text)
    }
}

/// The project's effects as text: a chain its slots hold whole (one plain
/// layer, [`effect_chains::slots::exact_slots`]) as `effects` lines, block
/// by block, as a session wrote them before chains; any other chain
/// (layers, modules, macros, routing, phases, a plug-in's own name) as one
/// `signal-chains` line, its serde form with its `owner`.
fn effect_lines(chains: &[effect_chains::OwnedChain]) -> (Vec<String>, Vec<String>) {
    let mut flat = Vec::new();
    let mut layered = Vec::new();
    for owned in chains {
        match effect_chains::slots::exact_slots(owned.owner, &owned.chain) {
            Some(slots) => flat.extend(slots.iter().map(|slot| effect(owned.owner, slot))),
            None => {
                let mut form = mirror::exact_form(&owned.chain);
                form.as_object_mut()
                    .expect("a chain is an object")
                    .insert("owner".into(), mirror::form(&owned.owner));
                layered.push(mirror::json(&form));
            }
        }
    }
    (flat, layered)
}
