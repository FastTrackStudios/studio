//! Session text back to the project's parts, every refusal a
//! [`TextError`] with the line and column it's about.

use std::collections::{BTreeMap, BTreeSet};

use automation::{Envelope, EnvelopeId, Target};
use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
use curve::{Point, Shape};
use effect_chains::old::{ChainSlots, EffectId, Slot};
use effect_chains::{BlockId, Owner as Chain, ParamValue};
use group::{Family, Group, GroupId, Groups, Member};
use item::{Fade, Item, ItemId, KindData, KindValue, Rating, StretchMarker, Take, TakeMarker, TakeMarkerId};
use marker::{MarkId, Marker, Region};
use mix_snapshot::{Category, FxMix, MixSnapshots, Panning, Snapshot, SnapshotId, StripMix};
use mixer::{DualPan, Input, Look, MasterOutput, MidiOutput, MidiPort, Monitoring, Record, Settings, Strip, TrackPorts};
use project::{
    Parts, ProjectState, TrackEntry,
    lanes::{OwnedComping, Owner},
};
use recording::{ClickWhen, InputQuantize, RecordMode, RecordingSettings};
use routing::{Channels, Destination, MidiRoute, Send, SendId, Tap};
use styx_tree::{Payload, ScalarKind, Span, Value};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TempoShape, TimeSignature};
use timebase::{BeatPlace, Ruler};
use track::{Track, TrackId};

use crate::{Problem, TextError, VERSION, words::Word};

/// A mark's fields: its name, colour, lane and number.
type MarkFields = (String, Option<u32>, Option<u32>, Option<u32>);

/// A gain from dB.
pub fn from_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Where something is in the text: 1-based line and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    pub line: u32,
    pub column: u32,
}

/// The kinds of thing that have an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Track,
    Item,
    Marker,
    Send,
    Effect,
    Envelope,
}

impl Kind {
    pub fn what(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Item => "item",
            Kind::Marker => "marker or region",
            Kind::Send => "send",
            Kind::Effect => "effect",
            Kind::Envelope => "envelope",
        }
    }
}

/// The text, read: the project's parts as written, and where each thing
/// with an id (and the tempo map and the master) was.
#[derive(Debug, Clone, Default)]
pub struct Read {
    pub parts: Parts,
    pub places: BTreeMap<(Kind, u64), Place>,
    /// Each group as written, and where.
    pub groups: Vec<(GroupId, Group, Place)>,
    /// Each snapshot as written, and where.
    pub snapshots: Vec<(SnapshotId, Snapshot, Place)>,
    /// Each edit group as written (its events and zones in it), and where;
    /// where each of its events and zones is.
    pub editing: Vec<(editing::EditGroup, Place)>,
    pub edit_places: BTreeMap<(u64, String), Place>,
    /// Where each fixture type (`type par`), fixture (`fixture 1`), fixture
    /// group, focus point, cue list (`list 1`) and cue (`cue 1/5`) is.
    pub lighting: BTreeMap<String, Place>,
    /// Where each owner's comping is.
    pub owners: BTreeMap<Owner, Place>,
    pub tempo: Place,
    pub master: Place,
    /// Where the mixer's settings are.
    pub mixing: Place,
}

/// The ids already taken, by kind, that a new entry's id must miss.
fn taken(project: &ProjectState) -> BTreeMap<Kind, u64> {
    let most = |ids: &mut dyn Iterator<Item = u64>| ids.max().unwrap_or(0);
    BTreeMap::from([
        (Kind::Track, most(&mut project.tracks.all().iter().map(|t| t.id.0))),
        (Kind::Item, most(&mut project.items.all().iter().map(|i| i.id.0))),
        (
            Kind::Marker,
            most(
                &mut project
                    .marks
                    .markers()
                    .iter()
                    .map(|m| m.id.0)
                    .chain(project.marks.regions().iter().map(|r| r.id.0)),
            ),
        ),
        (Kind::Send, most(&mut project.routing.sends().iter().map(|s| s.id.0))),
        (
            Kind::Effect,
            most(&mut project.effects.chains().iter().flat_map(|owned| {
                owned
                    .chain
                    .lanes
                    .iter()
                    .flat_map(|layer| layer.blocks.iter().filter_map(|block| block.id.parse::<u64>().ok()))
            })),
        ),
        (Kind::Envelope, most(&mut project.automation.envelopes().iter().map(|e| e.id.0))),
    ])
}

struct Reader<'t> {
    text: &'t str,
    /// Where each line after the first starts (one past its newline): a
    /// place is found by a search, not by counting the text before it
    /// (a 12 MB session of 25,000 items took 10 s, counting).
    lines: Vec<usize>,
    places: BTreeMap<(Kind, u64), Place>,
    /// How many of each kind have been read.
    counts: BTreeMap<Kind, usize>,
    /// Entries written without an id (the kind, and which of that kind),
    /// to be given one once every id in the text is known.
    unnamed: BTreeMap<(Kind, usize), Place>,
}

type Result<T> = std::result::Result<T, TextError>;

impl<'t> Reader<'t> {
    fn place(&self, span: Option<Span>) -> Place {
        let at = span.map_or(0, |span| span.start as usize).min(self.text.len());
        let line = self.lines.partition_point(|start| *start <= at);
        let start = line.checked_sub(1).map_or(0, |before| self.lines[before]);
        let column = self.text.get(start..at).map_or(0, |last| last.chars().count()) as u32 + 1;
        Place {
            line: line as u32 + 1,
            column,
        }
    }

    fn error(&self, span: Option<Span>, problem: Problem) -> TextError {
        let Place { line, column } = self.place(span);
        TextError { line, column, problem }
    }

    /// A refusal at a place already found.
    fn at(&self, Place { line, column }: Place, problem: Problem) -> TextError {
        TextError { line, column, problem }
    }

    fn expected(&self, value: &Value, what: &'static str) -> TextError {
        self.error(value.span, Problem::Expected { what, found: shown(value) })
    }

    // ── scalars ─────────────────────────────────────────────────────────

