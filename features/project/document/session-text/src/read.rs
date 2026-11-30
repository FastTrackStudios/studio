//! Session text back to the project's parts, every refusal a
//! [`TextError`] with the line and column it's about.

use std::collections::BTreeMap;

use automation::{Envelope, EnvelopeId, Point, Shape, Target};
use fx_chain::{Chain, ChainSlots, EffectId, ParamValue, Slot, SlotId};
use item::{Fade, Item, ItemId, KindData, KindValue};
use marker::{MarkId, Marker, Region};
use mixer::{Input, Monitoring, Strip};
use project::{Parts, ProjectState, TrackEntry};
use routing::{Channels, Destination, MidiRoute, Send, SendId, Tap};
use styx_tree::{Payload, ScalarKind, Span, Value};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TempoShape, TimeSignature};
use track::{Track, TrackId};

use crate::{Problem, TextError, VERSION, words::Word};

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
    pub tempo: Place,
    pub master: Place,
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
            most(&mut project.fx.chains().iter().flat_map(|c| c.slots.iter().map(|s| s.id.0))),
        ),
        (Kind::Envelope, most(&mut project.automation.envelopes().iter().map(|e| e.id.0))),
    ])
}

struct Reader<'t> {
    text: &'t str,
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
        let before = &self.text[..at];
        let line = before.matches('\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().map_or(0, |last| last.chars().count()) as u32 + 1;
        Place { line, column }
    }

    fn error(&self, span: Option<Span>, problem: Problem) -> TextError {
        let Place { line, column } = self.place(span);
        TextError { line, column, problem }
    }

    fn expected(&self, value: &Value, what: &'static str) -> TextError {
        self.error(value.span, Problem::Expected {
            what,
            found: shown(value),
        })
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

    // ── each kind of line ───────────────────────────────────────────────

    fn strip(&self, fields: &mut Fields<'_>) -> Result<Strip> {
        let mut strip = Strip::default();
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
        if let Some(v) = fields.take("input") {
            const WHAT: &str = "an input (@audio(1) or @midi{device 0, channel 1})";
            strip.input = Some(match self.tagged(v, WHAT)? {
                ("audio", payload) => Input::Audio {
                    channel: self.whole(&self.args(v, payload, 1, WHAT)?[0], "a channel")?,
                },
                ("midi", _) => {
                    let mut midi = self.fields(v, WHAT)?;
                    let device = midi.take("device").map(|d| self.whole(d, "a MIDI device")).transpose()?;
                    let channel = midi.take("channel").map(|c| self.whole(c, "a MIDI channel")).transpose()?;
                    self.finish(midi)?;
                    Input::Midi { device, channel }
                }
                _ => return Err(self.expected(v, WHAT)),
            });
        }
        Ok(strip)
    }

    fn track(&mut self, value: &Value, parts: &mut Parts) -> Result<()> {
        let mut fields = self.fields(value, "a track ({id 1, name Drums})")?;
        let id = TrackId(self.id(&mut fields, Kind::Track)?);
        let name = fields.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        let parent = fields
            .take("parent")
            .map(|v| self.whole(v, "a track's id").map(TrackId))
            .transpose()?;
        let strip = self.strip(&mut fields)?;
        if let Some(v) = fields.take("parent-send")
            && !self.flag(v)?
        {
            parts.parent_send_off.push(id);
        }
        self.finish(fields)?;
        parts.tracks.push(TrackEntry {
            track: Track { id, name, parent },
            strip,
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
        if let Some(v) = fields.take("fade-in") {
            item.fade_in = Fade::linear(self.number(v)?);
        }
        if let Some(v) = fields.take("fade-out") {
            item.fade_out = Fade::linear(self.number(v)?);
        }
        if let Some(v) = fields.take("mute") {
            item.muted = self.flag(v)?;
        }
        if let Some(v) = fields.take("data") {
            item.data = self.data(v)?;
        }
        self.finish(fields)?;
        Ok(item)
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

    fn tempo(&self, value: &Value, changes: Option<&Value>) -> Result<TempoMap> {
        let mut fields = self.fields(value, "the tempo ({bpm 120, signature 4/4})")?;
        let bpm = self.number(self.required(&mut fields, "bpm")?)?;
        let signature = self.signature(self.required(&mut fields, "signature")?)?;
        self.finish(fields)?;
        let mut points = Vec::new();
        for point in changes.map(|c| self.sequence(c, "a list of tempo changes")).transpose()?.unwrap_or(&[]) {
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

    fn mark_fields(&self, fields: &mut Fields<'_>) -> Result<(String, Option<u32>, Option<u32>, Option<u32>)> {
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
        const TO: &str = "where a send goes (@track(2), @track{id 2, channels {start 0, count 2}} or @hardware{start 0, count 2})";
        let mut fields = self.fields(value, "a send ({id 1, from 1, to @track(2)})")?;
        let id = SendId(self.id(&mut fields, Kind::Send)?);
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
        };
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
        const WHAT: &str = "a chain (@track(1), @input(1), @item(1), @master or @monitoring)";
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
            _ => return Err(self.expected(value, WHAT)),
        })
    }

    fn effect(&mut self, value: &Value) -> Result<(Chain, Slot)> {
        let mut fields = self.fields(value, "an effect ({id 1, chain @track(1), effect clap:fts.eq})")?;
        let id = SlotId(self.id(&mut fields, Kind::Effect)?);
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
            for param in self.sequence(v, "parameters ((index value) …)")? {
                let pair = self.sequence(param, "a parameter (index value)")?;
                let [index, value] = pair else {
                    return Err(self.expected(param, "a parameter (index value)"));
                };
                slot.params.push(ParamValue {
                    index: self.whole(index, "a parameter's index")?,
                    value: self.number(value)?,
                });
            }
        }
        if let Some(v) = fields.take("state") {
            slot.state = Some(self.text(v)?);
        }
        self.finish(fields)?;
        Ok((chain, slot))
    }

    fn target(&self, value: &Value) -> Result<Target> {
        const WHAT: &str = "what an envelope moves (@volume(1), @send-pan(2), @parameter(slot index), @master-volume…)";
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
                    slot: SlotId(self.whole(&args[0], "an effect's id")?),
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

    fn envelope(&mut self, value: &Value) -> Result<Envelope> {
        let mut fields = self.fields(value, "an envelope ({id 1, target @volume(1), points ((0 1))})")?;
        let id = EnvelopeId(self.id(&mut fields, Kind::Envelope)?);
        let target = self.target(self.required(&mut fields, "target")?)?;
        let mut envelope = Envelope::new(id, target);
        if let Some(v) = fields.take("mode") {
            envelope.mode = self.word(v)?;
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

/// The section names, in the order they're written.
const SECTIONS: [&str; 12] = [
    "version",
    "tempo",
    "tempo-changes",
    "master",
    "tracks",
    "items",
    "markers",
    "regions",
    "ruler-lanes",
    "sends",
    "effects",
    "envelopes",
];

/// Read session text. An entry with no id gets the next one free of
/// `taken`'s and the text's.
pub fn read(text: &str, taken_by: &ProjectState) -> Result<Read> {
    let mut reader = Reader {
        text,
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
        return Err(reader.error(version.span, Problem::Version {
            found: shown(version),
        }));
    }
    let mut out = Read::default();
    let list = |reader: &Reader<'_>, root: &mut Fields<'_>, name: &'static str| -> Result<Vec<Value>> {
        Ok(match root.take(name) {
            Some(value) => reader.sequence(value, "a list ( … )")?.to_vec(),
            None => Vec::new(),
        })
    };
    if let Some(tempo) = root.take("tempo") {
        out.tempo = reader.place(tempo.span);
        let changes = root.take("tempo-changes");
        out.parts.tempo = reader.tempo(tempo, changes)?;
    }
    if let Some(master) = root.take("master") {
        out.master = reader.place(master.span);
        let mut fields = reader.fields(master, "the master ({gain 0dB})")?;
        out.parts.master = reader.strip(&mut fields)?;
        reader.finish(fields)?;
    }
    for track in list(&reader, &mut root, "tracks")? {
        reader.track(&track, &mut out.parts)?;
    }
    for item in list(&reader, &mut root, "items")? {
        out.parts.items.push(reader.item(&item)?);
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
        slot.id = SlotId(name(Kind::Effect, n, slot.id.0));
        match out.parts.fx.iter_mut().find(|chains| chains.chain == chain) {
            Some(chains) => chains.slots.push(slot),
            None => out.parts.fx.push(ChainSlots { chain, slots: vec![slot] }),
        }
    }
    for (n, envelope) in out.parts.envelopes.iter_mut().enumerate() {
        envelope.id = EnvelopeId(name(Kind::Envelope, n, envelope.id.0));
    }
    out.parts.marks = marker::Marks::from_parts(markers, regions, lanes);
    out.places = places;
    Ok(out)
}
