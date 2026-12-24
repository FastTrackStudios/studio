//! `golden.styx`, read and written. Reading takes the file's whole shape
//! (every field it knows, nothing it doesn't: an unknown field is an error
//! with its line); writing gives text that reads back the same
//! [`Golden`].

use std::collections::BTreeMap;

use styx_tree::{Payload, ScalarKind, Span, Value};
use track_template::{Descriptor, TemplateField};

use crate::file::*;

/// The format's version: the number on the `version` line.
pub const VERSION: u32 = 1;

/// Why the text isn't a golden template, and where.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("line {line}, column {column}: {problem}")]
pub struct TextError {
    pub line: u32,
    pub column: u32,
    pub problem: Problem,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Problem {
    #[error("{why}")]
    Syntax { why: String },
    #[error("expected {what}, found {found}")]
    Expected { what: &'static str, found: String },
    #[error("{field} is missing")]
    Missing { field: &'static str },
    #[error("{name} isn't a field here")]
    UnknownField { name: String },
    #[error("this is version {found}; version {VERSION} is read")]
    Version { found: String },
}

type Result<T> = std::result::Result<T, TextError>;

struct Reader<'t> {
    text: &'t str,
}

/// A block's fields, each taken once.
struct Fields<'v> {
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

impl<'t> Reader<'t> {
    fn error(&self, span: Option<Span>, problem: Problem) -> TextError {
        let at = span.map_or(0, |span| span.start as usize).min(self.text.len());
        let before = &self.text[..at];
        let line = before.matches('\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().map_or(0, |last| last.chars().count()) as u32 + 1;
        TextError { line, column, problem }
    }

    fn expected(&self, value: &Value, what: &'static str) -> TextError {
        self.error(value.span, Problem::Expected { what, found: shown(value) })
    }

    fn text(&self, value: &Value) -> Result<String> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) => Ok(scalar.text.clone()),
            _ => Err(self.expected(value, "text")),
        }
    }