    fn scalar<'v>(&self, value: &'v Value, what: &'static str) -> Result<(&'v str, ScalarKind)> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) => Ok((scalar.text.as_str(), scalar.kind)),
            _ => Err(self.expected(value, what)),
        }
    }

    fn text(&self, value: &Value) -> Result<String> {
        Ok(self.scalar(value, "text")?.0.to_string())
    }

    fn number(&self, value: &Value) -> Result<f64> {
        let (text, kind) = self.scalar(value, "a number")?;
        match kind {
            ScalarKind::Bare => text.parse().map_err(|_| self.expected(value, "a number")),
            ScalarKind::Quoted | ScalarKind::Raw | ScalarKind::Heredoc => Err(self.expected(value, "a number")),
        }
    }

    fn whole<T: TryFrom<u64>>(&self, value: &Value, what: &'static str) -> Result<T> {
        let (text, _) = self.scalar(value, what)?;
        text.parse::<u64>()
            .ok()
            .and_then(|n| T::try_from(n).ok())
            .ok_or_else(|| self.expected(value, what))
    }

    fn flag(&self, value: &Value) -> Result<bool> {
        match self.scalar(value, "true or false")?.0 {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(self.expected(value, "true or false")),
        }
    }

    /// `-6dB`, or a plain factor.
    fn gain(&self, value: &Value) -> Result<f64> {
        let (text, _) = self.scalar(value, "a gain (in dB, or a factor)")?;
        let parsed = match text.strip_suffix("dB") {
            Some(db) => db.trim().parse::<f64>().map(from_db),
            None => text.parse(),
        };
        parsed.map_err(|_| self.expected(value, "a gain (in dB, or a factor)"))
    }

    fn word<W: Word>(&self, value: &Value) -> Result<W> {
        let (text, _) = self.scalar(value, W::WHAT)?;
        W::from_word(text).ok_or_else(|| self.expected(value, W::WHAT))
    }

    fn signature(&self, value: &Value) -> Result<TimeSignature> {
        let (text, _) = self.scalar(value, "a time signature (4/4)")?;
        text.split_once('/')
            .and_then(|(n, d)| Some(TimeSignature::new(n.parse().ok()?, d.parse().ok()?)))
            .ok_or_else(|| self.expected(value, "a time signature (4/4)"))
    }

    fn color(&self, value: &Value) -> Result<u32> {
        let (text, _) = self.scalar(value, "a colour (#rrggbb)")?;
        text.strip_prefix('#')
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| self.expected(value, "a colour (#rrggbb)"))
    }

    // ── structure ───────────────────────────────────────────────────────

    fn sequence<'v>(&self, value: &'v Value, what: &'static str) -> Result<&'v [Value]> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Sequence(sequence))) => Ok(&sequence.items),
            _ => Err(self.expected(value, what)),
        }
    }

    fn fields<'v>(&self, value: &'v Value, what: &'static str) -> Result<Fields<'v>> {
        match &value.payload {
            Some(Payload::Object(object)) => {
                let mut entries = Vec::new();
                for entry in &object.entries {
                    let name = self.scalar(&entry.key, "a field name")?.0;
                    entries.push((name, entry.key.span, &entry.value, false));
                }
                Ok(Fields { entries, span: value.span })
            }
            _ => Err(self.expected(value, what)),
        }
    }

    /// `@name(…)` or `@name{…}` or `@name`: the tag and what's in it.
    fn tagged<'v>(&self, value: &'v Value, what: &'static str) -> Result<(&'v str, Option<&'v Payload>)> {
        match &value.tag {
            Some(tag) => Ok((tag.name.as_str(), value.payload.as_ref())),
            None => Err(self.expected(value, what)),
        }
    }

    /// The numbers in `@name(1 2)`, exactly `count` of them.
    fn args<'v>(&self, value: &'v Value, payload: Option<&'v Payload>, count: usize, what: &'static str) -> Result<&'v [Value]> {
        match payload {
            Some(Payload::Sequence(sequence)) if sequence.items.len() == count => Ok(&sequence.items),
            None if count == 0 => Ok(&[]),
            _ => Err(self.expected(value, what)),
        }
    }

    fn id(&mut self, fields: &mut Fields<'_>, kind: Kind) -> Result<u64> {
        let place = self.place(fields.span);
        let count = self.counts.entry(kind).or_default();
        let ordinal = *count;
        *count += 1;
        match fields.take("id") {
            Some(value) => {
                let id = self.whole(value, "an id (a whole number)")?;
                if self.places.insert((kind, id), place).is_some() {
                    return Err(self.error(value.span, Problem::Repeated { what: kind.what(), id }));
                }
                Ok(id)
            }
            None => {
                // Given an id once every id in the text is known.
                self.unnamed.insert((kind, ordinal), place);
                Ok(0)
            }
        }
    }

    fn required<'v>(&self, fields: &mut Fields<'v>, name: &'static str) -> Result<&'v Value> {
        fields
            .take(name)
            .ok_or_else(|| self.error(fields.span, Problem::Missing { field: name }))
    }

    fn finish(&self, fields: Fields<'_>) -> Result<()> {
        match fields.entries.iter().find(|(.., used)| !used) {
            Some((name, at, ..)) => Err(self.error(*at, Problem::UnknownField { name: name.to_string() })),
            None => Ok(()),
        }
    }

    fn finish_strip(&self, fields: Fields<'_>) -> Result<()> {
        self.finish(fields).map_err(|mut error| {
            if let Problem::UnknownField { name } = &error.problem {
                error.problem = Problem::Newer {
                    what: format!("strip key {name:?}"),
                };
            }
            error
        })
    }

    // ── each kind of line ───────────────────────────────────────────────

    /// The port beside a MIDI device's number: its id, its name, or both;
    /// none in a text from before they were kept.
    fn port(&self, fields: &mut Fields<'_>) -> Result<Option<MidiPort>> {
        let id = fields.take("port").map(|v| self.text(v)).transpose()?;
        let name = fields.take("name").map(|v| self.text(v)).transpose()?;
        Ok((id.is_some() || name.is_some()).then(|| MidiPort {
            id: id.unwrap_or_default(),
            name: name.unwrap_or_default(),
        }))
    }

    /// A strip, and the MIDI ports beside its input and output.
    fn strip(&self, fields: &mut Fields<'_>) -> Result<(Strip, TrackPorts)> {
        let mut strip = Strip::default();
        let mut ports = TrackPorts::default();
        if let Some(v) = fields.take("gain") {
            strip.gain = self.gain(v)?;
        }
        if let Some(v) = fields.take("pan") {
            strip.pan = self.number(v)?;
        }
        if let Some(v) = fields.take("mute") {
            strip.muted = self.flag(v)?;
        }
        if let Some(v) = fields.take("solo") {
            strip.soloed = self.flag(v)?;
        }
        if let Some(v) = fields.take("invert") {
            strip.inverted = self.flag(v)?;
        }
        if let Some(v) = fields.take("arm") {
            strip.armed = self.flag(v)?;
        }
        if let Some(v) = fields.take("monitor") {
            strip.monitoring = self.word::<Monitoring>(v)?;
        }
        if let Some(v) = fields.take("record") {
            strip.record = self.word::<Record>(v)?;
        }
        if let Some(v) = fields.take("input") {
            const WHAT: &str = "an input (@audio(1), @stereo(0) or @midi{device 0, channel 1})";
            strip.input = Some(match self.tagged(v, WHAT)? {
                ("audio", payload) => Input::Audio {
                    channel: self.whole(&self.args(v, payload, 1, WHAT)?[0], "a channel")?,
                },
                ("stereo", payload) => Input::Stereo {
                    channel: self.whole(&self.args(v, payload, 1, WHAT)?[0], "a channel")?,
                },
                ("midi", _) => {
                    let mut midi = self.fields(v, WHAT)?;
                    let device = midi.take("device").map(|d| self.whole(d, "a MIDI device")).transpose()?;
                    let channel = midi.take("channel").map(|c| self.whole(c, "a MIDI channel")).transpose()?;
                    ports.input = self.port(&mut midi)?;
                    self.finish(midi)?;
                    Input::Midi { device, channel }
                }
                _ => return Err(self.expected(v, WHAT)),
            });
        }
        if let Some(v) = fields.take("volume-locked") {
            strip.volume_locked = self.flag(v)?;
        }
        if let Some(v) = fields.take("locked-level") {
            strip.locked_level = Some(self.locked_level(v)?);
        }
        if let Some(v) = fields.take("trim") {
            strip.trim = self.number(v)?;
        }
        if let Some(v) = fields.take("width") {
            strip.width = self.number(v)?;
        }
        if let Some(v) = fields.take("pan-mode") {
            strip.pan_mode = Some(self.word(v)?);
        }
        if let Some(v) = fields.take("pan-law") {
            strip.pan_law = Some(self.number(v)?);
        }
        if let Some(v) = fields.take("dual-pan") {
            strip.dual = self.dual_pan(v)?;
        }
        if let Some(v) = fields.take("solo-safe") {
            strip.solo_safe = self.flag(v)?;
        }
        if let Some(v) = fields.take("midi-out") {
            let mut out = self.fields(v, "a MIDI output ({device 0, channel 1})")?;
            let device = self.whole(self.required(&mut out, "device")?, "a MIDI device")?;
            let channel = out.take("channel").map(|c| self.whole(c, "a MIDI channel")).transpose()?;
            ports.output = self.port(&mut out)?;
            self.finish(out)?;
            strip.midi_output = Some(MidiOutput { device, channel });
        }
        if let Some(v) = fields.take("parent-offset") {
            strip.parent_offset = self.whole(v, "a channel offset")?;
        }
        Ok((strip, ports))
    }

    fn track(&mut self, value: &Value, parts: &mut Parts) -> Result<()> {
        let mut fields = self.fields(value, "a track ({id 1, name Drums})")?;
        let id = TrackId(self.id(&mut fields, Kind::Track)?);
        let name = fields.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        let parent = fields
            .take("parent")
            .map(|v| self.whole(v, "a track's id").map(TrackId))
            .transpose()?;
        let (strip, ports) = self.strip(&mut fields)?;
        if let Some(v) = fields.take("parent-send")
            && !self.flag(v)?
        {
            parts.parent_send_off.push(id);
        }
        let look = Look {
            color: fields.take("color").map(|v| self.color(v)).transpose()?,
            icon: fields.take("icon").map(|v| self.text(v)).transpose()?,
            notes: fields.take("notes").map(|v| self.text(v)).transpose()?,
            hidden_in_arrangement: fields
                .take("hidden-in-arrangement")
                .map(|v| self.flag(v))
                .transpose()?
                .unwrap_or(false),
            hidden_in_mixer: fields.take("hidden-in-mixer").map(|v| self.flag(v)).transpose()?.unwrap_or(false),
        };
        let timebase = fields.take("timebase").map(|v| self.word(v)).transpose()?;
        // A word a newer Studio wrote is left out, not refused.
        let kind = fields
            .take("track-kind")
            .map(|v| self.text(v))
            .transpose()?
            .and_then(|word| track::TrackKind::from_word(&word));
        let edit_locked = fields.take("edit-lock").map(|v| self.flag(v)).transpose()?.unwrap_or(false);
        let height = fields
            .take("height")
            .map(|v| self.whole::<u32>(v, "a track's height in pixels"))
            .transpose()?;
        self.finish_strip(fields)?;
        parts.tracks.push(TrackEntry {
            track: Track {
                id,
                name,
                parent,
                height,
                edit_locked,
                kind,
            },
            strip,
            look,
            ports,
            timebase,
        });
        Ok(())
    }

    fn item(&mut self, value: &Value) -> Result<Item> {
        let mut fields = self.fields(value, "an item ({id 1, track 1, kind audio, at 0, length 1})")?;
        let id = ItemId(self.id(&mut fields, Kind::Item)?);
        let track = TrackId(self.whole(self.required(&mut fields, "track")?, "a track's id")?);
        let kind = self.text(self.required(&mut fields, "kind")?)?;
        let position = self.number(self.required(&mut fields, "at")?)?;
        let length = self.number(self.required(&mut fields, "length")?)?;
        let mut item = Item::new(id, track, &kind, position, length);
        if let Some(v) = fields.take("offset") {
            item.offset = self.number(v)?;
        }
        if let Some(v) = fields.take("rate") {
            item.rate = self.number(v)?;
        }
        item.fade_in = self.fade(&mut fields, "fade-in")?;
        item.fade_out = self.fade(&mut fields, "fade-out")?;
        if let Some(v) = fields.take("mute") {
            item.muted = self.flag(v)?;
        }
        if let Some(v) = fields.take("data") {
            item.data = self.data(v)?;
        }
        if let Some(v) = fields.take("lane") {
            item.lane = Some(LaneId(self.whole(v, "a lane's id")?));
        }
        if let Some(v) = fields.take("timebase") {
            item.timebase = Some(self.word(v)?);
        }
        if let Some(v) = fields.take("beats") {
            let mut beats = self.fields(v, "a place in beats ({at 4, length 2})")?;
            item.beats = Some(BeatPlace {
                position: self.number(self.required(&mut beats, "at")?)?,
                length: self.number(self.required(&mut beats, "length")?)?,
            });
            self.finish(beats)?;
        }
        if let Some(v) = fields.take("ruler") {
            item.ruler = self.ruler(v)?;
        }
        if let Some(v) = fields.take("snap") {
            item.snap_offset = self.number(v)?;
        }
        if let Some(v) = fields.take("lock") {
            item.locked = self.flag(v)?;
        }
        if let Some(v) = fields.take("group") {
            item.group = Some(self.whole(v, "an item group")?);
        }
        if let Some(v) = fields.take("loop") {
            item.loop_source = self.flag(v)?;
        }
        if let Some(v) = fields.take("reverse") {
            item.reversed = self.flag(v)?;
        }
        if let Some(v) = fields.take("pitch") {
            item.pitch = self.number(v)?;
        }
        if let Some(v) = fields.take("preserve-pitch") {
            item.preserve_pitch = self.flag(v)?;
        }
        if let Some(v) = fields.take("stretch") {
            for marker in self.sequence(v, "stretch markers ((position source [slope]) …)")? {
                const WHAT: &str = "a stretch marker (position source [slope])";
                let (position, source, slope) = match self.sequence(marker, WHAT)? {
                    [position, source] => (position, source, None),
                    [position, source, slope] => (position, source, Some(slope)),
                    _ => return Err(self.expected(marker, WHAT)),
                };
                item.stretch_markers.push(StretchMarker {
                    slope: slope.map(|slope| self.number(slope)).transpose()?.unwrap_or(0.0),
                    ..StretchMarker::new(self.number(position)?, self.number(source)?)
                });
            }
        }
        if let Some(v) = fields.take("color") {
            item.color = Some(self.color(v)?);
        }
        if let Some(v) = fields.take("name") {
            item.name = self.text(v)?;
        }
        if let Some(v) = fields.take("notes") {
            item.notes = self.text(v)?;
        }
        self.finish(fields)?;
        Ok(item)
    }

    /// A fade's length, shape and curve (`fade-in`, `fade-in-shape`, `fade-in-curve`).
    fn fade(&self, fields: &mut Fields<'_>, end: &str) -> Result<Fade> {
        let mut fade = Fade::linear(fields.take(end).map(|v| self.number(v)).transpose()?.unwrap_or(0.0));
        if let Some(v) = fields.take(&format!("{end}-shape")) {
            fade.shape = self.word(v)?;
        }
        if let Some(v) = fields.take(&format!("{end}-curve")) {
            fade.curve = self.number(v)?;
        }
        Ok(fade)
    }

    /// `time`, `project`, or `@own{bpm 90, signature 6/8}`.
    fn ruler(&self, value: &Value) -> Result<Ruler> {
        const WHAT: &str = "a ruler (time, project or @own{bpm 90, signature 6/8})";
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) => match scalar.text.as_str() {
                "time" => Ok(Ruler::Time),
                "project" => Ok(Ruler::Project),
                _ => Err(self.expected(value, WHAT)),
            },
            (Some(tag), Some(Payload::Object(_))) if tag.name == "own" => {
                let mut own = self.fields(value, WHAT)?;
                let bpm = self.number(self.required(&mut own, "bpm")?)?;
                let signature = self.signature(self.required(&mut own, "signature")?)?;
                self.finish(own)?;
                Ok(Ruler::Own { bpm, signature })
            }
            _ => Err(self.expected(value, WHAT)),
        }
    }

    /// An item kind's own values: quoted is text, `true`/`false` a flag,
    /// any other bare word a number if it reads as one, text if not.
    fn data(&self, value: &Value) -> Result<KindData> {
        let fields = self.fields(value, "an item's data ({source \"kick.wav\"})")?;
        let mut data = KindData::new();
        for (name, _, value, _) in &fields.entries {
            let (text, kind) = self.scalar(value, "a value (text, a number, or true or false)")?;
            let value = match (kind, text) {
                (ScalarKind::Bare, "true") => KindValue::Flag(true),
                (ScalarKind::Bare, "false") => KindValue::Flag(false),
                (ScalarKind::Bare, text) => text.parse().map_or_else(|_| KindValue::Text(text.into()), KindValue::Number),
                (ScalarKind::Quoted | ScalarKind::Raw | ScalarKind::Heredoc, text) => KindValue::Text(text.into()),
            };
            data.insert((*name).to_string(), value);
        }
        Ok(data)
    }

    /// A line written by the mirror, read as `T`, without the keys in
    /// `besides` (the line's own, like `group`).
    fn mirrored<T: serde::de::DeserializeOwned + serde::Serialize>(
        &self,
        value: &Value,
        what: &'static str,
        besides: &[&str],
    ) -> Result<(T, Place)> {
        let mut form = crate::mirror::to_json(value).map_err(|why| self.unread(value, what, why))?;
        if let Some(fields) = form.as_object_mut() {
            for key in besides {
                fields.remove(*key);
            }
        }
        self.mirrored_form(value, what, form)
    }

    /// A serde form read as `T`, refusing a key `T` doesn't have.
    fn mirrored_form<T: serde::de::DeserializeOwned + serde::Serialize>(
        &self,
        value: &Value,
        what: &'static str,
        form: serde_json::Value,
    ) -> Result<(T, Place)> {
        let read: T = crate::mirror::read(form.clone()).map_err(|why| self.unread(value, what, why))?;
        if let Some(name) = crate::mirror::unknown_key(&form, &crate::mirror::form(&read)) {
            return Err(self.error(value.span, Problem::UnknownField { name }));
        }
        Ok((read, self.place(value.span)))
    }

    fn unread(&self, line: &Value, what: &'static str, why: crate::mirror::Unread<'_>) -> TextError {
        match why {
            crate::mirror::Unread::Here(at, expected) => self.error(
                at.span,
                Problem::Expected {
                    what: expected,
                    found: shown(at),
                },
            ),
            crate::mirror::Unread::Refused(why) if why.starts_with("unknown variant ") => self.error(
                line.span,
                Problem::Newer {
                    what: format!("{what} ({why})"),
                },
            ),
            crate::mirror::Unread::Refused(why) => self.error(line.span, Problem::Invalid { what, why }),
        }
    }

    /// The whole number a line's `key` field holds (a cue's `list`).
    fn whole_of(&self, value: &Value, key: &'static str, what: &'static str) -> Result<u64> {
        let mut fields = self.fields(value, what)?;
        self.whole(self.required(&mut fields, key)?, what)
    }

    /// Record where a lighting thing is, refusing a second with its key.
    fn place_lighting(&self, out: &mut Read, line: &Value, key: String, what: &'static str) -> Result<()> {
        if out.lighting.insert(key, self.place(line.span)).is_some() {
            return Err(self.error(
                line.span,
                Problem::NotKept {
                    what,
                    why: "another has its name or number",
                },
            ));
        }
        Ok(())
    }

    /// The `group` an event's or a zone's line names.
    fn group_of(&self, value: &Value) -> Result<(u64, Place)> {
        let mut fields = self.fields(value, "an event or zone of an edit group ({group 1, id …})")?;
        let group = self.whole(self.required(&mut fields, "group")?, "an edit group's id")?;
        Ok((group, self.place(value.span)))
    }

    /// `1` to `5` stars, or `down`.
    fn rating(&self, value: &Value) -> Result<Rating> {
        const WHAT: &str = "a rating (1 to 5, or down)";
        match self.scalar(value, WHAT)?.0 {
            "down" => Ok(Rating::Down),
            stars => stars
                .parse()
                .ok()
                // The contract's range (`Rating::is_valid` is private to `item`).
                .filter(|stars| (1..=5).contains(stars))
                .map(Rating::Up)
                .ok_or_else(|| self.expected(value, WHAT)),
        }
    }

    /// A take: the item it's on, and the take.
    fn take(&self, value: &Value) -> Result<(ItemId, Take, Place)> {
        let mut fields = self.fields(value, "a take ({item 10, lane 2, offset 0})")?;
        let place = self.place(fields.span);
        let item = ItemId(self.whole(self.required(&mut fields, "item")?, "an item's id")?);
        let lane = LaneId(self.whole(self.required(&mut fields, "lane")?, "a lane's id")?);
        let offset = self.number(self.required(&mut fields, "offset")?)?;
        let mut take = Take::new(lane, offset, KindData::new());
        take.color = fields.take("color").map(|v| self.color(v)).transpose()?;
        if let Some(v) = fields.take("data") {
            take.data = self.data(v)?;
        }
        if let Some(v) = fields.take("rating") {
            take.rating = Some(self.rating(v)?);
        }
        if let Some(v) = fields.take("markers") {
            for marker in self.sequence(v, "take markers ({id 1, at 0.5, name Good} …)")? {
                let mut mark = self.fields(marker, "a take marker ({id 1, at 0.5, name Good})")?;
                let id = TakeMarkerId(self.whole(self.required(&mut mark, "id")?, "a marker's id")?);
                let at = self.number(self.required(&mut mark, "at")?)?;
                let name = mark.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
                let color = mark.take("color").map(|v| self.color(v)).transpose()?;
                let length = mark.take("length").map(|v| self.number(v)).transpose()?;
                self.finish(mark)?;
                take.markers.push(TakeMarker {
                    id,
                    at,
                    name,
                    color,
                    length,
                });
            }
        }
        self.finish(fields)?;
        Ok((item, take, place))
    }

    fn owner(&self, value: &Value) -> Result<Owner> {
        const WHAT: &str = "an owner of lanes (@track(1) or @item(10))";
        let (tag, payload) = self.tagged(value, WHAT)?;
        let id = self.whole(&self.args(value, payload, 1, WHAT)?[0], "an id")?;
        match tag {
            "track" => Ok(Owner::Track(TrackId(id))),
            "item" => Ok(Owner::Item(ItemId(id))),
            _ => Err(self.expected(value, WHAT)),
        }
    }

    /// One owner's comping, refused if comping's own rule wouldn't keep it as written.
    fn comping(&self, value: &Value) -> Result<(Owner, Comping, Place)> {
        let mut fields = self.fields(value, "an owner's comping ({owner @track(1), lanes ((1 \"Take 1\"))})")?;
        let place = self.place(fields.span);
        let owner = self.owner(self.required(&mut fields, "owner")?)?;
        let mut lanes = Vec::new();
        if let Some(v) = fields.take("lanes") {
            for lane in self.sequence(v, "lanes ((id name) …)")? {
                const WHAT: &str = "a lane (id name)";
                let lane = match self.sequence(lane, WHAT)? {
                    [id] => Lane::new(LaneId(self.whole(id, "a lane's id")?), ""),
                    [id, name] => Lane::new(LaneId(self.whole(id, "a lane's id")?), self.text(name)?),
                    _ => return Err(self.expected(lane, WHAT)),
                };
                lanes.push(lane);
            }
        }
        let record = fields
            .take("record")
            .map(|v| self.whole(v, "a lane's id").map(LaneId))
            .transpose()?;
        let mut comps = Vec::new();
        if let Some(v) = fields.take("comps") {
            for comp in self.sequence(v, "comps ({id 1, name C1, areas (…)} …)")? {
                let mut entry = self.fields(comp, "a comp ({id 1, name C1, areas ((0 4 1))})")?;
                let id = CompId(self.whole(self.required(&mut entry, "id")?, "a comp's id")?);
                let name = entry.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
                let mut areas = Vec::new();
                if let Some(v) = entry.take("areas") {
                    for area in self.sequence(v, "areas ((start end lane [fade-in fade-out]) …)")? {
                        const WHAT: &str = "an area (start end lane [fade-in fade-out])";
                        let (start, end, lane, fades) = match self.sequence(area, WHAT)? {
                            [start, end, lane] => (start, end, lane, None),
                            [start, end, lane, fade_in, fade_out] => (start, end, lane, Some((fade_in, fade_out))),
                            _ => return Err(self.expected(area, WHAT)),
                        };
                        let mut read = Area::new(self.number(start)?, self.number(end)?, LaneId(self.whole(lane, "a lane's id")?));
                        if let Some((fade_in, fade_out)) = fades {
                            read.fade_in = self.number(fade_in)?;
                            read.fade_out = self.number(fade_out)?;
                        }
                        areas.push(read);
                    }
                }
                self.finish(entry)?;
                comps.push(Comp { id, name, areas });
            }
        }
        let play = match fields.take("play") {
            None => None,
            Some(v) => {
                const WHAT: &str = "what plays (@lane(2) or @comp(1))";
                let (tag, payload) = self.tagged(v, WHAT)?;
                let id = self.whole(&self.args(v, payload, 1, WHAT)?[0], "an id")?;
                Some(match tag {
                    "lane" => Choice::Lane(LaneId(id)),
                    "comp" => Choice::Comp(CompId(id)),
                    _ => return Err(self.expected(v, WHAT)),
                })
            }
        };
        self.finish(fields)?;
        let comping = Comping::from_parts(lanes.clone(), record, comps.clone(), play);
        if comping.lanes() != lanes.as_slice()
            || comping.comps() != comps.as_slice()
            || comping.record_lane() != record
            || comping.active() != play
        {
            return Err(self.error(
                value.span,
                Problem::NotKept {
                    what: "comping",
                    why: "a lane or comp repeats, an area is empty, out of order, overlaps another or names a lane that isn't there, \
                      a fade doesn't fit, or what's recorded or played isn't there",
                },
            ));
        }
        Ok((owner, comping, place))
    }

    fn params(&self, value: &Value) -> Result<Vec<ParamValue>> {
        self.sequence(value, "parameters ((index value) …)")?
            .iter()
            .map(|param| {
                let [index, value] = self.sequence(param, "a parameter (index value)")? else {
                    return Err(self.expected(param, "a parameter (index value)"));
                };
                Ok(ParamValue {
                    index: self.whole(index, "a parameter's index")?,
                    value: self.number(value)?,
                })
            })
            .collect()
    }

    /// A block's values by key: `((3 0.75) ("gain" 0.5))`, a number for a
    /// numbered parameter, quoted text for a named one.
    fn keyed_params(&self, value: &Value) -> Result<BTreeMap<String, f64>> {
        const WHAT: &str = "a parameter (key value)";
        self.sequence(value, "parameters ((key value) …)")?
            .iter()
            .map(|param| {
                let [key, value] = self.sequence(param, WHAT)? else {
                    return Err(self.expected(param, WHAT));
                };
                let key = match self.whole::<u32>(key, "a parameter's index") {
                    Ok(index) => index.to_string(),
                    Err(_) => self.text(key)?.to_owned(),
                };
                Ok((key, self.number(value)?))
            })
            .collect()
    }

    fn output(&self, value: &Value) -> Result<MasterOutput> {
        let mut fields = self.fields(value, "an output ({start 0, count 2})")?;
        let outputs = Channels {
            start: self.whole(self.required(&mut fields, "start")?, "a channel")?,
            count: self.whole(self.required(&mut fields, "count")?, "a channel count")?,
        };
        let mut output = MasterOutput {
            outputs,
            gain: 1.0,
            muted: false,
        };
        if let Some(v) = fields.take("gain") {
            output.gain = self.gain(v)?;
        }
        if let Some(v) = fields.take("mute") {
            output.muted = self.flag(v)?;
        }
        self.finish(fields)?;
        Ok(output)
    }

    /// The mixer's settings, and whether groups gang.
    fn mixing(&self, value: &Value) -> Result<(Settings, bool)> {
        let mut fields = self.fields(value, "the mixer's settings ({pan-mode balance, pan-law 1})")?;
        let mut settings = Settings::default();
        if let Some(v) = fields.take("pan-mode") {
            settings.pan_mode = self.word(v)?;
        }
        if let Some(v) = fields.take("pan-law") {
            settings.pan_law = self.number(v)?;
        }
        if let Some(v) = fields.take("solo-mode") {
            settings.solo_mode = self.word(v)?;
        }
        if let Some(v) = fields.take("exclusive-solo") {
            settings.exclusive_solo = self.flag(v)?;
        }
        if let Some(v) = fields.take("outputs") {
            settings.master_outputs = self
                .sequence(v, "outputs ({start 0, count 2} …)")?
                .iter()
                .map(|output| self.output(output))
                .collect::<Result<_>>()?;
        }
        if let Some(v) = fields.take("track-views") {
            settings.track_views = self.mirrored(v, "track views", &[])?.0;
        }
        if let Some(v) = fields.take("reference") {
            settings.reference = Some(TrackId(self.whole(v, "a track's id")?));
        }
        let ganging = fields.take("ganging").map(|v| self.flag(v)).transpose()?.unwrap_or(true);
        self.finish(fields)?;
        Ok((settings, ganging))
    }

    fn word_set<W: Word + Ord>(&self, value: &Value) -> Result<BTreeSet<W>> {
        self.sequence(value, "a list of words")?
            .iter()
            .map(|word| self.word(word))
            .collect()
    }

    /// One group slot.
    fn group(&self, value: &Value) -> Result<(GroupId, Group, Place)> {
        let mut fields = self.fields(value, "a group ({id 1, name Drums, members ({track 1, role lead})})")?;
        let place = self.place(fields.span);
        let id = GroupId(self.whole(self.required(&mut fields, "id")?, "a group's slot (1 to 128)")?);
        let mut group = Group {
            name: fields.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default(),
            enabled: fields.take("on").map(|v| self.flag(v)).transpose()?.unwrap_or(true),
            linked: fields
                .take("linked")
                .map(|v| self.word_set(v))
                .transpose()?
                .unwrap_or_else(Family::gang),
            members: BTreeMap::new(),
        };
        if let Some(v) = fields.take("members") {
            for member in self.sequence(v, "members ({track 1, role lead} …)")? {
                let mut entry = self.fields(member, "a member ({track 1, role lead})")?;
                let track = TrackId(self.whole(self.required(&mut entry, "track")?, "a track's id")?);
                let role = self.word(self.required(&mut entry, "role")?)?;
                let mut except = BTreeMap::new();
                if let Some(v) = entry.take("except") {
                    for pair in self.sequence(v, "exceptions ((family role) …)")? {
                        const WHAT: &str = "an exception (family role), the role lead, follow, both or none";
                        let [family, role] = self.sequence(pair, WHAT)? else {
                            return Err(self.expected(pair, WHAT));
                        };
                        let role = match self.scalar(role, WHAT)?.0 {
                            "none" => None,
                            _ => Some(self.word(role)?),
                        };
                        except.insert(self.word(family)?, role);
                    }
                }
                let modifiers = entry.take("modifiers").map(|v| self.word_set(v)).transpose()?.unwrap_or_default();
                self.finish(entry)?;
                if group.members.insert(track, Member { role, except, modifiers }).is_some() {
                    return Err(self.error(
                        member.span,
                        Problem::Repeated {
                            what: "member",
                            id: track.0,
                        },
                    ));
                }
            }
        }
        self.finish(fields)?;
        Ok((id, group, place))
    }

    fn strip_mix(&self, value: &Value) -> Result<StripMix> {
        let mut fields = self.fields(
            value,
            "a strip's mix ({gain 0dB, pan 0, width 1, mute false, solo false, invert false})",
        )?;
        let mix = StripMix {
            volume_locked: fields.take("volume-locked").map(|v| self.flag(v)).transpose()?.unwrap_or(false),
            locked_level: fields.take("locked-level").map(|v| self.locked_level(v)).transpose()?,
            gain: self.gain(self.required(&mut fields, "gain")?)?,
            pan: self.number(self.required(&mut fields, "pan")?)?,
            width: self.number(self.required(&mut fields, "width")?)?,
            muted: self.flag(self.required(&mut fields, "mute")?)?,
            soloed: self.flag(self.required(&mut fields, "solo")?)?,
            inverted: self.flag(self.required(&mut fields, "invert")?)?,
            trim: fields.take("trim").map(|v| self.number(v)).transpose()?,
            panning: fields.take("panning").map(|v| self.panning(v)).transpose()?,
        };
        self.finish(fields)?;
        Ok(mix)
    }

    fn locked_level(&self, value: &Value) -> Result<mixer::LockedLevel> {
        let mut fields = self.fields(value, "the level a fader is locked at ({target -23, measured -23})")?;
        let level = mixer::LockedLevel {
            target_lufs: self.number(self.required(&mut fields, "target")?)?,
            measured_lufs: self.number(self.required(&mut fields, "measured")?)?,
            tolerance_lu: fields
                .take("tolerance")
                .map(|v| self.number(v))
                .transpose()?
                .unwrap_or(mixer::LEVEL_TOLERANCE),
        };
        self.finish(fields)?;
        Ok(level)
    }

    fn panning(&self, value: &Value) -> Result<Panning> {
        let mut fields = self.fields(value, "how a strip pans ({mode balance, law 1, dual (-1 1)})")?;
        let panning = Panning {
            mode: fields.take("mode").map(|v| self.word(v)).transpose()?,
            law: fields.take("law").map(|v| self.number(v)).transpose()?,
            dual: fields.take("dual").map(|v| self.dual_pan(v)).transpose()?.unwrap_or_default(),
        };
        self.finish(fields)?;
        Ok(panning)
    }

    fn dual_pan(&self, value: &Value) -> Result<DualPan> {
        const WHAT: &str = "a dual pan (left right)";
        let [left, right] = self.sequence(value, WHAT)? else {
            return Err(self.expected(value, WHAT));
        };
        Ok(DualPan {
            left: self.number(left)?,
            right: self.number(right)?,
        })
    }

    /// One mix snapshot: its id, the snapshot, whether it's the head.
    fn snapshot(&self, value: &Value) -> Result<(SnapshotId, Snapshot, bool, Place)> {
        let mut fields = self.fields(value, "a mix snapshot ({id 1, name Verse, strips (…)})")?;
        let place = self.place(fields.span);
        let id = SnapshotId(self.whole(self.required(&mut fields, "id")?, "a snapshot's id")?);
        let name = self.text(self.required(&mut fields, "name")?)?;
        let head = fields.take("head").map(|v| self.flag(v)).transpose()?.unwrap_or(false);
        let parent = fields
            .take("parent")
            .map(|v| self.whole(v, "a snapshot's id").map(SnapshotId))
            .transpose()?;
        let scope = fields
            .take("scope")
            .map(|v| {
                self.sequence(v, "tracks ((1 2 …))")?
                    .iter()
                    .map(|track| self.whole(track, "a track's id").map(TrackId))
                    .collect::<Result<BTreeSet<_>>>()
            })
            .transpose()?;
        let only = fields
            .take("only")
            .map(|v| self.word_set(v))
            .transpose()?
            .unwrap_or_else(Category::all);
        let master = fields.take("master").map(|v| self.strip_mix(v)).transpose()?;
        let mut strips = BTreeMap::new();
        if let Some(v) = fields.take("strips") {
            for entry in self.sequence(v, "strips ({track 1, mix {…}} …)")? {
                let mut kept = self.fields(entry, "a strip ({track 1, mix {…}})")?;
                let track = TrackId(self.whole(self.required(&mut kept, "track")?, "a track's id")?);
                let mix = self.strip_mix(self.required(&mut kept, "mix")?)?;
                self.finish(kept)?;
                strips.insert(track, mix);
            }
        }
        let sends = match fields.take("sends") {
            Some(v) => self
                .sequence(v, "sends (…)")?
                .iter()
                .map(|send| self.kept_send(send))
                .collect::<Result<_>>()?,
            None => Vec::new(),
        };
        let parents_off = fields
            .take("parents-off")
            .map(|v| {
                self.sequence(v, "tracks ((1 2 …))")?
                    .iter()
                    .map(|track| self.whole(track, "a track's id").map(TrackId))
                    .collect::<Result<BTreeSet<_>>>()
            })
            .transpose()?;
        let chains_off = fields
            .take("chains-off")
            .map(|v| {
                let chains = self.sequence(v, "chains ((@track(1) …))")?;
                chains.iter().map(|on| self.chain(on)).collect::<Result<BTreeSet<_>>>()
            })
            .transpose()?;
        let mut fx = BTreeMap::new();
        if let Some(v) = fields.take("fx") {
            for entry in self.sequence(v, "effects ({slot 1, chain @track(1), name EQ, on true, params ()} …)")? {
                let mut kept = self.fields(entry, "an effect ({slot 1, chain @track(1), name EQ, on true, params ()})")?;
                let slot = BlockId(self.whole(self.required(&mut kept, "slot")?, "an effect's id")?);
                let chain = self.chain(self.required(&mut kept, "chain")?)?;
                let name = self.text(self.required(&mut kept, "name")?)?;
                let enabled = self.flag(self.required(&mut kept, "on")?)?;
                let params = self.keyed_params(self.required(&mut kept, "params")?)?;
                let state = kept.take("state").map(|v| self.text(v)).transpose()?;
                let processor = kept.take("effect").map(|v| self.text(v)).transpose()?;
                let algorithm = kept.take("algorithm").map(|v| self.text(v)).transpose()?;
                let wet = kept.take("wet").map(|v| self.number(v)).transpose()?;
                self.finish(kept)?;
                fx.insert(
                    slot,
                    FxMix {
                        chain,
                        name,
                        enabled,
                        params,
                        state,
                        processor,
                        algorithm,
                        wet,
                    },
                );
            }
        }
        let rides = fields
            .take("rides")
            .map(|v| {
                crate::value_of(v).map_err(|why| {
                    self.error(
                        v.span,
                        Problem::Invalid {
                            what: "mix automation",
                            why,
                        },
                    )
                })
            })
            .transpose()?;
        let placed = match fields.take("placed") {
            None => Vec::new(),
            Some(v) => crate::value_of(v).map_err(|why| {
                self.error(
                    v.span,
                    Problem::Invalid {
                        what: "mix snapshot's places",
                        why,
                    },
                )
            })?,
        };
        self.finish(fields)?;
        let snapshot = Snapshot {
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
        };
        Ok((id, snapshot, head, place))
    }

    /// How the project records, made by the recording contract's own
    /// actions from its defaults, so its rule refuses what it would.
    fn recording(&self, value: &Value) -> Result<RecordingSettings> {
        let mut fields = self.fields(value, "how it records ({mode punch, start 4, end 8, pre-roll 2})")?;
        let span = |fields: &mut Fields<'_>| -> Result<(f64, f64)> {
            Ok((
                self.number(self.required(fields, "start")?)?,
                self.number(self.required(fields, "end")?)?,
            ))
        };
        let mode = match fields.take("mode") {
            None => RecordMode::Normal,
            Some(v) => match self.scalar(v, "a record mode (normal, punch or loop)")?.0 {
                "normal" => RecordMode::Normal,
                "punch" => {
                    let (start, end) = span(&mut fields)?;
                    RecordMode::Punch { start, end }
                }
                "loop" => {
                    let (start, end) = span(&mut fields)?;
                    RecordMode::Loop { start, end }
                }
                _ => return Err(self.expected(v, "a record mode (normal, punch or loop)")),
            },
        };
        let mut want = RecordingSettings {
            mode,
            ..RecordingSettings::default()
        };
        if let Some(v) = fields.take("lanes") {
            want.lanes = self.word(v)?;
        }
        if let Some(v) = fields.take("pre-roll") {
            want.pre_roll.measures = self.number(v)?;
        }
        // Left out, a pre- or post-roll is on when it has a length (text
        // written before the switch says only its length).
        want.pre_roll.on = match fields.take("pre-roll-on") {
            Some(v) => self.flag(v)?,
            None => want.pre_roll.measures > 0.0,
        };
        if let Some(v) = fields.take("post-roll") {
            want.post_roll.measures = self.number(v)?;
        }
        want.post_roll.on = match fields.take("post-roll-on") {
            Some(v) => self.flag(v)?,
            None => want.post_roll.measures > 0.0,
        };
        if let Some(v) = fields.take("count-in") {
            want.pre_roll.count_in = self.flag(v)?;
        }
        if let Some(v) = fields.take("offset") {
            want.offset_frames = self.text(v)?.parse().map_err(|_| self.expected(v, "a whole number of frames"))?;
        }
        if let Some(v) = fields.take("midi") {
            want.midi_merge = self.word(v)?;
        }
        if let Some(v) = fields.take("quantize") {
            let grid = self
                .text(v)?
                .parse()
                .map_err(|_| self.expected(v, "a whole number of ticks (240 a sixteenth)"))?;
            let mut share = |name: &str, unless: f64| fields.take(name).map_or(Ok(unless), |v| self.number(v));
            want.input_quantize = Some(InputQuantize {
                grid,
                swing: share("quantize-swing", 0.0)?,
                strength: share("quantize-strength", 1.0)?,
            });
        }
        if let Some(v) = fields.take("click") {
            let word = self.text(v)?;
            want.click = ClickWhen::ALL
                .into_iter()
                .find(|when| when.word() == word)
                .ok_or_else(|| self.expected(v, "`always`, `count-in`, `pre-roll` or `recording`"))?;
        }
        self.finish(fields)?;
        RecordingSettings::default()
            .actions_to(&want)
            .iter()
            .try_fold(RecordingSettings::default(), |settings, action| settings.apply(action))
            .map_err(|why| self.error(value.span, Problem::Refused { why: why.into() }))
            .and_then(|made| {
                if made == want {
                    Ok(made)
                } else {
                    Err(self.error(
                        value.span,
                        Problem::NotKept {
                            what: "recording",
                            why: "the recording contract's actions don't make it as written",
                        },
                    ))
                }
            })
    }

    fn tempo(&self, value: &Value, changes: Option<&Value>) -> Result<TempoMap> {
        let mut fields = self.fields(value, "the tempo ({bpm 120, signature 4/4})")?;
        let bpm = self.number(self.required(&mut fields, "bpm")?)?;
        let signature = self.signature(self.required(&mut fields, "signature")?)?;
        self.finish(fields)?;
        let mut points = Vec::new();
        for point in changes
            .map(|c| self.sequence(c, "a list of tempo changes"))
            .transpose()?
            .unwrap_or(&[])
        {
            let mut fields = self.fields(point, "a tempo change ({at 8, bpm 140})")?;
            let at = self.number(self.required(&mut fields, "at")?)?;
            let bpm = self.number(self.required(&mut fields, "bpm")?)?;
            let mut point_value = TempoPoint::new(at, bpm);
            if let Some(v) = fields.take("signature") {
                point_value.signature = Some(self.signature(v)?);
            }
            if let Some(v) = fields.take("shape") {
                point_value.shape = self.word::<TempoShape>(v)?;
            }
            if let Some(v) = fields.take("tension") {
                point_value.tension = self.number(v)?;
            }
            self.finish(fields)?;
            points.push(point_value);
        }
        // The tempo map's own rule decides what's a valid one.
        TempoMap::default()
            .apply(&TempoAction::ReplaceTempoMap { bpm, signature, points })
            .map_err(|why| self.error(value.span, Problem::Refused { why: why.into() }))
    }

    fn mark_fields(&self, fields: &mut Fields<'_>) -> Result<MarkFields> {
        let name = fields.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        let color = fields.take("color").map(|v| self.color(v)).transpose()?;
        let lane = fields.take("lane").map(|v| self.whole(v, "a lane")).transpose()?;
        let number = fields.take("number").map(|v| self.whole(v, "a number")).transpose()?;
        Ok((name, color, lane, number))
    }

    fn marker(&mut self, value: &Value) -> Result<Marker> {
        let mut fields = self.fields(value, "a marker ({id 1, at 0, name Intro})")?;
        let id = MarkId(self.id(&mut fields, Kind::Marker)?);
        let at = self.number(self.required(&mut fields, "at")?)?;
        let (name, color, lane, number) = self.mark_fields(&mut fields)?;
        self.finish(fields)?;
        Ok(Marker {
            id,
            at,
            name,
            color,
            lane,
            number,
        })
    }

    fn region(&mut self, value: &Value) -> Result<Region> {
        let mut fields = self.fields(value, "a region ({id 2, start 0, end 8, name Verse})")?;
        let id = MarkId(self.id(&mut fields, Kind::Marker)?);
        let start = self.number(self.required(&mut fields, "start")?)?;
        let end = self.number(self.required(&mut fields, "end")?)?;
        let (name, color, lane, number) = self.mark_fields(&mut fields)?;
        self.finish(fields)?;
        Ok(Region {
            id,
            start,
            end,
            name,
            color,
            lane,
            number,
        })
    }

    fn channels(&self, value: &Value) -> Result<Channels> {
        let mut fields = self.fields(value, "channels ({start 0, count 2})")?;
        let start = self.whole(self.required(&mut fields, "start")?, "a channel")?;
        let count = self.whole(self.required(&mut fields, "count")?, "a channel count")?;
        self.finish(fields)?;
        Ok(Channels { start, count })
    }

    fn send(&mut self, value: &Value) -> Result<Send> {
        let mut fields = self.fields(value, "a send ({id 1, from 1, to @track(2)})")?;
        let id = SendId(self.id(&mut fields, Kind::Send)?);
        self.send_fields(id, fields)
    }

    /// A send as a snapshot keeps it: its id written, not one of the project's.
    fn kept_send(&self, value: &Value) -> Result<Send> {
        let mut fields = self.fields(value, "a send ({id 1, from 1, to @track(2)})")?;
        let id = SendId(self.whole(self.required(&mut fields, "id")?, "a send's id")?);
        self.send_fields(id, fields)
    }

    fn send_fields(&self, id: SendId, mut fields: Fields<'_>) -> Result<Send> {
        const TO: &str = "where a send goes (@track(2), @track{id 2, channels {start 0, count 2}} or @hardware{start 0, count 2})";
        let from = TrackId(self.whole(self.required(&mut fields, "from")?, "a track's id")?);
        let to_value = self.required(&mut fields, "to")?;
        let to = match self.tagged(to_value, TO)? {
            ("track", Some(Payload::Sequence(_))) => Destination::Track {
                track: TrackId(self.whole(&self.args(to_value, to_value.payload.as_ref(), 1, TO)?[0], "a track's id")?),
                channels: Channels::STEREO,
            },
            ("track", Some(Payload::Object(_))) => {
                let mut to = self.fields(to_value, TO)?;
                let track = TrackId(self.whole(self.required(&mut to, "id")?, "a track's id")?);
                let channels = self.channels(self.required(&mut to, "channels")?)?;
                self.finish(to)?;
                Destination::Track { track, channels }
            }
            ("hardware", Some(Payload::Object(_))) => Destination::Hardware {
                outputs: self.channels(to_value)?,
            },
            _ => return Err(self.expected(to_value, TO)),
        };
        let mut send = Send {
            id,
            from,
            to,
            gain: 1.0,
            pan: 0.0,
            muted: false,
            mono: false,
            inverted: false,
            tap: Tap::PostFader,
            audio: Some(Channels::STEREO),
            midi: None,
            output: None,
        };
        if let Some(v) = fields.take("output") {
            send.output = Some(self.flag(v)?);
        }
        if let Some(v) = fields.take("gain") {
            send.gain = self.gain(v)?;
        }
        if let Some(v) = fields.take("pan") {
            send.pan = self.number(v)?;
        }
        if let Some(v) = fields.take("mute") {
            send.muted = self.flag(v)?;
        }
        if let Some(v) = fields.take("mono") {
            send.mono = self.flag(v)?;
        }
        if let Some(v) = fields.take("invert") {
            send.inverted = self.flag(v)?;
        }
        if let Some(v) = fields.take("tap") {
            send.tap = self.word::<Tap>(v)?;
        }
        if let Some(v) = fields.take("audio") {
            send.audio = match (&v.tag, &v.payload) {
                (Some(tag), None) if tag.name == "none" => None,
                _ => Some(self.channels(v)?),
            };
        }
        if let Some(v) = fields.take("midi") {
            let mut midi = self.fields(v, "a MIDI route ({from 1, to 2})")?;
            let from_channel = midi.take("from").map(|c| self.whole(c, "a MIDI channel")).transpose()?;
            let to_channel = midi.take("to").map(|c| self.whole(c, "a MIDI channel")).transpose()?;
            self.finish(midi)?;
            send.midi = Some(MidiRoute { from_channel, to_channel });
        }
        self.finish(fields)?;
        Ok(send)
    }

    fn chain(&self, value: &Value) -> Result<Chain> {
        const WHAT: &str = "a chain (@track(1), @input(1), @item(1), @master, @monitoring or @mastering)";
        let (tag, payload) = self.tagged(value, WHAT)?;
        let arg = |what| -> Result<u64> { self.whole(&self.args(value, payload, 1, WHAT)?[0], what) };
        Ok(match tag {
            "track" => Chain::Track(TrackId(arg("a track's id")?)),
            "input" => Chain::Input(TrackId(arg("a track's id")?)),
            "item" => Chain::Item(ItemId(arg("an item's id")?)),
            "master" => {
                self.args(value, payload, 0, WHAT)?;
                Chain::Master
            }
            "monitoring" => {
                self.args(value, payload, 0, WHAT)?;
                Chain::Monitoring
            }
            "mastering" => {
                self.args(value, payload, 0, WHAT)?;
                Chain::Mastering
            }
            _ => return Err(self.expected(value, WHAT)),
        })
    }

    /// A chain written whole (`{owner {track 1}, name …, lanes (…)}`), its
    /// blocks' ids taken as effects' ids are.
    fn signal_chain(&mut self, line: &Value) -> Result<effect_chains::OwnedChain> {
        let owner_form = crate::mirror::to_json(line)
            .map_err(|why| self.unread(line, "signal chain", why))?
            .get("owner")
            .cloned()
            .ok_or_else(|| self.error(line.span, Problem::Missing { field: "owner" }))?;
        let owner: Chain = crate::mirror::read(owner_form).map_err(|why| self.unread(line, "signal chain's owner", why))?;
        let (chain, place) = self.mirrored::<signal::Chain>(line, "signal chain", &["owner"])?;
        for block in chain.lanes.iter().flat_map(|layer| layer.blocks.iter()) {
            let id = block
                .id
                .parse::<u64>()
                .ok()
                .filter(|id| id.to_string() == block.id)
                .ok_or_else(|| {
                    self.error(
                        line.span,
                        Problem::NotKept {
                            what: "signal chain",
                            why: "a block's id isn't a number",
                        },
                    )
                })?;
            if self.places.insert((Kind::Effect, id), place).is_some() {
                return Err(self.error(
                    line.span,
                    Problem::Repeated {
                        what: Kind::Effect.what(),
                        id,
                    },
                ));
            }
        }
        Ok(effect_chains::OwnedChain { owner, chain })
    }

    fn effect(&mut self, value: &Value) -> Result<(Chain, Slot)> {
        let mut fields = self.fields(value, "an effect ({id 1, chain @track(1), effect clap:fts.eq})")?;
        let id = BlockId(self.id(&mut fields, Kind::Effect)?);
        let chain = self.chain(self.required(&mut fields, "chain")?)?;
        let effect = EffectId::new(self.text(self.required(&mut fields, "effect")?)?);
        let mut slot = Slot::new(id, effect, "");
        if let Some(v) = fields.take("name") {
            slot.name = self.text(v)?;
        }
        if let Some(v) = fields.take("on") {
            slot.enabled = self.flag(v)?;
        }
        if let Some(v) = fields.take("offline") {
            slot.offline = self.flag(v)?;
        }
        if let Some(v) = fields.take("wet") {
            slot.wet = self.number(v)?;
        }
        if let Some(v) = fields.take("params") {
            slot.params = self.params(v)?;
        }
        if let Some(v) = fields.take("state") {
            slot.state = Some(self.text(v)?);
        }
        self.finish(fields)?;
        Ok((chain, slot))
    }

    /// What an envelope moves: a tag for each kind of target, or any
    /// parameter's address (`@address{holder {slot 7}, parameter "gain"}`).
    fn target(&self, value: &Value) -> Result<parameters::Address> {
        if let Some(tag) = &value.tag
            && tag.name == "address"
        {
            let mut plain = value.clone();
            plain.tag = None;
            let form = crate::mirror::to_json(&plain).map_err(|why| self.unread(value, "address", why))?;
            let address = self.mirrored_form::<parameters::Address>(value, "address", form)?.0;
            if automation::check_address(&address).is_err() {
                return Err(self.error(
                    value.span,
                    Problem::Newer {
                        what: match address.parameter {
                            parameters::ParameterId::Name(name) => format!("strip parameter {name:?}"),
                            parameters::ParameterId::Number(number) => format!("strip parameter {number}"),
                        },
                    },
                ));
            }
            return Ok(address);
        }
        Ok(self.target_named(value)?.address())
    }

    fn target_named(&self, value: &Value) -> Result<Target> {
        const WHAT: &str = "what an envelope moves (@volume(1), @send-pan(2), @parameter(slot index), @master-volume, @address{…}…)";
        let (tag, payload) = self.tagged(value, WHAT)?;
        let one = || -> Result<u64> { self.whole(&self.args(value, payload, 1, WHAT)?[0], "an id") };
        let none = || -> Result<()> { self.args(value, payload, 0, WHAT).map(drop) };
        Ok(match tag {
            "volume" => Target::Volume(TrackId(one()?)),
            "volume-pre-fx" => Target::VolumePreFx(TrackId(one()?)),
            "pan" => Target::Pan(TrackId(one()?)),
            "pan-pre-fx" => Target::PanPreFx(TrackId(one()?)),
            "width" => Target::Width(TrackId(one()?)),
            "width-pre-fx" => Target::WidthPreFx(TrackId(one()?)),
            "mute" => Target::Mute(TrackId(one()?)),
            "send-volume" => Target::SendVolume(SendId(one()?)),
            "send-pan" => Target::SendPan(SendId(one()?)),
            "send-mute" => Target::SendMute(SendId(one()?)),
            "item-volume" => Target::ItemVolume(ItemId(one()?)),
            "item-pan" => Target::ItemPan(ItemId(one()?)),
            "item-mute" => Target::ItemMute(ItemId(one()?)),
            "item-pitch" => Target::ItemPitch(ItemId(one()?)),
            "take-volume" => {
                let args = self.args(value, payload, 2, WHAT)?;
                Target::TakeVolume {
                    item: ItemId(self.whole(&args[0], "an item's id")?),
                    lane: comping::LaneId(self.whole(&args[1], "a take's lane")?),
                }
            }
            "master-volume" => {
                none()?;
                Target::MasterVolume
            }
            "master-pan" => {
                none()?;
                Target::MasterPan
            }
            "parameter" => {
                let args = self.args(value, payload, 2, WHAT)?;
                Target::Parameter {
                    slot: BlockId(self.whole(&args[0], "an effect's id")?),
                    index: self.whole(&args[1], "a parameter's index")?,
                }
            }
            "other" => {
                let args = self.args(value, payload, 2, WHAT)?;
                Target::Other {
                    track: TrackId(self.whole(&args[0], "a track's id")?),
                    name: self.text(&args[1])?,
                }
            }
            _ => return Err(self.expected(value, WHAT)),
        })
    }

    /// `{owner @track(1), mode latch}`, or `@master`.
    fn automation_mode(&self, value: &Value) -> Result<automation::OwnedMode> {
        const WHAT: &str = "whose mode (@track(1) or @master)";
        let mut fields = self.fields(value, "a track's automation mode ({owner @track(1), mode latch})")?;
        let owner_value = self.required(&mut fields, "owner")?;
        let (tag, payload) = self.tagged(owner_value, WHAT)?;
        let owner = match tag {
            "track" => automation::ModeOwner::Track(TrackId(self.whole(&self.args(owner_value, payload, 1, WHAT)?[0], "a track's id")?)),
            "master" => {
                self.args(owner_value, payload, 0, WHAT)?;
                automation::ModeOwner::Master
            }
            _ => return Err(self.expected(owner_value, WHAT)),
        };
        let mode = self.word(self.required(&mut fields, "mode")?)?;
        self.finish(fields)?;
        Ok(automation::OwnedMode { owner, mode })
    }

    fn envelope(&mut self, value: &Value) -> Result<Envelope> {
        let mut fields = self.fields(value, "an envelope ({id 1, target @volume(1), points ((0 1))})")?;
        let id = EnvelopeId(self.id(&mut fields, Kind::Envelope)?);
        let target = self.target(self.required(&mut fields, "target")?)?;
        let mut envelope = Envelope::new(id, target);
        // Written before modes were the track's: folded into its track's mode.
        if let Some(v) = fields.take("mode") {
            envelope.saved_mode = Some(self.word(v)?);
        }
        if let Some(v) = fields.take("time") {
            envelope.time = self.word(v)?;
        }
        if let Some(v) = fields.take("bypass") {
            envelope.bypassed = self.flag(v)?;
        }
        if let Some(v) = fields.take("default-shape") {
            envelope.default_shape = self.word(v)?;
        }
        if let Some(v) = fields.take("scaling") {
            envelope.scaling = self.word(v)?;
        }
        if let Some(v) = fields.take("placement") {
            envelope.placement = self.word(v)?;
        }
        if let Some(v) = fields.take("colour") {
            envelope.colour = Some(self.whole(v, "a colour (0xRRGGBB as a number)")?);
        }
        if let Some(v) = fields.take("order") {
            envelope.order = self.whole(v, "a lane's place")?;
        }
        if let Some(v) = fields.take("range") {
            const WHAT: &str = "a parameter's range and default ((10 23760 11885))";
            let [minimum, maximum, default] = self.sequence(v, WHAT)? else {
                return Err(self.expected(v, WHAT));
            };
            envelope.range = Some(automation::ParameterRange {
                minimum: self.number(minimum)?,
                maximum: self.number(maximum)?,
                default: self.number(default)?,
            });
        }
        if let Some(v) = fields.take("authors") {
            const WHAT: &str = "an author ((5 leveler) (6 plugin 7) (8 agent \"name\"))";
            for entry in self.sequence(v, "authors ((point who) …)")? {
                let parts = self.sequence(entry, WHAT)?;
                let author = match parts {
                    [point, who] => (point, self.text(who)?, None),
                    [point, who, what] => (point, self.text(who)?, Some(what)),
                    _ => return Err(self.expected(entry, WHAT)),
                };
                let (point, who, what) = author;
                let point = automation::PointId(self.whole(point, "a point's id")?);
                let author = match (who.as_str(), what) {
                    ("user", None) => automation::Author::User,
                    ("leveler", None) => automation::Author::Leveler,
                    ("sections", None) => automation::Author::Sections,
                    ("plugin", Some(block)) => automation::Author::Plugin(self.whole(block, "a block's id")?),
                    ("agent", Some(name)) => automation::Author::Agent(self.text(name)?),
                    _ => return Err(self.expected(entry, WHAT)),
                };
                envelope.authors.insert(point, author);
            }
        }
        if let Some(v) = fields.take("point-ids") {
            for id in self.sequence(v, "point ids (1 2 …)")? {
                envelope.point_ids.push(automation::PointId(self.whole(id, "a point's id")?));
            }
        }
        if let Some(v) = fields.take("visible") {
            envelope.visible = self.flag(v)?;
        }
        if let Some(v) = fields.take("arm") {
            envelope.armed = self.flag(v)?;
        }
        if let Some(v) = fields.take("height") {
            envelope.height = Some(self.whole(v, "a height")?);
        }
        if let Some(v) = fields.take("points") {
            for point in self.sequence(v, "points ((at value) …)")? {
                const WHAT: &str = "a point (at value [shape [tension]])";
                let parts = self.sequence(point, WHAT)?;
                let (at, value, shape, tension) = match parts {
                    [at, value] => (at, value, None, None),
                    [at, value, shape] => (at, value, Some(shape), None),
                    [at, value, shape, tension] => (at, value, Some(shape), Some(tension)),
                    _ => return Err(self.expected(point, WHAT)),
                };
                envelope.points.push(Point {
                    at: self.number(at)?,
                    value: self.number(value)?,
                    shape: shape.map(|s| self.word::<Shape>(s)).transpose()?.unwrap_or_default(),
                    tension: tension.map(|t| self.number(t)).transpose()?.unwrap_or(0.0),
                });
            }
        }
        self.finish(fields)?;
        Ok(envelope)
    }
}

