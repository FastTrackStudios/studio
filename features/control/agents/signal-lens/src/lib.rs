//! The Signal lens: what an agent needs to program a song's patch changes
//! through Studio's actions, and to check them against the song's chart.
//!
//! It is a [`Surface`] of its own over the action surface (`inner`), the way
//! `lighting-lens` is for lights. Every read is worked out from
//! `read.get_project`; every write is made of the table's own actions
//! (`item.*`, `effects.*`), so undo, refusals and the window see what a
//! press would. A patch change is an item of the `patch` kind on the track
//! whose Signal fx holds the rig (`patch-change`): from its place, play that
//! sound by name, until the next (docs/signal/mcp.md).
//!
//! - `signal.song`: the sections in bars, beats and seconds, where the
//!   song is, and for each rig the patch now, the patch next and what each
//!   section opens on.
//! - `signal.rigs`: the tracks holding a rig: its stacks, patches and
//!   blocks, which plays first and, when the engine says, which plays live.
//! - `signal.set_rig`: a rig put on a track, from stacks and patches by name.
//! - `signal.changes`: every patch change, each at its bar, beat and section.
//! - `signal.change`: a patch change at a section (and its nth), a bar and
//!   beat or seconds, answered with what was there; `signal.clear` takes
//!   one away.
//! - `signal.check`: the changes against the chart and the rig.

use std::sync::Arc;

use architect_surface::{Class, Effect, Fault, Op, Retry, Surface, Value};
use effect_chains::Owner;
use patch_change::{KIND, PatchChange, resolve_in_profile, sounds_in_profile};
use project::ProjectState;
use serde_json::json;
use signal_performance::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};
use song_place::{NEAR, described, project_with_sections, section_at, start_of};
use track::TrackId;

/// The lens over `inner`, the action surface.
pub struct Lens {
    inner: Arc<dyn Surface>,
    ops: Vec<Op>,
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn at_schema() -> Value {
    json!({
        "description": "Where: {\"section\": \"Chorus\", \"nth\": 2} (the 2nd Chorus's start; nth defaults to 1), {\"bar\": 33, \"beat\": 1} or {\"seconds\": 30.5}.",
        "type": "object",
        "properties": { "section": { "type": "string" }, "nth": { "type": "integer", "minimum": 1 }, "bar": { "type": "integer", "minimum": 1 }, "beat": { "type": "number", "minimum": 1 }, "seconds": { "type": "number", "minimum": 0 } },
    })
}

/// A track's rig: the Signal fx whose state is a profile.
struct Rig {
    track: TrackId,
    name: String,
    block: String,
    profile: Profile,
}

fn rigs(project: &ProjectState) -> Vec<Rig> {
    project
        .tracks
        .all()
        .iter()
        .filter_map(|track| {
            let chain = project.effects.chain(Owner::Track(track.id))?;
            chain.lanes.iter().flat_map(|lane| &lane.blocks).find_map(|block| {
                let own = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == "rig");
                let profile: Profile = own.then(|| serde_json::from_str(block.state.as_deref()?).ok()).flatten()?;
                profile.validate().ok()?;
                Some(Rig {
                    track: track.id,
                    name: track.name.clone(),
                    block: block.id.clone(),
                    profile,
                })
            })
        })
        .collect()
}

/// A track's patch changes in time order: the item and what it asks for.
fn changes_on(project: &ProjectState, track: TrackId) -> Vec<(&item::Item, PatchChange)> {
    let mut changes: Vec<_> = project
        .items
        .on(track)
        .filter(|item| item.kind == KIND)
        .filter_map(|item| Some((item, PatchChange::from_data(&item.data)?)))
        .collect();
    changes.sort_by(|a, b| a.0.position.total_cmp(&b.0.position));
    changes
}