    fn number(&self, value: &Value) -> Result<f64> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) if scalar.kind == ScalarKind::Bare => {
                scalar.text.parse().map_err(|_| self.expected(value, "a number"))
            }
            _ => Err(self.expected(value, "a number")),
        }
    }

    fn whole(&self, value: &Value) -> Result<u32> {
        let number = self.number(value)?;
        (number >= 0.0 && number.fract() == 0.0 && number <= f64::from(u32::MAX))
            .then_some(number as u32)
            .ok_or_else(|| self.expected(value, "a whole number"))
    }

    fn flag(&self, value: &Value) -> Result<bool> {
        match self.text(value)?.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(self.expected(value, "true or false")),
        }
    }

    fn colour(&self, value: &Value) -> Result<u32> {
        let text = self.text(value)?;
        text.strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| self.expected(value, "a colour (#rrggbb)"))
    }

    fn sequence<'v>(&self, value: &'v Value) -> Result<&'v [Value]> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Sequence(sequence))) => Ok(&sequence.items),
            _ => Err(self.expected(value, "a list ( … )")),
        }
    }

    fn texts(&self, value: &Value) -> Result<Vec<String>> {
        self.sequence(value)?.iter().map(|one| self.text(one)).collect()
    }

    /// An object's fields; `tag` the tag it must carry, if any.
    fn fields<'v>(&self, value: &'v Value, tag: Option<&str>, what: &'static str) -> Result<Fields<'v>> {
        let tagged = match (&value.tag, tag) {
            (None, None) => true,
            (Some(have), Some(want)) => have.name == want,
            _ => false,
        };
        match &value.payload {
            Some(Payload::Object(object)) if tagged => {
                let mut entries = Vec::new();
                for entry in &object.entries {
                    let name = match (&entry.key.tag, &entry.key.payload) {
                        (None, Some(Payload::Scalar(scalar))) => scalar.text.as_str(),
                        _ => return Err(self.expected(&entry.key, "a field name")),
                    };
                    entries.push((name, entry.key.span, &entry.value, false));
                }
                Ok(Fields { entries, span: value.span })
            }
            _ => Err(self.expected(value, what)),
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

    // ── shorthands over a block's fields ──

    fn req_text(&self, fields: &mut Fields<'_>, name: &'static str) -> Result<String> {
        self.text(self.required(fields, name)?)
    }

    fn opt_text(&self, fields: &mut Fields<'_>, name: &str) -> Result<Option<String>> {
        fields.take(name).map(|v| self.text(v)).transpose()
    }

    fn opt_texts(&self, fields: &mut Fields<'_>, name: &str) -> Result<Vec<String>> {
        Ok(fields.take(name).map(|v| self.texts(v)).transpose()?.unwrap_or_default())
    }

    fn req_texts(&self, fields: &mut Fields<'_>, name: &'static str) -> Result<Vec<String>> {
        self.texts(self.required(fields, name)?)
    }

    fn req_number(&self, fields: &mut Fields<'_>, name: &'static str) -> Result<f64> {
        self.number(self.required(fields, name)?)
    }

    fn req_whole(&self, fields: &mut Fields<'_>, name: &'static str) -> Result<u32> {
        self.whole(self.required(fields, name)?)
    }

    fn opt_flag(&self, fields: &mut Fields<'_>, name: &str, default: bool) -> Result<bool> {
        Ok(fields.take(name).map(|v| self.flag(v)).transpose()?.unwrap_or(default))
    }

    fn block<T>(
        &self,
        fields: &mut Fields<'_>,
        name: &'static str,
        what: &'static str,
        read: impl FnOnce(&mut Fields<'_>) -> Result<T>,
    ) -> Result<T> {
        let value = self.required(fields, name)?;
        let mut inner = self.fields(value, None, what)?;
        let out = read(&mut inner)?;
        self.finish(inner)?;
        Ok(out)
    }

    fn list<T>(&self, value: &Value, mut read: impl FnMut(&Value) -> Result<T>) -> Result<Vec<T>> {
        self.sequence(value)?.iter().map(&mut read).collect()
    }

    /// A block of `name number` pairs, in order.
    fn numbers(&self, value: &Value) -> Result<Vec<(String, f64)>> {
        let fields = self.fields(value, None, "a block of names and numbers")?;
        fields
            .entries
            .iter()
            .map(|(name, _, value, _)| Ok((name.to_string(), self.number(value)?)))
            .collect()
    }

    // ── the file's parts ──

    fn field(&self, value: &Value) -> Result<TemplateField> {
        let mut fields = self.fields(value, Some("group"), "a field's words (@group{name …, patterns (…)})")?;
        let field = TemplateField {
            name: self.req_text(&mut fields, "name")?,
            patterns: self.opt_texts(&mut fields, "patterns")?,
            exclude: self.opt_texts(&mut fields, "exclude")?,
        };
        self.finish(fields)?;
        Ok(field)
    }

    fn group(&self, value: &Value) -> Result<Group> {
        let mut fields = self.fields(value, Some("group"), "a group (@group{name …})")?;
        let mut group = Group::named(&self.req_text(&mut fields, "name")?);
        group.prefix = self.opt_text(&mut fields, "prefix")?;
        group.inherit_prefix = self.opt_flag(&mut fields, "inherit-prefix", true)?;
        group.blocked_prefixes = self.opt_texts(&mut fields, "blocked-prefixes")?;
        group.patterns = self.opt_texts(&mut fields, "patterns")?;
        group.exclude = self.opt_texts(&mut fields, "exclude")?;
        group.priority = fields.take("priority").map(|v| self.number(v)).transpose()?.map_or(0, |n| n as i32);
        group.requires_parent_match = self.opt_flag(&mut fields, "requires-parent-match", false)?;
        group.transparent = self.opt_flag(&mut fields, "transparent", false)?;
        group.metadata_only = self.opt_flag(&mut fields, "metadata-only", false)?;
        group.nest_secondary_mics = self.opt_flag(&mut fields, "nest-secondary-mics", false)?;
        group.color = fields.take("color").map(|v| self.colour(v)).transpose()?;
        group.icon = self.opt_text(&mut fields, "icon")?;
        group.bus = self.opt_text(&mut fields, "bus")?;
        group.band = self.opt_text(&mut fields, "band")?;
        group.uses = self.opt_texts(&mut fields, "uses")?;
        if let Some(value) = fields.take("defaults") {
            for one in self.sequence(value)? {
                let mut pair = self.fields(one, None, "a default ({field …, value …})")?;
                let (field, value) = (self.req_text(&mut pair, "field")?, self.req_text(&mut pair, "value")?);
                self.finish(pair)?;
                group.defaults.insert(field, value);
            }
        }
        if let Some(value) = fields.take("grouping") {
            for one in self.sequence(value)? {
                let mut pair = self.fields(one, None, "a grouping ({field …, strategy …})")?;
                let (field, strategy) = (self.req_text(&mut pair, "field")?, self.req_text(&mut pair, "strategy")?);
                self.finish(pair)?;
                group.grouping.insert(field, strategy);
            }
        }
        if let Some(value) = fields.take("descriptors") {
            for one in self.sequence(value)? {
                let mut block = self.fields(one, None, "descriptors ({field …, values (…)})")?;
                let field = self.req_text(&mut block, "field")?;
                let values = self.list(self.required(&mut block, "values")?, |one| {
                    let mut each = self.fields(one, None, "a value ({name …, patterns (…)})")?;
                    let descriptor = Descriptor {
                        name: self.req_text(&mut each, "name")?,
                        patterns: self.opt_texts(&mut each, "patterns")?,
                        exclude: self.opt_texts(&mut each, "exclude")?,
                    };
                    self.finish(each)?;
                    Ok(descriptor)
                })?;
                self.finish(block)?;
                group.descriptors.insert(field, values);
            }
        }
        group.collection = fields.take("collection").map(|v| self.field(v)).transpose()?;
        if let Some(value) = fields.take("fields") {
            group.fields = self.list(value, |one| self.field(one))?;
        }
        if let Some(value) = fields.take("groups") {
            group.groups = self.list(value, |one| self.group(one))?;
        }
        self.finish(fields)?;
        Ok(group)
    }

    fn bus(&self, value: &Value) -> Result<Bus> {
        let mut fields = self.fields(value, None, "a bus ({name …})")?;
        let bus = Bus {
            name: self.req_text(&mut fields, "name")?,
            parent: self.opt_text(&mut fields, "parent")?,
            sources: self.opt_texts(&mut fields, "sources")?,
            aliases: self.opt_texts(&mut fields, "aliases")?,
            color: fields.take("color").map(|v| self.colour(v)).transpose()?,
        };
        self.finish(fields)?;
        Ok(bus)
    }

    fn fx(&self, value: &Value) -> Result<Fx> {
        let mut fields = self.fields(value, Some("fx"), "an effect (@fx{effect …})")?;
        let mut fx = Fx::new(&self.req_text(&mut fields, "effect")?);
        fx.on = self.opt_flag(&mut fields, "on", true)?;
        if let Some(value) = fields.take("set") {
            let set = self.fields(value, None, "settings ({Name value, …})")?;
            fx.set = set
                .entries
                .iter()
                .map(|(name, _, value, _)| Ok((name.to_string(), self.text(value)?)))
                .collect::<Result<_>>()?;
        }
        fx.rest_off = self.opt_text(&mut fields, "rest-off")?;
        fx.on_for = self.opt_texts(&mut fields, "on-for")?;
        fx.unavailable = self.opt_text(&mut fields, "unavailable")?;
        self.finish(fields)?;
        Ok(fx)
    }

    fn fxs(&self, value: &Value) -> Result<Vec<Fx>> {
        self.list(value, |one| self.fx(one))
    }

    fn a_return(&self, value: &Value) -> Result<Return> {
        let mut fields = self.fields(value, Some("return"), "a return (@return{name …})")?;
        let out = Return {
            piece: self.opt_text(&mut fields, "piece")?,
            folder: self.opt_text(&mut fields, "folder")?,
            name: self.req_text(&mut fields, "name")?,
            fader_db: fields.take("fader-db").map(|v| self.number(v)).transpose()?,
            fx: fields.take("fx").map(|v| self.fxs(v)).transpose()?.unwrap_or_default(),
        };
        self.finish(fields)?;
        Ok(out)
    }

    fn returns(&self, value: &Value) -> Result<Vec<Return>> {
        self.list(value, |one| self.a_return(one))
    }

    fn bank(&self, fields: &mut Fields<'_>, name: &'static str) -> Result<Bank> {
        self.block(fields, name, "a bank ({folder …, returns (…)})", |bank| {
            Ok(Bank {
                folder: self.req_text(bank, "folder")?,
                returns: self.returns(self.required(bank, "returns")?)?,
            })
        })
    }

    fn mix(&self, fields: &mut Fields<'_>) -> Result<Mix> {
        let separated_record = self.block(fields, "separated-record", "a block", |f| {
            Ok(SeparatedRecord {
                stems: self.req_texts(f, "stems")?,
                at_least: self.req_whole(f, "at-least")?,
            })
        })?;
        let chains = self.block(fields, "chains", "the chains", |f| {
            Ok(Chains {
                tone: self.fxs(self.required(f, "tone")?)?,
                mic: self.fx(self.required(f, "mic")?)?,
                bus: self.fxs(self.required(f, "bus")?)?,
                not_groups: self.req_texts(f, "not-groups")?,
                referenced: self.req_texts(f, "referenced")?,
            })
        })?;
        let drum_shades = self.numbers(self.required(fields, "drum-shades")?)?;
        let gain_staging = self.block(fields, "gain-staging", "gain staging", |f| {
            Ok(GainStaging {
                block: self.req_whole(f, "block")?,
                window_ms: self.req_number(f, "window-ms")?,
                hit_range_db: self.req_number(f, "hit-range-db")?,
                percentile: self.req_number(f, "percentile")?,
                most_db: self.req_number(f, "most-db")?,
                targets: self.numbers(self.required(f, "targets")?)?,
                tom_spread: self.req_number(f, "tom-spread")?,
            })
        })?;
        let kit_loudness = self.block(fields, "kit-loudness", "the kit's loudness", |f| {
            Ok(KitLoudness {
                lufs: self.req_number(f, "lufs")?,
                window_steps: self.req_whole(f, "window-steps")?,
                step_ms: self.req_number(f, "step-ms")?,
                most_db: self.req_number(f, "most-db")?,
            })
        })?;
        let process = self.block(fields, "process", "the process folder", |f| {
            Ok(Process {
                folder: self.req_text(f, "folder")?,
                compress: self.bank(f, "compress")?,
                fx: self.block(f, "fx", "the FX bank", |g| {
                    Ok(ProcessFx {
                        folder: self.req_text(g, "folder")?,
                        returns: self.returns(self.required(g, "returns")?)?,
                        verb: self.bank(g, "verb")?,
                    })
                })?,
            })
        })?;
        let kit = self.block(fields, "kit", "the golden kit", |f| {
            Ok(Kit {
                sum: self.req_text(f, "sum")?,
                sample: self.req_text(f, "sample")?,
                pieces: self.list(self.required(f, "pieces")?, |one| {
                    let mut p = self.fields(one, Some("piece"), "a piece (@piece{name …})")?;
                    let name = self.req_text(&mut p, "name")?;
                    let one_note = self.block(&mut p, "one-note", "its one-note track", |o| {
                        Ok(OneNoteTrack {
                            name: self.req_text(o, "name")?,
                            beside_sum: self.flag(self.required(o, "beside-sum")?)?,
                            fed_by: self.req_text(o, "fed-by")?,
                        })
                    })?;
                    let verb = self.req_texts(&mut p, "verb")?;
                    self.finish(p)?;
                    Ok(Piece { name, one_note, verb })
                })?,
                toms: self.block(f, "toms", "the toms", |t| {
                    Ok(Toms {
                        count: self.req_whole(t, "count")?,
                        folder: self.req_text(t, "folder")?,
                        mic: self.req_text(t, "mic")?,
                        trigger: self.req_text(t, "trigger")?,
                        sample: self.req_text(t, "sample")?,
                        one_note: self.req_text(t, "one-note")?,
                        verb: self.req_texts(t, "verb")?,
                    })
                })?,
            })
        })?;
        let drum_returns = self.returns(self.required(fields, "drum-returns")?)?;
        let returns = self.returns(self.required(fields, "returns")?)?;
        let vox_fx = self.block(fields, "vox-fx", "the vocal returns", |f| {
            Ok(VoxFx {
                folder: self.req_text(f, "folder")?,
                banks: self.list(self.required(f, "banks")?, |one| {
                    let mut b = self.fields(one, None, "a bank ({folder …, returns (…)})")?;
                    let bank = VoxBank {
                        folder: self.opt_text(&mut b, "folder")?,
                        returns: self.req_texts(&mut b, "returns")?,
                    };
                    self.finish(b)?;
                    Ok(bank)
                })?,
                start: self.list(self.required(f, "start")?, |one| {
                    let mut s = self.fields(one, None, "a start ({folder …, name …, level-db …})")?;
                    let start = VoxStart {
                        folder: self.req_text(&mut s, "folder")?,
                        name: self.req_text(&mut s, "name")?,
                        level_db: self.req_number(&mut s, "level-db")?,
                    };
                    self.finish(s)?;
                    Ok(start)
                })?,
                quiet_db: self.req_number(f, "quiet-db")?,
            })
        })?;
        let gates = self.block(fields, "gates", "the gates", |f| {
            let (key_start, key_count) = self.block(f, "key-channels", "channels ({start …, count …})", |k| {
                Ok((self.req_whole(k, "start")?, self.req_whole(k, "count")?))
            })?;
            Ok(Gates {
                key_start,
                key_count,
                under_hits_db: self.req_number(f, "under-hits-db")?,
                over_floor_db: self.req_number(f, "over-floor-db")?,
                dead_trigger_db: self.req_number(f, "dead-trigger-db")?,
                floor_percentile: self.req_number(f, "floor-percentile")?,
                default_threshold_db: self.req_number(f, "default-threshold-db")?,
                snare: self.fx(self.required(f, "snare")?)?,
                other: self.fx(self.required(f, "other")?)?,
            })
        })?;
        let one_note = self.block(fields, "one-note", "the one-note tracks", |f| {
            Ok(OneNote {
                fader_db: self.req_number(f, "fader-db")?,
                ranges: self.list(self.required(f, "ranges")?, |one| {
                    let mut r = self.fields(one, None, "a range ({piece …, low …, high …, q …, release …})")?;
                    let range = NoteRange {
                        piece: self.req_text(&mut r, "piece")?,
                        low: self.req_number(&mut r, "low")?,
                        high: self.req_number(&mut r, "high")?,
                        q: self.req_text(&mut r, "q")?,
                        release: self.req_text(&mut r, "release")?,
                    };
                    self.finish(r)?;
                    Ok(range)
                })?,
                fundamental: self.block(f, "fundamental", "how a fundamental is found", |g| {
                    Ok(Fundamental {
                        rate: self.req_number(g, "rate")?,
                        window: self.req_whole(g, "window")?,
                        onset_rate: self.req_number(g, "onset-rate")?,
                        hit_under_db: self.req_number(g, "hit-under-db")?,
                        refractory_ms: self.req_number(g, "refractory-ms")?,
                        after_attack_ms: self.req_number(g, "after-attack-ms")?,
                        most_hits: self.req_whole(g, "most-hits")?,
                    })
                })?,
                fx: self.fxs(self.required(f, "fx")?)?,
            })
        })?;
        let hidden = self.block(fields, "hidden", "what's hidden", |f| {
            Ok(Hidden {
                captures: self.req_texts(f, "captures")?,
                buses: self.flag(self.required(f, "buses")?)?,
                after_order: self.req_texts(f, "after-order")?,
            })
        })?;
        let triggers = self.req_texts(fields, "triggers")?;
        let muted_stems = self.req_texts(fields, "muted-stems")?;
        let order = self.block(fields, "order", "the order", |f| {
            Ok(Order {
                first: self.req_texts(f, "first")?,
                instruments: self.req_texts(f, "instruments")?,
                last: self.req_texts(f, "last")?,
                shut: self.req_texts(f, "shut")?,
            })
        })?;
        Ok(Mix {
            separated_record,
            chains,
            drum_shades,
            gain_staging,
            kit_loudness,
            process,
            kit,
            drum_returns,
            returns,
            vox_fx,
            gates,
            one_note,
            hidden,
            triggers,
            muted_stems,
            order,
        })
    }
}

/// The golden template from its file's text.
pub fn from_text(text: &str) -> Result<Golden> {
    let reader = Reader { text };
    let root = styx_tree::parse(text).map_err(|why| {
        let span = match &why {
            styx_tree::BuildError::Parse(_, span) => Some(*span),
            _ => Some(Span {
                start: text.len() as u32,
                end: text.len() as u32,
            }),
        };
        reader.error(span, Problem::Syntax { why: why.to_string() })
    })?;
    let mut fields = reader.fields(&root, None, "a file of fields")?;
    let version = reader.required(&mut fields, "version")?;
    if reader.text(version)? != VERSION.to_string() {
        return Err(reader.error(version.span, Problem::Version { found: shown(version) }));
    }
    let name = reader.req_text(&mut fields, "name")?;
    let metadata = reader.list(reader.required(&mut fields, "metadata")?, |one| reader.field(one))?;
    let groups = reader.list(reader.required(&mut fields, "groups")?, |one| reader.group(one))?;
    let buses = reader.list(reader.required(&mut fields, "buses")?, |one| reader.bus(one))?;
    let mix = reader.block(&mut fields, "mix", "the mix rules", |f| reader.mix(f))?;
    reader.finish(fields)?;
    Ok(Golden {
        name,
        metadata,
        groups,
        buses,
        mix,
    })
}

// ── writing ─────────────────────────────────────────────────────────────

/// A scalar as Styx reads it back: bare where it can be, quoted otherwise.
fn scalar(text: &str) -> String {
    let bare = !text.is_empty()
        && !matches!(text, "true" | "false")
        && !text.starts_with(['@', '<', '-', '/'])
        && text.chars().all(|c| c.is_alphanumeric() || "_.+#&'!?%*:;~^$[]|".contains(c));
    if bare {
        text.to_string()
    } else {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
}

fn list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|item| scalar(item)).collect();
    format!("({})", inner.join(" "))
}

fn colour(value: u32) -> String {
    format!("\"#{value:06x}\"")
}

fn number(value: f64) -> String {
    format!("{value}")
}

struct Writer {
    out: String,
}

impl Writer {
    fn line(&mut self, depth: usize, text: &str) {
        for _ in 0..depth {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn field(&mut self, depth: usize, key: &str, field: &TemplateField) {
        let mut parts = vec![format!("name {}", scalar(&field.name))];
        if !field.patterns.is_empty() {
            parts.push(format!("patterns {}", list(&field.patterns)));
        }
        if !field.exclude.is_empty() {
            parts.push(format!("exclude {}", list(&field.exclude)));
        }
        self.line(depth, &format!("{key}@group{{{}}}", parts.join(", ")));
    }

    fn group(&mut self, depth: usize, group: &Group) {
        self.line(depth, "@group{");
        let d = depth + 1;
        self.line(d, &format!("name {}", scalar(&group.name)));
        if let Some(prefix) = &group.prefix {
            self.line(d, &format!("prefix {}", scalar(prefix)));
        }
        if !group.inherit_prefix {
            self.line(d, "inherit-prefix false");
        }
        let lists = [
            ("blocked-prefixes", &group.blocked_prefixes),
            ("patterns", &group.patterns),
            ("exclude", &group.exclude),
        ];
        for (key, items) in lists {
            if !items.is_empty() {
                self.line(d, &format!("{key} {}", list(items)));
            }
        }
        if group.priority != 0 {
            self.line(d, &format!("priority {}", group.priority));
        }
        let flags = [
            ("requires-parent-match", group.requires_parent_match),
            ("transparent", group.transparent),
            ("metadata-only", group.metadata_only),
            ("nest-secondary-mics", group.nest_secondary_mics),
        ];
        for (key, on) in flags {
            if on {
                self.line(d, &format!("{key} true"));
            }
        }
        if let Some(value) = group.color {
            self.line(d, &format!("color {}", colour(value)));
        }
        for (key, value) in [("icon", &group.icon), ("bus", &group.bus), ("band", &group.band)] {
            if let Some(value) = value {
                self.line(d, &format!("{key} {}", scalar(value)));
            }
        }
        if !group.uses.is_empty() {
            self.line(d, &format!("uses {}", list(&group.uses)));
        }
        if !group.defaults.is_empty() {
            let pairs: Vec<String> = group
                .defaults
                .iter()
                .map(|(field, value)| format!("{{field {}, value {}}}", scalar(field), scalar(value)))
                .collect();
            self.line(d, &format!("defaults ({})", pairs.join(" ")));
        }
        if !group.grouping.is_empty() {
            let pairs: Vec<String> = group
                .grouping
                .iter()
                .map(|(field, strategy)| format!("{{field {}, strategy {}}}", scalar(field), scalar(strategy)))
                .collect();
            self.line(d, &format!("grouping ({})", pairs.join(" ")));
        }
        if !group.descriptors.is_empty() {
            self.line(d, "descriptors (");
            for (field, values) in &group.descriptors {
                self.line(d + 1, "{");
                self.line(d + 2, &format!("field {}", scalar(field)));
                self.line(d + 2, "values (");
                for value in values {
                    let mut parts = vec![format!("name {}", scalar(&value.name))];
                    if !value.patterns.is_empty() {
                        parts.push(format!("patterns {}", list(&value.patterns)));
                    }
                    if !value.exclude.is_empty() {
                        parts.push(format!("exclude {}", list(&value.exclude)));
                    }
                    self.line(d + 3, &format!("{{{}}}", parts.join(", ")));
                }
                self.line(d + 2, ")");
                self.line(d + 1, "}");
            }
            self.line(d, ")");
        }
        if let Some(collection) = &group.collection {
            self.field(d, "collection ", collection);
        }
        if !group.fields.is_empty() {
            self.line(d, "fields (");
            for field in &group.fields {
                self.field(d + 1, "", field);
            }
            self.line(d, ")");
        }
        if !group.groups.is_empty() {
            self.line(d, "groups (");
            for child in &group.groups {
                self.group(d + 1, child);
            }
            self.line(d, ")");
        }
        self.line(depth, "}");
    }

    fn fx(fx: &Fx) -> String {
        let mut parts = vec![format!("effect {}", scalar(&fx.effect))];
        if !fx.on {
            parts.push("on false".into());
        }
        if !fx.set.is_empty() {
            let set: Vec<String> = fx
                .set
                .iter()
                .map(|(name, value)| format!("{} {}", scalar(name), scalar(value)))
                .collect();
            parts.push(format!("set {{{}}}", set.join(", ")));
        }
        if let Some(pattern) = &fx.rest_off {
            parts.push(format!("rest-off {}", scalar(pattern)));
        }
        if !fx.on_for.is_empty() {
            parts.push(format!("on-for {}", list(&fx.on_for)));
        }
        if let Some(why) = &fx.unavailable {
            parts.push(format!("unavailable {}", scalar(why)));
        }
        format!("@fx{{{}}}", parts.join(", "))
    }

    fn fxs(list: &[Fx]) -> String {
        let inner: Vec<String> = list.iter().map(Writer::fx).collect();
        format!("({})", inner.join(" "))
    }

    fn a_return(each: &Return) -> String {
        let mut parts = Vec::new();
        if let Some(piece) = &each.piece {
            parts.push(format!("piece {}", scalar(piece)));
        }
        if let Some(folder) = &each.folder {
            parts.push(format!("folder {}", scalar(folder)));
        }
        parts.push(format!("name {}", scalar(&each.name)));
        if let Some(db) = each.fader_db {
            parts.push(format!("fader-db {}", number(db)));
        }
        if !each.fx.is_empty() {
            parts.push(format!("fx {}", Writer::fxs(&each.fx)));
        }
        format!("@return{{{}}}", parts.join(", "))
    }

    fn returns(&mut self, depth: usize, key: &str, list: &[Return]) {
        self.line(depth, &format!("{key} ("));
        for each in list {
            self.line(depth + 1, &Writer::a_return(each));
        }
        self.line(depth, ")");
    }

    fn numbers(pairs: &[(String, f64)]) -> String {
        let inner: Vec<String> = pairs
            .iter()
            .map(|(name, value)| format!("{} {}", scalar(name), number(*value)))
            .collect();
        format!("{{{}}}", inner.join(", "))
    }

    fn bank(&mut self, depth: usize, key: &str, bank: &Bank) {
        self.line(depth, &format!("{key} {{"));
        self.line(depth + 1, &format!("folder {}", scalar(&bank.folder)));
        self.returns(depth + 1, "returns", &bank.returns);
        self.line(depth, "}");
    }

    fn mix(&mut self, mix: &Mix) {
        self.line(0, "mix {");
        let d = 1;
        let s = &mix.separated_record;
        self.line(
            d,
            &format!("separated-record {{stems {}, at-least {}}}", list(&s.stems), s.at_least),
        );
        let c = &mix.chains;
        self.line(d, "chains {");
        self.line(d + 1, &format!("tone {}", Writer::fxs(&c.tone)));
        self.line(d + 1, &format!("mic {}", Writer::fx(&c.mic)));
        self.line(d + 1, &format!("bus {}", Writer::fxs(&c.bus)));
        self.line(d + 1, &format!("not-groups {}", list(&c.not_groups)));
        self.line(d + 1, &format!("referenced {}", list(&c.referenced)));
        self.line(d, "}");
        self.line(d, &format!("drum-shades {}", Writer::numbers(&mix.drum_shades)));
        let g = &mix.gain_staging;
        self.line(d, "gain-staging {");
        self.line(d + 1, &format!("block {}", g.block));
        self.line(d + 1, &format!("window-ms {}", number(g.window_ms)));
        self.line(d + 1, &format!("hit-range-db {}", number(g.hit_range_db)));
        self.line(d + 1, &format!("percentile {}", number(g.percentile)));
        self.line(d + 1, &format!("most-db {}", number(g.most_db)));
        self.line(d + 1, &format!("targets {}", Writer::numbers(&g.targets)));
        self.line(d + 1, &format!("tom-spread {}", number(g.tom_spread)));
        self.line(d, "}");
        let k = &mix.kit_loudness;
        self.line(
            d,
            &format!(
                "kit-loudness {{lufs {}, window-steps {}, step-ms {}, most-db {}}}",
                number(k.lufs),
                k.window_steps,
                number(k.step_ms),
                number(k.most_db)
            ),
        );
        let p = &mix.process;
        self.line(d, "process {");
        self.line(d + 1, &format!("folder {}", scalar(&p.folder)));
        self.bank(d + 1, "compress", &p.compress);
        self.line(d + 1, "fx {");
        self.line(d + 2, &format!("folder {}", scalar(&p.fx.folder)));
        self.returns(d + 2, "returns", &p.fx.returns);
        self.bank(d + 2, "verb", &p.fx.verb);
        self.line(d + 1, "}");
        self.line(d, "}");
        let kit = &mix.kit;
        self.line(d, "kit {");
        self.line(d + 1, &format!("sum {}", scalar(&kit.sum)));
        self.line(d + 1, &format!("sample {}", scalar(&kit.sample)));
        self.line(d + 1, "pieces (");
        for piece in &kit.pieces {
            let o = &piece.one_note;
            self.line(
                d + 2,
                &format!(
                    "@piece{{name {}, one-note {{name {}, beside-sum {}, fed-by {}}}, verb {}}}",
                    scalar(&piece.name),
                    scalar(&o.name),
                    o.beside_sum,
                    scalar(&o.fed_by),
                    list(&piece.verb)
                ),
            );
        }
        self.line(d + 1, ")");
        let t = &kit.toms;
        self.line(
            d + 1,
            &format!(
                "toms {{count {}, folder {}, mic {}, trigger {}, sample {}, one-note {}, verb {}}}",
                t.count,
                scalar(&t.folder),
                scalar(&t.mic),
                scalar(&t.trigger),
                scalar(&t.sample),
                scalar(&t.one_note),
                list(&t.verb)
            ),
        );
        self.line(d, "}");
        self.returns(d, "drum-returns", &mix.drum_returns);
        self.returns(d, "returns", &mix.returns);
        let v = &mix.vox_fx;
        self.line(d, "vox-fx {");
        self.line(d + 1, &format!("folder {}", scalar(&v.folder)));
        self.line(d + 1, "banks (");
        for bank in &v.banks {
            let folder = bank.folder.as_ref().map(|f| format!("folder {}, ", scalar(f))).unwrap_or_default();
            self.line(d + 2, &format!("{{{folder}returns {}}}", list(&bank.returns)));
        }
        self.line(d + 1, ")");
        self.line(d + 1, "start (");
        for start in &v.start {
            self.line(
                d + 2,
                &format!(
                    "{{folder {}, name {}, level-db {}}}",
                    scalar(&start.folder),
                    scalar(&start.name),
                    number(start.level_db)
                ),
            );
        }
        self.line(d + 1, ")");
        self.line(d + 1, &format!("quiet-db {}", number(v.quiet_db)));
        self.line(d, "}");
        let g = &mix.gates;
        self.line(d, "gates {");
        self.line(d + 1, &format!("key-channels {{start {}, count {}}}", g.key_start, g.key_count));
        for (key, value) in [
            ("under-hits-db", g.under_hits_db),
            ("over-floor-db", g.over_floor_db),
            ("dead-trigger-db", g.dead_trigger_db),
            ("floor-percentile", g.floor_percentile),
            ("default-threshold-db", g.default_threshold_db),
        ] {
            self.line(d + 1, &format!("{key} {}", number(value)));
        }
        self.line(d + 1, &format!("snare {}", Writer::fx(&g.snare)));
        self.line(d + 1, &format!("other {}", Writer::fx(&g.other)));
        self.line(d, "}");
        let o = &mix.one_note;
        self.line(d, "one-note {");
        self.line(d + 1, &format!("fader-db {}", number(o.fader_db)));
        self.line(d + 1, "ranges (");
        for r in &o.ranges {
            self.line(
                d + 2,
                &format!(
                    "{{piece {}, low {}, high {}, q {}, release {}}}",
                    scalar(&r.piece),
                    number(r.low),
                    number(r.high),
                    scalar(&r.q),
                    scalar(&r.release)
                ),
            );
        }
        self.line(d + 1, ")");
        let f = &o.fundamental;
        self.line(
            d + 1,
            &format!(
                "fundamental {{rate {}, window {}, onset-rate {}, hit-under-db {}, refractory-ms {}, after-attack-ms {}, most-hits {}}}",
                number(f.rate),
                f.window,
                number(f.onset_rate),
                number(f.hit_under_db),
                number(f.refractory_ms),
                number(f.after_attack_ms),
                f.most_hits
            ),
        );
        self.line(d + 1, "fx (");
        for fx in &o.fx {
            self.line(d + 2, &Writer::fx(fx));
        }
        self.line(d + 1, ")");
        self.line(d, "}");
        let h = &mix.hidden;
        self.line(
            d,
            &format!(
                "hidden {{captures {}, buses {}, after-order {}}}",
                list(&h.captures),
                h.buses,
                list(&h.after_order)
            ),
        );
        self.line(d, &format!("triggers {}", list(&mix.triggers)));
        self.line(d, &format!("muted-stems {}", list(&mix.muted_stems)));
        let order = &mix.order;
        self.line(d, "order {");
        self.line(d + 1, &format!("first {}", list(&order.first)));
        self.line(d + 1, &format!("instruments {}", list(&order.instruments)));
        self.line(d + 1, &format!("last {}", list(&order.last)));
        self.line(d + 1, &format!("shut {}", list(&order.shut)));
        self.line(d, "}");
        self.line(0, "}");
    }
}

/// The text of `golden`, which [`from_text`] reads back as it is.
pub fn to_text(golden: &Golden) -> String {
    let mut w = Writer { out: String::new() };
    w.line(0, &format!("version {VERSION}"));
    w.line(0, &format!("name {}", scalar(&golden.name)));
    w.line(0, "metadata (");
    for field in &golden.metadata {
        w.field(1, "", field);
    }
    w.line(0, ")");
    w.line(0, "groups (");
    for group in &golden.groups {
        w.group(1, group);
    }
    w.line(0, ")");
    w.line(0, "buses (");
    for bus in &golden.buses {
        let mut parts = vec![format!("name {}", scalar(&bus.name))];
        if let Some(parent) = &bus.parent {
            parts.push(format!("parent {}", scalar(parent)));
        }
        if !bus.sources.is_empty() {
            parts.push(format!("sources {}", list(&bus.sources)));
        }
        if !bus.aliases.is_empty() {
            parts.push(format!("aliases {}", list(&bus.aliases)));
        }
        if let Some(value) = bus.color {
            parts.push(format!("color {}", colour(value)));
        }
        w.line(1, &format!("{{{}}}", parts.join(", ")));
    }
    w.line(0, ")");
    w.mix(&golden.mix);
    w.out
}

/// Settings and descriptors are kept in their file order; a map of them by
/// name, for reading.
pub fn settings(fx: &Fx) -> BTreeMap<&str, &str> {
    fx.set.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect()
}
