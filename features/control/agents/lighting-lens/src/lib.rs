//! The lighting lens: what an agent needs to program a light show for a
//! song through Studio's actions, and to check it with no eyes on a rig.
//!
//! It is a [`Surface`] of its own over the action surface (`inner`). Every
//! read is worked out from `read.get_project`, and every write is made of
//! the table's own actions, so undo, refusals and the window all see what a
//! press would. Nothing here plays the transport. The check evaluates the
//! document offline with the evaluator the engine plays with
//! (`show_cook::live_items`, safety rules applied), read off as the stage
//! reads the wire (`stage_picture::readings`).
//!
//! Reads, each one compact answer:
//! - `lighting.song`: the sections (regions) and markers in seconds, bars
//!   and quarter-note beats, the tempo map, and the length.
//! - `lighting.rig`: the fixtures (where, what, which groups), the groups,
//!   the focus points.
//! - `lighting.palettes`: every palette by kind, the schemes, the one in
//!   use, and the desk: each column (target, family, tier) with its
//!   entries and what's live on it.
//! - `lighting.shows`: what the lighting items already hold: lanes and
//!   clips, each clip in beats, seconds and the section it starts in.
//! - `lighting.hits`: where the drums hit (`drum_hits`, from the session's
//!   markers) per section, and the onsets a light hit suits (`picks`).
//!
//! The rig and the desk, each the table's own action, answered with what
//! it made: `lighting.import_venue` (a venue folder by its path),
//! `lighting.desk_from_rig`, `lighting.convert_show`.
//!
//! Writes, each one undo step (or part of the caller's batch):
//! - `lighting.start_show`: a lighting track and an item over the whole
//!   song, with a lane for each target asked for.
//! - `lighting.place`: one clip on a lane over a section, bars or seconds,
//!   its content a press of a desk entry (`press`: the column and the
//!   entry by name; the lane then plays that column), a look made of
//!   palettes, an effect, or any `ClipContent`, every other field defaulted
//!   and the times turned into the item's beats.
//!
//! The check:
//! - `lighting.check`: the song sampled (default 10 times a second), each
//!   section summed up per group (level, colours, movement, strobe), and
//!   findings: dark spans, flashing faster than a rate, sections nothing is
//!   programmed in, groups never lit.
//! - `lighting.picture`: the stage seen from above at a time, as a PNG
//!   (`stage_picture`'s plan), and each fixture's colour at its level.
//! - `lighting.frame`: the DMX bytes of every universe at a time, as
//!   `lights_read.frame` answers them, for the 3D stage to render offline
//!   (`visualizer-3d --frame <file> --snapshot <png>`).

use std::{collections::BTreeMap, sync::Arc};

use architect_surface::{Class, Effect, Fault, Op, Retry, Surface, Value};
use base64::Engine as _;
use lighting_item::{Clip, ClipContent, Lane, LightingItem, Palettes, PresetKind};
use project::ProjectState;
use serde_json::json;
use show_cook::{
    Stage,
    live_items::{ItemLights, PlayingItems},
};
use stage_picture::Reading;
use tempo_map::TempoMap;
use time::{Beats, SampleRate, Seconds};

/// The DMX rate the evaluator is built at.
const HZ: u32 = 40;
/// The default check: samples a second.
const SAMPLES_A_SECOND: f64 = 10.0;
/// Below this level (0 to 1), a fixture is dark.
const DARK: f32 = 0.05;
/// Flashing faster than this many times a second is a finding (a photo-
/// sensitivity limit's own number is 3: the light-safety contract's).
const FLASH_LIMIT_HZ: f64 = 3.0;
/// A dark span shorter than this isn't reported (a blackout hit).
const DARK_SPAN: f64 = 2.0;
/// The desk's own item when the show is evaluated (the player's numbers).
const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

/// The effect library as the app plays it now (the shipped effects with
/// the user's over them), for the offline evaluation; none when it can't
/// be read. Asked again at each check, picture and frame, so an effect
/// made a moment ago plays in them.
pub type Effects = Arc<dyn Fn() -> Option<light_effect_library::Library> + Send + Sync>;

/// The lens over `inner`, the action surface.
pub struct Lens {
    inner: Arc<dyn Surface>,
    ops: Vec<Op>,
    /// The effect library laid over the offline stage, as the engine lays
    /// it over its own (`effect_library_show::lay`): without it, per-frame
    /// (Luau `frame`, phaser) effects and the user's own don't play in
    /// lighting.check, lighting.picture and lighting.frame.
    effects: Option<Effects>,
    /// What the show names that its paired venue lacks, as the project was
    /// last read ([`Lens::project_and_source`]): `lighting.check`'s
    /// `unmapped` findings.
    unmapped: std::sync::Mutex<Vec<show_import::pairing::Unmapped>>,
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

/// Where a write goes: a section by name (its nth, from 1), bars, or seconds.
fn span_schema() -> Value {
    json!({
        "description": "Where: {\"section\": \"Chorus\", \"nth\": 2} (the 2nd Chorus; nth defaults to 1), {\"bars\": [17, 24]} (first and last bar, whole bars), {\"bar\": 33, \"beat\": 2.5, \"beats\": 0.5} (from a beat in a bar, from 1, for so many beats: a hit), or {\"seconds\": [30.0, 45.5]}.",
        "type": "object",
        "properties": {
            "section": { "type": "string" },
            "nth": { "type": "integer", "minimum": 1 },
            "bars": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 },
            "seconds": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
            "bar": { "type": "integer", "minimum": 1 },
            "beat": { "type": "number", "minimum": 1 },
            "beats": { "type": "number", "exclusiveMinimum": 0 },
        },
    })
}