/// One object's fields, each taken once; any not taken is an unknown field.
struct Fields<'v> {
    /// Each field's name, where the name is, its value, and whether it's been taken.
    entries: Vec<(&'v str, Option<Span>, &'v Value, bool)>,
    span: Option<Span>,
}

impl<'v> Fields<'v> {
    fn take(&mut self, name: &str) -> Option<&'v Value> {
        let entry = self.entries.iter_mut().find(|(field, _, _, used)| *field == name && !*used)?;
        entry.3 = true;
        Some(entry.2)
    }
}

fn shown(value: &Value) -> String {
    match (&value.tag, &value.payload) {
        (_, Some(Payload::Scalar(scalar))) => scalar.text.clone(),
        (Some(tag), _) => format!("@{}", tag.name),
        (None, Some(Payload::Sequence(_))) => "a list".into(),
        (None, Some(Payload::Object(_))) => "a block".into(),
        (None, None) => "nothing".into(),
    }
}

/// A place as a span, for an error about a whole entry already read.
fn comping_span(reader: &Reader<'_>, place: Place) -> Option<Span> {
    let line_start: usize = reader.text.split_inclusive('\n').take(place.line as usize - 1).map(str::len).sum();
    let start = reader.text[line_start..]
        .chars()
        .take(place.column as usize - 1)
        .map(char::len_utf8)
        .sum::<usize>()
        + line_start;
    Some(Span {
        start: start as u32,
        end: start as u32,
    })
}