/// What a rig plays at `at` seconds: the last change at or before it that
/// resolves (muted ones and ones with no such sound play nothing), else the
/// profile's own first patch. `(its name, its id, since when, the next change)`.
fn playing_at(rig: &Rig, changes: &[(&item::Item, PatchChange)], at: f64) -> (String, String, Option<f64>, Option<(f64, String)>) {
    let heard = |(item, change): &&(&item::Item, PatchChange)| !item.muted && resolve_in_profile(&rig.profile, &change.sound).is_some();
    let live: Vec<&(&item::Item, PatchChange)> = changes.iter().filter(heard).collect();
    let before = live.iter().rfind(|(item, _)| item.position <= at + NEAR);
    let next = live
        .iter()
        .find(|(item, _)| item.position > at + NEAR)
        .map(|(item, change)| (item.position, change.sound.clone()));
    match before {
        Some((item, change)) => {
            let (_, name, _) = resolve_in_profile(&rig.profile, &change.sound).expect("filtered to the ones that resolve");
            (name, change.sound.clone(), Some(item.position), next)
        }
        None => {
            let id = rig.profile.playing_id();
            let name = resolve_in_profile(&rig.profile, &id).map_or_else(|| id.clone(), |(_, name, _)| name);
            (name, id, None, next)
        }
    }
}

fn slug(name: &str) -> String {
    let slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    slug.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
}