impl Lens {
    pub fn new(inner: Arc<dyn Surface>) -> Lens {
        let target = json!({ "description": "Which fixtures: {\"group\": \"Pars\"}, {\"fixtures\": [1, 2]}, {\"role\": \"Front\"}, {\"tag\": \"wash\"}; none: every fixture (or the lane's).", "type": "object" });
        let look = json!({
            "description": "A look made of palettes by name: colour (a colour palette, a split, or a scheme slot like \"Primary\"), position (a focus point), beam, level (0 to 1), and effects riding on them.",
            "type": "object",
            "properties": {
                "colour": { "type": "string" }, "position": { "type": "string" }, "beam": { "type": "string" },
                "level": { "type": "number", "minimum": 0, "maximum": 1 },
                "effects": { "type": "array", "items": { "type": "object" } },
            },
            "additionalProperties": false,
        });
        let ops = vec![
            Op::new(
                "lighting.song",
                Effect::Reads,
                "The song as a light show is laid on it: its sections (regions) and markers, each in seconds, bars (from 1) and quarter-note beats from the start; the tempo and meter, with every change; and its length. Read this first.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.rig",
                Effect::Reads,
                "The rig: every fixture (channel number, name, type, mover or not, where it hangs, its groups and tags; a fixture patched lamp by lamp: its `cell` and its `master`), the groups (name, how many, and how each stands to the others, as the patch says: `covers` the groups all inside it, `within` the groups it's inside, `overlaps` the groups sharing some fixtures, `needs_master` the group holding its lamps' masters, whose level opens them, `lamps_in` the group of its masters' lamps), and the focus points movers can aim at. Light a set of groups that neither covers nor overlaps another.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.palettes",
                Effect::Reads,
                "The palettes by kind (colour, position, beam, intensity, fx) by name, the colour schemes (named slots like Primary and Accent, each a colour palette) and the scheme in use, `names` (every name a look may use), and the desk: each column's id, name, target, family and tier with its entries' names. Compact by default; a desk of more than 24 columns comes as one line per group (its columns' ids by family) until narrowed: `group` (columns on that group), `family` (colour, intensity, position, beam, fx, hit…), `columns_only` (the desk alone). `full`: what each palette holds, and each entry's id, what it plays, latch or flash, and what's live. A clip's look names the palettes; a press names a column and one of its entries.",
                object(
                    json!({ "group": { "type": "string" }, "family": { "type": "string" }, "columns_only": { "type": "boolean" }, "full": { "type": "boolean" } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.busk_looks",
                Effect::Reads,
                "The busk's looks, as the Console's Looks page lists them (in its order): the desk's energy levels, and each look's id, name, place, energy steps (id, name, where on the fader), FX changes, and each recorded cell: its step, focus (dark, silhouette, ambient, lead, all) and what it selects, columns and entries by name with a level. A cell not recorded plays the nearest recorded step at that focus. lighting_busk_look makes and changes them.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.busk_look",
                Effect::Changes,
                "Make or change one busk look by name, everything by name (the desk's own look actions, as the Console's Looks page makes them): `look` (made at the end, or at `index`, when the desk has no look of that name), `rename`, `index` (moved there among the looks: the order the Console lists them), `steps` ([{name, at}], calmest first, at 0 to 1 with the first near 0.2: 0 is dark; a step keeping its name keeps its cells), `cells` (each recorded over what was there: {step: a step's name or id (none: the first), focus: dark|silhouette|ambient|lead|all (none: all), columns: [{column: a desk column's name or id, or group + family, entries: [entry names], level: 0-1}]}), `clear` ([{step, focus}]), `fx` ([{kind: hit|build|fill|stop|final|swell, include: [tags], exclude: [tags]}]), `remove: true`. Names come from lighting_palettes {group} (columns and entries) and lighting_busk_looks. Refused as a whole, with why, when anything doesn't fit the desk. Answers the look as lighting_busk_looks reads it. One undo step.",
                object(
                    json!({
                        "look": { "type": "string" }, "rename": { "type": "string" }, "index": { "type": "integer", "minimum": 0 },
                        "steps": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "at": { "type": "number", "minimum": 0, "maximum": 1 } }, "required": ["name", "at"] } },
                        "cells": { "type": "array", "items": { "type": "object", "properties": {
                            "step": { "type": ["string", "integer"] }, "focus": { "type": "string", "enum": ["dark", "silhouette", "ambient", "lead", "all"] },
                            "columns": { "type": "array", "items": { "type": "object", "properties": {
                                "column": { "type": ["string", "integer"] }, "group": { "type": "string" }, "family": { "type": "string" },
                                "entries": { "type": "array", "items": { "type": "string" } }, "entry": { "type": "string" },
                                "level": { "type": "number", "minimum": 0, "maximum": 1 },
                            } } },
                        }, "required": ["columns"] } },
                        "clear": { "type": "array", "items": { "type": "object", "properties": { "step": { "type": ["string", "integer"] }, "focus": { "type": "string", "enum": ["dark", "silhouette", "ambient", "lead", "all"] } } } },
                        "fx": { "type": "array", "items": { "type": "object", "properties": { "kind": { "type": "string", "enum": ["hit", "build", "fill", "stop", "final", "swell"] }, "include": { "type": "array", "items": { "type": "string" } }, "exclude": { "type": "array", "items": { "type": "string" } } }, "required": ["kind"] } },
                        "remove": { "type": "boolean" },
                    }),
                    &["look"],
                ),
            ),
            Op::new(
                "lighting.shows",
                Effect::Reads,
                "What the song's lighting items hold now: each item's track and span, its lanes (name, target) and its clips (lane, content, start and end in beats and seconds, the section each starts in). Read it before adding, to see what's there.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.show_of_song",
                Effect::Reads,
                "The song's light show in one compact read, for changing it live: per section (name, its number among sections of that name, seconds and bars), what each lighting track plays: the item, lane and clip ids, the target, and what the clip plays resolved (a library scene's colour, level, position, beam and effects; a look; an effect and its params; a press), with intensity, priority and mutes. Runs of the same thing are one row. Narrow with `section` (+ `nth`), `track` (a track, lane or target name, e.g. Movers). Hits tracks are only counted unless `hits: true`.",
                object(
                    json!({ "section": { "type": "string" }, "nth": { "type": "integer", "minimum": 1 }, "track": { "type": "string" }, "hits": { "type": "boolean" } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.change",
                Effect::Changes,
                "Change what plays over a span, as said: `at` (a section, bars or seconds, as lighting.place takes; or `section` + `nth`; none: the whole song), narrowed by `track` (a track, lane or target name: Movers, Wash, group:Pars), `item`, `lane`, `clips` (ids), `kind` (scene, look, effect, press), `hits: false` to leave the Hits tracks alone. Each clip there that plays a scene or palettes gets palettes of its own (the scene's, so the library and other sections are untouched) with `colour`, `position`, `beam`, `level` (0-1), `effects` (replace: names or {effect, params, bars}), `add_effects`, `remove_effects` (a name, names or \"all\": a part of the name matches, e.g. \"strobe\"; an effect clip of that name is muted) and `params` ({name: value}, on every effect, or those named by `effect`) laid over. `intensity` (0-1), `muted` (the clips), `lane_muted` (their lanes, in each item). Answers each clip changed with what it was, and what was skipped and why. One undo step (history.undo).",
                object(
                    json!({
                        "at": span_schema(), "section": { "type": "string" }, "nth": { "type": "integer", "minimum": 1 },
                        "track": { "type": "string" }, "group": { "type": "string" }, "item": { "type": "integer" }, "lane": { "type": "integer" },
                        "clips": { "type": "array", "items": { "type": "integer" } }, "kind": { "type": "string" }, "hits": { "type": "boolean" },
                        "colour": { "type": "string" }, "color": { "type": "string" }, "position": { "type": "string" }, "beam": { "type": "string" },
                        "level": { "type": "number", "minimum": 0, "maximum": 1 },
                        "effects": { "type": "array" }, "add_effects": { "type": "array" }, "remove_effects": {},
                        "params": { "type": "object", "additionalProperties": { "type": "number" } }, "effect": { "type": "string" },
                        "intensity": { "type": "number", "minimum": 0, "maximum": 1 }, "muted": { "type": "boolean" }, "lane_muted": { "type": "boolean" },
                    }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.start_show",
                Effect::Changes,
                "Make a lighting track and an item over the whole song, with one lane for each target asked for (e.g. [{\"name\": \"Pars\", \"target\": {\"group\": \"Pars\"}}, {\"name\": \"Movers\", \"target\": {\"group\": \"Heads\"}}]), or for each desk column it presses ({\"name\": \"Front colour\", \"column\": 1}: its clips are presses of that column's entries). Answers the track, the item and the lanes' ids. One undo step.",
                object(
                    json!({ "name": { "type": "string" }, "lanes": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "target": target, "column": { "type": "integer" } } } } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.place",
                Effect::Changes,
                "Put one clip on a lane of a lighting item over a section, bars or seconds (`at`): a `press` of a desk entry ({\"column\": 1, \"entry\": \"Red\"}: the entry selected for the span, as a hand would; the lane then plays that column, and a lane playing another column refuses it), a `look` (palettes by name), an `effect` (a catalogue effect: {\"effect\": \"Pulse\", \"bars\": 1, \"params\": {}}), or `content` (any clip content, as lighting_item.edit_lighting's add_clip takes). Fades in/out in beats and intensity (a press's level) are optional; priority (2 look, 3 pinned over looks, 4 a hit) and a target of its own too, except on a press (its column's tier and target). Answers the clip's id, its beats and seconds. One undo step. Many at once: `placements`, a list of these (each without `item`), written as one undo step, all or nothing.",
                object(
                    json!({
                        "item": { "type": "integer" }, "lane": { "type": "integer" },
                        "at": span_schema(),
                        "look": look, "effect": { "type": "object" }, "content": { "type": "object" },
                        "press": { "type": "object", "properties": { "column": { "type": "integer" }, "entry": { "type": "string" } }, "required": ["column", "entry"], "additionalProperties": false },
                        "name": { "type": "string" },
                        "fade_in": { "type": "number", "minimum": 0 }, "fade_out": { "type": "number", "minimum": 0 },
                        "intensity": { "type": "number", "minimum": 0, "maximum": 1 },
                        "priority": { "type": "integer", "minimum": 1, "maximum": 4 },
                        "trim": { "type": "boolean", "description": "End the clip where the next clip on its lane begins, rather than be refused for overlapping it (a hit running into the next hit). For the whole call, or per placement." },
                        "target": target,
                        "placements": { "type": "array", "items": { "type": "object" }, "description": "Many placements, each as one call takes (lane, at, and its content), as one undo step." },
                    }),
                    &["item"],
                ),
            ),
            Op::new(
                "lighting.add_lane",
                Effect::Changes,
                "Add lanes to a lighting item, each as lighting.start_show's lanes take them: a `name` and a `target` ({\"group\": \"Pars\"}) or a desk `column` (its target and its presses). One lane (`name`, `target` or `column`) or several (`lanes`). Answers each new lane's id. One undo step.",
                object(
                    json!({ "item": { "type": "integer" }, "name": { "type": "string" }, "target": target, "column": { "type": "integer" }, "lanes": { "type": "array", "items": { "type": "object" } } }),
                    &["item"],
                ),
            ),
            Op::new(
                "lighting.set_scheme",
                Effect::Changes,
                "Make a colour scheme or give one its slots anew, and use it: `name`, `slots` ({\"Primary\": \"Deep Blue\", \"Accent\": \"Amber\"}, each a colour palette by name). A scheme of that name already there has its slots replaced (ones not given go). `use` (default true) makes it the scheme in use. One undo step. Then lighting.desk_refresh adds new slots to the desk.",
                object(
                    json!({ "name": { "type": "string" }, "slots": { "type": "object", "additionalProperties": { "type": "string" } }, "use": { "type": "boolean" } }),
                    &["name", "slots"],
                ),
            ),
            Op::new(
                "lighting.declare",
                Effect::Changes,
                "Keep findings of the check that are meant (a dark count-in, a tail, a section dark on purpose) with the show, so every later check, on a reopened song too, lists them under `declared`, not as findings. Takes the check's current findings of `kind` (dark, nothing_programmed, dips_dark; any of them when not given) in `section` (as the check names it: `(before the first section)`, `Intro`), with `reason` in words. Each is kept with its span and what's programmed there: if the span grows or something programmed over it changes, it's reported again. Answers what was declared. One undo step.",
                object(
                    json!({ "kind": { "type": "string" }, "section": { "type": "string" }, "reason": { "type": "string" } }),
                    &["section", "reason"],
                ),
            ),
            Op::new(
                "lighting.declarations",
                Effect::Reads,
                "The findings declared meant and kept with the show: each with its id, kind, section, span and reason, and whether it holds (`holds`), covers nothing now (`nothing`), or is stale (`stale`: the span grew or what's programmed there changed; the finding is reported again).",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.undeclare",
                Effect::Destroys,
                "Let go of declared findings: `id`, or `all: true`. Their findings are reported again. One undo step.",
                object(json!({ "id": { "type": "integer" }, "all": { "type": "boolean" } }), &[]),
            ),
            Op::new(
                "lighting.clear",
                Effect::Destroys,
                "Remove clips from a lighting item in one call, one undo step: every clip, or those on `lane`, and/or those starting in `at` (a section, bars or seconds, as lighting.place takes) or `section` (a section's name, `nth` for its 2nd time). Answers how many were removed and how many are left.",
                object(
                    json!({ "item": { "type": "integer" }, "lane": { "type": "integer" }, "at": span_schema(), "section": { "type": "string" }, "nth": { "type": "integer", "minimum": 1 } }),
                    &["item"],
                ),
            ),
            Op::new(
                "lighting.check",
                Effect::Reads,
                "Check the show without a rig: the song (or `from`..`to` seconds) evaluated offline as the engine plays it, safety applied, sampled `per_second` times a second (default 10). Answers each section summed up per group (level mean and peak, the colours it shows most, whether movers move, strobe), with the time outside the sections as spans of its own (`(before the first section)`, `(after the last section)`); `colours`: each group's pressed colour per section against what renders there; and findings: dark spans, flashing faster than 3 a second, sections with nothing programmed, groups never lit, colours not rendering as pressed (`not_as_pressed`); `aims`: each group's pressed position per section against where its heads point (each head's mean pan and tilt against where that position alone aims it), and heads pointing elsewhere (`not_aimed_as_pressed`). Run it after every change. `declared` as lighting.review takes it: a dark section you meant (`declared.dark`, with `before` and `after` for the time outside the sections) is listed under `declared`, not as a finding.",
                object(
                    json!({ "from": { "type": "number" }, "to": { "type": "number" }, "per_second": { "type": "number", "exclusiveMinimum": 0, "maximum": 40 }, "declared": { "type": "object", "properties": { "dark": { "type": "array", "items": { "type": "string" } }, "same": { "type": "array", "items": { "type": "string" } }, "busy_bars": { "type": "array", "items": { "type": "integer" } } }, "additionalProperties": false } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.frame",
                Effect::Reads,
                "The DMX the show sends at a time (`at` seconds, or `bar`), evaluated offline as the engine plays it: every patched universe's 512 bytes, as lights_read.frame answers with bytes. Saved as a file, the 3D stage renders it with no network: `visualizer-3d --venue <venue> --frame <file> --snapshot out.png`.",
                object(
                    json!({ "at": { "type": "number" }, "seconds": { "type": "number" }, "bar": { "type": "integer", "minimum": 1 }, "beat": { "type": "number", "minimum": 1 } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.picture",
                Effect::Reads,
                "The stage seen from above at a time (`at` seconds, or `bar`), every fixture drawn in its colour at its level, as a PNG; and each fixture's colour (#rrggbb at its level), level, pan and tilt.",
                object(
                    json!({ "at": { "type": "number" }, "seconds": { "type": "number" }, "bar": { "type": "integer", "minimum": 1 }, "beat": { "type": "number", "minimum": 1 }, "width": { "type": "integer", "minimum": 64, "maximum": 2048 }, "height": { "type": "integer", "minimum": 64, "maximum": 2048 } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.review",
                Effect::Reads,
                "Judge a finished show by the recipe's own rules, each passed or not with findings you can act on: every section lit (unless `declared.dark` names it; `before` and `after` name the time outside the sections), verses calmer than choruses (saying what it compared: a verse against a chorus, refrain, hook or drop; a pre-chorus is neither), a hit at every hit marker (a marker named hit, drop, stab or accent), movers used and aimed (pointing where their position aims them), colours through the scheme in use, each group's colour rendering as pressed, no section looking the same as the one before (unless `declared.same` names it), and, when the song has drum onsets (lighting.hits), hits that land on them, one in each section with cymbals, never more than two a bar. Answers each rule, a score (rules passed of those that apply) and `ok`.",
                object(
                    json!({ "declared": { "type": "object", "properties": { "dark": { "type": "array", "items": { "type": "string" } }, "same": { "type": "array", "items": { "type": "string" } }, "busy_bars": { "type": "array", "items": { "type": "integer" } } }, "additionalProperties": false }, "per_second": { "type": "number", "exclusiveMinimum": 0, "maximum": 40 } }),
                    &[],
                ),
            ),
            Op::new(
                "lighting.brief",
                Effect::Reads,
                "What to light the song by, beyond its form: the tempo and meter (and where they change), the key, the markers with their bars, per section the band's audio and MIDI tracks that play in it (named, and which enter or leave; guide tracks, chord, chart, lyrics, click, video, aren't counted; `density` says when it tells nothing), and `chart`: what the chart's own text says per section, its dynamics (mp, mf, f, crescendo), a key or tempo change, its accented hits and stops, its cues. Loudness isn't measured here (nothing stored holds it; measuring renders the song), and says so.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.hits",
                Effect::Reads,
                "Where the drums hit, from the session's markers (a marker named for a drum, `kick`, `snare 60%`, `crash`…, is an onset; any other is a note of the band's): per section each onset's kind, strength (0 to 1), seconds, bar, beat in the bar and quarter-note beats; how many of each kind; the onsets outside every section and the notes, apart. `picks`: per section the onsets a light hit suits (crashes and cymbals, snares at 80% or more, the band's hit and accent markers, at most one per beat and two per bar; and every hit on a track named for hits, a MIDI note each, `kind: track`): place hits on these, not on every kick. `track_hits`: that track's hits alone, each with the section it falls in (a hit in the wrong section says the track sits at the wrong bar). The chart's accents and stops, timed, are in lighting_brief's chart events.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.import_venue",
                Effect::Changes,
                "Pair the session with a venue: the show plays on the venue's rig (its fixtures, places, groups, focus points and role bindings), which stays the venue's, never copied into the session; pair another venue to play the same show there. A copy an older import made is dropped and each difference from the venue answered. The profile's colours (and its library when the show has none) become the show's. `venue`: a venue of Studio's lighting data by name, or its folder's path; `profile`: an .ig-profile's path (Studio's own by default). Answers the venue's rig (fixtures, groups with their sizes, focus points, roles), the palettes added, what a copy held that was dropped. One undo step. Then lighting.desk_from_rig; lighting.check lists each name the show uses that the venue lacks (`unmapped`).",
                object(
                    json!({ "venue": { "type": "string" }, "profile": { "type": "string" } }),
                    &["venue"],
                ),
            ),
            Op::new(
                "lighting.set_focus_point",
                Effect::Changes,
                "Set a focus point in the paired venue (or move the one of that name): metres, x across (stage left +), y downstage (house −), z up. The venue is edited, never the session: every session paired with it aims there, and a position palette or press of that name follows. Refused when the session isn't paired (lighting.import_venue first). Not a step of the session's undo.",
                object(
                    json!({ "name": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" } }),
                    &["name", "x", "y", "z"],
                ),
            ),
            Op::new(
                "lighting.remove_focus_point",
                Effect::Changes,
                "Take a focus point out of the paired venue (the venue edited, never the session). A press of its name then shows in lighting.check as unmapped.",
                object(json!({ "name": { "type": "string" } }), &["name"]),
            ),
            Op::new(
                "lighting.desk_from_rig",
                Effect::Changes,
                "A starting desk made from the rig: for each group its level, colour, position, beam, FX and hit columns as its fixtures can use them, filled from the show's palettes and effects (made when there are none) and the scheme in use's slots. Make or choose the scheme first: with none in use it's refused (or give `without_scheme: true`), since a desk is made once. Answers how many columns and entries, and one line per group: its columns' ids by family; lighting_palettes {\"group\": …} gives a group's entries. One undo step; refused while the show has a desk.",
                object(json!({ "without_scheme": { "type": "boolean" } }), &[]),
            ),
            Op::new(
                "lighting.drum_hits_from_markers",
                Effect::Changes,
                "Move the open song's drum markers (`kick`, `snare 53%`: an older import's) to hit items on each drum's track in the Ignition folder, as opening the song does (show_import.drum_hits_from_markers): answers how many moved by drum, the tracks, the markers kept. One undo step; nothing when it has none.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.pair_venue",
                Effect::Changes,
                "Pair the open song with its venue, as opening it does (show_import.pair_venue): a copy of a venue it holds (an older import's) dropped for the venue it came from; answers what was dropped and how the copy differed. One undo step; nothing when it holds no copy.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.desk_refresh",
                Effect::Changes,
                "Bring the desk up to the rig, palettes and scheme as they are now: each column gains the entries a desk made now would have and it lacks (a scheme's slots, their `<slot> Full` hits), a new group's columns are added; nothing on the desk is changed or removed, an entry made by hand stays. Run it after making or changing the scheme. Answers like lighting.desk_from_rig, with how many entries each group gained. One undo step.",
                object(json!({}), &[]),
            ),
            Op::new(
                "lighting.convert_show",
                Effect::Changes,
                "A show programmed with looks and effects made presses of a desk made for it (a look column per lane's target, an FX column per effect's), playing as it did. Answers how many presses it made, how many clips no press plays (left as they were) and the desk. One undo step; refused while the show has a desk.",
                object(json!({}), &[]),
            ),
        ];
        Lens {
            inner,
            ops,
            effects: None,
            unmapped: std::sync::Mutex::default(),
        }
    }

    /// The project as the lens reads it: a session with no regions has its
    /// chart's sections laid as regions on this copy (never written), so
    /// every read, placement and check finds them by name.
    fn project(&self) -> Result<ProjectState, Fault> {
        Ok(self.project_and_source()?.0)
    }

    /// [`Lens::project`], and where its sections came from: `regions`,
    /// `chart`, or `none`.
    fn project_and_source(&self) -> Result<(ProjectState, &'static str), Fault> {
        let value = self.inner.call("read.get_project", json!({}))?;
        let project: ProjectState =
            serde_json::from_value(value).map_err(|why| Fault::new(Class::Failed, format!("the project doesn't read: {why}")))?;
        // On its paired venue's rig (features/lighting/WIRING.md): the
        // session holds the show, the venue the fixtures, places and points.
        let rig = show_import::pairing::rig(&project);
        *self.unmapped.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = rig.unmapped.clone();
        drop(rig);
        let project = show_import::pairing::paired(&project).into_owned();
        if !project.marks.regions().is_empty() {
            return Ok((project, "regions"));
        }
        // The chart's sections, where it has any (a written chart; one
        // generated from no regions has none).
        let chart = self.inner.call("read.get_chart", json!({})).unwrap_or(Value::Null);
        let regions = chart_regions(&project.tempo, &chart);
        if regions.is_empty() {
            return Ok((project, "none"));
        }
        let mut laid = project;
        for region in regions {
            laid = laid
                .apply(&project::ProjectAction::Marker(marker::MarkerAction::AddRegion { region }))
                .map_err(|why| Fault::new(Class::Failed, format!("the chart's sections don't lay as regions: {why}")))?;
        }
        Ok((laid, "chart"))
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
            "lighting.song" => {
                let (project, from) = self.project_and_source()?;
                let mut answer = song(&project);
                answer["sections_from"] = json!(from);
                Ok(answer)
            }
            "lighting.rig" => Ok(rig(&self.project()?)),
            "lighting.palettes" => {
                let full = args["full"] == true;
                let live = if full {
                    self.inner.call("playback_read.desk_state", json!({})).ok()
                } else {
                    None
                };
                let project = self.project()?;
                Ok(palettes(&project, &self.known(&project), live, &args))
            }
            "lighting.busk_looks" => Ok(busk::looks(&self.project()?.show.desk)),
            "lighting.busk_look" => self.grouped("Lighting: busk look", |lens| lens.busk_look(&args)),
            "lighting.shows" => Ok(shows(&self.project()?)),
            "lighting.show_of_song" => live::show_of_song(&self.project()?, &args),
            "lighting.change" => self.grouped("Lighting: change", |lens| lens.change(&args)),
            "lighting.start_show" => self.grouped("Lighting: start a show", |lens| lens.start_show(&args)),
            "lighting.place" => self.grouped("Lighting: place a clip", |lens| lens.place(&args)),
            "lighting.clear" => self.grouped("Lighting: clear clips", |lens| lens.clear(&args)),
            "lighting.add_lane" => self.grouped("Lighting: add a lane", |lens| lens.add_lane(&args)),
            "lighting.set_scheme" => self.grouped("Lighting: set the scheme", |lens| lens.set_scheme(&args)),
            "lighting.declare" => self.grouped("Lighting: declare findings", |lens| lens.declare(&args)),
            "lighting.declarations" => Ok(declarations(&self.project()?, self.library().as_ref())),
            "lighting.undeclare" => self.grouped("Lighting: undeclare findings", |lens| lens.undeclare(&args)),
            "lighting.check" => {
                let project = self.project()?;
                let unmapped = self.unmapped.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                check(&project, &args, &unmapped, self.library().as_ref())
            }
            "lighting.picture" => picture(&self.project()?, &args, self.library().as_ref()),
            "lighting.frame" => frame(&self.project()?, &args, self.library().as_ref()),
            "lighting.brief" => {
                let project = self.project()?;
                let chart = self
                    .inner
                    .call("read.get_chart", json!({}))
                    .ok()
                    .filter(|c| c["source"] == "chart")
                    .or_else(|| project.chart.text.clone().map(|text| json!({ "text": text, "sections": [] })));
                Ok(brief(&project, chart.as_ref()))
            }
            "lighting.review" => review(&self.project()?, &args, self.library().as_ref()),
            "lighting.hits" => {
                let (project, from) = self.project_and_source()?;
                let mut answer = hits(&project);
                answer["sections_from"] = json!(from);
                Ok(answer)
            }
            "lighting.import_venue" => {
                let venue = args["venue"]
                    .as_str()
                    .ok_or_else(|| Fault::bad_arguments("lighting.import_venue", "`venue` is a venue folder's path"))?;
                let mut asked = json!({ "venue": venue });
                if let Some(profile) = args["profile"].as_str() {
                    asked["profile"] = json!(profile);
                }
                let mut answer = self.inner.call("patch_import.import_venue", asked)?;
                answer["next"] = json!("lighting.desk_from_rig makes a starting desk from this rig; lighting.rig reads it");
                Ok(answer)
            }
            "lighting.set_focus_point" | "lighting.remove_focus_point" => {
                let action = if name == "lighting.set_focus_point" {
                    "patch_import.set_venue_focus_point"
                } else {
                    "patch_import.remove_venue_focus_point"
                };
                self.inner.call(action, args)
            }
            "lighting.desk_from_rig" => {
                let before = self.project()?;
                if before.show.palettes.scheme.is_none() && args["without_scheme"] != true {
                    let schemes: Vec<&str> = before.show.palettes.schemes.iter().map(|s| s.name.as_str()).collect();
                    return Err(Fault::new(
                        Class::Refused,
                        format!(
                            "no colour scheme is in use, so the desk's colour columns would have no slot entries (Primary, Accent…), and a desk is made once. First {}; or give `without_scheme: true`",
                            if schemes.is_empty() { "make one: palette_add_scheme {\"scheme\": {\"name\": \"Song\", \"slots\": {\"Primary\": \"Blue\", \"Accent\": \"Red\"}}}, then palette_set_scheme {\"scheme\": \"Song\"}".to_owned() } else { format!("choose one of {}: palette_set_scheme {{\"scheme\": …}}", schemes.join(", ")) },
                        ),
                    )
                    .with_see(["lighting.palettes"]));
                }
                let made = self.inner.call("desk_convert.desk_from_rig", json!({}))?;
                self.desk_made()?;
                let project = self.project()?;
                let mut answer = desk_summary(&project);
                answer["palettes_made"] = made["palettes_made"].clone();
                Ok(answer)
            }
            "lighting.drum_hits_from_markers" => self.inner.call("show_import.drum_hits_from_markers", json!({})),
            "lighting.pair_venue" => self.inner.call("show_import.pair_venue", json!({})),
            "lighting.desk_refresh" => {
                let before: BTreeMap<u32, usize> = self
                    .project()?
                    .show
                    .desk
                    .columns
                    .iter()
                    .map(|c| (c.id.0, c.entries.len()))
                    .collect();
                let made = self.inner.call("desk_convert.refresh_desk", json!({}))?;
                self.desk_made()?;
                let project = self.project()?;
                let mut answer = desk_summary(&project);
                let added: usize = project
                    .show
                    .desk
                    .columns
                    .iter()
                    .map(|c| c.entries.len().saturating_sub(before.get(&c.id.0).copied().unwrap_or(0)))
                    .sum();
                answer["added"] = json!(added);
                answer["new_columns"] = json!(project.show.desk.columns.iter().filter(|c| !before.contains_key(&c.id.0)).count());
                answer["palettes_made"] = made["palettes_made"].clone();
                Ok(answer)
            }
            "lighting.convert_show" => {
                let mut answer = self.inner.call("desk_convert.convert_show", json!({}))?;
                answer["desk"] = self.desk_made()?;
                Ok(answer)
            }
            other => unreachable!("{other} is in the list"),
        }
    }
}

impl Lens {
    /// The desk compactly, once a change to it shows in the project read: a
    /// window's copy takes the engine's change a moment later, so it's
    /// read again for up to a second while the desk is empty.
    fn desk_made(&self) -> Result<Value, Fault> {
        for _ in 0..20 {
            let project = self.project()?;
            if !project.show.desk.columns.is_empty() {
                return Ok(desk(&project, None, &json!({})));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(json!([]))
    }

    /// `work` as one undo step, unless a step is open already (a batch's):
    /// then it's part of that one.
    fn grouped(&self, label: &str, work: impl FnOnce(&Lens) -> Result<Value, Fault>) -> Result<Value, Fault> {
        let opened = self.inner.begin_group(label).is_ok();
        let done = work(self);
        if opened {
            self.inner.end_group(label, done.is_ok())?;
        }
        done
    }

    fn start_show(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let track = project.tracks.all().iter().map(|track| track.id.0).max().unwrap_or(0) + 1;
        let item = project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1;
        let name = args["name"].as_str().unwrap_or("Lights");
        self.inner
            .call("track.add_track", json!({ "track": { "id": track, "name": name } }))?;
        let mut lighting = LightingItem::default();
        let mut lanes = Vec::new();
        for (n, lane) in args["lanes"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![json!({ "name": "All" })])
            .iter()
            .enumerate()
        {
            let id = lighting_item::LaneId(n as u32 + 1);
            let mut made = Lane::new(id, lane["name"].as_str().unwrap_or("Lane"));
            if !lane["target"].is_null() {
                made.target = Some(
                    serde_json::from_value(lane["target"].clone())
                        .map_err(|why| Fault::bad_arguments("lighting.start_show", format!("lane {}'s target: {why}", made.name)))?,
                );
            }
            if let Some(column) = lane["column"].as_u64() {
                let column = desk_column(&project, column, "lighting.start_show")?;
                made.column = Some(column.id);
                made.target.clone_from(&column.target);
            }
            lanes.push(json!({ "lane": id.0, "name": made.name, "column": made.column.map(|c| c.0) }));
            lighting.lanes.push(made);
        }
        let length = song_length(&project).max(1.0);
        let made = lighting.item(item::ItemId(item), track::TrackId(track), 0.0, length);
        self.inner.call("item.add_item", json!({ "item": made }))?;
        Ok(json!({ "track": track, "item": item, "start": 0.0, "length": length, "lanes": lanes }))
    }

    /// One clip, or many (`placements`): each applied to the item by its
    /// own rule, the item then written once (`item.set_item_data`), so a
    /// whole show placed at once is one undo step wherever it runs (in a
    /// window as in the engine).
    fn place(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let item_id = item::ItemId(
            args["item"]
                .as_u64()
                .ok_or_else(|| Fault::bad_arguments("lighting.place", "`item` is a lighting item's id"))?,
        );
        let item = project
            .items
            .get(item_id)
            .filter(|item| item.kind == lighting_item::KIND)
            .ok_or_else(|| {
                Fault::new(Class::NotFound, format!("there's no lighting item {}", item_id.0))
                    .with_see(["lighting.shows"])
                    .with_retry(Retry::AfterReading)
            })?;
        let mut lighting = LightingItem::from_data(&item.data).unwrap_or_default();
        let known = self.known(&project);
        let placements: Vec<Value> = match args.get("placements") {
            Some(Value::Array(many)) if !many.is_empty() => many.clone(),
            Some(_) => {
                return Err(Fault::bad_arguments(
                    "lighting.place",
                    "`placements` is a list of placements (each as a single place takes, without `item`)",
                ));
            }
            None => vec![args.clone()],
        };
        let mut placed: Vec<Value> = Vec::new();
        for (step, one) in placements.iter().enumerate() {
            // `trim` given for the whole call holds for each placement.
            let one = if args["trim"] == true && one["trim"].is_null() {
                let mut one = one.clone();
                one["trim"] = json!(true);
                one
            } else {
                one.clone()
            };
            let said = |mut fault: Fault| {
                // Overlapping one placed earlier in this call: say which, and when.
                let with = fault.detail["with"].as_u64();
                if let Some((earlier, other)) =
                    with.and_then(|clip| placed.iter().enumerate().find(|(_, p)| p["clip"].as_u64() == Some(clip)))
                {
                    let (from, to) = span(&project, &one["at"]).unwrap_or((0.0, 0.0));
                    fault.message = format!(
                        "placement {step} ({from:.3}-{to:.3} s) overlaps placement {earlier} ({}-{} s) on lane {}; end it sooner, or give `trim: true` to end it where the next clip on its lane begins",
                        other["from"], other["to"], other["lane"]
                    );
                    return fault;
                }
                if placements.len() > 1 {
                    fault.message = format!("placement {step}: {}", fault.message);
                }
                fault
            };
            let answer = self.place_one(&project, item, &mut lighting, &known, &one).map_err(said)?;
            placed.push(answer);
        }
        self.inner
            .call("item.set_item_data", json!({ "id": item_id.0, "data": lighting.to_data() }))?;
        Ok(if placements.len() == 1 && args.get("placements").is_none() {
            placed.remove(0)
        } else {
            json!({ "placed": placed })
        })
    }

    /// `lighting.busk_look`: the desk's look actions [`busk::plan`] makes,
    /// each sent as the table's own `desk.*` action.
    fn busk_look(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let (actions, answer) = busk::plan(&project.show.desk, args)?;
        for action in actions {
            let mut fields = serde_json::to_value(&action).map_err(|why| Fault::new(Class::Failed, why.to_string()))?;
            let op = fields
                .as_object_mut()
                .and_then(|f| f.remove("action"))
                .and_then(|a| a.as_str().map(str::to_owned))
                .unwrap_or_default();
            self.inner.call(&format!("desk.{op}"), fields)?;
        }
        Ok(answer)
    }

    fn declare(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let section = args["section"].as_str().ok_or_else(|| {
            Fault::bad_arguments(
                "lighting.declare",
                "`section` is the section the finding is in, as the check names it",
            )
        })?;
        let reason = args["reason"]
            .as_str()
            .filter(|r| !r.trim().is_empty())
            .ok_or_else(|| Fault::bad_arguments("lighting.declare", "`reason`: why it's meant, in words"))?;
        let checked = check(&project, &json!({ "per_second": 4 }), &[], self.library().as_ref())?;
        let declarable = |f: &&Value| matches!(f["kind"].as_str(), Some("dark" | "nothing_programmed" | "dips_dark"));
        let all: Vec<&Value> = checked["findings"].as_array().into_iter().flatten().filter(declarable).collect();
        let wanted: Vec<&Value> = all
            .iter()
            .copied()
            .filter(|f| f["section"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(section)))
            .filter(|f| args["kind"].as_str().is_none_or(|kind| f["kind"] == kind))
            .collect();
        if wanted.is_empty() {
            let there: Vec<String> = all
                .iter()
                .map(|f| {
                    format!(
                        "{} in {}",
                        f["kind"].as_str().unwrap_or_default(),
                        f["section"].as_str().unwrap_or_default()
                    )
                })
                .collect();
            return Err(Fault::new(
                Class::NotFound,
                format!(
                    "no finding to declare in {section}; the check finds: {}",
                    if there.is_empty() {
                        "none that can be declared".to_owned()
                    } else {
                        there.join(", ")
                    }
                ),
            )
            .with_see(["lighting.check"]));
        }
        let mut id = project.declared.next_id();
        let mut made = Vec::new();
        #[expect(
            clippy::explicit_counter_loop,
            reason = "id numbers the cues made, which is not the finding's place"
        )]
        for finding in wanted {
            let (from, to) = (finding["from"].as_f64().unwrap_or(0.0), finding["to"].as_f64().unwrap_or(0.0));
            // Over the section it's in, so a finding inside it found again a
            // little differently is still the one declared.
            let (from, to) = spans_of(&project, 0.0, song_length(&project).max(to))
                .into_iter()
                .find(|(name, a, b)| name == finding["section"].as_str().unwrap_or_default() && *a <= from + NEAR && to <= *b + NEAR)
                .map_or((from, to), |(_, a, b)| (a, b));
            let declared = show::Declared {
                id,
                kind: finding["kind"].as_str().unwrap_or_default().to_owned(),
                section: finding["section"].as_str().unwrap_or_default().to_owned(),
                from,
                to,
                reason: reason.to_owned(),
                programmed: programmed(&project, from, to),
            };
            self.inner.call("lighting_declared.declare", json!({ "declared": declared }))?;
            made.push(json!(declared));
            id += 1;
        }
        Ok(json!({ "declared": made }))
    }

    fn undeclare(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let ids: Vec<u32> = if args["all"] == true {
            project.declared.declared.iter().map(|d| d.id).collect()
        } else {
            vec![args["id"].as_u64().ok_or_else(|| {
                Fault::bad_arguments(
                    "lighting.undeclare",
                    "`id` (a declaration's, from lighting_declarations) or `all: true`",
                )
            })? as u32]
        };
        for id in &ids {
            self.inner.call("lighting_declared.undeclare", json!({ "id": id }))?;
        }
        Ok(json!({ "undeclared": ids }))
    }

    fn set_scheme(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let name = args["name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| Fault::bad_arguments("lighting.set_scheme", "`name` is the scheme's name"))?;
        let slots: BTreeMap<String, String> = serde_json::from_value(args["slots"].clone())
            .map_err(|_| Fault::bad_arguments("lighting.set_scheme", "`slots` is {slot: colour palette's name}"))?;
        let colours: Vec<&str> = project
            .show
            .palettes
            .palettes
            .iter()
            .filter(|p| p.kind() == palette::PaletteKind::Colour)
            .map(|p| p.name.as_str())
            .collect();
        if let Some((slot, colour)) = slots.iter().find(|(_, colour)| !colours.contains(&colour.as_str())) {
            return Err(Fault::new(
                Class::NotFound,
                format!("slot {slot}: there's no colour palette {colour}; there are: {}", colours.join(", ")),
            )
            .with_see(["lighting.palettes"])
            .with_retry(Retry::AfterReading));
        }
        let made = match project.show.palettes.scheme_named(name) {
            Some(was) => {
                for slot in was.slots.keys().filter(|slot| !slots.contains_key(*slot)) {
                    self.inner
                        .call("palette.set_scheme_slot", json!({ "scheme": name, "slot": slot, "colour": null }))?;
                }
                for (slot, colour) in &slots {
                    self.inner
                        .call("palette.set_scheme_slot", json!({ "scheme": name, "slot": slot, "colour": colour }))?;
                }
                "replaced"
            }
            None => {
                self.inner
                    .call("palette.add_scheme", json!({ "scheme": { "name": name, "slots": slots } }))?;
                "made"
            }
        };
        let using = args["use"].as_bool().unwrap_or(true);
        if using {
            self.inner.call("palette.set_scheme", json!({ "scheme": name }))?;
        }
        Ok(
            json!({ "scheme": name, "slots": slots, made: true, "in_use": using, "next": "lighting_desk_refresh {} adds new slots to the desk's colour and hit columns" }),
        )
    }

    fn add_lane(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let item_id = item::ItemId(
            args["item"]
                .as_u64()
                .ok_or_else(|| Fault::bad_arguments("lighting.add_lane", "`item` is a lighting item's id"))?,
        );
        let item = project
            .items
            .get(item_id)
            .filter(|item| item.kind == lighting_item::KIND)
            .ok_or_else(|| {
                Fault::new(Class::NotFound, format!("there's no lighting item {}", item_id.0))
                    .with_see(["lighting.shows"])
                    .with_retry(Retry::AfterReading)
            })?;
        let mut lighting = LightingItem::from_data(&item.data).unwrap_or_default();
        let asked = match args["lanes"].as_array() {
            Some(many) => many.clone(),
            None => vec![args.clone()],
        };
        let mut made = Vec::new();
        for lane in &asked {
            let id = lighting_item::LaneId(lighting.lanes.iter().map(|l| l.id.0).max().unwrap_or(0) + 1);
            let mut new = Lane::new(id, lane["name"].as_str().unwrap_or("Lane"));
            if !lane["target"].is_null() {
                new.target = Some(
                    serde_json::from_value(lane["target"].clone())
                        .map_err(|why| Fault::bad_arguments("lighting.add_lane", format!("lane {}'s target: {why}", new.name)))?,
                );
            }
            if let Some(column) = lane["column"].as_u64() {
                let column = desk_column(&project, column, "lighting.add_lane")?;
                new.column = Some(column.id);
                new.target.clone_from(&column.target);
            }
            made.push(json!({ "lane": id.0, "name": new.name, "column": new.column.map(|c| c.0) }));
            lighting.lanes.push(new);
        }
        self.inner
            .call("item.set_item_data", json!({ "id": item_id.0, "data": lighting.to_data() }))?;
        Ok(json!({ "item": item_id.0, "lanes": made }))
    }

    fn clear(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let item_id = item::ItemId(
            args["item"]
                .as_u64()
                .ok_or_else(|| Fault::bad_arguments("lighting.clear", "`item` is a lighting item's id"))?,
        );
        let item = project
            .items
            .get(item_id)
            .filter(|item| item.kind == lighting_item::KIND)
            .ok_or_else(|| {
                Fault::new(Class::NotFound, format!("there's no lighting item {}", item_id.0))
                    .with_see(["lighting.shows"])
                    .with_retry(Retry::AfterReading)
            })?;
        let mut lighting = LightingItem::from_data(&item.data).unwrap_or_default();
        let lane = args["lane"].as_u64().map(|lane| lighting_item::LaneId(lane as u32));
        let at = match (&args["at"], args["section"].as_str()) {
            (Value::Null, Some(section)) => json!({ "section": section, "nth": args["nth"].as_u64().unwrap_or(1) }),
            (at, _) => at.clone(),
        };
        let span = if at.is_null() { None } else { Some(span(&project, &at)?) };
        let (start, end) = span.map_or((f64::NEG_INFINITY, f64::INFINITY), |(from, to)| {
            (beats_in(&project.tempo, item, from), beats_in(&project.tempo, item, to))
        });
        let before = lighting.clips.len();
        lighting.clips.retain(|_, clip| {
            !(lane.is_none_or(|lane| clip.lane == lane) && clip.start >= start - SNAP_BEATS && clip.start < end - SNAP_BEATS)
        });
        let removed = before - lighting.clips.len();
        if removed > 0 {
            self.inner
                .call("item.set_item_data", json!({ "id": item_id.0, "data": lighting.to_data() }))?;
        }
        Ok(json!({ "removed": removed, "left": lighting.clips.len() }))
    }

    fn place_one(
        &self,
        project: &ProjectState,
        item: &item::Item,
        lighting: &mut LightingItem,
        known: &Known,
        args: &Value,
    ) -> Result<Value, Fault> {
        let lane = lighting_item::LaneId(
            args["lane"]
                .as_u64()
                .map(|lane| lane as u32)
                .ok_or_else(|| Fault::bad_arguments("lighting.place", "`lane` is a lane's id"))?,
        );
        if lighting.lane(lane).is_none() {
            let lanes: Vec<String> = lighting.lanes.iter().map(|l| format!("{} {}", l.id.0, l.name)).collect();
            return Err(Fault::new(
                Class::NotFound,
                format!("item {} has no lane {}; its lanes are: {}", item.id.0, lane.0, lanes.join(", ")),
            )
            .with_see(["lighting.shows"])
            .with_retry(Retry::AfterReading));
        }
        let (from, to) = span(project, &args["at"])?;
        let (from, to) = (on_an_edge(project, from), on_an_edge(project, to));
        let (from, to) = (from.max(item.position), to.min(item.position + item.length));
        if to <= from {
            return Err(Fault::new(
                Class::Refused,
                format!(
                    "{from:.2}s to {to:.2}s is outside item {} ({:.2}s to {:.2}s)",
                    item.id.0,
                    item.position,
                    item.position + item.length
                ),
            )
            .with_see(["lighting.shows"]));
        }
        let (start, mut end) = snapped(
            lighting,
            lane,
            beats_in(&project.tempo, item, from),
            beats_in(&project.tempo, item, to),
        );
        // `trim`: end where the next clip on the lane begins (a hit three
        // quarters of a beat long running into the next hit).
        let mut trimmed = None;
        if args["trim"] == true
            && let Some(next) = lighting
                .clips_on(lane)
                .map(|c| c.start)
                .filter(|at| *at > start + SNAP_BEATS && *at < end)
                .min_by(f64::total_cmp)
        {
            trimmed = Some(round(end - next));
            end = next;
        }
        let content = match &args["press"] {
            Value::Null => {
                let content = content_of(args)?;
                known.check(&content)?;
                content
            }
            press => self.pressing(project, lighting, lane, press, args)?,
        };
        let id = lighting_item::ClipId(lighting.clips.keys().map(|id| id.0).max().unwrap_or(0) + 1);
        let mut clip = Clip::new(id, lane, start, end - start, content);
        clip.fade_in = args["fade_in"].as_f64().unwrap_or(0.0);
        clip.fade_out = args["fade_out"].as_f64().unwrap_or(0.0);
        clip.intensity = args["intensity"].as_f64().unwrap_or(1.0);
        clip.priority = args["priority"].as_u64().map_or(lighting_item::NORMAL_PRIORITY, |p| p as u8);
        if !args["target"].is_null() {
            clip.target = Some(
                serde_json::from_value(args["target"].clone())
                    .map_err(|why| Fault::bad_arguments("lighting.place", format!("target: {why}")))?,
            );
        }
        *lighting = lighting.apply(&lighting_item::Edit::AddClip { clip }).map_err(|why| {
            let mut fault = Fault::refused(&why).with_see(["lighting.shows"]);
            if fault.message.contains("overlap") {
                fault.message = format!("{} (one lane holds one clip at a time: put a second thing, an effect over a look, on a lane of its own: lighting_item.edit_lighting add_lane, or lighting.start_show's lanes)", fault.message);
            }
            fault
        })?;
        let to = match trimmed {
            Some(_) => {
                let origin = lighting_item::beats_from(&project.tempo, lighting_item::content_start(item));
                project
                    .tempo
                    .seconds_at(Beats(origin + end / if item.rate > 0.0 { item.rate } else { 1.0 }))
                    .0
            }
            None => to,
        };
        let mut answer = json!({ "clip": id.0, "lane": lane.0, "start_beat": round(start), "end_beat": round(end), "from": round(from), "to": round(to) });
        if let Some(by) = trimmed {
            answer["trimmed_beats"] = json!(by);
        }
        Ok(answer)
    }

    /// A press's content (#1149 step 4): `press`'s entry of its column, the
    /// lane set to play that column first when it plays none. Refused for
    /// a column or entry the desk doesn't have, a lane that plays another
    /// column, or a target or priority of its own (the column's).
    fn pressing(
        &self,
        project: &ProjectState,
        lighting: &mut LightingItem,
        lane: lighting_item::LaneId,
        press: &Value,
        args: &Value,
    ) -> Result<ClipContent, Fault> {
        let wrong = |why: &str| Fault::bad_arguments("lighting.place", why);
        if !(args["look"].is_null() && args["effect"].is_null() && args["content"].is_null()) {
            return Err(wrong("give exactly one of `press`, `look`, `effect` or `content`"));
        }
        if !(args["target"].is_null() && args["priority"].is_null()) {
            return Err(wrong(
                "a press plays on its column's target at its tier: no `target` or `priority` of its own",
            ));
        }
        let column = desk_column(
            project,
            press["column"]
                .as_u64()
                .ok_or_else(|| wrong("`press.column` is a desk column's id"))?,
            "lighting.place",
        )?;
        if !args["intensity"].is_null()
            && matches!(
                column.family,
                playback::Family::Colour | playback::Family::Position | playback::Family::Beam
            )
        {
            let levels: Vec<String> = project
                .show
                .desk
                .columns
                .iter()
                .filter(|c| c.family == playback::Family::Intensity && c.target == column.target)
                .flat_map(|c| c.entries.iter().map(|e| e.name.clone()))
                .collect();
            return Err(Fault::bad_arguments(
                "lighting.place",
                format!(
                    "`intensity` does nothing on a {} press: it scales a level. Press the group's level column instead ({}), or give `intensity` on that level press",
                    json!(column.family).as_str().unwrap_or("colour"),
                    if levels.is_empty() {
                        "none on this target".to_owned()
                    } else {
                        levels.join(", ")
                    }
                ),
            ));
        }
        let entry = press["entry"].as_str().ok_or_else(|| wrong("`press.entry` is an entry's name"))?;
        if !column.entries.iter().any(|e| e.name == entry) {
            let names: Vec<&str> = column.entries.iter().map(|e| e.name.as_str()).collect();
            return Err(Fault::new(
                Class::NotFound,
                format!(
                    "column {} ({}) has no entry {entry}; its entries are: {}",
                    column.id.0,
                    column.name,
                    names.join(", ")
                ),
            )
            .with_see(["lighting.palettes"])
            .with_retry(Retry::AfterReading));
        }
        match lighting.lane(lane).and_then(|l| l.column) {
            Some(plays) if plays == column.id => {}
            Some(plays) => {
                return Err(Fault::new(
                    Class::Refused,
                    format!(
                        "lane {} plays column {}; press column {} on a lane of its own (lighting.start_show's lanes take a column)",
                        lane.0, plays.0, column.id.0
                    ),
                )
                .with_see(["lighting.shows"]));
            }
            None => {
                *lighting = lighting
                    .apply(&lighting_item::Edit::SetLaneColumn {
                        lane,
                        column: Some(column.id),
                    })
                    .map_err(|why| Fault::refused(&why))?;
            }
        }
        Ok(ClipContent::Press { entry: entry.to_owned() })
    }
}

/// Every name a clip can play, as the evaluator's stage resolves them: what
/// a look's colour, position and beam, and an effect, may name.
struct Known {
    colours: Vec<String>,
    positions: Vec<String>,
    beams: Vec<String>,
    effects: Vec<String>,
    /// MAtricks presets an effect's `trick_preset` may name.
    trick_presets: Vec<String>,
    /// Files in the effect library that have never loaded, with why: an
    /// effect named here is refused with its error.
    broken: Vec<(String, String)>,
}

impl Lens {
    /// The lens with `effects` laid over its offline stage ([`Effects`]).
    #[must_use]
    pub fn with_effects(mut self, effects: Effects) -> Lens {
        self.effects = Some(effects);
        self
    }

    fn library(&self) -> Option<light_effect_library::Library> {
        self.effects.as_ref().and_then(|effects| effects())
    }

    /// [`Known::of`] `project`, with the effect library's names: the
    /// engine's library (shipped and user effects, per-frame ones too, and
    /// MAtricks presets) is what plays, so what it holds may be placed.
    /// No library answering (a surface without one): the show's own.
    fn known(&self, project: &ProjectState) -> Known {
        let mut known = Known::of(project);
        match self.inner.call("effect_library.list_effect_files", json!({})) {
            Ok(Value::Array(entries)) => known.add_library(&entries),
            // No library answering here: the one laid over the offline
            // stage, if any, is what plays.
            _ => {
                if let Some(library) = self.library() {
                    known.effects.extend(library.effects().map(|effect| effect.name.clone()));
                    known.trick_presets.extend(library.trick_presets().into_keys());
                    known.effects.sort();
                    known.effects.dedup();
                }
            }
        }
        known
    }
}

impl Known {
    fn of(project: &ProjectState) -> Known {
        let stage = Stage::from_project(&project.patch, &project.fixtures, &project.show);
        let mut colours: Vec<String> = stage
            .palettes
            .colors
            .iter()
            .map(|c| c.name.clone())
            .chain(stage.palettes.splits.iter().map(|s| s.name.clone()))
            .collect();
        colours.extend(stage.profile.colors.iter().map(|c| c.name.clone()));
        colours.extend(project.show.palettes.schemes.iter().flat_map(|scheme| scheme.slots.keys().cloned()));
        colours.sort();
        colours.dedup();
        let mut positions: Vec<String> = stage.palettes.focus.iter().map(|f| f.name.clone()).collect();
        for entry in &project.show.palettes.palettes {
            if matches!(entry.body, palette::Body::Position(_)) {
                positions.push(entry.name.clone());
            }
        }
        positions.extend(project.patch.focus_points().iter().map(|point| point.name.clone()));
        positions.sort();
        positions.dedup();
        Known {
            colours,
            positions,
            beams: stage.beams.keys().cloned().collect(),
            effects: stage.profile.effects.keys().cloned().collect(),
            trick_presets: stage.trick_presets.keys().cloned().collect(),
            broken: Vec::new(),
        }
    }

    /// The effect library's entries (`effect_library.list_effect_files`'
    /// answer) added: effects of every kind, and MAtricks presets.
    fn add_library(&mut self, entries: &[Value]) {
        for entry in entries {
            let Some(name) = entry["name"].as_str() else { continue };
            if entry["plays"] == false {
                self.broken
                    .push((name.to_owned(), entry["error"].as_str().unwrap_or("it doesn't load").to_owned()));
                continue;
            }
            let list = if entry["kind"] == "matricks" {
                &mut self.trick_presets
            } else {
                &mut self.effects
            };
            list.push(name.to_owned());
        }
        for list in [&mut self.effects, &mut self.trick_presets] {
            list.sort();
            list.dedup();
        }
    }

    fn missing(what: &str, name: &str, there: &[String], read: &str) -> Fault {
        let close = close_matches(name, there);
        let close = if close.is_empty() {
            String::new()
        } else {
            format!(" (close: {})", close.join(", "))
        };
        Fault::new(
            Class::NotFound,
            format!(
                "there's no {what} {name}{close}; there are: {}",
                if there.is_empty() { "none".into() } else { there.join(", ") }
            ),
        )
        .with_see([read])
        .with_retry(Retry::AfterReading)
    }

    /// `content`'s names, each one the stage knows. A position naming a
    fn check(&self, content: &ClipContent) -> Result<(), Fault> {
        match content {
            ClipContent::Effect { effect, trick_preset, .. } => {
                self.effect(effect)?;
                trick_preset.as_ref().map_or(Ok(()), |preset| self.trick_preset(preset))
            }
            ClipContent::Preset { kind, name, palettes } => {
                let palettes_empty = palettes.colour.is_none()
                    && palettes.position.is_none()
                    && palettes.beam.is_none()
                    && palettes.effects.is_empty()
                    && palettes.level.is_none()
                    && palettes.direction.is_none();
                match (kind, palettes_empty) {
                    (PresetKind::Colour, _) => self.colour(name),
                    (PresetKind::Position, _) => self.position(name),
                    (PresetKind::Beam, _) => self.beam(name),
                    (PresetKind::Set, true) => Ok(()),
                    (PresetKind::Set, false) => {
                        if let Some(colour) = &palettes.colour {
                            self.colour(colour)?;
                        }
                        if let Some(position) = &palettes.position {
                            self.position(position)?;
                        }
                        if let Some(beam) = &palettes.beam {
                            self.beam(beam)?;
                        }
                        palettes.effects.iter().try_for_each(|effect| self.effect_ref(effect))
                    }
                }
            }
            _ => Ok(()),
        }
    }

    fn colour(&self, name: &str) -> Result<(), Fault> {
        if self.colours.iter().any(|c| c == name) {
            Ok(())
        } else {
            Err(Known::missing("colour", name, &self.colours, "lighting.palettes"))
        }
    }

    fn beam(&self, name: &str) -> Result<(), Fault> {
        if self.beams.iter().any(|b| b == name) {
            Ok(())
        } else {
            Err(Known::missing("beam", name, &self.beams, "lighting.palettes"))
        }
    }

    fn effect(&self, name: &str) -> Result<(), Fault> {
        if self.effects.iter().any(|e| e == name) {
            return Ok(());
        }
        if let Some((_, error)) = self.broken.iter().find(|(broken, _)| broken == name) {
            return Err(Fault::refused(&format!("the effect {name} is in the library's folder but doesn't load ({error}); fix it (effect_library.update_effect_file) and place it again"))
                .with_see(["effect_library.read_effect_file"]));
        }
        Err(Known::missing("effect", name, &self.effects, "effect_library.list_effect_files"))
    }

    /// An effect riding on palettes: its effect, and its MAtricks preset.
    fn effect_ref(&self, effect: &lighting_item::EffectRef) -> Result<(), Fault> {
        self.effect(&effect.effect)?;
        effect.trick_preset.as_ref().map_or(Ok(()), |preset| self.trick_preset(preset))
    }

    fn trick_preset(&self, name: &str) -> Result<(), Fault> {
        if self.trick_presets.iter().any(|p| p == name) {
            Ok(())
        } else {
            Err(Known::missing(
                "MAtricks preset",
                name,
                &self.trick_presets,
                "effect_library.list_matricks_presets",
            ))
        }
    }

    fn position(&self, name: &str) -> Result<(), Fault> {
        if self.positions.iter().any(|p| p == name) {
            Ok(())
        } else {
            Err(Known::missing(
                "position (focus point or position palette)",
                name,
                &self.positions,
                "lighting.rig",
            ))
        }
    }
}

/// The names in `there` close to `name`, closest first (at most five):
/// one holding the other, case aside, or a few letters' edit away.
fn close_matches<'t>(name: &str, there: &'t [String]) -> Vec<&'t str> {
    let asked = name.to_lowercase();
    let mut close: Vec<(usize, &str)> = there
        .iter()
        .filter_map(|other| {
            let lower = other.to_lowercase();
            let distance = if lower.contains(&asked) || asked.contains(&lower) {
                0
            } else {
                edit_distance(&asked, &lower)
            };
            (distance <= (asked.chars().count() / 3).max(2)).then_some((distance, other.as_str()))
        })
        .collect();
    close.sort();
    close.into_iter().take(5).map(|(_, name)| name).collect()
}

/// Levenshtein distance between `a` and `b`, by character.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Desk column `id`, or what there is.
fn desk_column<'p>(project: &'p ProjectState, id: u64, op: &str) -> Result<&'p playback::Column, Fault> {
    let desk = &project.show.desk;
    u32::try_from(id)
        .ok()
        .and_then(|id| desk.column(playback::ColumnId(id)))
        .ok_or_else(|| {
            let names: Vec<String> = desk.columns.iter().map(|c| format!("{} {}", c.id.0, c.name)).collect();
            Fault::new(
                Class::NotFound,
                format!(
                    "{op}: the desk has no column {id}; its columns are: {}",
                    if names.is_empty() { "none".into() } else { names.join(", ") }
                ),
            )
            .with_see(["lighting.palettes"])
            .with_retry(Retry::AfterReading)
        })
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Every field a look (`Palettes`) has, as its own schema names them.
fn look_fields() -> Vec<String> {
    let schema = serde_json::to_value(schemars::schema_for!(Palettes)).unwrap_or_default();
    schema["properties"]
        .as_object()
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default()
}

/// A clip's content from `look`, `effect` or `content`.
fn content_of(args: &Value) -> Result<ClipContent, Fault> {
    let name = args["name"].as_str().map(str::to_owned);
    match (&args["look"], &args["effect"], &args["content"]) {
        (look @ Value::Object(fields), Value::Null, Value::Null) => {
            let known = look_fields();
            let unknown: Vec<&str> = fields
                .keys()
                .map(String::as_str)
                .filter(|field| !known.iter().any(|k| k == field))
                .collect();
            if !unknown.is_empty() {
                return Err(Fault::bad_arguments(
                    "lighting.place",
                    format!("look: {} isn't a look field; a look has {}", unknown.join(", "), known.join(", ")),
                ));
            }
            let palettes: Palettes =
                serde_json::from_value(look.clone()).map_err(|why| Fault::bad_arguments("lighting.place", format!("look: {why}")))?;
            let name = name.unwrap_or_else(|| {
                [palettes.colour.as_deref(), palettes.position.as_deref(), palettes.beam.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" + ")
            });
            Ok(ClipContent::Preset {
                kind: PresetKind::Set,
                name: if name.is_empty() { "Look".into() } else { name },
                palettes,
            })
        }
        (Value::Null, effect @ Value::Object(_), Value::Null) => {
            let mut effect = effect.clone();
            effect["content"] = json!("effect");
            serde_json::from_value(effect).map_err(|why| Fault::bad_arguments("lighting.place", format!("effect: {why}")))
        }
        (Value::Null, Value::Null, content @ Value::Object(_)) => {
            serde_json::from_value(content.clone()).map_err(|why| Fault::bad_arguments("lighting.place", format!("content: {why}")))
        }
        _ => Err(Fault::bad_arguments(
            "lighting.place",
            "give exactly one of `look`, `effect` or `content`",
        )),
    }
}

/// The grid a clip's beats are snapped to: a millionth of a beat, far
/// finer than anything heard (a microsecond at 60 bpm), far coarser than
/// the rounding of a seconds-to-beats conversion (about 1e-14).
const BEAT_GRID: f64 = 1_000_000.0;

/// Seconds on the timeline as beats of `item`'s content (the clip's time),
/// snapped to [`BEAT_GRID`]. Two spans that touch in seconds or bars (one's
/// end the next one's start) convert through the tempo map to beats that
/// can differ by a rounding, and the lane refuses the pair as overlapping;
/// snapped, the same time is the same beat, and touching is legal.
fn beats_in(tempo: &TempoMap, item: &item::Item, at: f64) -> f64 {
    let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
    let beats = (tempo.beats_at(Seconds(at)).0 - lighting_item::beats_from(tempo, lighting_item::content_start(item))) * rate;
    (beats * BEAT_GRID).round() / BEAT_GRID
}

/// Where `at` (a section, bars or seconds) is, in seconds.
fn span(project: &ProjectState, at: &Value) -> Result<(f64, f64), Fault> {
    if let Some(name) = at["section"].as_str() {
        let nth = at["nth"].as_u64().unwrap_or(1).max(1) as usize;
        let wanted = name.trim().to_lowercase();
        let found = project
            .marks
            .regions()
            .iter()
            .filter(|region| region.name.trim().to_lowercase() == wanted)
            .nth(nth - 1);
        return found.map(|region| (region.start, region.end)).ok_or_else(|| {
            let names: Vec<String> = project.marks.regions().iter().map(|region| region.name.clone()).collect();
            Fault::new(
                Class::NotFound,
                format!("there's no section {name} (number {nth}); the sections are: {}", names.join(", ")),
            )
            .with_see(["lighting.song"])
            .with_retry(Retry::AfterReading)
        });
    }
    if let Some([first, last]) = at["bars"].as_array().map(Vec::as_slice) {
        let (first, last) = (first.as_i64().unwrap_or(1) as i32, last.as_i64().unwrap_or(1) as i32);
        if last < first || first < 1 {
            return Err(Fault::bad_arguments(
                "lighting.place",
                format!("bars {first} to {last}: the first is 1 or more and no later than the last"),
            ));
        }
        let at_bar = |bar: i32| seconds_of_bar(&project.tempo, bar, 1.0);
        return Ok((at_bar(first), at_bar(last + 1)));
    }
    if let Some([from, to]) = at["seconds"].as_array().map(Vec::as_slice) {
        return Ok((from.as_f64().unwrap_or(0.0), to.as_f64().unwrap_or(0.0)));
    }
    if let Some(bar) = at["bar"].as_i64() {
        // From a beat in a bar (from 1; 4.5 the and of four), for `beats`
        // quarter notes (one when not given): a hit's span.
        let beat = at["beat"].as_f64().unwrap_or(1.0).max(1.0);
        let from = seconds_of_bar(&project.tempo, bar.max(1) as i32, beat);
        let beats = at["beats"].as_f64().filter(|b| *b > 0.0).unwrap_or(1.0);
        let to = project.tempo.seconds_at(Beats(project.tempo.beats_at(Seconds(from)).0 + beats)).0;
        return Ok((from, to));
    }
    Err(Fault::bad_arguments(
        "lighting.place",
        "`at` is {\"section\": …}, {\"bars\": [first, last]}, {\"bar\": b, \"beat\": n, \"beats\": 0.5} or {\"seconds\": [from, to]}",
    ))
}

/// A section's energy in a check's summary: each group's mean level times
/// how much of the section it's lit, weighted by how many fixtures it has.
fn energy(section: &Value, sizes: &BTreeMap<String, usize>) -> f64 {
    let groups = section["groups"].as_object();
    let (mut sum, mut fixtures) = (0.0, 0usize);
    for (name, group) in groups.into_iter().flatten() {
        let size = sizes.get(name).copied().unwrap_or(1);
        sum += group["level"].as_f64().unwrap_or(0.0) * group["lit"].as_f64().unwrap_or(0.0) * size as f64;
        fixtures += size;
    }
    if fixtures == 0 { 0.0 } else { sum / fixtures as f64 }
}

/// Whether a section named `name` is a calm one: a verse.
fn calm(name: &Value) -> bool {
    name.as_str().is_some_and(|name| name.to_lowercase().contains("verse"))
}

/// What makes a section big, in words (the review says it).
const BIG_SAYS: &str = "big: a chorus, refrain, hook or drop; not a pre-chorus (a build), a down chorus or a breakdown (pulled back)";

/// Whether a section named `name` is a big one: a chorus, a refrain, a
/// hook or a drop; not a pre-chorus, a down chorus (DownChorus, Down
/// Chorus) or a breakdown, which are pulled back.
fn big(name: &Value) -> bool {
    name.as_str().is_some_and(|name| {
        let name = name.to_lowercase();
        if name.contains("pre") || name.contains("down") {
            return false;
        }
        name.contains("chorus") || ["refrain", "hook", "drop"].iter().any(|word| name.contains(word))
    })
}

/// How a section looks, coarsely: per group, its level to a tenth, its
/// main colour (as rendered, 0 to 255), whether it moves.
fn look_of(section: &Value) -> Vec<(String, i64, Option<[f64; 3]>, bool)> {
    section["groups"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, group)| {
            let colour = group["colours"][0].as_str().and_then(|c| c.split('#').nth(1)).and_then(|hex| {
                let at = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok().map(f64::from);
                Some([at(0)?, at(2)?, at(4)?])
            });
            (
                name.clone(),
                (group["level"].as_f64().unwrap_or(0.0) * 10.0).round() as i64,
                colour,
                group["moves"].as_bool().unwrap_or(false),
            )
        })
        .collect()
}

/// Whether two sections look the same: every group at the same level, in
/// the same colour (within [`COLOUR_TOLERANCE`], each scaled to its
/// brightest, so two colours a name apart differ), moving or not alike.
fn same_look(a: &Value, b: &Value) -> bool {
    let (a, b) = (look_of(a), look_of(b));
    a.len() == b.len()
        && a.iter().zip(&b).all(|((ga, la, ca, ma), (gb, lb, cb, mb))| {
            let colour = match (ca, cb) {
                (Some(x), Some(y)) => hue_distance(*x, *y) <= COLOUR_TOLERANCE / 2.0,
                (None, None) => true,
                _ => false,
            };
            ga == gb && la == lb && ma == mb && colour
        })
}

/// How a kept declaration stands to a finding: it holds (the finding is in
/// its span and what's programmed there is as it was), or it's stale (the
/// same kind and section, but the span grew or what's programmed there
/// changed), with why.
enum Covered {
    Holds(show::Declared),
    Stale(show::Declared, String),
}

/// The kept declaration covering `finding`, if one does, and whether it
/// still holds.
fn covering(project: &ProjectState, finding: &Value) -> Option<Covered> {
    let (kind, section) = (finding["kind"].as_str()?, finding["section"].as_str().unwrap_or_default());
    let (from, to) = (finding["from"].as_f64()?, finding["to"].as_f64()?);
    let same: Vec<&show::Declared> = project
        .declared
        .declared
        .iter()
        .filter(|d| d.kind == kind && d.section == section)
        .collect();
    let within = |d: &show::Declared| from >= d.from - SPAN_SLACK && to <= d.to + SPAN_SLACK;
    if let Some(by) = same.iter().find(|d| within(d)) {
        return Some(if programmed(project, by.from, by.to) == by.programmed {
            Covered::Holds((*by).clone())
        } else {
            Covered::Stale((*by).clone(), "something programmed over it has changed since".to_owned())
        });
    }
    same.first().map(|by| {
        Covered::Stale(
            (*by).clone(),
            format!("it covered {:.2}-{:.2} s and the finding runs {from:.2}-{to:.2} s", by.from, by.to),
        )
    })
}

/// How far a finding's span may run past a declaration's and still be the
/// one declared: the check samples a few times a second.
const SPAN_SLACK: f64 = 0.3;

/// What's programmed over `from`..`to` seconds, as a fingerprint: each
/// lighting clip overlapping it (its item, lane, start, end, content),
/// hashed. A declaration keeps it; different later, and the span changed.
fn programmed(project: &ProjectState, from: f64, to: f64) -> String {
    let shown = shows(project);
    let mut over: Vec<String> = Vec::new();
    for item in shown["items"].as_array().into_iter().flatten() {
        for clip in item["clips"].as_array().into_iter().flatten() {
            let (a, b) = (clip["from"].as_f64().unwrap_or(0.0), clip["to"].as_f64().unwrap_or(0.0));
            if a < to && b > from {
                over.push(format!(
                    "{}/{}/{}/{}/{}/{}",
                    item["item"], clip["lane"], clip["start_beat"], clip["end_beat"], clip["content"], clip["intensity"]
                ));
            }
        }
    }
    over.sort();
    // FNV-1a, 64 bits: the same clips, the same text, on every machine.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in over.join("\n").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}:{}", over.len())
}

/// `lighting.declarations`: each kept declaration and whether it holds.
fn declarations(project: &ProjectState, library: Option<&light_effect_library::Library>) -> Value {
    let checked = check(project, &json!({ "per_second": 4 }), &[], library).unwrap_or_default();
    let listed: Vec<Value> = project
        .declared
        .declared
        .iter()
        .map(|d| {
            let held = checked["declared"].as_array().into_iter().flatten().any(|f| f["declared"]["id"] == d.id);
            let stale = checked["findings"].as_array().into_iter().flatten().any(|f| f["stale_declaration"] == d.id);
            let state = if held { "holds" } else if stale { "stale" } else { "nothing" };
            json!({ "id": d.id, "kind": d.kind, "section": d.section, "from": round(d.from), "to": round(d.to), "reason": d.reason, "state": state })
        })
        .collect();
    json!({ "declared": listed, "note": "holds: its finding is declared; stale: the span grew or what's programmed there changed, and the finding is reported again; nothing: no finding there now (lighting_undeclare it)" })
}

/// Whether `args`' `declared.dark` names `section` (case aside; `before`
/// and `after` the time outside the sections).
fn declared_dark(args: &Value, section: &str) -> bool {
    let section = section.to_lowercase();
    args["declared"]["dark"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_lowercase)
        .any(|dark| dark == section || (section == BEFORE && dark == "before") || (section == AFTER && dark == "after"))
}

/// `lighting.review`: the show judged by the recipe's rules.
fn review(project: &ProjectState, args: &Value, library: Option<&light_effect_library::Library>) -> Result<Value, Fault> {
    let per_second = args["per_second"].as_f64().unwrap_or(4.0);
    let checked = check(project, &json!({ "per_second": per_second }), &[], library)?;
    let declared = |key: &str| -> Vec<String> {
        args["declared"][key]
            .as_array()
            .map(|names| names.iter().filter_map(|n| n.as_str().map(str::to_lowercase)).collect())
            .unwrap_or_default()
    };
    let same_ok = declared("same");
    let findings = checked["findings"].as_array().cloned().unwrap_or_default();
    let sections = checked["sections"].as_array().cloned().unwrap_or_default();
    let sizes: BTreeMap<String, usize> = project
        .patch
        .groups()
        .iter()
        .map(|group| (group.name.clone(), group.chans.len()))
        .collect();
    let mut rules: Vec<Value> = Vec::new();
    let mut said = |name: &str, applies: bool, found: Vec<Value>, says: Option<String>| {
        let mut answer = json!({ "rule": name, "applies": applies, "passed": applies && found.is_empty(), "findings": found });
        if let Some(says) = says {
            answer["says"] = json!(says);
        }
        rules.push(answer);
    };
    let declared_dark = |section: &str| declared_dark(args, section);

    // 1. Every section lit, unless declared dark.
    let unlit: Vec<Value> = findings
        .iter()
        .filter(|f| matches!(f["kind"].as_str(), Some("dark" | "nothing_programmed" | "dips_dark")))
        .filter(|f| !f["section"].as_str().is_some_and(declared_dark))
        .map(|f| json!({ "section": f["section"], "says": format!("{} (light it, or declare it dark: declared.dark, \"before\" and \"after\" for the time outside the sections)", f["says"].as_str().unwrap_or_default()) }))
        .collect();
    said("every_section_lit", true, unlit, None);

    // 2. Verses calmer than choruses: the calm sections (verses) against
    // the big ones (choruses, refrains, hooks, drops; a pre-chorus is a
    // build, neither), saying what was compared.
    let (verses, choruses): (Vec<&Value>, Vec<&Value>) = (
        sections.iter().filter(|s| calm(&s["section"])).collect(),
        sections.iter().filter(|s| big(&s["section"])).collect(),
    );
    let calmest_chorus = choruses.iter().map(|s| energy(s, &sizes)).fold(f64::INFINITY, f64::min);
    let loud_verses: Vec<Value> = verses
        .iter()
        .filter(|verse| energy(verse, &sizes) >= calmest_chorus * 0.9)
        .map(|verse| json!({ "section": verse["section"], "from": verse["from"], "says": format!("{} at {:.1} s is as full as the calmest of the big sections (energy {:.2} against {:.2}): lower its level or light fewer groups", verse["section"].as_str().unwrap_or_default(), verse["from"].as_f64().unwrap_or(0.0), energy(verse, &sizes), calmest_chorus) }))
        .collect();
    let names = |list: &[&Value]| list.iter().filter_map(|s| s["section"].as_str()).collect::<Vec<_>>().join(", ");
    let compared = if verses.is_empty() || choruses.is_empty() {
        format!(
            "nothing to compare: {} (calm: a verse; {BIG_SAYS})",
            if verses.is_empty() && choruses.is_empty() {
                "no verse and no chorus".to_owned()
            } else if verses.is_empty() {
                format!("no verse (big: {})", names(&choruses))
            } else {
                format!("no chorus (calm: {})", names(&verses))
            }
        )
    } else {
        format!("compared calm {} with big {} ({BIG_SAYS})", names(&verses), names(&choruses))
    };
    said(
        "verses_calmer_than_choruses",
        !verses.is_empty() && !choruses.is_empty(),
        loud_verses,
        Some(compared),
    );

    // 3. A hit at every hit marker.
    let shown = shows(project);
    let clips: Vec<Value> = shown["items"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|item| item["clips"].as_array().cloned().unwrap_or_default())
        .collect();
    let hit_markers: Vec<&marker::Marker> = project
        .marks
        .markers()
        .iter()
        .filter(|m| {
            ["hit", "drop", "stab", "accent"]
                .iter()
                .any(|word| m.name.to_lowercase().contains(word))
        })
        .collect();
    let missed: Vec<Value> = hit_markers
        .iter()
        .filter(|marker| {
            !clips.iter().any(|clip| {
                let starts = (clip["from"].as_f64().unwrap_or(f64::MAX) - marker.at).abs() <= 0.25;
                let short = clip["end_beat"].as_f64().unwrap_or(0.0) - clip["start_beat"].as_f64().unwrap_or(0.0) <= 4.0;
                starts && (short || clip["priority"].as_u64().unwrap_or(2) >= 3)
            })
        })
        .map(|marker| {
            let at = place_of(&project.tempo, marker.at);
            json!({ "marker": marker.name, "at": at, "says": format!("no hit at the marker {} (bar {}): place a short clip there, a bar or less, priority 4, on a lane of its own", marker.name, at["bar"]) })
        })
        .collect();
    said(
        "hits_on_hit_markers",
        !hit_markers.is_empty(),
        missed,
        hit_markers
            .is_empty()
            .then(|| "doesn't apply: no marker is named hit, drop, stab or accent".to_owned()),
    );

    // 4. Movers used and aimed.
    let movers: Vec<fixture::ChanId> = project
        .patch
        .fixtures()
        .filter(|p| project.fixtures.get(&p.fixture.fixture_type).is_some_and(|t| t.movement.is_some()))
        .map(|p| p.fixture.chan)
        .collect();
    let mover_groups: Vec<&patch::Group> = project
        .patch
        .groups()
        .iter()
        .filter(|g| !g.chans.is_empty() && g.chans.iter().all(|c| movers.contains(c)))
        .collect();
    let mut mover_findings: Vec<Value> = findings
        .iter()
        .filter(|f| matches!(f["kind"].as_str(), Some("never_aimed" | "not_aimed_as_pressed")))
        .map(|f| json!({ "says": f["says"] }))
        .collect();
    for group in &mover_groups {
        let used = sections
            .iter()
            .any(|s| s["groups"][&group.name]["lit"].as_f64().unwrap_or(0.0) > 0.0);
        if !used {
            mover_findings.push(json!({ "group": group.name, "says": format!("the movers ({}) are never used: give them a lane with a look and a position in the bigger sections", group.name) }));
        }
    }
    said(
        "movers_used_and_aimed",
        !movers.is_empty(),
        mover_findings,
        movers.is_empty().then(|| "doesn't apply: the rig has no movers".to_owned()),
    );

    // 5. Colours through the scheme in use.
    let scheme = project
        .show
        .palettes
        .scheme
        .as_ref()
        .and_then(|name| project.show.palettes.schemes.iter().find(|s| &s.name == name));
    let direct: BTreeMap<String, usize> = clips
        .iter()
        .filter_map(|clip| clip["content"]["palettes"]["colour"].as_str().map(str::to_owned))
        .filter(|colour| scheme.is_some_and(|scheme| !scheme.slots.contains_key(colour)))
        .fold(BTreeMap::new(), |mut counted, colour| {
            *counted.entry(colour).or_default() += 1;
            counted
        });
    let scheme_findings: Vec<Value> = direct
        .iter()
        .map(|(colour, n)| {
            let slots: Vec<&String> = scheme.map(|s| s.slots.keys().collect()).unwrap_or_default();
            json!({ "colour": colour, "clips": n, "says": format!("{n} clips name {colour} directly while the scheme {} is in use: name a slot ({}) so changing the scheme recolours the show", scheme.map_or("", |s| s.name.as_str()), slots.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) })
        })
        .collect();
    said(
        "colours_through_the_scheme",
        scheme.is_some(),
        scheme_findings,
        scheme.is_none().then(|| "doesn't apply: no colour scheme is in use".to_owned()),
    );

    // 5b. What renders is what was pressed: each group's colour in each
    // section, as the check sees it, against the palette (or scheme slot)
    // pressed or named there.
    let not_as_pressed: Vec<Value> = findings
        .iter()
        .filter(|f| f["kind"] == "not_as_pressed")
        .map(|f| json!({ "group": f["group"], "section": f["section"], "says": f["says"] }))
        .collect();
    let compared = checked["colours"].as_array().map_or(0, Vec::len);
    said(
        "colours_as_pressed",
        compared > 0,
        not_as_pressed,
        Some(if compared > 0 {
            format!("{compared} group colours compared, a group's pressed colour in a section against what renders there")
        } else {
            "doesn't apply: no clip asks a group for a colour (a press of a colour entry, or a look's colour, on a group)".to_owned()
        }),
    );

    // 6. No section looking the same as the one before.
    let mut repeats = Vec::new();
    for pair in sections.windows(2) {
        let (before, now) = (&pair[0], &pair[1]);
        let name = now["section"].as_str().unwrap_or_default();
        if same_look(before, now) && !same_ok.contains(&name.to_lowercase()) && !look_of(now).iter().all(|(_, level, _, _)| *level == 0) {
            repeats.push(json!({ "section": name, "from": now["from"], "says": format!("{} at {:.1} s looks the same as {} before it: change a colour, level or movement, or declare it (declared.same)", name, now["from"].as_f64().unwrap_or(0.0), before["section"].as_str().unwrap_or_default()) }));
        }
    }
    said(
        "each_section_its_own_look",
        sections.len() > 1,
        repeats,
        (sections.len() < 2).then(|| "doesn't apply: one section, nothing before it to differ from".to_owned()),
    );

    // 7. Hits follow the drums: when the song has drum onsets, hits land
    // on them, the big ones get one, and they're not so dense they flicker.
    let busy_ok: Vec<i64> = args["declared"]["busy_bars"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .collect();
    let (drums, found) = hits_follow_the_drums(project, &shown, &busy_ok);
    said("hits_follow_the_drums", drums, found, (!drums).then(|| "doesn't apply: no drum onsets among the markers (a marker named kick, snare, crash… is one) and no Hits track; lighting_hits reads both".to_owned()));

    let applying: Vec<&Value> = rules.iter().filter(|r| r["applies"] == true).collect();
    let passed = applying.iter().filter(|r| r["passed"] == true).count();
    Ok(
        json!({ "rules": rules, "score": format!("{passed}/{}", applying.len()), "ok": passed == applying.len(), "check_ok": checked["ok"] }),
    )
}

/// The kinds a light hit suits whatever their strength: cymbals, and the
/// band's own hit markers.
const BIG: &[&str] = &["crash", "cymbal", "china", "splash", "hit", "stab", "accent"];

/// The band's hit markers, which `drum_hits` reads as onsets too: not the
/// drums.
const BANDS: &[&str] = &["hit", "stab", "accent"];

/// Whether a light hit suits `onset`: a cymbal or a band's hit, or a snare
/// at 80% or more.
fn suits(onset: &drum_hits::Onset) -> bool {
    BIG.contains(&onset.kind.as_str()) || (onset.kind == "snare" && onset.strength >= 0.8)
}

/// Of `onsets`, those a hit suits, at most one per beat and two per bar (a
/// cymbal before a snare, then the stronger, then the earlier), in time
/// order: what the review's density rule passes.
fn picks(onsets: &[drum_hits::Onset]) -> Vec<&drum_hits::Onset> {
    let rank = |o: &drum_hits::Onset| (BIG.contains(&o.kind.as_str()), o.strength);
    let mut per_beat: BTreeMap<i64, &drum_hits::Onset> = BTreeMap::new();
    for onset in onsets.iter().filter(|o| suits(o)) {
        let beat = onset.beats.floor() as i64;
        if per_beat.get(&beat).is_none_or(|kept| rank(onset) > rank(kept)) {
            per_beat.insert(beat, onset);
        }
    }
    let mut per_bar: BTreeMap<i32, Vec<&drum_hits::Onset>> = BTreeMap::new();
    for onset in per_beat.into_values() {
        per_bar.entry(onset.bar).or_default().push(onset);
    }
    let mut kept: Vec<&drum_hits::Onset> = per_bar
        .into_values()
        .flat_map(|mut bar| {
            bar.sort_by(|a, b| {
                rank(b)
                    .partial_cmp(&rank(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.seconds.total_cmp(&b.seconds))
            });
            bar.truncate(PER_BAR);
            bar
        })
        .collect();
    kept.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    kept
}

/// The most hits a bar takes before they read as flicker.
const PER_BAR: usize = 2;

/// `lighting.hits`: where the drums hit ([`drum_hits::hits`]), and per
/// section the onsets a hit suits.
fn hits(project: &ProjectState) -> Value {
    let found = drum_hits::hits_with(&project.marks, project.items.all(), &project.tempo);
    let tracked = track_hits(project);
    let picked: Vec<Value> = found
        .sections
        .iter()
        .map(|section| {
            let mut onsets: Vec<Value> = picks(&section.onsets).into_iter().map(|o| json!(o)).collect();
            onsets.extend(
                tracked
                    .iter()
                    .filter(|h| h["seconds"].as_f64().is_some_and(|at| section.from <= at && at < section.to))
                    .cloned(),
            );
            onsets.sort_by(|a, b| {
                a["seconds"]
                    .as_f64()
                    .unwrap_or(0.0)
                    .total_cmp(&b["seconds"].as_f64().unwrap_or(0.0))
            });
            json!({ "section": section.name, "from": round(section.from), "to": round(section.to), "onsets": onsets })
        })
        .collect();
    let mut answer = serde_json::to_value(&found).unwrap_or_default();
    answer["picks"] = json!(picked);
    answer["track_hits"] = json!(tracked);
    answer["note"] = json!(
        "Place hits on `picks` (one lighting.place with `placements`), a beat or less each, on a hit column or at priority 4: a hit on every kick is hundreds of clips and reads as flicker."
    );
    answer
}

/// The hits a session keeps on a track of its own (a track named for hits,
/// `Hits`, `Band hits`): each MIDI note of its items, or each item where it
/// isn't MIDI, as an onset of kind `track` with its track, strength (the
/// note's velocity), seconds, bar, beat and beats.
fn track_hits(project: &ProjectState) -> Vec<Value> {
    let tempo = &project.tempo;
    let mut found = Vec::new();
    for track in project.tracks.all().iter().filter(|t| t.name.to_lowercase().contains("hit")) {
        for item in project
            .items
            .all()
            .iter()
            .filter(|i| i.track == track.id && !i.muted && i.kind != lighting_item::KIND)
        {
            let mut at = |seconds: f64, strength: f64| {
                if seconds < item.position - NEAR || seconds > item.position + item.length + NEAR {
                    return;
                }
                let bar = tempo.bar_at(Seconds(seconds));
                found.push(json!({ "kind": "track", "track": track.name, "strength": round(strength), "seconds": round(seconds), "bar": bar.bar, "beat": round(f64::from(bar.beat) + bar.fraction), "beats": round(tempo.beats_at(Seconds(seconds)).0), "section": section_at(project, seconds) }));
            };
            match midi_item::MidiItem::from_data(&item.data).filter(|_| item.kind == midi_item::KIND) {
                Some(midi) => {
                    let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
                    let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
                    for note in midi.notes.values() {
                        let beats = origin + note.start as f64 / midi_item::TICKS_PER_QUARTER as f64 / rate;
                        at(tempo.seconds_at(Beats(beats)).0, f64::from(note.velocity) / 127.0);
                    }
                }
                None => at(item.position, 1.0),
            }
        }
    }
    found.sort_by(|a, b| {
        a["seconds"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&b["seconds"].as_f64().unwrap_or(0.0))
    });
    found
}

/// The hit clips of `shown` (`lighting.shows`' answer): on a lane playing a
/// hit-tier column, or at priority 4; a bar or less. Each one's start and
/// section, in seconds.
fn hit_clips(project: &ProjectState, shown: &Value) -> Vec<f64> {
    let hit_columns: Vec<u64> = project
        .show
        .desk
        .columns
        .iter()
        .filter(|c| c.tier == playback::Tier::Hit)
        .map(|c| u64::from(c.id.0))
        .collect();
    let mut starts = Vec::new();
    for item in shown["items"].as_array().into_iter().flatten() {
        let on_hit_column = |lane: &Value| {
            item["lanes"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|l| l["lane"] == *lane && l["column"].as_u64().is_some_and(|c| hit_columns.contains(&c)))
        };
        for clip in item["clips"].as_array().into_iter().flatten() {
            let short = clip["end_beat"].as_f64().unwrap_or(0.0) - clip["start_beat"].as_f64().unwrap_or(0.0) <= 4.0;
            if short && (clip["priority"].as_u64().unwrap_or(2) >= 4 || on_hit_column(&clip["lane"])) {
                starts.push(clip["from"].as_f64().unwrap_or(0.0));
            }
        }
    }
    starts
}

/// The review's seventh rule: whether it applies (the song has drum
/// onsets), and its findings. Hits land on an onset or a marker; a
/// section with cymbals gets one; no section has more than two a bar.
fn hits_follow_the_drums(project: &ProjectState, shown: &Value, busy_ok: &[i64]) -> (bool, Vec<Value>) {
    let mut found = drum_hits::hits_with(&project.marks, project.items.all(), &project.tempo);
    // A session's Hits track counts as the drums do: each of its notes an
    // onset (kind `track`), placed, covered and counted the same way.
    for hit in track_hits(project) {
        let onset = drum_hits::Onset {
            kind: "track".into(),
            strength: hit["strength"].as_f64().unwrap_or(1.0) as f32,
            seconds: hit["seconds"].as_f64().unwrap_or(0.0),
            bar: hit["bar"].as_i64().unwrap_or(1) as i32,
            beat: hit["beat"].as_f64().unwrap_or(1.0),
            beats: hit["beats"].as_f64().unwrap_or(0.0),
        };
        match found.sections.iter_mut().find(|s| s.from <= onset.seconds && onset.seconds < s.to) {
            Some(section) => section.onsets.push(onset),
            None => found.outside.push(onset),
        }
    }
    let onsets: Vec<&drum_hits::Onset> = found.sections.iter().flat_map(|s| &s.onsets).chain(&found.outside).collect();
    let drums = onsets.iter().filter(|o| !BANDS.contains(&o.kind.as_str())).count();
    let starts = hit_clips(project, shown);
    if drums == 0 && starts.is_empty() {
        return (false, Vec::new());
    }
    let mut findings = busy_bars(project, &starts, busy_ok);
    if drums == 0 {
        // Hits with no drums to follow: only how many a bar is judged.
        return (true, findings);
    }
    if starts.is_empty() {
        let picked: usize = found.sections.iter().map(|s| picks(&s.onsets).len()).sum();
        findings.push(json!({ "says": format!("the drums hit {drums} times and no hit is placed: place hits on lighting.hits' {picked} picks (crashes, strong snares), all in one lighting.place with placements") }));
        return (true, findings);
    }
    let near = |at: f64| {
        onsets.iter().any(|o| (o.seconds - at).abs() <= 0.08) || project.marks.markers().iter().any(|m| (m.at - at).abs() <= 0.08)
    };
    let stray: Vec<f64> = starts.iter().copied().filter(|at| !near(*at)).collect();
    if let Some(first) = stray.first() {
        findings.push(json!({ "at": round(*first), "says": format!("{} hits land on no drum onset or marker (the first at {first:.2} s): move them onto lighting.hits' onsets", stray.len()) }));
    }
    for section in &found.sections {
        let inside = starts.iter().filter(|at| section.from <= **at && **at < section.to).count();
        let bars = (project.tempo.bar_at(Seconds(section.to)).bar - project.tempo.bar_at(Seconds(section.from)).bar).max(1) as usize;
        if inside > PER_BAR * bars {
            findings.push(json!({ "section": section.name, "from": round(section.from), "says": format!("{inside} hits in the {} bars of {}: more than two a bar reads as flicker; keep the crashes and strongest snares (lighting.hits' picks)", bars, section.name) }));
        }
        let cymbals = section
            .onsets
            .iter()
            .filter(|o| BIG.contains(&o.kind.as_str()) && !BANDS.contains(&o.kind.as_str()))
            .count();
        let tracked = section.onsets.iter().filter(|o| o.kind == "track").count();
        if cymbals > 0 && inside == 0 {
            findings.push(json!({ "section": section.name, "from": round(section.from), "says": format!("{} has {cymbals} cymbal hits and no light hit: place one on its crashes", section.name) }));
        } else if tracked > 0 && inside == 0 {
            findings.push(json!({ "section": section.name, "from": round(section.from), "says": format!("{} has {tracked} hits on the Hits track and no light hit: place them (lighting_hits' picks of kind track)", section.name) }));
        }
    }
    (true, findings)
}

/// Each bar holding more than [`PER_BAR`] hits (`starts`, seconds), unless
/// declared (`busy_ok`, bars: a figure the band plays, stab for stab).
fn busy_bars(project: &ProjectState, starts: &[f64], busy_ok: &[i64]) -> Vec<Value> {
    let mut per_bar: BTreeMap<i32, usize> = BTreeMap::new();
    for at in starts {
        *per_bar.entry(project.tempo.bar_at(Seconds(at + NEAR)).bar).or_default() += 1;
    }
    per_bar
        .into_iter()
        .filter(|(bar, n)| *n > PER_BAR && !busy_ok.contains(&i64::from(*bar)))
        .map(|(bar, n)| {
            let at = seconds_of_bar(&project.tempo, bar, 1.0);
            json!({ "bar": bar, "hits": n, "section": section_at(project, at), "says": format!("{n} hits in bar {bar}: more than two a bar reads as flicker; keep the strongest two, or, if it's a figure the band plays stab for stab, declare it (declared.busy_bars: [{bar}])") })
        })
        .collect()
}

/// What an orchestrator needs to hand a song to an agent, from its project
/// alone (`studio light-set` reads each song's saved text into one): its
/// sections and where they come from, whether it's lit already, and its
/// length. `chart_written`: the song has a chart of its own (its sections,
/// with no regions, come from it once Studio reads it).
pub fn facts(project: &ProjectState) -> Value {
    let regions = project.marks.regions().len();
    let lighting: Vec<&item::Item> = project.items.all().iter().filter(|item| item.kind == lighting_item::KIND).collect();
    let clips: usize = lighting
        .iter()
        .filter_map(|item| LightingItem::from_data(&item.data))
        .map(|item| item.clips.len())
        .sum();
    let chart_written = project.chart.text.as_deref().is_some_and(|text| !text.trim().is_empty());
    json!({
        "sections": regions,
        "sections_from": if regions > 0 { "regions" } else if chart_written { "chart" } else { "none" },
        "chart_written": chart_written,
        "lit": { "items": lighting.len(), "clips": clips },
        "length": round(song_length(project)),
        "tempo": { "bpm": project.tempo.bpm, "changes": project.tempo.points().len() },
        "fixtures": project.patch.fixtures().count(),
    })
}

/// The song beyond its form (`lighting.brief`): tempo, key, markers, and
/// per section who plays.
fn brief(project: &ProjectState, chart: Option<&Value>) -> Value {
    let tempo = &project.tempo;
    let changes: Vec<Value> = tempo
        .points()
        .iter()
        .map(|point| json!({ "at": place_of(tempo, point.at), "bpm": point.bpm, "signature": point.signature }))
        .collect();
    let markers: Vec<Value> = project
        .marks
        .markers()
        .iter()
        .map(|marker| json!({ "name": marker.name, "at": place_of(tempo, marker.at), "section": section_at(project, marker.at) }))
        .collect();
    // The tracks with an unmuted audio or MIDI item sounding in a span:
    // the band, not its guides (a chord, chart, lyrics, click or video
    // track).
    let playing = |from: f64, to: f64| -> Vec<String> {
        let mut names: Vec<String> = project
            .items
            .all()
            .iter()
            .filter(|item| {
                matches!(item.kind.as_str(), "audio" | "midi") && !item.muted && item.position < to && item.position + item.length > from
            })
            .filter(|item| !guide_track(project, item.track))
            .filter_map(|item| project.tracks.get(item.track).map(|track| track.name.clone()))
            .collect();
        names.sort();
        names.dedup();
        names
    };
    // Who enters and leaves, against the section before on the same ruler
    // lane: a region on another lane (a note, a lyric) isn't the section
    // before.
    let mut before: BTreeMap<Option<u32>, Vec<String>> = BTreeMap::new();
    let mut sections: Vec<Value> = project
        .marks
        .regions()
        .iter()
        .map(|region| {
            let now = playing(region.start, region.end);
            let was = before.get(&region.lane).cloned().unwrap_or_default();
            let enter: Vec<&String> = now.iter().filter(|name| !was.contains(name)).collect();
            let leave: Vec<&String> = was.iter().filter(|name| !now.contains(name)).collect();
            let answer = json!({
                "name": region.name,
                "start": place_of(tempo, region.start),
                "end": place_of(tempo, region.end),
                "playing": now, "density": now.len(), "enter": enter, "leave": leave,
            });
            before.insert(region.lane, now);
            answer
        })
        .collect();
    let densities: Vec<u64> = sections.iter().filter_map(|s| s["density"].as_u64()).collect();
    let playing_in = densities.iter().filter(|d| **d > 0).count();
    let density_says = match densities.iter().max() {
        None => None,
        Some(0) => Some("tells nothing: no audio or MIDI track plays in any section (the song's guides, chord, chart, lyrics, click and video tracks, aren't counted)".to_owned()),
        Some(top) if densities.iter().all(|d| d == top) => Some(format!("tells nothing: the same {top} tracks play in every section")),
        Some(_) if playing_in < 2 => Some(format!("tells nothing: the band's tracks play in {playing_in} section of {} (the rest are guides or empty)", densities.len())),
        Some(_) => None,
    };
    let chart = chart.map_or_else(
        || json!({ "says": "the song has no chart of its own" }),
        |chart| chart_cues(chart, tempo, project.marks.regions()),
    );
    // The chart's dynamic in force at each section's start: where the
    // energy is, said by whoever wrote the chart.
    let dynamics: Vec<(f64, String)> = chart["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "dynamic")
        .filter_map(|e| Some((e["at"]["seconds"].as_f64()?, e["what"].as_str()?.to_owned())))
        .collect();
    for (section, region) in sections.iter_mut().zip(project.marks.regions()) {
        if let Some((_, what)) = dynamics
            .iter()
            .rfind(|(at, _)| *at <= region.start + NEAR)
            .or_else(|| dynamics.iter().find(|(at, _)| *at < region.end))
        {
            section["dynamic"] = json!(what);
        }
        if density_says.is_some()
            && let Some(fields) = section.as_object_mut()
        {
            for field in ["playing", "density", "enter", "leave"] {
                fields.remove(field);
            }
        }
    }
    json!({
        "tempo": { "bpm": tempo.bpm, "signature": tempo.signature, "changes": changes },
        "key": project.key.key(),
        "markers": markers,
        "sections": sections,
        "density": density_says.unwrap_or_else(|| "per section, how many of the band's audio and MIDI tracks play (guide tracks aren't counted), and who enters and leaves: more is fuller".to_owned()),
        "chart": chart,
        "loudness": null,
        "loudness_note": "not measured: nothing Studio keeps holds a section's loudness (the listen cache keeps recordings, not measurements), and measuring renders the song. Each section's `dynamic` (the chart's, in force at its start) and density (how many tracks play, when it tells anything) are the honest picture of where the energy is.",
    })
}

/// Whether a track named `name` is a guide, not the band: a chord, chart,
/// lyrics, reference, click, count or video track.
fn guide(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "chord",
        "chart",
        "lyric",
        "reference",
        "click",
        "count",
        "video",
        "guide",
        "cue",
        "measure",
        "sections",
        "song name",
        "tempo",
        "tuning",
        "marker",
        "timecode",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// Whether `track` is a guide: named as one, or in a guide folder (the
/// session's Guide family: MEASURES, SECTIONS +CC, SONG NAME, TEMPO…).
fn guide_track(project: &ProjectState, track: track::TrackId) -> bool {
    let mut at = project.tracks.get(track);
    while let Some(now) = at {
        if guide(&now.name) {
            return true;
        }
        at = now.parent.and_then(|parent| project.tracks.get(parent));
    }
    false
}

/// What a chart's text (Keyflow) says per section beyond its chords:
/// each section's header as written and, where the summary lists the same
/// number of sections, its name and first bar; its dynamics (`dyn mf`,
/// hairpins), a key change (`#C`, `bF` on the header), a tempo change
/// (`->84bpm`), how many accented hits (`>`), stops (`!STOP`, `\stop`) and
/// fermatas, and its cues (`@drums "Drums in"`, quoted text).
fn chart_cues(chart: &Value, tempo: &TempoMap, regions: &[marker::Region]) -> Value {
    let text = chart["text"].as_str().unwrap_or_default();
    let parsed = keyflow_lang::text::chart::parse_chart(text).ok();
    // The bars before chart bar 1: the summary's, else the chart's own count.
    let count_in = chart["count_in"]
        .as_i64()
        .map(|n| n as i32)
        .or_else(|| {
            parsed.as_ref().map(|c| {
                c.sections
                    .iter()
                    .filter(|s| s.section.section_type.is_compact())
                    .map(|s| s.measures().len() as i32)
                    .sum()
            })
        })
        .unwrap_or(0);
    let named = chart["sections"].as_array().cloned().unwrap_or_default();
    // Where the chart's bar 1 sits in the session: as placed, its sections
    // on the session's regions, not where its text's count-in would put it.
    let offset = placed_offset(tempo, regions, &named, count_in);
    let header = |line: &str| -> Option<(String, Option<String>)> {
        let line = line.trim();
        let (label, rest) = if line.starts_with('[') {
            let close = line.find(']')?;
            (&line[..=close], line[close + 1..].trim())
        } else {
            let mut words = line.splitn(2, ' ');
            let label = words.next()?;
            (label, words.next().unwrap_or("").trim())
        };
        let bracketed = label.starts_with('[');
        if !bracketed && !(label.len() >= 2 && label.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())) {
            return None;
        }
        let mut rest = rest.split_whitespace();
        rest.next()?.parse::<u32>().ok()?;
        let key = rest
            .find(|w| (w.starts_with('#') || w.starts_with('b')) && w[1..].starts_with(|c: char| ('A'..='G').contains(&c)))
            .map(|w| w[1..].to_owned());
        Some((label.trim_matches(['[', ']']).to_owned(), key))
    };
    let initial_key = text.lines().find_map(|line| {
        line.trim()
            .strip_prefix('#')
            .and_then(|rest| rest.split_whitespace().next())
            .map(str::to_owned)
    });
    let mut sections: Vec<Value> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((label, key)) = header(trimmed) {
            sections.push(json!({ "header": trimmed, "label": label, "key_change": key, "dynamics": [], "tempo_change": null, "accents": 0, "stops": 0, "fermatas": 0, "cues": [] }));
            continue;
        }
        let Some(section) = sections.last_mut() else { continue };
        if let Some(level) = trimmed.strip_prefix("dyn ") {
            section["dynamics"].as_array_mut().expect("a list").push(json!(level.trim()));
        } else if let Some(rest) = trimmed.strip_prefix("hairpin ") {
            let way = if rest.starts_with('<') { "crescendo" } else { "diminuendo" };
            section["dynamics"].as_array_mut().expect("a list").push(json!(way));
        }
        if trimmed.starts_with("[lyrics")
            || trimmed.starts_with("@1")
            || trimmed.starts_with("@2")
            || trimmed.starts_with("@3")
            || trimmed.starts_with("@4")
        {
            continue;
        }
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let count = |test: &dyn Fn(&str) -> bool| words.iter().filter(|w| test(w)).count() as u64;
        let accents = count(&|w| w.starts_with('>') && !w.starts_with("->"));
        let stops = count(&|w| w.eq_ignore_ascii_case("!stop") || w == "\\stop");
        let fermatas = count(&|w| w == "\\fermata");
        for (field, more) in [("accents", accents), ("stops", stops), ("fermatas", fermatas)] {
            section[field] = json!(section[field].as_u64().unwrap_or(0) + more);
        }
        if let Some(bpm) = words.iter().find_map(|w| w.strip_prefix("->").and_then(|w| w.strip_suffix("bpm"))) {
            section["tempo_change"] = json!(bpm.parse::<f64>().ok());
        }
        let mut quoted = trimmed.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>();
        section["cues"]
            .as_array_mut()
            .expect("a list")
            .extend(quoted.drain(..).map(Value::from));
    }
    if sections.len() == named.len() {
        for (section, summary) in sections.iter_mut().zip(&named) {
            section["name"] = summary["name"].clone();
            if let Some(first) = summary["first_bar"].as_i64() {
                let at = chart_place(tempo, offset, first as i32, 0, 0);
                section["bar"] = at["bar"].clone();
                section["chart_bar"] = json!(first);
                section["seconds"] = at["seconds"].clone();
            }
            section["bars"] = summary["bars"].clone();
        }
    }
    let events = parsed.as_ref().map(|chart| chart_events(chart, tempo, offset)).unwrap_or_default();
    json!({
        "initial_key": initial_key,
        "count_in": count_in,
        "bar_one": 1 + offset,
        "sections": sections,
        "events": events,
        "says": "From the chart's own text: dynamics (pp to ff, crescendo, diminuendo) say where the energy goes; accents and stops are the band's hits (light them: `events` gives each its seconds, bar and beat); a key change is a natural place to change colour. `bar` is the project's bar, as lighting_song and lighting_place's `at.bars` count; `chart_bar` is the chart's own number (1 after the count-in).",
    })
}

/// How many bars the session's bars are past the chart's (chart bar 1 is
/// session bar `1 + offset`): the shift that puts the most of the chart's
/// sections (`named`, the summary's, by first bar) on the starts of the
/// session's regions, as the import places a chart (its bar 1 on the
/// region its sections line up with: Drive To LA's on the verse, past a
/// 4-bar intro its text doesn't have); the text's own count-in when no
/// shift lines up more.
fn placed_offset(tempo: &TempoMap, regions: &[marker::Region], named: &[Value], count_in: i32) -> i32 {
    let starts: Vec<i32> = regions.iter().map(|r| tempo.bar_at(Seconds(r.start + NEAR)).bar).collect();
    let firsts: Vec<i32> = named.iter().filter_map(|s| s["first_bar"].as_i64().map(|b| b as i32)).collect();
    let lined_up = |offset: i32| firsts.iter().filter(|first| starts.contains(&(*first + offset))).count();
    let by_count_in = lined_up(count_in);
    let candidates = firsts
        .first()
        .map(|first| starts.iter().map(|start| start - first).collect::<Vec<_>>())
        .unwrap_or_default();
    candidates
        .into_iter()
        .map(|offset| (offset, lined_up(offset)))
        .filter(|(_, n)| *n > by_count_in)
        .max_by_key(|(offset, n)| (*n, -offset.abs()))
        .map_or(count_in, |(offset, _)| offset)
}

/// Where chart bar `chart_bar` (1 after the count-in), `beat` (from 0) and
/// `subdivision` (thousandths of a beat) falls on the project's timeline:
/// its seconds, the project's bar and beat, and the chart's own bar.
fn chart_place(tempo: &TempoMap, count_in: i32, chart_bar: i32, beat: i32, subdivision: i32) -> Value {
    let bar = chart_bar + count_in;
    let seconds = seconds_of_bar(tempo, bar.max(1), f64::from(beat + 1) + f64::from(subdivision) / 1000.0);
    json!({ "seconds": round(seconds), "bar": bar, "beat": round(f64::from(beat + 1) + f64::from(subdivision) / 1000.0), "chart_bar": chart_bar })
}

/// Every timed thing a chart marks beyond its chords, in order: accented
/// hits, stops and fermatas (on a chord), cues (`@drums "…"`), dynamics
/// (`dyn mf`, `<Build>`) and key changes, each with its seconds, the
/// project's bar and beat, and the chart's own bar. A repeat's bars count
/// once (as written).
fn chart_events(chart: &chord_chart::chart::Chart, tempo: &TempoMap, count_in: i32) -> Vec<Value> {
    let mut events = Vec::new();
    let mut next_bar = 0;
    for (index, section) in chart.sections.iter().enumerate() {
        let kind = &section.section.section_type;
        if kind.is_compact() || matches!(kind, chord_chart::sections::SectionType::End) {
            continue;
        }
        let first_bar = section
            .measures()
            .iter()
            .find_map(|m| m.chords.first().map(|c| c.position.total_duration.measure))
            .unwrap_or(next_bar);
        if chart.key_changes.iter().any(|k| k.position.section_index == index) {
            for key in chart.key_changes.iter().filter(|k| k.position.section_index == index) {
                events.push(
                    json!({ "kind": "key", "what": key.to_key.to_string(), "at": chart_place(tempo, count_in, first_bar + 1, 0, 0) }),
                );
            }
        }
        for measure in section.measures() {
            let bar = measure.chords.first().map_or(next_bar, |c| c.position.total_duration.measure);
            next_bar = bar + 1;
            for chord in &measure.chords {
                let at = chord.position.total_duration;
                let place = || chart_place(tempo, count_in, at.measure + 1, at.beat, at.subdivision);
                if chord.commands.iter().any(|c| c.is_accent()) {
                    events.push(json!({ "kind": "accent", "what": chord.full_symbol, "at": place() }));
                }
                if chord.commands.iter().any(|c| c.is_stop()) {
                    events.push(json!({ "kind": "stop", "what": chord.full_symbol, "at": place() }));
                }
                if chord.commands.iter().any(|c| matches!(c, chord_chart::chart::Command::Fermata)) {
                    events.push(json!({ "kind": "fermata", "what": chord.full_symbol, "at": place() }));
                }
            }
            for cue in &measure.text_cues {
                let beat = cue.beat.map_or(0, |b| i32::from(b).saturating_sub(1).max(0));
                events.push(json!({ "kind": "cue", "what": cue.text, "at": chart_place(tempo, count_in, bar + 1, beat, 0) }));
            }
            for dynamic in &measure.classical_dynamics {
                events.push(json!({ "kind": "dynamic", "what": format!("{:?}", dynamic.level).to_lowercase(), "at": chart_place(tempo, count_in, bar + 1, i32::from(dynamic.beat).saturating_sub(1).max(0), 0) }));
            }
            for marking in &measure.dynamics {
                events.push(json!({ "kind": "dynamic", "what": marking.text, "at": chart_place(tempo, count_in, bar + 1, marking.beat.map_or(0, i32::from), 0) }));
            }
        }
    }
    events
}

/// The chart's sections (`read.get_chart`'s answer) as regions on the
/// timeline: chart bar `n` is the tempo map's bar `n + count_in`.
fn chart_regions(tempo: &TempoMap, chart: &Value) -> Vec<marker::Region> {
    let count_in = chart["count_in"].as_i64().unwrap_or(0) as i32;
    let at_bar = |bar: i32| seconds_of_bar(tempo, bar.max(1), 1.0);
    chart["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(n, section)| {
            let first = section["first_bar"].as_i64()? as i32 + count_in;
            let bars = section["bars"].as_i64()? as i32;
            (bars > 0).then(|| marker::Region {
                id: marker::MarkId(1_000_000 + n as u64),
                start: at_bar(first),
                end: at_bar(first + bars),
                name: section["name"].as_str().unwrap_or("Section").to_owned(),
                color: None,
                lane: None,
                number: None,
            })
        })
        .collect()
}

/// The song's length: its last region, marker or item's end.
fn song_length(project: &ProjectState) -> f64 {
    let regions = project.marks.regions().iter().map(|region| region.end);
    let markers = project.marks.markers().iter().map(|marker| marker.at);
    let items = project
        .items
        .all()
        .iter()
        .filter(|item| item.kind != lighting_item::KIND)
        .map(|item| item.position + item.length);
    regions.chain(markers).chain(items).fold(0.0, f64::max)
}

/// Where bar `bar`, beat `beat` (from 1, with its fraction) is, in
/// seconds: the exact inverse of the place every read gives
/// ([`place_of`], the tempo map's `bar_at`), found by searching the beats
/// for where that place begins. The tempo map's own `seconds_at_bar` can
/// disagree with `bar_at` where meter points sit a hair off the barlines
/// (a recital session's tempo map, a point every bar): a hit written at
/// "bar 11 beat 2" landed a beat before where the song read bar 11 beat 2.
/// One conversion, so what's read is where it's written.
fn seconds_of_bar(tempo: &TempoMap, bar: i32, beat: f64) -> f64 {
    let wanted = (bar.max(1), beat.max(1.0));
    let reached = |beats: f64| {
        let at = tempo.bar_at_beats(Beats(beats));
        (at.bar, f64::from(at.beat) + at.fraction) >= (wanted.0, wanted.1 - 1e-9)
    };
    // A bracket: from 0 up to well past where the map's own sum puts it.
    let guess = tempo
        .beats_at_bar(tempo_map::BarPosition {
            bar: wanted.0,
            beat: wanted.1.floor() as i32,
            fraction: wanted.1.fract(),
        })
        .0;
    let (mut low, mut high) = (0.0_f64, guess.max(1.0) * 2.0 + 64.0);
    while !reached(high) {
        high *= 2.0;
    }
    for _ in 0..80 {
        let middle = (low + high) / 2.0;
        if reached(middle) { high = middle } else { low = middle }
    }
    tempo.seconds_at(Beats(high)).0
}

/// Where `at` seconds is: its seconds, bar, beat in the bar (from 1, with
/// its fraction: 2.5 is the and of two) and quarter-note beats.
fn place_of(tempo: &TempoMap, at: f64) -> Value {
    let bar = tempo.bar_at(Seconds(at + 1e-9));
    let beat = f64::from(bar.beat) + bar.fraction;
    // A beat a rounding short of the next is that beat.
    let beat = if (beat - beat.round()).abs() < 1e-6 {
        beat.round()
    } else {
        round(beat)
    };
    json!({ "seconds": round(at), "bar": bar.bar, "beat": beat, "beats": round(tempo.beats_at(Seconds(at)).0) })
}

/// How many bars a span from `start` to `end` seconds covers: its first
/// bar to its last, a span's edges a millisecond either side of a barline
/// on it (a 2-bar intro whose end rounds a hair past bar 3's start is 2
/// bars); a bar it ends in partway counts.
fn bars_between(tempo: &TempoMap, start: f64, end: f64) -> i32 {
    if end <= start {
        return 0;
    }
    let first = tempo.bar_at(Seconds(start + NEAR)).bar;
    let last = tempo.bar_at(Seconds((end - NEAR).max(start))).bar;
    last - first + 1
}

fn song(project: &ProjectState) -> Value {
    let tempo = &project.tempo;
    let sections: Vec<Value> = project
        .marks
        .regions()
        .iter()
        .map(|region| {
            let bars = bars_between(tempo, region.start, region.end);
            json!({
                "name": region.name,
                "start": place_of(tempo, region.start),
                "end": place_of(tempo, region.end),
                "bars": bars.max(0),
            })
        })
        .collect();
    let markers: Vec<Value> = project
        .marks
        .markers()
        .iter()
        .map(|marker| json!({ "name": marker.name, "at": place_of(tempo, marker.at) }))
        .collect();
    let changes: Vec<Value> = tempo.points().iter().map(|point| json!(point)).collect();
    let length = song_length(project);
    json!({
        "length": place_of(tempo, length),
        "tempo": { "bpm": tempo.bpm, "signature": tempo.signature, "changes": changes },
        "sections": sections,
        "markers": markers,
        "note": "Beats are quarter notes from the song's start; a lighting item from 0 s places clips at these beats.",
    })
}

fn rig(project: &ProjectState) -> Value {
    let groups = project.patch.groups();
    // How each group stands to the others, as the patch says it.
    let relations = project.patch.relations();
    let fixtures: Vec<Value> = project
        .patch
        .fixtures()
        .map(|patched| {
            let chan = patched.fixture.chan;
            let mover = project.fixtures.get(&patched.fixture.fixture_type).is_some_and(|t| t.movement.is_some());
            json!({
                "chan": chan,
                "name": patched.fixture.name,
                "type": patched.fixture.fixture_type,
                "mover": mover,
                "at": patched.placement.as_ref().map(|place| [round(place.position.x), round(place.position.y), round(place.position.z)]),
                "groups": groups.iter().filter(|group| group.chans.contains(&chan)).map(|group| group.name.clone()).collect::<Vec<_>>(),
                "tags": patched.tags,
                "cell": patched.cell,
                "wheel_guessed": project.fixtures.get(&patched.fixture.fixture_type).is_some_and(|t| !t.colour.wheel.is_empty() && t.colour.wheel_guessed),
                "master": project.patch.masters_of(&[chan]).first(),
            })
        })
        .collect();
    json!({
        "fixtures": fixtures,
        "groups": groups
            .iter()
            .map(|group| {
                let mut answer = json!({ "name": group.name, "count": group.chans.len() });
                if let Some(stands) = relations.iter().find(|r| r.name == group.name) {
                    for (field, names) in [("covers", &stands.covers), ("within", &stands.within), ("overlaps", &stands.overlaps), ("needs_master", &stands.needs_master), ("lamps_in", &stands.lamps_in)] {
                        if !names.is_empty() {
                            answer[field] = json!(names);
                        }
                    }
                }
                answer
            })
            .collect::<Vec<_>>(),
        "focus_points": project.patch.focus_points().iter().map(|point| json!(point)).collect::<Vec<_>>(),
        "roles": project.patch.bindings().roles.keys().collect::<Vec<_>>(),
    })
}

/// What a desk entry plays, in a word or two.
fn plays(content: &playback::Content) -> String {
    match content {
        playback::Content::Palette { palette } => format!(
            "{} {}",
            serde_json::to_value(palette.kind)
                .ok()
                .and_then(|k| k.as_str().map(str::to_owned))
                .unwrap_or_default(),
            palette.name
        ),
        playback::Content::Scene { scene } => format!("scene {scene}"),
        playback::Content::Off => "off".into(),
        playback::Content::Nothing => "nothing".into(),
    }
}

/// The desk: each column with its entries' names, narrowed by `args`'
/// `group` (its target's group) and `family`; with `full`, each entry's
/// id, what it plays and its mode, and from `live`
/// (`playback_read.desk_state`) what's live on the column and whose it is.
fn desk(project: &ProjectState, live: Option<&Value>, args: &Value) -> Value {
    let full = args["full"] == true;
    project
        .show
        .desk
        .columns
        .iter()
        .filter(|column| args["group"].as_str().is_none_or(|group| matches!(&column.target, Some(palette::Target::Group(g)) if g == group)))
        .filter(|column| args["family"].as_str().is_none_or(|family| json!(column.family) == json!(family)))
        .map(|column| {
            if !full {
                return json!({ "column": column.id.0, "name": column.name, "target": column.target, "family": column.family, "tier": column.tier, "entries": column.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>() });
            }
            let state = live.map(|live| &live["columns"][column.id.0.to_string()]).filter(|state| !state.is_null());
            json!({
                "column": column.id.0,
                "name": column.name,
                "target": column.target,
                "family": column.family,
                "tier": column.tier,
                "exclusive": column.exclusive,
                "entries": column.entries.iter().map(|e| json!({ "entry": e.id.0, "name": e.name, "plays": plays(&e.content), "mode": e.mode })).collect::<Vec<_>>(),
                "live": state.map_or_else(|| json!([]), |s| s["live"].clone()),
                "owner": state.map_or_else(|| json!("timeline"), |s| s["owner"]["owner"].clone()),
                "locked": state.is_some_and(|s| s["locked"] == true),
            })
        })
        .collect()
}

/// The desk in a line per group: its columns' ids by family, and how many
/// entries; counts over all. What a desk of a hundred columns answers
/// until a `group` or `family` asks for entries.
fn desk_summary(project: &ProjectState) -> Value {
    let columns = &project.show.desk.columns;
    let mut groups: Vec<(String, serde_json::Map<String, Value>, usize)> = Vec::new();
    for column in columns {
        let target = match &column.target {
            Some(palette::Target::Group(group)) => group.clone(),
            Some(other) => serde_json::to_string(other).unwrap_or_default(),
            None => "(no target)".to_owned(),
        };
        let family = json!(column.family).as_str().unwrap_or("other").to_owned();
        let at = groups.iter().position(|(name, _, _)| *name == target).unwrap_or_else(|| {
            groups.push((target.clone(), serde_json::Map::new(), 0));
            groups.len() - 1
        });
        groups[at].1.insert(family, json!(column.id.0));
        groups[at].2 += column.entries.len();
    }
    json!({
        "columns": columns.len(),
        "entries": columns.iter().map(|c| c.entries.len()).sum::<usize>(),
        "groups": groups.into_iter().map(|(group, columns, entries)| json!({ "group": group, "columns": columns, "entries": entries })).collect::<Vec<_>>(),
        "next": "lighting_palettes {\"group\": …} (or {\"family\": …}) gives those columns with their entries",
    })
}

/// A desk this big or smaller is answered whole; a bigger one by its
/// summary unless narrowed.
const WHOLE_DESK: usize = 24;

fn palettes(project: &ProjectState, known: &Known, live: Option<Value>, args: &Value) -> Value {
    let full = args["full"] == true;
    let narrowed = args["group"].is_string() || args["family"].is_string() || full;
    let columns = project.show.desk.columns.len();
    let desk = if narrowed || columns <= WHOLE_DESK {
        desk(project, live.as_ref(), args)
    } else {
        desk_summary(project)
    };
    if args["columns_only"] == true {
        return json!({ "desk": desk, "columns": columns });
    }
    let store = &project.show.palettes;
    let mut by_kind: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for palette in &store.palettes {
        let kind = serde_json::to_value(palette.kind())
            .ok()
            .and_then(|kind| kind.as_str().map(str::to_owned))
            .unwrap_or_else(|| "other".into());
        by_kind.entry(kind).or_default().push(if full {
            json!({ "name": palette.name, "holds": palette.body })
        } else {
            json!(palette.name)
        });
    }
    let focus: Vec<Value> = project
        .patch
        .focus_points()
        .iter()
        .map(|point| if full { json!(point) } else { json!(point.name) })
        .collect();
    json!({
        "palettes": by_kind,
        "schemes": store.schemes.iter().map(|scheme| json!({ "name": scheme.name, "slots": scheme.slots })).collect::<Vec<_>>(),
        "scheme": store.scheme,
        "focus_points": focus,
        "names": names(project, known),
        "desk": desk,
        "columns": columns,
    })
}

/// Every name a look or an effect clip may use, as the evaluator resolves
/// them: what `lighting.place` accepts (and refuses anything else).
fn names(project: &ProjectState, known: &Known) -> Value {
    let stage = Stage::from_project(&project.patch, &project.fixtures, &project.show);
    let effects: Vec<Value> = known
        .effects
        .iter()
        .map(|name| json!({ "name": name, "hit": stage.profile.effects.get(name).is_some_and(|recipe| recipe.timing.once) }))
        .collect();
    json!({
        "colours": known.colours,
        "positions": known.positions,
        "beams": known.beams,
        "effects": effects,
        "trick_presets": known.trick_presets,
    })
}

/// The section `at` seconds is in: the latest to start at or before it,
/// a millisecond's rounding either way (a clip starting on a boundary,
/// its seconds worked out from beats, is in the section that starts
/// there).
fn section_at(project: &ProjectState, at: f64) -> Option<String> {
    let at = at + NEAR;
    project
        .marks
        .regions()
        .iter()
        .filter(|r| r.start <= at && at < r.end + NEAR)
        .max_by(|a, b| a.start.total_cmp(&b.start))
        .map(|region| region.name.clone())
}

/// `at` moved onto a section's edge or a marker when it's as near one as
/// the seconds the reads give (three places): a clip placed at a section
/// start read as 8.001 s starts on the section, not a beat's thousandth
/// after it (where a frame on the boundary missed it).
fn on_an_edge(project: &ProjectState, at: f64) -> f64 {
    let edges = project
        .marks
        .regions()
        .iter()
        .flat_map(|r| [r.start, r.end])
        .chain(project.marks.markers().iter().map(|m| m.at));
    edges
        .filter(|edge| (edge - at).abs() <= EDGE_SNAP)
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
        .unwrap_or(at)
}

/// How near a section's edge or a marker a placement's edge snaps to it:
/// half a millisecond of rounding, and a little more.
const EDGE_SNAP: f64 = 0.0015;

/// A millisecond: closer than this, two times are the same (the reads
/// round seconds to three places).
const NEAR: f64 = 0.001;

/// `start` and `end` (beats in the item) snapped to the end and start of
/// the clips already on `lane` when they're as near as the seconds an
/// agent reads back (a span given as a section's end read to three
/// places, 172.235 against 172.2352, would overlap by a hair and be
/// refused).
fn snapped(lighting: &LightingItem, lane: lighting_item::LaneId, start: f64, end: f64) -> (f64, f64) {
    let mut out = (start, end);
    for clip in lighting.clips_on(lane) {
        let (their_start, their_end) = (clip.start, clip.start + clip.length);
        if (out.0 - their_end).abs() <= SNAP_BEATS {
            out.0 = their_end;
        }
        if (out.1 - their_start).abs() <= SNAP_BEATS {
            out.1 = their_start;
        }
    }
    out
}

/// How near in beats a span's edge snaps to a neighbour's: 2 ms at 60 bpm,
/// well under any clip.
const SNAP_BEATS: f64 = 0.002;

fn shows(project: &ProjectState) -> Value {
    let tempo = &project.tempo;
    let items: Vec<Value> = project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .map(|item| {
            let lighting = LightingItem::from_data(&item.data).unwrap_or_default();
            let origin = lighting_item::beats_from(tempo, lighting_item::content_start(item));
            let seconds = |beats: f64| lighting_item::seconds_from(tempo, origin + beats / if item.rate > 0.0 { item.rate } else { 1.0 });
            let clips: Vec<Value> = lighting
                .clips
                .values()
                .map(|clip| {
                    let (from, to) = (seconds(clip.start), seconds(clip.start + clip.length));
                    json!({
                        "clip": clip.id.0, "lane": clip.lane.0,
                        "content": clip.content,
                        "start_beat": round(clip.start), "end_beat": round(clip.start + clip.length),
                        "from": round(from), "to": round(to),
                        "section": section_at(project, from),
                        "priority": clip.priority, "intensity": clip.intensity,
                        "target": clip.target,
                    })
                })
                .collect();
            json!({
                "item": item.id.0, "track": item.track.0,
                "track_name": project.tracks.get(item.track).map(|track| track.name.clone()),
                "from": round(item.position), "to": round(item.position + item.length),
                "lanes": lighting.lanes.iter().map(|lane| json!({ "lane": lane.id.0, "name": lane.name, "target": lane.target, "column": lane.column.map(|c| c.0), "muted": lane.muted })).collect::<Vec<_>>(),
                "clips": clips,
            })
        })
        .collect();
    json!({ "items": items })
}

/// The show, evaluated offline: every lighting item, safety applied.
struct Evaluated {
    lights: ItemLights,
    frames: u64,
}

impl Evaluated {
    fn of(project: &ProjectState) -> Evaluated {
        Evaluated::with(project, None)
    }

    /// `project` evaluated with `library` laid over its stage, as the
    /// engine plays it.
    fn with(project: &ProjectState, library: Option<&light_effect_library::Library>) -> Evaluated {
        let mut stage = Stage::from_project(&project.patch, &project.fixtures, &project.show);
        if let Some(library) = library {
            effect_library_show::lay(&mut stage, library, &effect_library_show::LastGood::default());
        }
        let stage = Arc::new(stage);
        let timeline: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .cloned()
            .collect();
        // Presses played through the desk, as the engine plays them, with
        // no hand on it.
        let items = desk_items::played(
            &timeline,
            &project.show.desk,
            &playback::Live::default(),
            &project.show.palettes,
            &project.tempo,
            DESK,
        );
        let lists = show_cook::items::lists(&project.show.lists);
        let lights = ItemLights::build_growing(&PlayingItems {
            stage,
            lists: &lists,
            items: &items,
            tempo: &project.tempo,
            rate: SampleRate::constant(48_000),
            hz: HZ,
            hand: None,
        })
        .with_safety(&project.safety);
        Evaluated { lights, frames: 0 }
    }

    /// Every fixture's reading at `at` seconds.
    fn at(&mut self, project: &ProjectState, at: f64) -> Vec<Reading> {
        let frame = self.frame(at);
        stage_picture::readings(&project.patch, &project.fixtures, |universe| frame.universe(universe))
    }

    /// The frame at `at` seconds.
    fn frame(&mut self, at: f64) -> &show_cook::live::Frame {
        self.frames += 1;
        self.lights.evaluate_at(self.frames, Seconds(at), 0.0)
    }

    /// The frame at `at` seconds, after a few frames up to it so fades and
    /// effects are where they'd be.
    fn settled(&mut self, at: f64) -> &show_cook::live::Frame {
        for back in [0.5, 0.25, 0.1] {
            let _ = self.frame((at - back).max(0.0));
        }
        self.frame(at)
    }
}

/// Each mover's pan and tilt with nothing playing (its rest), by chan,
/// with its name.
fn resting_aims(project: &ProjectState) -> BTreeMap<fixture::ChanId, (String, (f32, f32))> {
    let mut bare = project.clone();
    let lighting: Vec<item::ItemId> = bare
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .map(|item| item.id)
        .collect();
    for id in lighting {
        if let Ok(next) = bare.apply(&project::ProjectAction::Item(item::ItemAction::RemoveItem { id })) {
            bare = next;
        }
    }
    Evaluated::of(&bare)
        .at(&bare, 0.0)
        .into_iter()
        .filter_map(|r| Some((r.fixture.chan, (r.fixture.name.clone(), (r.fixture.pan?, r.fixture.tilt?)))))
        .collect()
}

/// Where a fixture is aimed: from, to (pan, tilt).
type Aim = ((f32, f32), (f32, f32));

/// What one group did over a span.
#[derive(Default)]
struct Summary {
    samples: usize,
    level_sum: f64,
    level_peak: f32,
    colours: BTreeMap<String, usize>,
    /// Each mover's own pan and tilt range, once the span has settled (a
    /// re-aim at a section's start, fading in, isn't movement in it).
    aims: BTreeMap<fixture::ChanId, Aim>,
    strobe: f32,
    lit_samples: usize,
}

/// How long into a span a mover may still be travelling to its aim
/// without that counting as movement.
const SETTLING: f64 = 1.0;

/// A change of aim this big, degrees, is movement.
const MOVES: f32 = 5.0;

impl Summary {
    fn take(&mut self, readings: &[&Reading], settling: bool) {
        if readings.is_empty() {
            return;
        }
        self.samples += 1;
        let level = readings.iter().map(|r| r.fixture.intensity.clamp(0.0, 1.0)).sum::<f32>() / readings.len() as f32;
        self.level_sum += f64::from(level);
        self.level_peak = self.level_peak.max(level);
        if level > DARK {
            self.lit_samples += 1;
            for reading in readings.iter().filter(|r| r.fixture.intensity > DARK) {
                *self.colours.entry(name_of(reading.fixture.colour)).or_default() += 1;
            }
        }
        for reading in readings {
            if let (false, Some(pan), Some(tilt)) = (settling, reading.fixture.pan, reading.fixture.tilt) {
                let range = self.aims.entry(reading.fixture.chan).or_insert(((pan, pan), (tilt, tilt)));
                range.0 = (range.0.0.min(pan), range.0.1.max(pan));
                range.1 = (range.1.0.min(tilt), range.1.1.max(tilt));
            }
            self.strobe = self.strobe.max(reading.strobe.unwrap_or(0.0));
        }
    }

    fn moved(&self) -> bool {
        self.aims.values().any(|((p0, p1), (t0, t1))| p1 - p0 > MOVES || t1 - t0 > MOVES)
    }

    fn answer(&self) -> Value {
        let mut colours: Vec<(&String, &usize)> = self.colours.iter().collect();
        colours.sort_by(|a, b| b.1.cmp(a.1));
        json!({
            "level": round(self.level_sum / self.samples.max(1) as f64),
            "peak": round(f64::from(self.level_peak)),
            "lit": round(self.lit_samples as f64 / self.samples.max(1) as f64),
            "colours": colours.into_iter().take(3).map(|(name, _)| name.clone()).collect::<Vec<_>>(),
            "moves": self.moved(),
            "strobe": round(f64::from(self.strobe)),
        })
    }
}

/// A colour's nearest plain name (and its hex): what an agent can compare
/// with the palette it asked for.
fn name_of(colour: [u8; 3]) -> String {
    const NAMES: &[(&str, [u8; 3])] = &[
        ("white", [255, 255, 255]),
        ("red", [255, 0, 0]),
        ("orange", [255, 128, 0]),
        ("amber", [255, 191, 0]),
        ("yellow", [255, 255, 0]),
        ("lime", [128, 255, 0]),
        ("green", [0, 255, 0]),
        ("cyan", [0, 255, 255]),
        ("blue", [0, 0, 255]),
        ("purple", [128, 0, 255]),
        ("magenta", [255, 0, 255]),
        ("pink", [255, 105, 180]),
        ("warm white", [255, 214, 170]),
        ("cool white", [200, 220, 255]),
    ];
    let distance = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).map(|(x, y)| (i32::from(*x) - i32::from(y)).pow(2)).sum::<i32>();
    let nearest = NAMES
        .iter()
        .min_by_key(|(_, rgb)| distance(colour, *rgb))
        .map_or("?", |(name, _)| name);
    format!("{nearest} #{:02x}{:02x}{:02x}", colour[0], colour[1], colour[2])
}

fn check(
    project: &ProjectState,
    args: &Value,
    unmapped: &[show_import::pairing::Unmapped],
    library: Option<&light_effect_library::Library>,
) -> Result<Value, Fault> {
    let length = song_length(project);
    let from = args["from"].as_f64().unwrap_or(0.0).max(0.0);
    let to = args["to"].as_f64().unwrap_or(length).min(length.max(from));
    let per_second = args["per_second"].as_f64().unwrap_or(SAMPLES_A_SECOND).clamp(0.5, 40.0);
    if to <= from {
        return Err(Fault::bad_arguments(
            "lighting.check",
            format!("{from} to {to}: nothing to check (the song is {length:.1} s)"),
        ));
    }
    let groups = project.patch.groups();
    let mut evaluated = Evaluated::with(project, library);
    // Where each mover rests when nothing aims it: what "never aimed" is.
    let rest = resting_aims(project);
    let mut movers: BTreeMap<fixture::ChanId, (String, bool, bool)> =
        rest.iter().map(|(chan, (name, _))| (*chan, (name.clone(), false, false))).collect();
    // Sections, and the stretches outside any.
    let spans = spans_of(project, from, to);
    let span_at = |at: f64| {
        spans
            .iter()
            .find(|(_, a, b)| at >= *a && at < *b)
            .or(spans.last())
            .map(|(name, _, _)| name.clone())
    };
    let pressed = pressed_colours(project);
    let mut tallies: Vec<Tally> = Vec::new();
    let positions = asked(project, palette::PaletteKind::Position);
    let mut aims: Vec<AimTally> = Vec::new();
    let mut summaries: Vec<BTreeMap<String, Summary>> = spans.iter().map(|_| BTreeMap::new()).collect();
    let mut findings = Vec::new();
    let mut dark_from: Option<f64> = None;
    // Shorter runs of everything dark: a dip inside a lit section is one
    // more than a beat long.
    let mut dips: Vec<(f64, f64)> = Vec::new();
    let mut lit_groups: BTreeMap<String, bool> = groups.iter().map(|g| (g.name.clone(), false)).collect();
    // Flash counting per group: last level side, and crossings in the last second.
    let mut flashes: BTreeMap<String, (bool, Vec<f64>, bool)> = BTreeMap::new();
    let step = 1.0 / per_second;
    let mut at = from;
    while at < to {
        let readings = evaluated.at(project, at);
        let all_dark = readings.iter().all(|r| r.fixture.intensity <= DARK);
        match (all_dark, dark_from) {
            (true, None) => dark_from = Some(at),
            (false, Some(began)) => {
                if at - began >= DARK_SPAN {
                    findings.push(json!({ "kind": "dark", "from": round(began), "to": round(at), "section": span_at(began), "says": format!("everything is dark from {began:.1} s to {at:.1} s") }));
                } else {
                    dips.push((began, at));
                }
                dark_from = None;
            }
            _ => {}
        }
        for reading in &readings {
            if let (Some(seen), Some((_, (pan, tilt))), Some(here), Some(there)) = (
                movers.get_mut(&reading.fixture.chan),
                rest.get(&reading.fixture.chan),
                reading.fixture.pan,
                reading.fixture.tilt,
            ) && reading.fixture.intensity > DARK
            {
                seen.1 = true;
                seen.2 |= (here - pan).abs() > 1.0 || (there - tilt).abs() > 1.0;
            }
        }
        let span = spans.iter().position(|(_, a, b)| at >= *a && at < *b);
        for want in positions.iter().filter(|p| at >= p.settled && at < p.to) {
            let section = span.map_or_else(|| "(outside)".to_owned(), |n| spans[n].0.clone());
            let key = (want.group.clone(), section, want.name.clone());
            let n = aims.iter().position(|t| t.key == key).unwrap_or_else(|| {
                aims.push(AimTally {
                    key,
                    heads: BTreeMap::new(),
                });
                aims.len() - 1
            });
            // A dark head isn't judged: it may be moving to the next
            // section's position while nobody sees it.
            for reading in readings
                .iter()
                .filter(|r| want.chans.contains(&r.fixture.chan) && r.fixture.intensity > DARK)
            {
                if let (Some(pan), Some(tilt)) = (reading.fixture.pan, reading.fixture.tilt) {
                    let head = aims[n].heads.entry(reading.fixture.chan).or_insert((0.0, 0.0, 0));
                    *head = (head.0 + f64::from(pan), head.1 + f64::from(tilt), head.2 + 1);
                }
            }
        }
        for want in pressed.iter().filter(|p| at >= p.settled && at < p.to) {
            let lit: Vec<&Reading> = readings
                .iter()
                .filter(|r| want.chans.contains(&r.fixture.chan) && r.fixture.intensity > DARK)
                .collect();
            if lit.is_empty() {
                continue;
            }
            let mean = [0, 1, 2].map(|i| lit.iter().map(|r| f64::from(r.fixture.colour[i])).sum::<f64>() / lit.len() as f64);
            let section = span.map_or_else(|| "(outside)".to_owned(), |n| spans[n].0.clone());
            let key = (want.group.clone(), section, want.colour.clone());
            let tally = match tallies.iter().position(|t| t.key == key) {
                Some(n) => &mut tallies[n],
                None => {
                    tallies.push(Tally {
                        key,
                        chans: want.chans.clone(),
                        expected: want.rgb,
                        samples: 0,
                        off: 0,
                        rendered: BTreeMap::new(),
                    });
                    tallies.last_mut().expect("just pushed")
                }
            };
            tally.samples += 1;
            if hue_distance(mean, tally.expected) > COLOUR_TOLERANCE {
                tally.off += 1;
                *tally.rendered.entry(rgb_name(mean)).or_default() += 1;
            }
        }
        for group in groups {
            let members: Vec<&Reading> = readings.iter().filter(|r| group.chans.contains(&r.fixture.chan)).collect();
            if let Some(span) = span {
                let settling = at - spans[span].1 < SETTLING;
                summaries[span].entry(group.name.clone()).or_default().take(&members, settling);
            }
            let level = if members.is_empty() {
                0.0
            } else {
                members.iter().map(|r| r.fixture.intensity).sum::<f32>() / members.len() as f32
            };
            if level > DARK {
                lit_groups.insert(group.name.clone(), true);
            }
            let (high, crossings, said) = flashes.entry(group.name.clone()).or_insert((false, Vec::new(), false));
            let now_high = level > 0.5;
            if now_high != *high {
                crossings.push(at);
                *high = now_high;
            }
            crossings.retain(|t| at - t <= 1.0);
            let rate = crossings.len() as f64 / 2.0;
            if rate > FLASH_LIMIT_HZ && !*said {
                *said = true;
                findings.push(json!({ "kind": "flashing", "group": group.name, "at": round(at), "section": span_at(at), "rate_hz": rate, "says": format!("{} flashes about {rate:.0} times a second at {at:.1} s (more than {FLASH_LIMIT_HZ}); sample faster (per_second) to measure it", group.name) }));
            }
        }
        at += step;
    }
    if let Some(began) = dark_from
        && to - began >= DARK_SPAN
    {
        findings.push(json!({ "kind": "dark", "from": round(began), "to": round(to), "section": span_at(began), "says": format!("everything is dark from {began:.1} s to the end ({to:.1} s)") }));
    }
    // A dip to black inside a lit section: every fixture under the dark
    // level for more than a beat (too short for `dark`), while the section
    // is lit around it (a level faded up from zero, say).
    for (began, ended) in dips {
        let beat = project.tempo.seconds_at(Beats(project.tempo.beats_at(Seconds(began)).0 + 1.0)).0 - began;
        let Some(n) = spans.iter().position(|(_, a, b)| began >= *a && began < *b) else {
            continue;
        };
        let lit_around = summaries[n].values().any(|summary| summary.lit_samples > 0);
        if ended - began > beat && lit_around {
            let name = &spans[n].0;
            findings.push(json!({
                "kind": "dips_dark", "from": round(began), "to": round(ended), "section": name,
                "says": format!("everything dips to black in {name} from {began:.2} s to {ended:.2} s (more than a beat, in a section lit around it): a level fading up from zero, or a gap between two clips on a level lane; declare it if it's meant (declared.dark)"),
            }));
        }
    }
    // Sections no clip starts or plays in.
    let shown = shows(project);
    let clips: Vec<(f64, f64)> = shown["items"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|item| item["clips"].as_array().cloned().unwrap_or_default())
        .map(|clip| (clip["from"].as_f64().unwrap_or(0.0), clip["to"].as_f64().unwrap_or(0.0)))
        .collect();
    for (name, a, b) in &spans {
        if !clips.iter().any(|(from, to)| from < b && to > a) {
            findings.push(json!({ "kind": "nothing_programmed", "section": name, "from": round(*a), "to": round(*b), "says": format!("nothing is programmed in {name} ({a:.1} s to {b:.1} s)") }));
        }
    }
    let unaimed: Vec<&String> = movers
        .values()
        .filter(|(_, lit, aimed)| *lit && !*aimed)
        .map(|(name, _, _)| name)
        .collect();
    if !unaimed.is_empty() {
        let names: Vec<&str> = unaimed.iter().map(|name| name.as_str()).collect();
        findings.push(json!({ "kind": "never_aimed", "fixtures": names, "says": format!("{} lit but never aimed: still at their rest position (give their lane a look with a position: a focus point or a position palette)", names.join(", ")) }));
    }
    for (group, lit) in &lit_groups {
        if !lit {
            findings.push(json!({ "kind": "never_lit", "group": group, "says": format!("the group {group} is never lit from {from:.1} s to {to:.1} s") }));
        }
    }
    let colours: Vec<Value> = tallies.iter().map(Tally::answer).collect();
    // Where the heads point against where their position aims them.
    let mut expected: BTreeMap<(String, String), BTreeMap<fixture::ChanId, (f32, f32)>> = BTreeMap::new();
    let mut aimed = Vec::new();
    for tally in aims.iter().filter(|t| !t.heads.is_empty()) {
        let (group, section, position) = &tally.key;
        let wants = expected
            .entry((group.clone(), position.clone()))
            .or_insert_with(|| aim_of(project, group, position));
        let points: Vec<(fixture::ChanId, f32, f32)> = tally
            .heads
            .iter()
            .map(|(chan, (pan, tilt, n))| (*chan, (*pan / *n as f64) as f32, (*tilt / *n as f64) as f32))
            .collect();
        let off: Vec<Value> = points
            .iter()
            .filter_map(|(chan, pan, tilt)| {
                let (want_pan, want_tilt) = wants.get(chan)?;
                let apart = pan_apart(*pan, *want_pan).max((tilt - want_tilt).abs());
                (apart > AIM_TOLERANCE).then(|| json!({ "chan": chan, "points": [round(f64::from(*pan)), round(f64::from(*tilt))], "aimed": [round(f64::from(*want_pan)), round(f64::from(*want_tilt))], "apart": round(f64::from(apart)) }))
            })
            .collect();
        let alike = points.len() > 1
            && points
                .windows(2)
                .all(|w| pan_apart(w[0].1, w[1].1) < 1.0 && (w[0].2 - w[1].2).abs() < 1.0);
        aimed.push(
            json!({ "group": group, "section": section, "pressed": position, "heads": points.len(), "off": off.len(), "all_alike": alike }),
        );
        if !off.is_empty() {
            let worst = off.iter().filter_map(|o| o["apart"].as_f64()).fold(0.0, f64::max);
            findings.push(json!({
                "kind": "not_aimed_as_pressed", "group": group, "section": section, "position": position, "heads": off,
                "says": format!("{group} in {section}: pressed {position}, but {} of {} heads point elsewhere (up to {worst:.0} degrees off){}: something over the position wins (a movement effect, another lane's position)", off.len(), points.len(), if alike { ", all at one pan and tilt" } else { "" }),
            }));
        }
    }
    for tally in tallies.iter().filter(|t| t.wrong()) {
        let (group, section, colour) = &tally.key;
        let wheel = wheel_colours(project, &tally.chans);
        let why = match &wheel {
            Some(slots) => format!(
                "{group}'s fixtures make colour with a wheel, which has: {} (press the nearest of these)",
                slots.join(", ")
            ),
            None => "the fixtures can't make it, or something over it on another lane or a higher priority wins".to_owned(),
        };
        let mut finding = json!({
            "kind": "not_as_pressed", "group": group, "section": section, "colour": colour,
            "says": format!("{group} in {section}: pressed {colour} ({}), renders {} ({:.0}% of the time): {why}; see lighting_picture there", rgb_name(tally.expected), tally.renders(), 100.0 * tally.off as f64 / tally.samples as f64),
        });
        if let Some(slots) = wheel {
            finding["wheel"] = json!(slots);
        }
        findings.push(finding);
    }
    let sections: Vec<Value> = spans
        .iter()
        .zip(&summaries)
        .map(|((name, a, b), groups)| json!({ "section": name, "name": name, "from": round(*a), "to": round(*b), "groups": groups.iter().map(|(name, summary)| (name.clone(), summary.answer())).collect::<serde_json::Map<String, Value>>() }))
        .collect();
    // What's declared is said apart, not held against the show: declared
    // for this check (`declared.dark`), or kept with the show
    // (lighting.declare) while its span and what's programmed there hold.
    let mut declared = Vec::new();
    let mut kept = Vec::new();
    for mut finding in findings {
        let declarable = matches!(finding["kind"].as_str(), Some("dark" | "nothing_programmed" | "dips_dark"));
        if declarable && finding["section"].as_str().is_some_and(|section| declared_dark(args, section)) {
            declared.push(finding);
            continue;
        }
        match declarable.then(|| covering(project, &finding)).flatten() {
            Some(Covered::Holds(by)) => {
                finding["declared"] = json!({ "id": by.id, "reason": by.reason });
                declared.push(finding);
            }
            Some(Covered::Stale(by, why)) => {
                finding["stale_declaration"] = json!(by.id);
                finding["says"] = json!(format!(
                    "{} (declared #{} \"{}\", but {why}: declare it again, or lighting_undeclare {{\"id\": {}}})",
                    finding["says"].as_str().unwrap_or_default(),
                    by.id,
                    by.reason,
                    by.id
                ));
                kept.push(finding);
            }
            None => kept.push(finding),
        }
    }
    let mut findings = kept;
    // Each name the show uses that the paired venue lacks: played as a
    // role or focus role of the name, or not at all (WIRING.md).
    for gap in unmapped {
        let plays = gap
            .fallback
            .as_ref()
            .map_or_else(|| "plays nothing".to_string(), |by| format!("plays as the venue's {by}"));
        findings.push(json!({
            "kind": "unmapped",
            "what": gap.kind,
            "name": gap.name,
            "used_by": gap.used_by,
            "fallback": gap.fallback,
            "says": format!("the venue has no {} {}: {plays} ({})", gap.kind, gap.name, gap.used_by.join("; ")),
        }));
    }
    Ok(
        json!({ "from": round(from), "to": round(to), "per_second": per_second, "sections": sections, "colours": colours, "aims": aimed, "findings": findings, "declared": declared, "ok": findings.is_empty() }),
    )
}

/// The spans the check sums up: each section (region) from `from` to `to`,
/// and the stretches outside every section as spans of their own (a
/// count-in before the first, a tail after the last, a gap between two),
/// so nothing the show plays goes unread.
fn spans_of(project: &ProjectState, from: f64, to: f64) -> Vec<(String, f64, f64)> {
    let mut regions: Vec<&marker::Region> = project.marks.regions().iter().collect();
    regions.sort_by(|a, b| a.start.total_cmp(&b.start));
    if regions.is_empty() {
        return vec![("(the song)".into(), from, to)];
    }
    let mut spans = Vec::new();
    let mut edge = from;
    for (n, region) in regions.iter().enumerate() {
        if region.start - edge >= OUTSIDE && region.start > from {
            let name = if n == 0 {
                BEFORE.to_owned()
            } else {
                format!("(between {} and {})", regions[n - 1].name, region.name)
            };
            spans.push((name, edge, region.start.min(to)));
        }
        if region.end > from && region.start < to {
            spans.push((region.name.clone(), region.start.max(from), region.end.min(to)));
        }
        edge = edge.max(region.end);
    }
    if to - edge >= OUTSIDE {
        spans.push((AFTER.to_owned(), edge.max(from), to));
    }
    spans.retain(|(_, a, b)| b > a);
    spans
}

/// The span before the first section and after the last.
const BEFORE: &str = "(before the first section)";
const AFTER: &str = "(after the last section)";

/// A stretch outside the sections this long or longer is a span of its
/// own.
const OUTSIDE: f64 = 0.5;

/// A colour a clip asks a group for: a press of a colour entry, or a
/// look's colour; its span (from when it has settled), as the review
/// compares it with what renders.
struct Pressed {
    group: String,
    chans: Vec<fixture::ChanId>,
    colour: String,
    rgb: [f64; 3],
    settled: f64,
    to: f64,
}

/// Every clip's asked-for colour on a group ([`Pressed`]): a press of an
/// entry playing a colour palette (or a scheme slot), or a look naming a
/// colour, on a lane, column or clip targeting a group. Splits and other
/// targets aren't compared.
fn pressed_colours(project: &ProjectState) -> Vec<Pressed> {
    asked(project, palette::PaletteKind::Colour)
        .into_iter()
        .filter_map(|ask| {
            let made = played_colour(&project.show.palettes, &ask.name)?;
            let rgb = intended(&made).map(|c| f64::from(c) * 255.0);
            Some(Pressed {
                group: ask.group,
                chans: ask.chans,
                colour: ask.name,
                rgb,
                settled: ask.settled,
                to: ask.to,
            })
        })
        .collect()
}

/// A palette of one kind a clip asks a group for: by a press of an entry
/// playing it, or a look naming it; its span from when it has settled.
struct Asked {
    group: String,
    chans: Vec<fixture::ChanId>,
    name: String,
    settled: f64,
    to: f64,
}

/// Every clip's ask of a `kind` of palette (colour, position) on a group
/// ([`Asked`]): a press of an entry playing that kind's palette, or a
/// look naming one, on a column, clip or lane targeting a group.
fn asked(project: &ProjectState, kind: palette::PaletteKind) -> Vec<Asked> {
    let tempo = &project.tempo;
    let mut asked = Vec::new();
    for item in project.items.all().iter().filter(|item| item.kind == lighting_item::KIND) {
        let Some(lighting) = LightingItem::from_data(&item.data) else {
            continue;
        };
        let origin = lighting_item::beats_from(tempo, lighting_item::content_start(item));
        let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
        let seconds = |beats: f64| lighting_item::seconds_from(tempo, origin + beats / rate);
        for clip in lighting.clips.values().filter(|c| !c.muted) {
            let Some(lane) = lighting.lane(clip.lane) else { continue };
            let (name, target) = match &clip.content {
                ClipContent::Press { entry } => {
                    let Some(column) = lane.column.and_then(|id| project.show.desk.columns.iter().find(|c| c.id == id)) else {
                        continue;
                    };
                    let palette = column.entries.iter().find(|e| e.name == *entry).and_then(|e| match &e.content {
                        playback::Content::Palette { palette } if palette.kind == kind => Some(palette.name.clone()),
                        _ => None,
                    });
                    (palette, column.target.clone())
                }
                ClipContent::Preset { palettes, .. } => {
                    let named = match kind {
                        palette::PaletteKind::Colour => palettes.colour.clone(),
                        palette::PaletteKind::Position => palettes.position.clone(),
                        _ => None,
                    };
                    (named, clip.target.clone().or_else(|| lane.target.clone()))
                }
                _ => continue,
            };
            let (Some(name), Some(palette::Target::Group(group))) = (name, target) else {
                continue;
            };
            let Some(chans) = project.patch.groups().iter().find(|g| g.name == group).map(|g| g.chans.clone()) else {
                continue;
            };
            let (from, to) = (seconds(clip.start), seconds(clip.start + clip.length));
            let fade = seconds(clip.start + clip.fade_in) - from;
            let settled = from + fade.max(SETTLING).min((to - from) / 2.0);
            // Read away from its fades: until its fade out begins, or a
            // little short of its end where the next clip fades in.
            let fade_out = to - seconds(clip.start + clip.length - clip.fade_out);
            let to = to - fade_out.max(EDGE).min((to - from) / 4.0);
            asked.push(Asked {
                group,
                chans,
                name,
                settled,
                to,
            });
        }
    }
    asked
}

/// Where `position` aims each of `chans`, alone: the rig with only a look
/// of that position on `group`, evaluated as the show is. Pan and tilt by
/// chan.
fn aim_of(project: &ProjectState, group: &str, position: &str) -> BTreeMap<fixture::ChanId, (f32, f32)> {
    let mut probe = project.clone();
    let lighting: Vec<&item::Item> = probe.items.all().iter().filter(|item| item.kind == lighting_item::KIND).collect();
    let Some(track) = lighting.first().map(|item| item.track) else {
        return BTreeMap::new();
    };
    let ids: Vec<item::ItemId> = lighting.iter().map(|item| item.id).collect();
    for id in ids {
        if let Ok(next) = probe.apply(&project::ProjectAction::Item(item::ItemAction::RemoveItem { id })) {
            probe = next;
        }
    }
    let lane = lighting_item::LaneId(1);
    let mut only = LightingItem::default();
    only.lanes.push(Lane {
        target: Some(palette::Target::Group(group.to_owned())),
        ..Lane::new(lane, "probe")
    });
    let palettes = Palettes {
        position: Some(position.to_owned()),
        level: Some(1.0),
        ..Palettes::default()
    };
    let clip = Clip::new(
        lighting_item::ClipId(1),
        lane,
        0.0,
        16.0,
        ClipContent::Preset {
            kind: PresetKind::Set,
            name: "probe".into(),
            palettes,
        },
    );
    only.clips.insert(clip.id, clip);
    let item = only.item(item::ItemId(u64::MAX - 1), track, 0.0, 8.0);
    let Ok(probe) = probe.apply(&project::ProjectAction::Item(item::ItemAction::AddItem { item })) else {
        return BTreeMap::new();
    };
    let mut evaluated = Evaluated::of(&probe);
    let frame = evaluated.settled(2.0).clone();
    stage_picture::readings(&probe.patch, &probe.fixtures, |u| frame.universe(u))
        .into_iter()
        .filter_map(|r| Some((r.fixture.chan, (r.fixture.pan?, r.fixture.tilt?))))
        .collect()
}

/// How far before a clip's end its colour and aim stop being read: the
/// next clip may be fading in.
const EDGE: f64 = 0.25;

/// How far apart two pans are, degrees, the same aim a turn apart (a head
/// with 540 degrees reaches some aims twice).
fn pan_apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Further apart than this, degrees, a head isn't where its position
/// aims it.
const AIM_TOLERANCE: f32 = 10.0;

/// One group's pressed position in one span: each head's pan and tilt
/// summed over the samples once settled.
struct AimTally {
    /// Group, span, position pressed.
    key: (String, String, String),
    heads: BTreeMap<fixture::ChanId, (f64, f64, usize)>,
}

/// The colour `name` plays, resolved as the stage does
/// (`light_show::contract::lay_palettes`: the palettes laid by name, then
/// each slot of the scheme in use laid over a palette of the same name):
/// the scheme's slot first, then a colour palette. Room 138's library has
/// palettes named Primary, Secondary and Accent; with a scheme in use,
/// pressing Primary plays the slot. A split is no one colour: none.
fn played_colour(palettes: &palette::Palettes, name: &str) -> Option<palette::Colour> {
    let direct = |name: &str| match palettes.get(palette::PaletteKind::Colour, name).map(|p| &p.body) {
        Some(palette::Body::Colour(colour)) => Some(colour.clone()),
        _ => None,
    };
    let slot = palettes
        .scheme
        .as_deref()
        .and_then(|scheme| palettes.scheme_named(scheme))
        .and_then(|scheme| scheme.slots.get(name));
    match slot {
        Some(named) => direct(named),
        None => direct(name),
    }
}

/// The colour a palette's colour makes, as the stage reads it back: its
/// intent's (a colour temperature, an xy, a gel) where it has one, in the
/// linear RGB the readings are in; else its triple. (Warm White's triple
/// is 1/0.78/0.55, its 3200 K reads 1/0.52/0.2.)
fn intended(colour: &palette::Colour) -> [f32; 3] {
    let triple = [colour.red, colour.green, colour.blue];
    let Some(intent) = colour
        .intent
        .as_ref()
        .and_then(|i| serde_json::to_value(i).ok())
        .and_then(|v| serde_json::from_value::<light_colour::color::Intent>(v).ok())
    else {
        return triple;
    };
    intent.rgb().map_or(triple, |rgb| [rgb.red, rgb.green, rgb.blue])
}

/// How far two colours' hues are apart, each scaled to its brightest
/// component (so a colour at half level is the same colour): 0 the same,
/// about 1.4 opposite. Black is no hue: 0.
fn hue_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let scaled = |c: [f64; 3]| {
        let top = c.iter().copied().fold(0.0, f64::max);
        (top > 0.0).then(|| c.map(|v| v / top))
    };
    match (scaled(a), scaled(b)) {
        (Some(a), Some(b)) => a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt(),
        _ => 0.0,
    }
}

/// Further apart than this, a rendered colour isn't the one pressed.
const COLOUR_TOLERANCE: f64 = 0.35;

/// A colour, 0 to 255 a component, by its nearest name.
fn rgb_name(rgb: [f64; 3]) -> String {
    name_of(rgb.map(|c| c.round().clamp(0.0, 255.0) as u8))
}

/// The colours a wheel can make, when every fixture of `chans` that makes
/// colour does it with a wheel and no mixing: its slots by colour name, in
/// wheel order, each once. `None` when any mixes.
fn wheel_colours(project: &ProjectState, chans: &[fixture::ChanId]) -> Option<Vec<String>> {
    let mut slots: Vec<String> = Vec::new();
    for chan in chans {
        let patched = project.patch.fixtures().find(|p| p.fixture.chan == *chan)?;
        let kind = project.fixtures.get(&patched.fixture.fixture_type)?;
        if !kind.colour.emitters.is_empty() {
            return None;
        }
        for slot in &kind.colour.wheel {
            let name = if slot.colour.is_empty() {
                slot.name.clone()
            } else {
                slot.colour.clone()
            };
            if !slots.contains(&name) {
                slots.push(name);
            }
        }
    }
    (!slots.is_empty()).then_some(slots)
}

/// One group's pressed colour in one span, summed up over the check.
struct Tally {
    /// Group, span, colour pressed.
    key: (String, String, String),
    chans: Vec<fixture::ChanId>,
    expected: [f64; 3],
    samples: usize,
    off: usize,
    /// The colours rendered when off, by name, how often each.
    rendered: BTreeMap<String, usize>,
}

impl Tally {
    /// Off more than half the time it was lit.
    fn wrong(&self) -> bool {
        self.samples > 0 && self.off * 2 > self.samples
    }

    /// What it rendered most often when off, by name (no blend of them).
    fn renders(&self) -> String {
        self.rendered
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(name, _)| name.clone())
            .unwrap_or_default()
    }

    fn answer(&self) -> Value {
        let (group, section, colour) = &self.key;
        json!({
            "group": group, "section": section, "pressed": colour, "expected": rgb_name(self.expected),
            "as_pressed": round(1.0 - self.off as f64 / self.samples.max(1) as f64),
            "renders": if self.off > 0 { json!(self.renders()) } else { json!(rgb_name(self.expected)) },
        })
    }
}

/// The moment `args` names: `at` seconds or the start of `bar`.
fn moment(project: &ProjectState, args: &Value, op: &str) -> Result<f64, Fault> {
    match (args["at"].as_f64().or_else(|| args["seconds"].as_f64()), args["bar"].as_i64()) {
        (Some(at), _) => Ok(at),
        (None, Some(bar)) => {
            // The beat in the bar from 1, as placements count it (4.5 is the "and" of four).
            let beat = args["beat"].as_f64().unwrap_or(1.0).max(1.0);
            Ok(seconds_of_bar(&project.tempo, bar as i32, beat))
        }
        (None, None) => Err(Fault::bad_arguments(
            op,
            "give `at` or `seconds`, or `bar` (and `beat` in it, from 1)",
        )),
    }
}

/// How far after the moment asked a frame or a picture is read: on a
/// section's first beat it shows that section, its clips and a hit
/// starting at that instant included, as it's labelled (read at the
/// instant itself, a rounding put it in the section before).
const JUST_AFTER: f64 = 0.001;

fn frame(project: &ProjectState, args: &Value, library: Option<&light_effect_library::Library>) -> Result<Value, Fault> {
    let at = moment(project, args, "lighting.frame")?;
    let mut evaluated = Evaluated::with(project, library);
    let frame = evaluated.settled(at + JUST_AFTER);
    let universes: Vec<Value> = frame
        .numbers
        .iter()
        .zip(frame.levels.iter())
        .filter(|(number, _)| **number != 0)
        .map(|(number, levels)| json!({ "universe": number, "bytes": levels.to_vec() }))
        .collect();
    Ok(json!({ "at": place_of(&project.tempo, at), "section": section_at(project, at), "universes": universes }))
}

fn picture(project: &ProjectState, args: &Value, library: Option<&light_effect_library::Library>) -> Result<Value, Fault> {
    let at = moment(project, args, "lighting.picture")?;
    let mut evaluated = Evaluated::with(project, library);
    let _ = evaluated.settled(at + JUST_AFTER);
    let readings = evaluated.at(project, at + JUST_AFTER);
    let placed = stage_picture::StagePicture {
        fixtures: readings.iter().filter(|r| r.placed).map(|r| r.fixture.clone()).collect(),
    };
    let size = (
        args["width"].as_u64().unwrap_or(640) as u32,
        args["height"].as_u64().unwrap_or(400) as u32,
    );
    let png = stage_picture::png(&placed, size);
    let fixtures: Vec<Value> = readings
        .iter()
        .map(|r| json!({ "chan": r.fixture.chan, "name": r.fixture.name, "lit": r.fixture.lit(), "colour": name_of(r.fixture.colour), "level": round(f64::from(r.fixture.intensity)), "pan": r.fixture.pan, "tilt": r.fixture.tilt }))
        .collect();
    Ok(json!({
        "at": place_of(&project.tempo, at),
        "section": section_at(project, at),
        "fixtures": fixtures,
        "_images": [{ "data": base64::engine::general_purpose::STANDARD.encode(png), "mimeType": "image/png" }],
    }))
}

mod busk;
mod live;

#[cfg(test)]
mod tests;