/// The section names, in the order they're written.
const SECTIONS: [&str; 58] = [
    "version",
    "tempo",
    "tempo-changes",
    "timebase",
    "recording",
    "master",
    "mixing",
    "tracks",
    "items",
    "takes",
    "comping",
    "markers",
    "regions",
    "ruler-lanes",
    "sends",
    "effects",
    "signal-chains",
    "envelopes",
    "automation-modes",
    "groups",
    "mix-snapshots",
    "recall-safes",
    "editing",
    "edit-events",
    "edit-zones",
    "fixture-types",
    "patch",
    "fixtures",
    "fixture-groups",
    "focus-points",
    "show",
    "cue-lists",
    "cues",
    "track-regions",
    "track-markers",
    "points-of-interest",
    "comments",
    "script-state",
    "clip-grid",
    "mix-variants",
    "comp-holds",
    "key-changes",
    "chart",
    "chart-header",
    "chart-sections",
    "chart-contents",
    "light-safety",
    "lighting-declared",
    "levelers",
    "automation-pools",
    "automation-items",
    "live-tracks",
    "note-names",
    "leave-points",
    "ears",
    "seek-preroll",
    "midi-chase",
    "song-tracks",
];

type Section<'t> = fn(&Reader<'t>, &mut Fields<'t>, &'static str) -> Result<Vec<Value>>;