impl Lens {
    #[must_use]
    pub fn new(inner: Arc<dyn Surface>) -> Lens {
        let track =
            json!({ "description": "The track holding the rig (signal.rigs lists them); none when there's one.", "type": "integer" });
        let change = json!({ "type": "object", "properties": { "track": track, "at": at_schema(), "sound": { "type": "string", "description": "The patch to play from there, by its name (or `stack/patch` id): signal.rigs lists them." } }, "required": ["at", "sound"], "additionalProperties": false });
        let block = json!({ "type": "object", "properties": { "kind": { "type": "string", "description": "One of Signal's own: reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler." }, "name": { "type": "string" }, "params": { "type": "object", "additionalProperties": { "type": "number" } } }, "required": ["kind"], "additionalProperties": false });
        let ops = vec![
            Op::new(
                "signal.song",
                Effect::Reads,
                "The song a rig plays against: its sections (from its regions, else its chart) each in seconds, bars and beats, with the patch every rig opens it on; where the song is now (`at`, else the transport's) and, for each rig, the patch playing there, since when and the patch next. Read this first.",
                object(json!({ "at": at_schema() }), &[]),
            ),
            Op::new(
                "signal.rigs",
                Effect::Reads,
                "The rigs: each track whose Signal fx holds a profile, with its stacks, their patches (name, id, blocks) and the patch it opens on; and, when the engine runs it, the patch playing live.",
                object(json!({}), &[]),
            ),
            Op::new(
                "signal.set_rig",
                Effect::Changes,
                "Put a rig on a track: a profile of stacks (a sound family on a footswitch) each with its patches (a chain of blocks by kind), made as the Signal fx the engine plays. A rig already there is replaced whole. Patches are asked for by their names in patch changes, so give each its own.",
                object(
                    json!({
                        "track": { "type": "integer", "description": "The track the rig plays on; none: a new track named after the rig. The track is made a live instrument track (input `input`, armed, monitored, writing nothing), as the engine's own rigs are." },
                        "input": { "type": "integer", "minimum": 0, "description": "The sound card input the instrument is on (from 0; 0 when not given)." },
                        "name": { "type": "string" },
                        "stacks": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "colour": { "type": "string", "description": "#rrggbb" }, "patches": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "blocks": { "type": "array", "items": block } }, "required": ["name"], "additionalProperties": false } } }, "required": ["name", "patches"], "additionalProperties": false } },
                        "opens_on": { "type": "string", "description": "The patch (name) it plays before the first change; none: the first." },
                    }),
                    &["name", "stacks"],
                ),
            ),
            Op::new(
                "signal.changes",
                Effect::Reads,
                "Every patch change of every rig, in time order: its item, where (seconds, bar, beat, section and its nth), the sound it asks for, whether the rig has it, and whether it is muted.",
                object(json!({}), &[]),
            ),
            Op::new(
                "signal.change",
                Effect::Changes,
                "Make the rig play a patch from a place on: at a section's start (`at: {section, nth}`), a bar and beat or seconds, it holds until the next change. A change already there is changed; answers each with what was there. Refused, naming the patches the rig has, when it has none of that name. `changes` makes many as one undo step. The song plays it by itself, in step with the transport.",
                json!({ "type": "object", "properties": { "track": track, "at": at_schema(), "sound": { "type": "string" }, "changes": { "type": "array", "items": change, "description": "Many changes, each as above." } }, "additionalProperties": false }),
            ),
            Op::new(
                "signal.clear",
                Effect::Destroys,
                "Take away the patch change that starts at a place (the rig then plays what the one before asked for).",
                object(json!({ "track": track, "at": at_schema() }), &["at"]),
            ),
            Op::new(
                "signal.check",
                Effect::Reads,
                "The patch changes checked against the rig and the chart: sounds the rig lacks, changes that start off a bar line or in no section, two at one place, a change that changes nothing, muted ones, sections the chart has that the session lacks (or of another length), and for each rig what every section plays.",
                object(json!({}), &[]),
            ),
        ];
        Lens { inner, ops }
    }

    fn op(&self, name: &str) -> Result<&Op, Fault> {
        self.ops
            .iter()
            .find(|op| op.name == name)
            .ok_or_else(|| Fault::new(Class::NotFound, format!("there's no operation {name}")))
    }

    fn project(&self) -> Result<(ProjectState, &'static str), Fault> {
        project_with_sections(&*self.inner)
    }

    /// `work` as one undo step, unless a step is open already (a batch's).
    fn grouped(&self, label: &str, work: impl FnOnce(&Lens) -> Result<Value, Fault>) -> Result<Value, Fault> {
        let opened = self.inner.begin_group(label).is_ok();
        let done = work(self);
        if opened {
            self.inner.end_group(label, done.is_ok())?;
        }
        done
    }

    /// The rig on `track`, or the only one there is.
    fn rig_of<'p>(&self, rigs: &'p [Rig], track: Option<u64>, op: &str) -> Result<&'p Rig, Fault> {
        let listed = || {
            rigs.iter()
                .map(|rig| format!("{} ({})", rig.track.0, rig.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (track, rigs) {
            (_, []) => Err(
                Fault::new(Class::NotFound, "no track holds a rig yet: signal.set_rig puts one on a track")
                    .with_see(["signal.rigs"])
                    .with_retry(Retry::AfterReading),
            ),
            (Some(track), _) => rigs.iter().find(|rig| rig.track.0 == track).ok_or_else(|| {
                Fault::new(
                    Class::NotFound,
                    format!("track {track} holds no rig; the rigs are on: {}", listed()),
                )
                .with_see(["signal.rigs"])
                .with_retry(Retry::AfterReading)
            }),
            (None, [one]) => Ok(one),
            (None, _) => Err(Fault::bad_arguments(op, format!("`track` is the rig's track: {}", listed()))),
        }
    }

    /// The patch playing live in each rig, when the engine says.
    fn live(&self) -> Value {
        self.inner.call("read.get_rigs", json!({})).unwrap_or(Value::Null)
    }

    fn position(&self) -> f64 {
        let transport = self.inner.call("read.get_transport", json!({})).unwrap_or(Value::Null);
        let rate = transport["rate"].as_f64().filter(|rate| *rate > 0.0).unwrap_or(48_000.0);
        transport["anchor"].as_f64().unwrap_or(0.0) / rate
    }

    fn song(&self, args: &Value) -> Result<Value, Fault> {
        let (project, from) = self.project()?;
        let tempo = &project.tempo;
        let rigs = rigs(&project);
        let at = if args["at"].is_object() {
            start_of(&project, &args["at"], "signal.song")?
        } else {
            self.position()
        };
        let live = self.live();
        let sections: Vec<Value> = project
            .marks
            .regions()
            .iter()
            .map(|region| {
                let opens: Vec<Value> = rigs.iter().map(|rig| json!({ "track": rig.track.0, "sound": playing_at(rig, &changes_on(&project, rig.track), region.start).0 })).collect();
                json!({ "name": region.name, "start": described(&project, region.start), "end": song_place::place_of(tempo, region.end), "opens_on": opens })
            })
            .collect();
        let now: Vec<Value> = rigs
            .iter()
            .map(|rig| {
                let (name, id, since, next) = playing_at(rig, &changes_on(&project, rig.track), at);
                let live = live["rigs"]
                    .as_array()
                    .and_then(|all| all.iter().find(|one| one["track"] == json!(rig.track.0)))
                    .map(|one| one["playing"].clone());
                json!({
                    "track": rig.track.0, "name": rig.name, "sound": name, "id": id,
                    "since": since.map(|at| described(&project, at)),
                    "next": next.map(|(at, sound)| json!({ "at": described(&project, at), "sound": sound })),
                    "live": live,
                })
            })
            .collect();
        let end = project.marks.regions().iter().map(|region| region.end).fold(0.0, f64::max);
        Ok(json!({
            "sections_from": from,
            "tempo": { "bpm": tempo.bpm, "signature": tempo.signature },
            "length": song_place::place_of(tempo, end),
            "now": described(&project, at),
            "sections": sections,
            "rigs": now,
        }))
    }

    fn rigs_read(&self) -> Result<Value, Fault> {
        let (project, _) = self.project()?;
        let live = self.live();
        let rigs: Vec<Value> = rigs(&project)
            .iter()
            .map(|rig| {
                let place = |id: &str| sounds_in_profile(&rig.profile).iter().find(|(name, _, _)| name == id).map(|(_, place, _)| *place);
                let stacks: Vec<Value> = rig
                    .profile
                    .stacks
                    .iter()
                    .map(|stack| {
                        let patches: Vec<Value> = stack
                            .patches
                            .iter()
                            .map(|patch| {
                                let blocks: Vec<Value> = patch.chain.lanes.iter().flat_map(|lane| &lane.blocks).map(|block| json!({ "id": block.id, "kind": block.kind, "name": block.name, "bypass": block.bypass })).collect();
                                json!({ "name": patch.name, "id": signal_performance::patch_id(&stack.id.0, &patch.id.0), "place": place(&patch.name), "blocks": blocks })
                            })
                            .collect();
                        json!({ "name": stack.name, "id": stack.id.0, "colour": stack.colour, "patches": patches })
                    })
                    .collect();
                let playing = live["rigs"].as_array().and_then(|all| all.iter().find(|one| one["track"] == json!(rig.track.0))).map(|one| one["playing"].clone());
                json!({ "track": rig.track.0, "name": rig.name, "block": rig.block, "profile": rig.profile.name, "opens_on": rig.profile.playing_id(), "live": playing, "stacks": stacks })
            })
            .collect();
        Ok(json!({ "rigs": rigs }))
    }

    fn set_rig(&self, args: &Value) -> Result<Value, Fault> {
        let (project, _) = self.project()?;
        let name = args["name"].as_str().unwrap_or("Rig");
        let made_track = args["track"].is_null();
        let track = match args["track"].as_u64() {
            Some(track) => track,
            None => project.tracks.all().iter().map(|each| each.id.0).max().unwrap_or(0) + 1,
        };
        if !made_track && !project.tracks.all().iter().any(|each| each.id.0 == track) {
            return Err(Fault::new(Class::NotFound, format!("there's no track {track}"))
                .with_see(["read.get_project"])
                .with_retry(Retry::AfterReading));
        }
        let track_id = TrackId(track);
        let mut stacks = Vec::new();
        for stack in args["stacks"].as_array().cloned().unwrap_or_default() {
            let stack_name = stack["name"].as_str().unwrap_or("Stack");
            let mut patches = Vec::new();
            for patch in stack["patches"].as_array().cloned().unwrap_or_default() {
                let patch_name = patch["name"].as_str().unwrap_or("Patch");
                let blocks = patch["blocks"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .map(|(n, block)| {
                        let kind = block["kind"].as_str().unwrap_or("eq");
                        let mut made = signal::Block::signal(format!("{}-{}", slug(kind), n + 1), kind);
                        made.name = block["name"].as_str().unwrap_or_default().to_owned();
                        for (key, value) in block["params"].as_object().into_iter().flatten() {
                            made.params.insert(key.clone(), value.as_f64().unwrap_or(0.0));
                        }
                        made
                    })
                    .collect();
                patches.push(Patch {
                    modules: Default::default(),
                    variations: Default::default(),
                    id: PatchId(slug(patch_name)),
                    name: patch_name.to_owned(),
                    chain: signal::Chain::serial(patch_name, blocks),
                });
            }
            stacks.push(Stack {
                id: StackId(slug(stack_name)),
                name: stack_name.to_owned(),
                colour: stack["colour"].as_str().unwrap_or("#3b82f6").to_owned(),
                patches,
                playing_patch: 0,
            });
        }
        let opens = args["opens_on"].as_str();
        let first = opens
            .and_then(|wanted| {
                stacks.iter().find_map(|stack| {
                    stack
                        .patches
                        .iter()
                        .find(|patch| patch.name == wanted)
                        .map(|patch| (stack.id.clone(), patch.id.clone()))
                })
            })
            .or_else(|| {
                stacks
                    .first()
                    .and_then(|stack| Some((stack.id.clone(), stack.patches.first()?.id.clone())))
            })
            .ok_or_else(|| {
                Fault::bad_arguments(
                    "signal.set_rig",
                    "a rig has at least one stack with one patch, and `opens_on` names one of them",
                )
            })?;
        let on = |n: usize| stacks.get(n).map_or(Switch::Empty, |stack| Switch::Stack(stack.id.clone()));
        let profile = Profile {
            name: name.to_owned(),
            switches: SwitchBank {
                main: std::array::from_fn(on),
                hold: std::array::from_fn(|_| Switch::Empty),
            },
            playing: Playing {
                stack: first.0,
                patch: first.1,
            },
            stacks,
            tempo_bpm: 0.0,
            // None: the grid draws the guitar rig's.
            layout: Vec::new(),
        };
        profile
            .validate()
            .map_err(|why| Fault::bad_arguments("signal.set_rig", format!("the rig isn't valid: {why}")))?;
        let state = serde_json::to_string(&profile).map_err(|why| Fault::new(Class::Failed, why.to_string()))?;
        let owner = json!({ "track": track_id.0 });
        let existing = rigs(&project).into_iter().find(|rig| rig.track == track_id);
        self.grouped("Signal: set the rig", |lens| {
            if made_track {
                lens.inner.call("track.add_track", json!({ "track": { "id": track, "name": name } }))?;
            }
            // A live instrument track, as the engine's own rigs are: its input heard, nothing recorded.
            let input = args["input"].as_u64().unwrap_or(0);
            lens.inner.call("mixer.set_input", json!({ "id": track, "input": { "audio": { "channel": input } } }))?;
            lens.inner.call("mixer.set_record", json!({ "id": track, "record": "monitor_only" }))?;
            lens.inner.call("mixer.set_record_arm", json!({ "id": track, "armed": true }))?;
            lens.inner.call("mixer.set_monitoring", json!({ "id": track, "monitoring": "on" }))?;
            match &existing {
                Some(rig) => lens.inner.call("effects.set_block_state", json!({ "owner": owner, "layer": "Main", "block": rig.block, "state": state }))?,
                None => {
                    let used = project.effects.chains().iter().flat_map(|owned| owned.chain.lanes.iter().flat_map(|lane| lane.blocks.iter().filter_map(|block| block.id.parse::<u64>().ok()))).max().unwrap_or(0);
                    let block = json!({ "id": (used + 1).to_string(), "kind": { "signal": "signal" }, "name": name, "state": state });
                    lens.inner.call("effects.add_block", json!({ "owner": owner, "layer": "Main", "block": block }))?
                }
            };
            Ok(json!({ "track": track, "rig": name, "replaced": existing.is_some(), "patches": sounds_in_profile(&profile).iter().map(|(sound, _, _)| sound).collect::<Vec<_>>() }))
        })
    }

    fn changes_read(&self) -> Result<Value, Fault> {
        let (project, _) = self.project()?;
        let rigs: Vec<Value> = rigs(&project)
            .iter()
            .map(|rig| {
                let changes: Vec<Value> = changes_on(&project, rig.track)
                    .iter()
                    .map(|(item, change)| json!({ "item": item.id.0, "at": described(&project, item.position), "sound": change.sound, "resolves": resolve_in_profile(&rig.profile, &change.sound).is_some(), "muted": item.muted, "length": song_place::round(item.length) }))
                    .collect();
                json!({ "track": rig.track.0, "name": rig.name, "opens_on": rig.profile.playing_id(), "changes": changes })
            })
            .collect();
        Ok(json!({ "rigs": rigs }))
    }

    fn change(&self, args: &Value) -> Result<Value, Fault> {
        let many = match args.get("changes") {
            Some(Value::Array(many)) if !many.is_empty() => Some(many.clone()),
            Some(_) => {
                return Err(Fault::bad_arguments(
                    "signal.change",
                    "`changes` is a list of changes (each as one takes: track, at, sound)",
                ));
            }
            None => None,
        };
        let list = many.clone().unwrap_or_else(|| vec![args.clone()]);
        let mut made = Vec::new();
        for (n, one) in list.iter().enumerate() {
            let one = if one["track"].is_null() && !args["track"].is_null() {
                let mut one = one.clone();
                one["track"] = args["track"].clone();
                one
            } else {
                one.clone()
            };
            made.push(self.change_one(&one).map_err(|mut fault| {
                if many.is_some() {
                    fault.message = format!("change {n}: {}", fault.message);
                }
                fault
            })?);
        }
        Ok(if many.is_some() {
            json!({ "changed": made })
        } else {
            made.remove(0)
        })
    }

    fn change_one(&self, args: &Value) -> Result<Value, Fault> {
        let (project, _) = self.project()?;
        let all = rigs(&project);
        let rig = self.rig_of(&all, args["track"].as_u64(), "signal.change")?;
        let sound = args["sound"]
            .as_str()
            .ok_or_else(|| Fault::bad_arguments("signal.change", "`sound` is the patch's name (signal.rigs lists them)"))?;
        let Some((_, name, _)) = resolve_in_profile(&rig.profile, sound) else {
            let have: Vec<String> = sounds_in_profile(&rig.profile).into_iter().map(|(name, _, _)| name).collect();
            return Err(Fault::new(
                Class::NotFound,
                format!(
                    "the rig on track {} has no patch {sound}; its patches are: {}",
                    rig.track.0,
                    have.join(", ")
                ),
            )
            .with_see(["signal.rigs"])
            .with_retry(Retry::AfterReading));
        };
        let start = start_of(&project, &args["at"], "signal.change")?;
        // A start read back as a section's (to three places) is the section's.
        let start = project
            .marks
            .regions()
            .iter()
            .map(|region| region.start)
            .find(|edge| (edge - start).abs() <= 0.0015)
            .unwrap_or(start);
        let end = match (args["at"]["section"].is_string(), section_at(&project, start)) {
            (_, Some((_, _, _, end))) => end,
            _ => start + 4.0,
        };
        let length = (end - start).max(0.25);
        let there = changes_on(&project, rig.track)
            .into_iter()
            .find(|(item, _)| (item.position - start).abs() <= NEAR);
        let data = PatchChange::of(&name).to_data();
        let (id, was) = match there {
            Some((item, was)) => {
                self.inner.call("item.set_item_data", json!({ "id": item.id.0, "data": data }))?;
                (item.id.0, Some(was.sound))
            }
            None => {
                let id = project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1;
                let item = PatchChange::of(&name).item(item::ItemId(id), rig.track, start, length);
                self.inner.call("item.add_item", json!({ "item": item }))?;
                (id, None)
            }
        };
        Ok(json!({ "track": rig.track.0, "item": id, "at": described(&project, start), "sound": name, "was": was }))
    }

    fn clear(&self, args: &Value) -> Result<Value, Fault> {
        let (project, _) = self.project()?;
        let all = rigs(&project);
        let rig = self.rig_of(&all, args["track"].as_u64(), "signal.clear")?;
        let start = start_of(&project, &args["at"], "signal.clear")?;
        let there: Vec<_> = changes_on(&project, rig.track)
            .into_iter()
            .filter(|(item, _)| (item.position - start).abs() <= 0.0015)
            .collect();
        if there.is_empty() {
            return Err(Fault::new(Class::NotFound, "no patch change starts there")
                .with_see(["signal.changes"])
                .with_retry(Retry::AfterReading));
        }
        let mut removed = Vec::new();
        for (item, change) in there {
            self.inner.call("item.remove_item", json!({ "id": item.id.0 }))?;
            removed.push(json!({ "item": item.id.0, "sound": change.sound }));
        }
        Ok(json!({ "removed": removed }))
    }

    fn check(&self) -> Result<Value, Fault> {
        let (project, from) = self.project()?;
        let tempo = &project.tempo;
        let mut findings: Vec<Value> = Vec::new();
        let mut note = |level: &str, kind: &str, message: String, at: Option<f64>| {
            findings.push(json!({ "level": level, "kind": kind, "message": message, "at": at.map(|at| described(&project, at)) }))
        };
        let regions = project.marks.regions();
        let end = regions.iter().map(|region| region.end).fold(0.0, f64::max);
        // The chart's sections against the session's.
        let chart = self.inner.call("read.get_chart", json!({})).unwrap_or(Value::Null);
        let count_in = chart["count_in"].as_i64().unwrap_or(0);
        for section in chart["sections"].as_array().into_iter().flatten() {
            let (name, bars) = (section["name"].as_str().unwrap_or(""), section["bars"].as_i64().unwrap_or(0));
            let wanted = name.trim().to_lowercase();
            match regions.iter().find(|region| region.name.trim().to_lowercase() == wanted) {
                None if from != "chart" => note(
                    "warn",
                    "chart_section_missing",
                    format!("the chart has a section {name} the session has no region for"),
                    None,
                ),
                Some(region) if from == "regions" => {
                    let there = i64::from(
                        song_place::place_of(tempo, region.end)["bar"].as_i64().unwrap_or(0) as i32
                            - song_place::place_of(tempo, region.start)["bar"].as_i64().unwrap_or(0) as i32,
                    );
                    if there != bars && bars > 0 {
                        note(
                            "warn",
                            "section_length",
                            format!("the chart says {name} is {bars} bars; the session's region is {there} (count-in {count_in})"),
                            Some(region.start),
                        );
                    }
                }
                _ => {}
            }
        }
        let all = rigs(&project);
        if all.is_empty() {
            note("info", "no_rig", "no track holds a rig".to_owned(), None);
        }
        let mut plays = Vec::new();
        for rig in &all {
            let changes = changes_on(&project, rig.track);
            for (item, change) in &changes {
                let place = song_place::place_of(tempo, item.position);
                let label = format!(
                    "{} on track {} at bar {} beat {}",
                    change.sound, rig.track.0, place["bar"], place["beat"]
                );
                if resolve_in_profile(&rig.profile, &change.sound).is_none() {
                    note(
                        "error",
                        "unknown_sound",
                        format!("{label}: the rig has no such patch, so it plays nothing"),
                        Some(item.position),
                    );
                }
                if item.muted {
                    note("warn", "muted", format!("{label} is muted"), Some(item.position));
                }
                if item.position < -NEAR || item.position > end + NEAR && end > 0.0 {
                    note(
                        "error",
                        "outside_song",
                        format!("{label} is outside the song (0 to {} s)", song_place::round(end)),
                        Some(item.position),
                    );
                }
                let starts_a_section = regions.iter().any(|region| (region.start - item.position).abs() <= 0.0015);
                let on_a_bar = (place["beat"].as_f64().unwrap_or(1.0) - 1.0).abs() < 1e-6;
                if !starts_a_section && !on_a_bar {
                    note(
                        "warn",
                        "off_the_bar_line",
                        format!("{label}: not on a bar line, which a change on a footswitch is not meant to be"),
                        Some(item.position),
                    );
                } else if !starts_a_section && !regions.is_empty() {
                    note(
                        "info",
                        "mid_section",
                        format!(
                            "{label}: inside {}",
                            section_at(&project, item.position)
                                .map_or("no section".to_owned(), |(name, nth, _, _)| format!("{name} {nth}"))
                        ),
                        Some(item.position),
                    );
                }
            }
            for pair in changes.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                if (b.0.position - a.0.position).abs() <= NEAR {
                    note(
                        "error",
                        "two_at_one_place",
                        format!(
                            "two changes on track {} at {} s: {} and {}",
                            rig.track.0,
                            song_place::round(a.0.position),
                            a.1.sound,
                            b.1.sound
                        ),
                        Some(a.0.position),
                    );
                } else if resolve_in_profile(&rig.profile, &a.1.sound).map(|r| r.0)
                    == resolve_in_profile(&rig.profile, &b.1.sound).map(|r| r.0)
                {
                    note(
                        "info",
                        "changes_nothing",
                        format!(
                            "{} at {} s asks for what already plays ({})",
                            b.1.sound,
                            song_place::round(b.0.position),
                            a.1.sound
                        ),
                        Some(b.0.position),
                    );
                }
            }
            let per_section: Vec<Value> = regions
                .iter()
                .map(|region| {
                    let starts = changes.iter().any(|(item, _)| (item.position - region.start).abs() <= 0.0015 || (item.position > region.start && item.position < region.end));
                    json!({ "section": region.name, "starts": described(&project, region.start), "plays": playing_at(rig, &changes, region.start).0, "changes_inside": starts })
                })
                .collect();
            plays.push(json!({ "track": rig.track.0, "name": rig.name, "sections": per_section }));
        }
        let worst = findings.iter().any(|finding| finding["level"] == "error");
        Ok(json!({ "ok": !worst, "sections_from": from, "findings": findings, "rigs": plays }))
    }
}

impl Surface for Lens {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = self.op(op)?.name.clone();
        let args = if args.is_null() { json!({}) } else { args };
        match name.as_str() {
            "signal.song" => self.song(&args),
            "signal.rigs" => self.rigs_read(),
            "signal.set_rig" => self.set_rig(&args),
            "signal.changes" => self.changes_read(),
            "signal.change" => self.grouped("Signal: patch changes", |lens| lens.change(&args)),
            "signal.clear" => self.grouped("Signal: clear a patch change", |lens| lens.clear(&args)),
            "signal.check" => self.check(),
            other => Err(Fault::new(Class::NotFound, format!("there's no operation {other}"))),
        }
    }
}