/// The fixture types, the patch and the show: each line its serde form
/// (`mirror`), read through the contract's own types.
fn read_lighting<'t>(reader: &Reader<'t>, root: &mut Fields<'t>, out: &mut Read, list: Section<'t>) -> Result<()> {
    let mut types = Vec::new();
    for line in list(reader, root, "fixture-types")? {
        let (fixture_type, _) = reader.mirrored::<fixture::FixtureType>(&line, "fixture type", &[])?;
        reader.place_lighting(
            out,
            &line,
            format!("type {}", fixture::normalize(&fixture_type.name)),
            "fixture type",
        )?;
        types.push(fixture_type);
    }
    let (library, refused) = fixture::FixtureLibrary::from_types(types);
    if let Some((name, why)) = refused.into_iter().next() {
        let place = out
            .lighting
            .get(&format!("type {}", fixture::normalize(&name)))
            .copied()
            .unwrap_or_default();
        return Err(reader.at(place, Problem::Refused { why: why.into() }));
    }
    out.parts.fixtures = library;
    let mut venue = String::new();
    let mut bindings = patch::Bindings::default();
    if let Some(line) = root.take("patch") {
        #[derive(serde::Deserialize, serde::Serialize)]
        struct Own {
            #[serde(default)]
            venue: String,
            #[serde(default, skip_serializing_if = "patch::Bindings::is_empty")]
            bindings: patch::Bindings,
        }
        let own = reader.mirrored::<Own>(line, "patch", &[])?.0;
        (venue, bindings) = (own.venue, own.bindings);
    }
    let mut fixtures = Vec::new();
    for line in list(reader, root, "fixtures")? {
        let mut form = crate::mirror::to_json(&line).map_err(|why| reader.unread(&line, "fixture", why))?;
        if let Some(fields) = form.as_object_mut() {
            let own: serde_json::Map<String, serde_json::Value> = ["chan", "fixture_type", "mode", "name"]
                .into_iter()
                .filter_map(|key| Some((key.to_owned(), fields.remove(key)?)))
                .collect();
            fields.insert("fixture".into(), serde_json::Value::Object(own));
        }
        let (patched, _) = reader.mirrored_form::<patch::Patched>(&line, "fixture", form)?;
        reader.place_lighting(out, &line, format!("fixture {}", patched.fixture.chan), "fixture")?;
        fixtures.push(patched);
    }
    let mut groups = Vec::new();
    for line in list(reader, root, "fixture-groups")? {
        let (group, _) = reader.mirrored::<patch::Group>(&line, "fixture group", &[])?;
        reader.place_lighting(out, &line, format!("fixture group {}", group.name), "fixture group")?;
        groups.push(group);
    }
    let mut points = Vec::new();
    for line in list(reader, root, "focus-points")? {
        let (point, _) = reader.mirrored::<patch::FocusPoint>(&line, "focus point", &[])?;
        reader.place_lighting(out, &line, format!("focus point {}", point.name), "focus point")?;
        points.push(point);
    }
    let patch = patch::Patch::from_parts(venue, fixtures, groups, points);
    out.parts.patch = patch.set_bindings(&bindings).unwrap_or(patch);
    let mut show = show::ShowDocument::default();
    if let Some(line) = root.take("show") {
        show = reader.mirrored::<show::ShowDocument>(line, "show", &[])?.0;
        out.lighting.insert("show".into(), reader.place(line.span));
        if !show.lists.is_empty() {
            return Err(reader.error(line.span, Problem::UnknownField { name: "lists".into() }));
        }
    }
    for line in list(reader, root, "cue-lists")? {
        let mut form = crate::mirror::to_json(&line).map_err(|why| reader.unread(&line, "cue list", why))?;
        if let Some(fields) = form.as_object_mut() {
            if fields.contains_key("cues") {
                return Err(reader.error(line.span, Problem::UnknownField { name: "cues".into() }));
            }
            // Its cues are lines of their own.
            fields.insert("cues".into(), serde_json::Value::Array(Vec::new()));
        }
        let (cue_list, _) = reader.mirrored_form::<show::CueList>(&line, "cue list", form)?;
        reader.place_lighting(out, &line, format!("list {}", cue_list.id.0), "cue list")?;
        show.lists.push(cue_list);
    }
    for line in list(reader, root, "cues")? {
        let list_id = reader.whole_of(&line, "list", "a cue ({list 1, id …})")?;
        let (cue, _) = reader.mirrored::<show::Cue>(&line, "cue", &["list"])?;
        let Some(into) = show.lists.iter_mut().find(|l| l.id.0 == list_id) else {
            return Err(reader.error(
                line.span,
                Problem::NotKept {
                    what: "cue",
                    why: "its cue list isn't there",
                },
            ));
        };
        if out
            .lighting
            .keys()
            .any(|key| key.starts_with("cue ") && key.ends_with(&format!("/{}", cue.id.0)))
        {
            return Err(reader.error(line.span, Problem::Repeated { what: "cue", id: cue.id.0 }));
        }
        out.lighting
            .insert(format!("cue {}/{}", list_id, cue.id.0), reader.place(line.span));
        into.cues.push(cue);
    }
    // A cue the show wouldn't take is refused, with the show's reason.
    let kept = show::ShowDocument::from_lists(show.name.clone(), show.profile.clone(), show.venue.clone(), show.lists.clone());
    for list in &show.lists {
        for cue in &list.cues {
            if kept.cue(list.id, cue.id) != Some(cue) {
                let place = out
                    .lighting
                    .get(&format!("cue {}/{}", list.id.0, cue.id.0))
                    .copied()
                    .unwrap_or_default();
                let why = show::ShowDocument::default()
                    .apply(&show::ShowAction::AddList {
                        list: list.id,
                        name: String::new(),
                    })
                    .and_then(|alone| {
                        alone.apply(&show::ShowAction::AddCue {
                            list: list.id,
                            index: 0,
                            cue: cue.clone(),
                        })
                    })
                    .err()
                    .unwrap_or(show::ShowError::CueTaken { cue: cue.id });
                return Err(reader.at(place, Problem::Refused { why: why.into() }));
            }
        }
    }
    // Its library, as the show takes it, and its palettes (checked with
    // the rest of the lighting, `lib.rs`).
    let mut kept = kept.set_library(&show.library).unwrap_or(kept);
    kept.palettes = show.palettes;
    kept.desk = show.desk;
    out.parts.show = kept;
    Ok(())
}

/// A line's own number field (`track`, `group`): what it hangs on.
fn hangs_on(reader: &Reader<'_>, line: &Value, key: &'static str, what: &'static str) -> Result<u64> {
    reader.whole_of(line, key, what)
}

/// Track marks, points of interest, mix variants, comp holds, the key, the
/// chart, levelers, automation items and render-live tracks: each line its
/// serde form, read through the contract's own types; each place recorded
/// for `kept`'s refusals.
fn read_extras<'t>(reader: &Reader<'t>, root: &mut Fields<'t>, out: &mut Read, list: Section<'t>) -> Result<()> {
    use std::collections::BTreeMap;
    let mut marks: BTreeMap<track::TrackId, marker::OneTrack> = BTreeMap::new();
    for line in list(reader, root, "track-regions")? {
        let track = hangs_on(reader, &line, "track", "a track region ({track 1, id …})")?;
        let (region, _) = reader.mirrored::<marker::TrackRegion>(&line, "track region", &["track"])?;
        reader.place_lighting(out, &line, format!("track mark {}", region.id.0), "track mark")?;
        marks.entry(track::TrackId(track)).or_default().regions.push(region);
    }
    for line in list(reader, root, "track-markers")? {
        let track = hangs_on(reader, &line, "track", "a track marker ({track 1, id …})")?;
        let (marker, _) = reader.mirrored::<marker::TrackMarker>(&line, "track marker", &["track"])?;
        reader.place_lighting(out, &line, format!("track mark {}", marker.id.0), "track mark")?;
        marks.entry(track::TrackId(track)).or_default().markers.push(marker);
    }
    let kept = marker::TrackMarks::from_parts(marks.clone());
    for (track, one) in &marks {
        let ids = one.regions.iter().map(|r| r.id).chain(one.markers.iter().map(|m| m.id));
        let same = kept
            .of(*track)
            .is_some_and(|k| one.regions.iter().all(|r| k.regions.contains(r)) && one.markers.iter().all(|m| k.markers.contains(m)));
        if !same {
            let place = ids
                .map(|id| out.lighting.get(&format!("track mark {}", id.0)).copied().unwrap_or_default())
                .next()
                .unwrap_or_default();
            return Err(reader.at(
                place,
                Problem::NotKept {
                    what: "track mark",
                    why: "a time isn't a time, or a region doesn't end after it starts",
                },
            ));
        }
    }
    out.parts.track_marks = kept;
    let mut points = Vec::new();
    for line in list(reader, root, "points-of-interest")? {
        let (point, _) = reader.mirrored::<marker::PointOfInterest>(&line, "point of interest", &[])?;
        reader.place_lighting(out, &line, format!("point {}", point.id.0), "point of interest")?;
        points.push(point);
    }
    let kept = marker::PointsOfInterest::from_parts(points.clone());
    if let Some(point) = points.iter().find(|p| kept.point(p.id) != Some(*p)) {
        let place = out.lighting.get(&format!("point {}", point.id.0)).copied().unwrap_or_default();
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "point of interest",
                why: "its time isn't a time",
            },
        ));
    }
    out.parts.points_of_interest = kept;
    let mut comments = Vec::new();
    for line in list(reader, root, "comments")? {
        let (comment, _) = reader.mirrored::<comment::Comment>(&line, "comment", &[])?;
        reader.place_lighting(out, &line, format!("comment {}", comment.id), "comment")?;
        comments.push(comment);
    }
    let kept = comment::Comments::from_parts(comments.clone());
    if let Some(comment) = comments.iter().find(|comment| kept.get(&comment.id) != Some(*comment)) {
        let place = out.lighting.get(&format!("comment {}", comment.id)).copied().unwrap_or_default();
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "comment",
                why: "it has no words, its place isn't a time, or it answers one that isn't there",
            },
        ));
    }
    out.parts.comments = kept;
    let mut entries = Vec::new();
    for line in list(reader, root, "script-state")? {
        let (entry, place) = reader.mirrored::<script_state::Entry>(&line, "script state", &[])?;
        if script_state::allowed(&entry.section, &entry.key, &entry.value).is_err() {
            return Err(reader.at(
                place,
                Problem::NotKept {
                    what: "script state",
                    why: "it has no section or key, or it's too long",
                },
            ));
        }
        entries.push(entry);
    }
    out.parts.script_state = entries.into();
    let (mut entries, mut last_place) = (Vec::new(), None);
    for line in list(reader, root, "clip-grid")? {
        let (entry, place) = reader.mirrored::<clip_grid::Entry>(&line, "clip grid", &[])?;
        entries.push(entry);
        last_place = Some(place);
    }
    let count = entries.len();
    let grid = clip_grid::ClipGrid::from(entries);
    if let (true, Some(place)) = (grid.entries().count() != count, last_place) {
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "clip grid",
                why: "a clip is in a scene that isn't there, or a scene or a slot is there twice",
            },
        ));
    }
    out.parts.clip_grid = grid;
    let mut groups = Vec::new();
    let mut active = None;
    for line in list(reader, root, "mix-variants")? {
        let id = hangs_on(reader, &line, "id", "a group of mix variants ({id 1, name …})")?;
        let mut form = crate::mirror::to_json(&line).map_err(|why| reader.unread(&line, "mix variant group", why))?;
        let fields = form
            .as_object_mut()
            .ok_or_else(|| reader.error(line.span, Problem::Missing { field: "id" }))?;
        fields.remove("id");
        if fields.remove("active") == Some(serde_json::Value::Bool(true)) {
            if active.is_some() {
                return Err(reader.error(
                    line.span,
                    Problem::Repeated {
                        what: "active mix variant group",
                        id,
                    },
                ));
            }
            active = Some(mix_variants::VariantGroupId(id));
        }
        if fields.contains_key("audition") {
            return Err(reader.error(line.span, Problem::UnknownField { name: "audition".into() }));
        }
        let (group, _) = reader.mirrored_form::<mix_variants::VariantGroup>(&line, "mix variant group", form)?;
        reader.place_lighting(out, &line, format!("variant group {id}"), "mix variant group")?;
        groups.push((mix_variants::VariantGroupId(id), group));
    }
    out.parts.mix_variants = mix_variants::MixVariants::from_parts(groups, active);
    for line in list(reader, root, "comp-holds")? {
        let group = hangs_on(reader, &line, "group", "a group's comp holds ({group 3, …})")?;
        let (holds, _) = reader.mirrored::<comping::CompHolds>(&line, "comp holds", &["group"])?;
        reader.place_lighting(out, &line, format!("comp holds {group}"), "comp holds")?;
        out.parts.comp_holds.insert(track::TrackId(group), holds);
    }
    let mut changes = Vec::new();
    for line in list(reader, root, "key-changes")? {
        let (change, _) = reader.mirrored::<song_key::KeyChange>(&line, "key change", &[])?;
        reader.place_lighting(out, &line, format!("key change {}", change.at), "key change")?;
        changes.push(change);
    }
    let kept = song_key::SongKey::from_changes(changes.clone());
    if let Some(change) = changes.iter().find(|c| !kept.changes().contains(c)) {
        let place = out.lighting.get(&format!("key change {}", change.at)).copied().unwrap_or_default();
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "key change",
                why: "its time isn't a time, its root isn't 0 to 11, or another is at its time",
            },
        ));
    }
    out.parts.key = kept;
    if let Some(chart) = root.take("chart") {
        out.lighting.insert("chart".into(), reader.place(chart.span));
        out.parts.chart.text = Some(reader.text(chart)?.to_owned());
    }
    if let Some(line) = root.take("chart-header") {
        let (header, _) = reader.mirrored::<chart_document::Header>(line, "chart header", &[])?;
        out.lighting.insert("chart header".into(), reader.place(line.span));
        let mut sections: Vec<chart_document::Section> = Vec::new();
        for line in list(reader, root, "chart-sections")? {
            let (section, _) = reader.mirrored::<chart_document::Section>(&line, "chart section", &[])?;
            if sections.iter().any(|had| had.id == section.id) {
                return Err(reader.error(
                    line.span,
                    Problem::NotKept {
                        what: "chart section",
                        why: "another section has its id",
                    },
                ));
            }
            sections.push(section);
        }
        let mut contents: Vec<chart_document::Content> = Vec::new();
        for line in list(reader, root, "chart-contents")? {
            let (content, _) = reader.mirrored::<chart_document::Content>(&line, "chart content", &[])?;
            contents.push(content);
        }
        out.parts.chart.document = Some(chart_document::ChartDocument {
            header,
            sections,
            contents,
        });
    } else if root.take("chart-sections").is_some() {
        return Err(reader.error(
            Default::default(),
            Problem::NotKept {
                what: "chart sections",
                why: "they need a chart-header before them",
            },
        ));
    }
    if let Some(line) = root.take("light-safety") {
        out.parts.safety = reader.mirrored::<light_safety::SafetyRules>(line, "light safety", &[])?.0;
        out.lighting.insert("light safety".into(), reader.place(line.span));
    }
    if let Some(line) = root.take("lighting-declared") {
        out.parts.declared = reader.mirrored::<show::Declarations>(line, "declared findings", &[])?.0;
        out.lighting.insert("declared findings".into(), reader.place(line.span));
    }
    if let Some(line) = root.take("ears") {
        out.parts.ears = reader.mirrored::<routing::Ears>(line, "ears", &[])?.0;
    }
    if let Some(line) = root.take("leave-points") {
        out.parts.leave_points = reader.flag(line)?;
    }
    if let Some(line) = root.take("song-tracks") {
        out.parts.song_tracks = reader.mirrored::<project::SongTracks>(line, "track template", &[])?.0;
    }
    if let Some(line) = root.take("seek-preroll") {
        out.parts.seek_preroll = reader.mirrored::<project::SeekPreroll>(line, "seek pre-roll", &[])?.0;
    }
    if let Some(line) = root.take("midi-chase") {
        out.parts.midi_chase = reader.mirrored::<midi_item::Chase>(line, "MIDI chase", &[])?.0;
    }
    let mut levelers = serde_json::Map::new();
    for line in list(reader, root, "levelers")? {
        let track = hangs_on(reader, &line, "track", "a leveler ({track 1, …})")?;
        let (leveler, _) = reader.mirrored::<vocal_leveling::Leveler>(&line, "leveler", &["track"])?;
        reader.place_lighting(out, &line, format!("leveler {track}"), "leveler")?;
        levelers.insert(track.to_string(), serde_json::to_value(leveler).expect("our own values serialize"));
    }
    out.parts.levelers = serde_json::from_value(serde_json::Value::Object(levelers)).expect("levelers read as they were written");
    let mut pools = Vec::new();
    for line in list(reader, root, "automation-pools")? {
        let (pool, _) = reader.mirrored::<automation::Pool>(&line, "automation pool", &[])?;
        reader.place_lighting(out, &line, format!("pool {}", pool.id.0), "automation pool")?;
        pools.push(pool);
    }
    let mut items = Vec::new();
    for line in list(reader, root, "automation-items")? {
        let (item, _) = reader.mirrored::<automation::AutomationItem>(&line, "automation item", &[])?;
        reader.place_lighting(out, &line, format!("automation item {}", item.id.0), "automation item")?;
        items.push(item);
    }
    let kept = automation::AutomationItems::from_parts(pools.clone(), items.clone());
    let lost_pool = pools
        .iter()
        .find(|p| kept.pool(p.id) != Some(*p))
        .map(|p| format!("pool {}", p.id.0));
    let lost_item = items
        .iter()
        .find(|i| kept.item(i.id) != Some(*i))
        .map(|i| format!("automation item {}", i.id.0));
    if let Some(key) = lost_pool.or(lost_item) {
        let place = out.lighting.get(&key).copied().unwrap_or_default();
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "automation item or pool",
                why: "a length isn't positive, or its pool isn't there",
            },
        ));
    }
    out.parts.automation_items = kept;
    if let Some(live) = root.take("live-tracks") {
        out.lighting.insert("live tracks".into(), reader.place(live.span));
        let tracks = reader
            .sequence(live, "track ids ( … )")?
            .iter()
            .map(|id| reader.whole(id, "a track's id").map(track::TrackId))
            .collect::<Result<Vec<_>>>()?;
        out.parts.live_tracks = render_ahead::LiveTracks::from_tracks(tracks);
    }
    let mut maps = Vec::new();
    for line in list(reader, root, "note-names")? {
        let what = "note names ({track 1, …} or {item 1, …})";
        let owner = match hangs_on(reader, &line, "item", what) {
            Ok(item) => note_map::MapOwner::Item(item::ItemId(item)),
            Err(_) => note_map::MapOwner::Track(track::TrackId(hangs_on(reader, &line, "track", what)?)),
        };
        let (map, _) = reader.mirrored::<note_map::NoteMap>(&line, "note names", &["track", "item"])?;
        reader.place_lighting(out, &line, format!("note names {}", owner.key()), "note names")?;
        maps.push((owner, map));
    }
    let kept = note_map::NoteMaps::from_maps(maps.clone());
    if let Some((owner, _)) = maps.iter().find(|(owner, map)| kept.get(*owner) != Some(map)) {
        let place = out
            .lighting
            .get(&format!("note names {}", owner.key()))
            .copied()
            .unwrap_or_default();
        return Err(reader.at(
            place,
            Problem::NotKept {
                what: "note names",
                why: "a row's value is out of its range, two rows have the same notes, or its owner has two maps",
            },
        ));
    }
    out.parts.note_maps = kept;
    Ok(())
}

/// Read session text. An entry with no id gets the next one free of
/// `taken`'s and the text's.
pub fn read(text: &str, taken_by: &ProjectState) -> Result<Read> {
    let mut reader = Reader {
        text,
        lines: text.match_indices('\n').map(|(at, _)| at + 1).collect(),
        places: BTreeMap::new(),
        counts: BTreeMap::new(),
        unnamed: BTreeMap::new(),
    };
    let root = styx_tree::parse(text).map_err(|why| {
        let span = match &why {
            styx_tree::BuildError::Parse(_, span) => Some(*span),
            styx_tree::BuildError::UnexpectedEvent(_) | styx_tree::BuildError::UnclosedStructure | styx_tree::BuildError::EmptyDocument => {
                Some(Span {
                    start: text.len() as u32,
                    end: text.len() as u32,
                })
            }
        };
        reader.error(span, Problem::Syntax { why: why.to_string() })
    })?;
    let mut root = reader.fields(&root, "a session")?;
    for (name, at, ..) in &root.entries {
        if !SECTIONS.contains(name) {
            return Err(reader.error(*at, Problem::UnknownField { name: name.to_string() }));
        }
    }
    let version = reader.required(&mut root, "version")?;
    if reader.text(version)? != VERSION.to_string() {
        return Err(reader.error(version.span, Problem::Version { found: shown(version) }));
    }
    let mut out = Read::default();
    let list = |reader: &Reader<'_>, root: &mut Fields<'_>, name: &'static str| -> Result<Vec<Value>> {
        Ok(match root.take(name) {
            Some(value) => reader.sequence(value, "a list ( … )")?.to_vec(),
            None => Vec::new(),
        })
    };
    for line in list(&reader, &mut root, "editing")? {
        let (mut group, place) = reader.mirrored::<editing::EditGroup>(&line, "edit group", &[])?;
        group.events.clear();
        group.zones.clear();
        if out.editing.iter().any(|(other, _)| other.id == group.id) {
            return Err(reader.error(
                line.span,
                Problem::Repeated {
                    what: "edit group",
                    id: group.id.0,
                },
            ));
        }
        out.editing.push((group, place));
    }
    for line in list(&reader, &mut root, "edit-events")? {
        let (group, place) = reader.group_of(&line)?;
        let (event, _) = reader.mirrored::<editing::Event>(&line, "edit event", &["group"])?;
        let Some((into, _)) = out.editing.iter_mut().find(|(other, _)| other.id.0 == group) else {
            return Err(reader.error(
                line.span,
                Problem::NotKept {
                    what: "edit event",
                    why: "its group isn't there",
                },
            ));
        };
        if out.edit_places.insert((group, format!("event {}", event.id.0)), place).is_some() {
            return Err(reader.error(
                line.span,
                Problem::NotKept {
                    what: "edit event",
                    why: "another event of its group has its id",
                },
            ));
        }
        into.events.push(event);
    }
    for line in list(&reader, &mut root, "edit-zones")? {
        let (group, place) = reader.group_of(&line)?;
        let (zone, _) = reader.mirrored::<editing::Zone>(&line, "edit zone", &["group"])?;
        let Some((into, _)) = out.editing.iter_mut().find(|(other, _)| other.id.0 == group) else {
            return Err(reader.error(
                line.span,
                Problem::NotKept {
                    what: "edit zone",
                    why: "its group isn't there",
                },
            ));
        };
        if out.edit_places.insert((group, format!("zone {}", zone.id.0)), place).is_some() {
            return Err(reader.error(
                line.span,
                Problem::Repeated {
                    what: "edit zone",
                    id: zone.id.0,
                },
            ));
        }
        into.zones.push(zone);
    }
    out.parts.editing = editing::Editing::from_groups(out.editing.iter().map(|(group, _)| group.clone()));
    read_lighting(&reader, &mut root, &mut out, list)?;
    read_extras(&reader, &mut root, &mut out, list)?;
    if let Some(timebase) = root.take("timebase") {
        out.parts.timebase = reader.word(timebase)?;
    }
    let mut ganging = true;
    if let Some(mixing) = root.take("mixing") {
        out.mixing = reader.place(mixing.span);
        let (settings, gangs) = reader.mixing(mixing)?;
        out.parts.mixing = settings;
        ganging = gangs;
    }
    for group in list(&reader, &mut root, "groups")? {
        let (id, read, place) = reader.group(&group)?;
        if out.groups.iter().any(|(other, ..)| *other == id) {
            return Err(reader.error(
                group.span,
                Problem::Repeated {
                    what: "group",
                    id: id.0.into(),
                },
            ));
        }
        out.groups.push((id, read, place));
    }
    let mut head = None;
    for snapshot in list(&reader, &mut root, "mix-snapshots")? {
        let (id, read, is_head, place) = reader.snapshot(&snapshot)?;
        if out.snapshots.iter().any(|(other, ..)| *other == id) {
            return Err(reader.error(
                snapshot.span,
                Problem::Repeated {
                    what: "mix snapshot",
                    id: id.0,
                },
            ));
        }
        if read.name.trim().is_empty() {
            return Err(reader.error(
                snapshot.span,
                Problem::NotKept {
                    what: "mix snapshot",
                    why: "it has no name",
                },
            ));
        }
        // Names are unique: the contract replaces a snapshot by name and refuses a name taken.
        if out.snapshots.iter().any(|(_, other, _)| other.name == read.name) {
            return Err(reader.error(
                snapshot.span,
                Problem::NotKept {
                    what: "mix snapshot",
                    why: "another snapshot has its name",
                },
            ));
        }
        if is_head {
            if head.is_some() {
                return Err(reader.error(
                    snapshot.span,
                    Problem::Repeated {
                        what: "head snapshot",
                        id: id.0,
                    },
                ));
            }
            head = Some(id);
        }
        out.snapshots.push((id, read, place));
    }
    let mut safes: Vec<mix_snapshot::Safe> = Vec::new();
    for safe in list(&reader, &mut root, "recall-safes")? {
        let span = safe.span;
        safes.push(crate::value_of(&safe).map_err(|why| reader.error(span, Problem::Invalid { what: "recall safe", why }))?);
    }
    if let Some(recording) = root.take("recording") {
        out.parts.recording = reader.recording(recording)?;
    }
    if let Some(tempo) = root.take("tempo") {
        out.tempo = reader.place(tempo.span);
        let changes = root.take("tempo-changes");
        out.parts.tempo = reader.tempo(tempo, changes)?;
    }
    if let Some(master) = root.take("master") {
        out.master = reader.place(master.span);
        let mut fields = reader.fields(master, "the master ({gain 0dB})")?;
        let (strip, ports) = reader.strip(&mut fields)?;
        if ports != TrackPorts::default() {
            return Err(reader.error(fields.span, Problem::UnknownField { name: "port".into() }));
        }
        out.parts.master = strip;
        reader.finish_strip(fields)?;
    }
    for track in list(&reader, &mut root, "tracks")? {
        reader.track(&track, &mut out.parts)?;
    }
    for item in list(&reader, &mut root, "items")? {
        out.parts.items.push(reader.item(&item)?);
    }
    let takes = list(&reader, &mut root, "takes")?
        .iter()
        .map(|t| reader.take(t))
        .collect::<Result<Vec<_>>>()?;
    for comping in list(&reader, &mut root, "comping")? {
        let (owner, comping, place) = reader.comping(&comping)?;
        if out.owners.insert(owner, place).is_some() {
            let (what, id) = match owner {
                Owner::Track(track) => ("comping for track", track.0),
                Owner::Item(item) => ("comping for item", item.0),
            };
            return Err(reader.error(comping_span(&reader, place), Problem::Repeated { what, id }));
        }
        out.parts.compings.push(OwnedComping { owner, comping });
    }
    let markers = list(&reader, &mut root, "markers")?
        .iter()
        .map(|m| reader.marker(m))
        .collect::<Result<Vec<_>>>()?;
    let regions = list(&reader, &mut root, "regions")?
        .iter()
        .map(|r| reader.region(r))
        .collect::<Result<Vec<_>>>()?;
    let mut lanes = list(&reader, &mut root, "ruler-lanes")?
        .iter()
        .map(|lane| reader.text(lane))
        .collect::<Result<Vec<_>>>()?;
    // Unnamed lanes at the end aren't lanes: naming one "" removes it.
    while lanes.last().is_some_and(String::is_empty) {
        lanes.pop();
    }
    for send in list(&reader, &mut root, "sends")? {
        out.parts.sends.push(reader.send(&send)?);
    }
    let effects = list(&reader, &mut root, "effects")?
        .iter()
        .map(|e| reader.effect(e))
        .collect::<Result<Vec<_>>>()?;
    let layered = list(&reader, &mut root, "signal-chains")?
        .iter()
        .map(|line| reader.signal_chain(line))
        .collect::<Result<Vec<_>>>()?;
    for line in list(&reader, &mut root, "automation-modes")? {
        out.parts.automation_modes.push(reader.automation_mode(&line)?);
    }
    for envelope in list(&reader, &mut root, "envelopes")? {
        out.parts.envelopes.push(reader.envelope(&envelope)?);
    }
    // Every section is taken above; `tempo-changes` with no `tempo` is the one left.
    if let Some(changes) = root.take("tempo-changes") {
        return Err(reader.error(changes.span, Problem::Missing { field: "tempo" }));
    }

    // Ids for entries written without one: past every id already taken.
    let mut most = taken(taken_by);
    for (kind, id) in reader.places.keys() {
        let top = most.entry(*kind).or_default();
        *top = (*top).max(*id);
    }
    let Reader { mut places, unnamed, .. } = reader;
    let mut name = |kind: Kind, ordinal: usize, id: u64| -> u64 {
        let Some(place) = unnamed.get(&(kind, ordinal)) else { return id };
        let top = most.entry(kind).or_default();
        *top += 1;
        places.insert((kind, *top), *place);
        *top
    };
    for (n, entry) in out.parts.tracks.iter_mut().enumerate() {
        entry.track.id = TrackId(name(Kind::Track, n, entry.track.id.0));
    }
    for (n, item) in out.parts.items.iter_mut().enumerate() {
        item.id = ItemId(name(Kind::Item, n, item.id.0));
    }
    let markers: Vec<Marker> = markers
        .into_iter()
        .enumerate()
        .map(|(n, mut m)| {
            m.id = MarkId(name(Kind::Marker, n, m.id.0));
            m
        })
        .collect();
    let count = markers.len();
    let regions: Vec<Region> = regions
        .into_iter()
        .enumerate()
        .map(|(n, mut r)| {
            r.id = MarkId(name(Kind::Marker, count + n, r.id.0));
            r
        })
        .collect();
    for (n, send) in out.parts.sends.iter_mut().enumerate() {
        send.id = SendId(name(Kind::Send, n, send.id.0));
    }
    for (n, (chain, mut slot)) in effects.into_iter().enumerate() {
        slot.id = BlockId(name(Kind::Effect, n, slot.id.0));
        match out.parts.fx.iter_mut().find(|chains| chains.chain == chain) {
            Some(chains) => chains.slots.push(slot),
            None => out.parts.fx.push(ChainSlots { chain, slots: vec![slot] }),
        }
    }
    for (n, envelope) in out.parts.envelopes.iter_mut().enumerate() {
        envelope.id = EnvelopeId(name(Kind::Envelope, n, envelope.id.0));
    }
    // Each take onto its item, in lane order: the contract's one rule for it.
    for (item, take, place) in takes {
        let at = |problem| TextError {
            line: place.line,
            column: place.column,
            problem,
        };
        let Some(on) = out.parts.items.iter_mut().find(|other| other.id == item) else {
            return Err(at(Problem::NotKept {
                what: "take",
                why: "its item isn't there",
            }));
        };
        if on.takes.iter().any(|other| other.lane == take.lane) {
            return Err(at(Problem::Repeated {
                what: "take on lane",
                id: take.lane.0,
            }));
        }
        on.takes.push(take);
        on.takes.sort_by_key(|take| take.lane);
    }
    out.parts.marks = marker::Marks::from_parts(markers, regions, lanes);
    // Groups and snapshots: each made valid by its own contract's rule
    // (`kept` refuses what that rule changes).
    let tracks = track::Tracks::from_tracks(out.parts.tracks.iter().map(|entry| entry.track.clone()));
    out.parts.groups = Groups::from_parts(out.groups.iter().map(|(id, group, _)| (*id, group.clone())), ganging, &tracks);
    out.parts.snapshots =
        MixSnapshots::from_parts(out.snapshots.iter().map(|(id, snapshot, _)| (*id, snapshot.clone())), head).with_safes(safes);
    // The effects as chains: each owner's `effects` lines its one layer,
    // then the chains written whole.
    for ChainSlots { chain: owner, slots } in core::mem::take(&mut out.parts.fx) {
        let mut blocks = Vec::with_capacity(slots.len());
        for slot in &slots {
            let block = effect_chains::slots::block_of(slot).map_err(|_| {
                let place = places.get(&(Kind::Effect, slot.id.0)).copied().unwrap_or_default();
                TextError {
                    line: place.line,
                    column: place.column,
                    problem: if let Some((kind, id)) = slot.effect.0.split_once(':')
                        && !kind.trim().is_empty()
                        && !id.trim().is_empty()
                    {
                        Problem::Newer {
                            what: format!("effect kind {kind:?}"),
                        }
                    } else {
                        Problem::NotKept {
                            what: "effect",
                            why: "its effect id isn't `format:id`",
                        }
                    },
                }
            })?;
            blocks.push(block);
        }
        let chain = signal::Chain::serial(effect_chains::owner_name(owner), blocks);
        out.parts.effects.push(effect_chains::OwnedChain { owner, chain });
    }
    out.parts.effects.extend(layered);
    out.places = places;
    Ok(out)
}
