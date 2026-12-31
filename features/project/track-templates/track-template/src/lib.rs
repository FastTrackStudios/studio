//! Track templates: a reusable description of one or more tracks, how one
//! is added to a project, and how incoming tracks are organised into one
//! by their names (old Studio's golden template and its organize pass).
//! Values and pure functions; adding or organising is a list of ordinary
//! track, mixer, routing and effect actions ([`Change`]), so undo and sync
//! need nothing special.
//!
//! - [`TrackTemplate`]: its tracks ([`TemplateTrack`]) in order, each with
//!   a name, a parent among them, its strip, look, parent send, effects
//!   and sends to the others, and the word patterns that match incoming
//!   names to it. [`capture`] makes one from tracks in a project.
//! - [`insert`]: the template added to a project as new tracks (old
//!   Studio's `TRACK_ADD_INSTRUMENT` and `FTS_SESSION_CREATE_NEW_*`):
//!   refused when the folder it goes in already has a track called what a
//!   top track of the template is.
//! - [`TrackTemplate::find`]: **the matching rule**, old Studio's
//!   `monarchy` parser (`music/monarchy/src/parser.rs:67`, at `6985ad98f`):
//!   a name matches a template track when one of its patterns is in the
//!   name as a word ([`contains_word`]) and none of its exclusions is; a
//!   track with no patterns matches only through its children. Of every
//!   path that matches, the deepest wins; at equal depth, the one where
//!   more tracks on the path match the name ("808 Kick" is Electronic Kit
//!   → Kick, not Drum Kit → Kick); top tracks are tried in priority order.
//! - [`land`] and [`organize`]: **where incoming tracks go**
//!   (`dynamic-template/src/apply/organize.rs` with monarchy's collapse): a
//!   template track that one incoming track matches is filled by it (the
//!   track takes its place and settings: a group of one collapses); one
//!   that several match becomes a folder holding them; a name that matches
//!   nothing goes in an `UNSORTED` folder. Only the template tracks
//!   something lands in (and their folders) are made. Run again, it finds
//!   them made and changes nothing.
//!
//! - **Buses** ([`TemplateTrack::routes_to`]): a template track can feed a
//!   bus (another template track) instead of its folder, as old Studio's
//!   golden template routes each instrument group (`dynamic-template/src/
//!   buses.rs`, `apply/mod.rs:1198`): only the outermost placed track on a
//!   path does, and a bus is made, with its folders, when something placed
//!   routes to it.
//! - **The players' ears** ([`TemplateTrack::ears_only`], [`TemplateEars`]):
//!   a click, a count or a guide only the players may hear, and the outputs
//!   they hear it on, are saved with a template and said of the song it's
//!   added to; the house's outputs there stay the house's.
//! - **The vocabulary's other words** ([`Vocabulary`], and
//!   [`TrackTemplate::metadata`]): old Studio's metadata fields (performer,
//!   section, multi-mic…), their values, a group's tagged collection and
//!   prefixes. Kept whole, so a template says everything the old one said;
//!   [`organize`] files by the patterns alone and doesn't read them yet.
//!
//! The golden template itself is data: `golden-template`'s `golden.styx`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod selection;
mod words;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec,
    vec::Vec,
};

use effect_chains::old::Slot;
use effect_chains::{EffectChains, EffectsAction, Owner};
use item::ItemAction;
use mixer::{Look, Mixer, MixerAction, Strip, StripId};
use routing::{Audience, Channels, Destination, Routing, RoutingAction, Send, SendId, Tap};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::{Chain, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId, Tracks};

pub use selection::{file, look_of};
pub use words::contains_word;

/// A track in a template: its place in [`TrackTemplate::tracks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TemplateKey(pub u32);

/// A word list the vocabulary reads a name for (old Studio's monarchy
/// field groups: a metadata field like `MultiMic` or `Performer`, or a
/// group's tagged collection like the kick's `SUM`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateField {
    pub name: String,
    #[serde(default)]
    pub patterns: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// One value a field can read as, and the words that say it (monarchy's
/// `FieldValueDescriptor`: `In` read from `in`). With no patterns, the
/// value's own name is its word.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Descriptor {
    pub name: String,
    #[serde(default)]
    pub patterns: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// What a template track's vocabulary says past the words that land a
/// name on it (old Studio's monarchy `Group`, `music/monarchy/src/group.rs`):
/// data the golden template carries whole; [`organize`] doesn't read it yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Vocabulary {
    /// The short name it gives what lands in it (`GTR`).
    #[serde(default)]
    pub prefix: Option<String>,
    /// Whether what's inside it is prefixed with its prefix too (the default).
    #[serde(default = "yes")]
    pub inherit_prefix: bool,
    /// Prefixes it doesn't pass on.
    #[serde(default)]
    pub blocked_prefixes: Vec<String>,
    /// The metadata fields it reads (`multi_mic`, `performer`…).
    #[serde(default)]
    pub uses: Vec<String>,
    /// Its own word lists for some of them, in order (performer, then
    /// section…): the sub-folders a group deepens into.
    #[serde(default)]
    pub fields: Vec<TemplateField>,
    /// The values some fields read as, by field.
    #[serde(default)]
    pub descriptors: BTreeMap<String, Vec<Descriptor>>,
    /// A conditional grouping inside it: what matches is gathered under it.
    #[serde(default)]
    pub collection: Option<TemplateField>,
    /// A field's value when the name says none (`Layers`: `Main`).
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
    /// How a field's values are grouped (`MultiMic`: `MainOnContainer`).
    #[serde(default)]
    pub grouping: BTreeMap<String, String>,
    /// A secondary mic (a DI beside its amp) nested under the main one.
    #[serde(default)]
    pub nest_secondary_mics: bool,
    /// The group-slot band its tracks are in (`Electric Gtr`).
    #[serde(default)]
    pub band: Option<String>,
}

impl Vocabulary {
    fn plain() -> Vocabulary {
        Vocabulary {
            inherit_prefix: true,
            ..Vocabulary::default()
        }
    }
}

/// A send from one template track to another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateSend {
    pub to: TemplateKey,
    #[serde(default = "unity")]
    pub gain: f64,
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub tap: Tap,
}

/// A send from a template track to outputs only the players hear: a
/// drummer's headphones, a singer's in-ears.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateEars {
    pub outputs: Channels,
    #[serde(default = "unity")]
    pub gain: f64,
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub tap: Tap,
}

fn unity() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

/// One track of a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateTrack {
    pub name: String,
    /// Its folder in the template, which comes before it.
    #[serde(default)]
    pub parent: Option<TemplateKey>,
    /// Words that match an incoming name to it. None: it matches only
    /// through its children (a container).
    #[serde(default)]
    pub patterns: Vec<String>,
    /// Words that stop a name matching it.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Among top tracks, the higher is tried first.
    #[serde(default)]
    pub priority: i32,
    /// It matches only when its folder matches the name too.
    #[serde(default)]
    pub requires_parent_match: bool,
    /// It matches, but makes no folder: what lands in it goes in its
    /// folder (old Studio's transparent groups, `Violins`).
    #[serde(default)]
    pub transparent: bool,
    /// Other names it goes by: a track already called one of these, in
    /// its place, is it (a bus called `GTR BUS` is the `GUITAR BUS`).
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The bus it feeds instead of its folder, when no track placed above
    /// it feeds one: a post-fader send at unity, its parent send off.
    #[serde(default)]
    pub routes_to: Option<TemplateKey>,
    /// What else its vocabulary says.
    #[serde(default = "Vocabulary::plain")]
    pub vocabulary: Vocabulary,
    #[serde(default)]
    pub strip: Strip,
    #[serde(default)]
    pub look: Look,
    /// Whether it goes to its folder (or the master).
    #[serde(default = "yes")]
    pub parent_send: bool,
    /// Its effects, as a signal chain (block ids made fresh when added).
    /// A template saved before chains (`fx`, a list of slots) reads as a
    /// chain of one layer.
    #[serde(default, alias = "fx", deserialize_with = "saved_effects", skip_serializing_if = "Option::is_none")]
    pub effects: Option<Chain>,
    #[serde(default)]
    pub sends: Vec<TemplateSend>,
    /// The players' outputs it's heard on: said to be theirs in the song
    /// it's added to, unless something there goes to the house on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ears: Vec<TemplateEars>,
    /// Only the players may hear it: a click, a count, a guide.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub ears_only: bool,
}

impl TemplateTrack {
    /// A track called `name` at the top, matched by its name.
    pub fn new(name: impl Into<String>) -> TemplateTrack {
        let name = name.into();
        TemplateTrack {
            patterns: vec![name.clone()],
            name,
            parent: None,
            exclude: Vec::new(),
            priority: 0,
            requires_parent_match: false,
            transparent: false,
            aliases: Vec::new(),
            routes_to: None,
            vocabulary: Vocabulary::plain(),
            strip: Strip::default(),
            look: Look::default(),
            parent_send: true,
            effects: None,
            sends: Vec::new(),
            ears: Vec::new(),
            ears_only: false,
        }
    }

    /// Whether `name` matches this track alone (monarchy's
    /// `Group::matches`): no exclusion is in it, and a pattern is (or it
    /// has none).
    pub fn matches(&self, name: &str) -> bool {
        if self.exclude.iter().any(|word| contains_word(name, word)) {
            return false;
        }
        self.patterns.is_empty() || self.patterns.iter().any(|word| contains_word(name, word))
    }
}

/// A template: its tracks, each folder before what's in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackTemplate {
    pub name: String,
    pub tracks: Vec<TemplateTrack>,
    /// The fields every name is read for, wherever it lands (old Studio's
    /// metadata-only group): data, not read by [`organize`] yet.
    #[serde(default)]
    pub metadata: Vec<TemplateField>,
}

/// The project a template is added to or organises: what it reads.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    pub tracks: &'a Tracks,
    pub mixer: &'a Mixer,
    pub routing: &'a Routing,
    pub effects: &'a EffectChains,
}

/// One ordinary action adding or organising runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Change {
    Track(TrackAction),
    Mixer(MixerAction),
    Routing(RoutingAction),
    Effects(EffectsAction),
    /// An item's (a level found by listening, set as its gain).
    Item(ItemAction),
}

/// Where an incoming track goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Landing {
    /// It takes the template track's place and settings.
    Fill(TemplateKey),
    /// Inside the template track, made a folder.
    Inside(TemplateKey),
    /// Matched nothing: in the `UNSORTED` folder.
    Unsorted,
}

/// What [`organize`] decided and the actions that do it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Organized {
    pub landings: Vec<(TrackId, Landing)>,
    pub changes: Vec<Change>,
}

/// The folder a name that matches nothing goes in (old organize's).
pub const UNSORTED: &str = "UNSORTED";

impl TrackTemplate {
    fn track(&self, key: TemplateKey) -> &TemplateTrack {
        &self.tracks[key.0 as usize]
    }

    fn keys(&self) -> impl Iterator<Item = TemplateKey> + '_ {
        (0..self.tracks.len() as u32).map(TemplateKey)
    }

    /// Its tracks inside `parent` (none: at the top), in order.
    pub fn children(&self, parent: Option<TemplateKey>) -> impl Iterator<Item = TemplateKey> + '_ {
        self.keys().filter(move |key| self.track(*key).parent == parent)
    }

    /// Every track in display order: each folder, then what's in it.
    pub fn in_order(&self) -> Vec<TemplateKey> {
        fn walk(template: &TrackTemplate, parent: Option<TemplateKey>, out: &mut Vec<TemplateKey>) {
            for key in template.children(parent) {
                out.push(key);
                walk(template, Some(key), out);
            }
        }
        let mut out = Vec::new();
        walk(self, None, &mut out);
        out
    }

    /// Whether it can be used: every track named, every folder before what's
    /// in it, every send to one of its tracks.
    pub fn check(&self) -> Result<(), TemplateError> {
        if self.tracks.is_empty() {
            return Err(TemplateError::Empty);
        }
        for (n, track) in self.tracks.iter().enumerate() {
            let key = TemplateKey(n as u32);
            if track.name.trim().is_empty() {
                return Err(TemplateError::EmptyName { key });
            }
            if track.parent.is_some_and(|parent| parent.0 as usize >= n) {
                return Err(TemplateError::FolderAfter { key });
            }
            if let Some(send) = track
                .sends
                .iter()
                .find(|send| send.to.0 as usize >= self.tracks.len() || send.to == key)
            {
                return Err(TemplateError::NoSuchSend { key, to: send.to });
            }
            if let Some(to) = track.routes_to.filter(|to| to.0 as usize >= self.tracks.len() || *to == key) {
                return Err(TemplateError::NoSuchBus { key, to });
            }
        }
        Ok(())
    }

    /// The template track `name` lands under: its path from the top, or
    /// none (monarchy's `parse`: the deepest match, then the most
    /// matching on the path; top tracks by priority, the first kept on a
    /// tie).
    pub fn find(&self, name: &str) -> Option<Vec<TemplateKey>> {
        let mut roots: Vec<TemplateKey> = self.children(None).collect();
        roots.sort_by_key(|key| core::cmp::Reverse(self.track(*key).priority));
        let mut best: Option<(usize, usize, Vec<TemplateKey>)> = None;
        for root in roots {
            if let Some(path) = self.deepest(root, name, Vec::new()) {
                let count = self.matching(&path, name);
                let better = best
                    .as_ref()
                    .is_none_or(|(depth, most, _)| path.len() > *depth || (path.len() == *depth && count > *most));
                if better {
                    best = Some((path.len(), count, path));
                }
            }
        }
        best.map(|(_, _, path)| path)
    }

    /// The folder `key` goes in: its nearest parent that makes one (a
    /// transparent one doesn't).
    pub fn folder_of(&self, key: TemplateKey) -> Option<TemplateKey> {
        let mut at = self.track(key).parent;
        while let Some(parent) = at {
            if !self.track(parent).transparent {
                return Some(parent);
            }
            at = self.track(parent).parent;
        }
        None
    }

    /// Whether `key` is a group: a top-level track. A group is always a
    /// folder, and nothing fills it: old Studio's arrange put even a lone
    /// `Bass` in a `Bass` folder (`apply/live.rs:554`, `group_of`).
    fn is_group(&self, key: TemplateKey) -> bool {
        self.track(key).parent.is_none()
    }

    /// Whether `key` is a bus: no name lands on it or on anything inside
    /// it, so only the template makes it, and it's found made by its name
    /// alone.
    fn is_bus(&self, key: TemplateKey) -> bool {
        self.track(key).patterns.is_empty() && self.children(Some(key)).all(|child| self.is_bus(child))
    }

    /// Whether a track called `name` is `key` (its name or an alias).
    fn is_called(&self, key: TemplateKey, name: &str) -> bool {
        let track = self.track(key);
        track.name.eq_ignore_ascii_case(name) || track.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(name))
    }

    /// The tracks above `key`, nearest first.
    fn ancestors(&self, key: TemplateKey) -> impl Iterator<Item = TemplateKey> + '_ {
        core::iter::successors(self.track(key).parent, move |at| self.track(*at).parent)
    }

    /// Of `placed`, those that feed their bus: no placed track above
    /// routes to one. Each with its bus.
    fn routed(&self, placed: &BTreeSet<TemplateKey>) -> Vec<(TemplateKey, TemplateKey)> {
        placed
            .iter()
            .filter_map(|key| {
                let bus = self.track(*key).routes_to?;
                let covered = self
                    .ancestors(*key)
                    .any(|above| placed.contains(&above) && self.track(above).routes_to.is_some());
                (!covered).then_some((*key, bus))
            })
            .collect()
    }

    fn matching(&self, path: &[TemplateKey], name: &str) -> usize {
        path.iter().filter(|key| self.track(**key).matches(name)).count()
    }

    /// monarchy's `find_deepest_matching_group`.
    fn deepest(&self, key: TemplateKey, name: &str, mut path: Vec<TemplateKey>) -> Option<Vec<TemplateKey>> {
        let track = self.track(key);
        path.push(key);
        let this = track.matches(name);
        if track.requires_parent_match && path.len() >= 2 && !self.track(path[path.len() - 2]).matches(name) {
            return None;
        }
        let mut deepest: Vec<Vec<TemplateKey>> = Vec::new();
        for child in self.children(Some(key)) {
            if self.track(child).requires_parent_match && !this {
                continue;
            }
            if let Some(found) = self.deepest(child, name, path.clone()) {
                match deepest.first().map(Vec::len) {
                    Some(depth) if found.len() < depth => {}
                    Some(depth) if found.len() == depth => deepest.push(found),
                    _ => deepest = vec![found],
                }
            }
        }
        // The most matching on the path; on a tie the last, as Rust's
        // `max_by_key` (which the old one used) gives.
        if let Some(found) = deepest.into_iter().max_by_key(|found| self.matching(found, name)) {
            return Some(found);
        }
        (this && !track.patterns.is_empty()).then_some(path)
    }
}

/// `roots` and everything inside them as a template called `name`: their
/// names (each its own pattern), folders, strips (unsoloed), looks,
/// parent sends, track effects, the sends among them, and what of them only
/// the players hear, with the outputs they hear it on.
pub fn capture(name: impl Into<String>, roots: &BTreeSet<TrackId>, song: Song) -> TrackTemplate {
    let ids: Vec<TrackId> = song
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| roots.iter().any(|root| song.tracks.is_within(*id, *root)))
        .collect();
    // One of the players' heard through a folder left behind goes nowhere by
    // itself: at the top of another song that's the house.
    let loses_folder = |track: &Track| {
        let left_behind = track.parent.is_some_and(|parent| !ids.contains(&parent));
        let holds_ears = |ears: &TrackId| ids.contains(ears) && song.tracks.is_within(*ears, track.id);
        left_behind && song.routing.ears().tracks.iter().any(holds_ears)
    };
    let key_of = |id: TrackId| ids.iter().position(|kept| *kept == id).map(|n| TemplateKey(n as u32));
    let tracks = ids
        .iter()
        .map(|id| {
            let track = song.tracks.get(*id).expect("listed");
            TemplateTrack {
                parent: track.parent.and_then(key_of),
                strip: Strip {
                    soloed: false,
                    ..song.mixer.strip(*id)
                },
                look: song.mixer.look(*id),
                parent_send: song.routing.parent_send(*id) && !loses_folder(track),
                effects: song.effects.chain(Owner::Track(*id)).cloned(),
                sends: song
                    .routing
                    .sends_from(*id)
                    .filter_map(|send| {
                        Some(TemplateSend {
                            to: key_of(send.to_track_id()?)?,
                            gain: send.gain,
                            pan: send.pan,
                            muted: send.muted,
                            tap: send.tap,
                        })
                    })
                    .collect(),
                ears: song
                    .routing
                    .sends_from(*id)
                    .filter_map(|send| match send.to {
                        Destination::Hardware { outputs } if song.routing.ears().audience(outputs) == Audience::Ears => {
                            Some(TemplateEars {
                                outputs,
                                gain: send.gain,
                                pan: send.pan,
                                muted: send.muted,
                                tap: send.tap,
                            })
                        }
                        Destination::Hardware { .. } | Destination::Track { .. } => None,
                    })
                    .collect(),
                ears_only: song.routing.ears().tracks.contains(id),
                ..TemplateTrack::new(track.name.clone())
            }
        })
        .collect();
    TrackTemplate {
        name: name.into(),
        tracks,
        metadata: Vec::new(),
    }
}

/// Fresh ids for what adding makes: tracks, sends, effect slots. Whoever
/// adds picks them (at random, as for anything added).
pub type Fresh<'a> = &'a mut dyn FnMut() -> u64;

/// Whether only the players may hear `id` already.
fn is_theirs(song: Song, id: TrackId) -> bool {
    song.routing.ears().tracks.contains(&id)
}

/// The actions that give `id` the template track's settings: its strip
/// where it isn't the default, its look, its parent send, its effects.
fn settings(track: &TemplateTrack, id: TrackId, parent_send: bool, song: Song, fresh: Fresh) -> Vec<Change> {
    let mut out = Vec::new();
    let is = song.mixer.strip(id);
    let want = track.strip;
    let default = Strip::default();
    let strip = StripId::Track(id);
    let mut set = |differs: bool, action: MixerAction| {
        if differs {
            out.push(Change::Mixer(action));
        }
    };
    set(
        want.gain != default.gain && want.gain != is.gain,
        MixerAction::SetVolume {
            id: strip,
            gain: want.gain,
        },
    );
    set(
        want.pan != default.pan && want.pan != is.pan,
        MixerAction::SetPan { id: strip, pan: want.pan },
    );
    set(
        want.width != default.width && want.width != is.width,
        MixerAction::SetWidth {
            id: strip,
            width: want.width,
        },
    );
    set(want.muted && !is.muted, MixerAction::SetMute { id: strip, muted: true });
    set(
        want.inverted && !is.inverted,
        MixerAction::SetPolarity { id: strip, inverted: true },
    );
    set(
        want.pan_mode.is_some() && want.pan_mode != is.pan_mode,
        MixerAction::SetPanMode {
            id: strip,
            mode: want.pan_mode,
        },
    );
    set(
        want.pan_law.is_some() && want.pan_law != is.pan_law,
        MixerAction::SetPanLaw {
            id: strip,
            law: want.pan_law,
        },
    );
    set(want.solo_safe && !is.solo_safe, MixerAction::SetSoloSafe { id, safe: true });
    let look = song.mixer.look(id);
    set(
        track.look.color.is_some() && track.look.color != look.color,
        MixerAction::SetColor {
            id,
            color: track.look.color,
        },
    );
    set(
        track.look.icon.is_some() && track.look.icon != look.icon,
        MixerAction::SetIcon {
            id,
            icon: track.look.icon.clone(),
        },
    );
    // What only the players hear isn't put in the mix by being filed.
    if parent_send != song.routing.parent_send(id) && !(parent_send && is_theirs(song, id)) {
        out.push(Change::Routing(RoutingAction::SetParentSend {
            track: id,
            on: parent_send,
        }));
    }
    if let Some(chain) = &track.effects {
        out.extend(effects(chain, Owner::Track(id), song.effects, fresh));
    }
    out
}

/// A template track's effects put on `owner`: its whole chain where the
/// owner has none; otherwise each block the owner hasn't (the same kind
/// and name) added to the layer of the same name, or `Main`. Every block
/// gets a fresh id.
fn effects(template: &Chain, owner: Owner, chains: &EffectChains, fresh: Fresh) -> Vec<Change> {
    let on = |action: ChainAction| Change::Effects(EffectsAction { owner, action });
    let Some(there) = chains.chain(owner) else {
        let mut chain = template.clone();
        chain.name = effect_chains::owner_name(owner);
        for block in chain.lanes.iter_mut().flat_map(|layer| layer.blocks.iter_mut()) {
            block.id = fresh().to_string();
        }
        return vec![on(ChainAction::ReplaceChain { chain })];
    };
    let had = |block: &signal::Block| {
        there
            .lanes
            .iter()
            .flat_map(|layer| &layer.blocks)
            .any(|have| have.kind == block.kind && have.name == block.name)
    };
    let mut out = Vec::new();
    for layer in &template.lanes {
        let into = if there.layer(&layer.name).is_some() {
            layer.name.clone()
        } else {
            String::from(MAIN)
        };
        for block in layer.blocks.iter().filter(|block| !had(block)) {
            let mut block = block.clone();
            block.id = fresh().to_string();
            out.push(on(ChainAction::AddBlock {
                layer: into.clone(),
                block,
                at: None,
            }));
        }
    }
    out
}

/// A template track's effects as saved: a chain, or the slots a template
/// saved before chains kept (read as a chain of one layer; a slot whose
/// effect id isn't `format:id` is left out).
fn saved_effects<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Chain>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Chain(Chain),
        Slots(Vec<Slot>),
    }
    Ok(match Option::<Saved>::deserialize(deserializer)? {
        None => None,
        Some(Saved::Chain(chain)) => Some(chain),
        Some(Saved::Slots(slots)) => {
            let blocks = slots.iter().filter_map(|slot| effect_chains::slots::block_of(slot).ok()).collect();
            Some(Chain::serial("template", blocks))
        }
    })
}

/// The settings of every placed track, with its parent send off where it
/// feeds a bus, and the sends to the buses (but those already there).
fn placed_settings(template: &TrackTemplate, placed: &BTreeMap<TemplateKey, TrackId>, song: Song, fresh: Fresh) -> Vec<Change> {
    let routed = template.routed(&placed.keys().copied().collect());
    let mut out = Vec::new();
    for (key, id) in placed {
        let feeds_bus = routed.iter().any(|(from, _)| from == key);
        out.extend(settings(
            template.track(*key),
            *id,
            template.track(*key).parent_send && !feeds_bus,
            song,
            fresh,
        ));
    }
    for (key, bus) in routed {
        let (Some(from), Some(to)) = (placed.get(&key), placed.get(&bus)) else {
            continue;
        };
        if !is_theirs(song, *from) && !song.routing.sends_from(*from).any(|had| had.to_track_id() == Some(*to)) {
            out.push(Change::Routing(RoutingAction::AddSend {
                send: Send::to_track(SendId(fresh()), *from, *to),
            }));
        }
    }
    out
}

/// The template's sends between the tracks that stand for its tracks, but
/// those already there.
fn sends(template: &TrackTemplate, placed: &BTreeMap<TemplateKey, TrackId>, routing: &Routing, fresh: Fresh) -> Vec<Change> {
    let mut out = Vec::new();
    for (key, from) in placed.iter().filter(|(_, from)| !routing.ears().tracks.contains(from)) {
        for send in &template.track(*key).sends {
            let Some(to) = placed.get(&send.to) else { continue };
            if routing.sends_from(*from).any(|had| had.to_track_id() == Some(*to)) {
                continue;
            }
            out.push(Change::Routing(RoutingAction::AddSend {
                send: Send {
                    gain: send.gain,
                    pan: send.pan,
                    muted: send.muted,
                    tap: send.tap,
                    ..Send::to_track(SendId(fresh()), *from, *to)
                },
            }));
        }
    }
    out
}

/// The song's tracks and routing once `changes` have run.
fn routed_after(song: Song, changes: &[Change]) -> (Tracks, Routing) {
    let (mut tracks, mut routing) = (song.tracks.clone(), song.routing.clone());
    for change in changes {
        match change {
            Change::Track(action) => tracks = tracks.apply(action).unwrap_or(tracks),
            Change::Routing(action) => routing = routing.apply(&tracks, action).unwrap_or(routing),
            Change::Mixer(_) | Change::Effects(_) | Change::Item(_) => {}
        }
    }
    (tracks, routing)
}

/// What only the players hear, after everything else is in its place
/// (`changes`): their outputs, the sends to them, and the tracks for their
/// ears only. Outputs the song sends to the house on stay the house's and
/// get nothing; a track with a way to the house isn't marked, for the song
/// would refuse the whole step.
fn ears(template: &TrackTemplate, placed: &BTreeMap<TemplateKey, TrackId>, song: Song, changes: &[Change], fresh: Fresh) -> Vec<Change> {
    if !template.tracks.iter().any(|track| track.ears_only || !track.ears.is_empty()) {
        return Vec::new();
    }
    let (tracks, mut routing) = routed_after(song, changes);
    let mut out = Vec::new();
    let mut run = |action: RoutingAction| {
        if let Ok(next) = routing.apply(&tracks, &action) {
            routing = next;
            out.push(Change::Routing(action));
        }
    };
    let to_outputs = |send: &Send| match send.to {
        Destination::Hardware { outputs } => Some(outputs),
        Destination::Track { .. } => None,
    };
    let the_houses: Vec<Channels> = song
        .routing
        .sends()
        .iter()
        .filter_map(to_outputs)
        .filter(|outputs| song.routing.ears().audience(*outputs) == Audience::House)
        .collect();
    for (key, id) in placed {
        for heard in &template.track(*key).ears {
            if the_houses.iter().any(|house| house.meet(heard.outputs)) {
                continue;
            }
            if song.routing.ears().audience(heard.outputs) == Audience::House {
                run(RoutingAction::SetOutputAudience {
                    outputs: heard.outputs,
                    audience: Audience::Ears,
                });
            }
            if !song.routing.sends_from(*id).any(|had| to_outputs(had) == Some(heard.outputs)) {
                run(RoutingAction::AddSend {
                    send: Send {
                        gain: heard.gain,
                        pan: heard.pan,
                        muted: heard.muted,
                        tap: heard.tap,
                        ..Send::new(SendId(fresh()), *id, Destination::Hardware { outputs: heard.outputs })
                    },
                });
            }
        }
    }
    for (key, id) in placed {
        if template.track(*key).ears_only && !is_theirs(song, *id) {
            run(RoutingAction::SetEarsOnly { track: *id, on: true });
        }
    }
    out
}

/// The template added to `song` as new tracks at the bottom, inside
/// `parent` (none: at the top). Refused when that folder already has a
/// track called what one of the template's top tracks is (old Studio's
/// `TRACK_ADD_INSTRUMENT`), or the template can't be used.
pub fn insert(template: &TrackTemplate, song: Song, parent: Option<TrackId>, fresh: Fresh) -> Result<Vec<Change>, TemplateError> {
    template.check()?;
    if let Some(parent) = parent.filter(|parent| song.tracks.get(*parent).is_none()) {
        return Err(TemplateError::NoSuchTrack { track: parent });
    }
    for root in template.children(None) {
        let name = &template.track(root).name;
        if song
            .tracks
            .all()
            .iter()
            .any(|track| track.parent == parent && track.name.eq_ignore_ascii_case(name))
        {
            return Err(TemplateError::NameTaken { name: name.clone() });
        }
    }
    let mut placed: BTreeMap<TemplateKey, TrackId> = BTreeMap::new();
    let mut out = Vec::new();
    for key in template.in_order() {
        let track = template.track(key);
        if track.transparent {
            continue;
        }
        let id = TrackId(fresh());
        let in_folder = template.folder_of(key).map_or(parent, |folder| placed.get(&folder).copied());
        out.push(Change::Track(TrackAction::AddTrack {
            track: Track {
                parent: in_folder,
                ..Track::new(id, track.name.clone())
            },
        }));
        placed.insert(key, id);
    }
    out.extend(placed_settings(template, &placed, song, fresh));
    out.extend(sends(template, &placed, song.routing, fresh));
    let theirs = ears(template, &placed, song, &out, fresh);
    out.extend(theirs);
    Ok(out)
}

/// Where each named track goes in `template`: one matching a template
/// track nobody else matches fills it (if it has no children something
/// else lands in); several matching one share it as a folder; none,
/// unsorted.
pub fn land<'n>(template: &TrackTemplate, names: impl IntoIterator<Item = (TrackId, &'n str)>) -> Vec<(TrackId, Landing)> {
    let found: Vec<(TrackId, Option<TemplateKey>)> = names
        .into_iter()
        .map(|(id, name)| (id, template.find(name).and_then(|path| path.last().copied())))
        .collect();
    let mut count: BTreeMap<TemplateKey, usize> = BTreeMap::new();
    for key in found.iter().filter_map(|(_, key)| *key) {
        *count.entry(key).or_default() += 1;
    }
    // A template track something lands below can't be filled: it's a folder.
    let below = |key: TemplateKey| {
        count.keys().any(|other| {
            let mut at = template.track(*other).parent;
            while let Some(parent) = at {
                if parent == key {
                    return true;
                }
                at = template.track(parent).parent;
            }
            false
        })
    };
    found
        .into_iter()
        .map(|(id, key)| {
            let landing = match key {
                None => Landing::Unsorted,
                Some(key) if count[&key] == 1 && !below(key) && !template.is_group(key) => Landing::Fill(key),
                // Inside a transparent one is inside its folder.
                Some(key) if template.track(key).transparent => template.folder_of(key).map_or(Landing::Unsorted, Landing::Inside),
                Some(key) => Landing::Inside(key),
            };
            (id, landing)
        })
        .collect()
}

/// Organise `incoming` (tracks of `song`) into `template`: where each
/// lands ([`land`]), and the actions that make the template tracks needed
/// (reusing those already there: a folder called the same in the same
/// place), give filled ones their settings, add the sends among them, and
/// put everything in order: the tracks left alone first as they were,
/// then the template's, then `UNSORTED`.
pub fn organize(template: &TrackTemplate, song: Song, incoming: &[TrackId], fresh: Fresh) -> Result<Organized, TemplateError> {
    template.check()?;
    if let Some(track) = incoming.iter().find(|track| song.tracks.get(**track).is_none()) {
        return Err(TemplateError::NoSuchTrack { track: *track });
    }
    let all = song.tracks.all();
    let has_children = |id: TrackId| all.iter().any(|track| track.parent == Some(id));
    // The template's folders already made, in template order.
    let mut made: BTreeMap<TemplateKey, TrackId> = BTreeMap::new();
    for key in template.in_order() {
        if template.track(key).transparent {
            continue;
        }
        let parent = match template.folder_of(key) {
            Some(folder) => match made.get(&folder) {
                Some(id) => Some(*id),
                None => continue,
            },
            None => None,
        };
        let bus = template.is_bus(key);
        if let Some(track) = all
            .iter()
            .find(|track| track.parent == parent && template.is_called(key, &track.name) && (has_children(track.id) || bus))
        {
            made.insert(key, track.id);
        }
    }
    let unsorted_folder = all
        .iter()
        .find(|track| track.parent.is_none() && track.name == UNSORTED)
        .map(|track| track.id);
    let structure: BTreeSet<TrackId> = made.values().copied().chain(unsorted_folder).collect();
    let incoming: Vec<TrackId> = incoming.iter().copied().filter(|id| !structure.contains(id)).collect();
    let names = incoming
        .iter()
        .map(|id| (*id, song.tracks.get(*id).expect("checked").name.as_str()));
    let landings = land(template, names);

    // The template tracks needed: each landing's, and their folders.
    let mut needed: BTreeSet<TemplateKey> = BTreeSet::new();
    let with_folders = |needed: &mut BTreeSet<TemplateKey>, key: TemplateKey| {
        let mut at = Some(key);
        while let Some(key) = at {
            if !template.track(key).transparent {
                needed.insert(key);
            }
            at = template.track(key).parent;
        }
    };
    for (_, landing) in &landings {
        let (Landing::Fill(key) | Landing::Inside(key)) = landing else {
            continue;
        };
        with_folders(&mut needed, *key);
    }
    // The buses what's placed feeds, and theirs: those made already count.
    let mut fed: BTreeSet<TemplateKey> = needed.iter().chain(made.keys()).copied().collect();
    loop {
        let more: Vec<TemplateKey> = template
            .routed(&fed)
            .into_iter()
            .map(|(_, bus)| bus)
            .filter(|bus| !fed.contains(bus))
            .collect();
        if more.is_empty() {
            break;
        }
        for bus in more {
            with_folders(&mut needed, bus);
            with_folders(&mut fed, bus);
        }
    }
    // Whatever made is still needed where it was: settings and routing
    // stay true of it.
    needed.extend(made.keys().copied());
    let mut changes = Vec::new();
    let mut placed: BTreeMap<TemplateKey, TrackId> = BTreeMap::new();
    for key in template.in_order().into_iter().filter(|key| needed.contains(key)) {
        let want = template.track(key);
        let parent = template.folder_of(key).and_then(|folder| placed.get(&folder).copied());
        let filler = landings
            .iter()
            .find(|(_, landing)| *landing == Landing::Fill(key))
            .map(|(id, _)| *id);
        let id = match (filler, made.get(&key)) {
            (Some(id), _) | (None, Some(&id)) => id,
            (None, None) => {
                let id = TrackId(fresh());
                changes.push(Change::Track(TrackAction::AddTrack {
                    track: Track {
                        parent,
                        ..Track::new(id, want.name.clone())
                    },
                }));
                id
            }
        };
        placed.insert(key, id);
    }
    // Settings against the song as it is (a new track's strip is the default).
    changes.extend(placed_settings(template, &placed, song, fresh));
    changes.extend(sends(template, &placed, song.routing, fresh));
    // A track gathered inside one takes its colour.
    for (id, landing) in &landings {
        let Landing::Inside(key) = landing else { continue };
        let color = template.track(*key).look.color;
        if color.is_some() && song.mixer.look(*id).color != color {
            changes.push(Change::Mixer(MixerAction::SetColor { id: *id, color }));
        }
    }
    let unsorted: Vec<TrackId> = landings
        .iter()
        .filter(|(_, landing)| *landing == Landing::Unsorted)
        .map(|(id, _)| *id)
        .collect();
    let unsorted_folder = match (unsorted.is_empty(), unsorted_folder) {
        (true, folder) => folder,
        (false, Some(folder)) => Some(folder),
        (false, None) => {
            let id = TrackId(fresh());
            changes.push(Change::Track(TrackAction::AddTrack {
                track: Track::new(id, UNSORTED),
            }));
            Some(id)
        }
    };

    // The order: (track, its folder), top to bottom.
    let moved: BTreeSet<TrackId> = incoming
        .iter()
        .copied()
        .chain(placed.values().copied())
        .chain(unsorted_folder)
        .collect();
    let mut order: Vec<(TrackId, Option<TrackId>)> = all
        .iter()
        .filter(|track| !moved.contains(&track.id) && !moved.iter().any(|folder| song.tracks.is_within(track.id, *folder)))
        .map(|track| (track.id, track.parent))
        .collect();
    #[expect(clippy::too_many_arguments, reason = "the walk carries what it has placed, by position")]
    fn block(
        template: &TrackTemplate,
        parent: Option<TemplateKey>,
        placed: &BTreeMap<TemplateKey, TrackId>,
        landings: &[(TrackId, Landing)],
        song: Song,
        moved: &BTreeSet<TrackId>,
        folder: Option<TrackId>,
        order: &mut Vec<(TrackId, Option<TrackId>)>,
    ) {
        for key in template.children(parent) {
            if template.track(key).transparent {
                block(template, Some(key), placed, landings, song, moved, folder, order);
                continue;
            }
            let Some(id) = placed.get(&key) else { continue };
            order.push((*id, folder));
            block(template, Some(key), placed, landings, song, moved, Some(*id), order);
            for (track, _) in landings.iter().filter(|(_, landing)| *landing == Landing::Inside(key)) {
                order.push((*track, Some(*id)));
                kept_inside(song, *track, moved, order);
            }
            // What was already inside it and isn't moving stays inside it.
            kept_inside(song, *id, moved, order);
        }
    }
    fn kept_inside(song: Song, folder: TrackId, moved: &BTreeSet<TrackId>, order: &mut Vec<(TrackId, Option<TrackId>)>) {
        for track in song
            .tracks
            .all()
            .iter()
            .filter(|track| track.parent == Some(folder) && !moved.contains(&track.id))
        {
            order.push((track.id, Some(folder)));
            kept_inside(song, track.id, moved, order);
        }
    }
    block(template, None, &placed, &landings, song, &moved, None, &mut order);
    if let Some(folder) = unsorted_folder {
        order.push((folder, None));
        for id in &unsorted {
            order.push((*id, Some(folder)));
            kept_inside(song, *id, &moved, &mut order);
        }
        kept_inside(song, folder, &moved, &mut order);
    }

    // Moves that make that order, against the list as the adds leave it.
    let mut list: Vec<(TrackId, Option<TrackId>)> = all.iter().map(|track| (track.id, track.parent)).collect();
    for change in &changes {
        if let Change::Track(TrackAction::AddTrack { track }) = change {
            list.push((track.id, track.parent));
        }
    }
    for (to, (id, parent)) in order.iter().enumerate() {
        if list.get(to) == Some(&(*id, *parent)) {
            continue;
        }
        let from = list
            .iter()
            .position(|(listed, _)| listed == id)
            .expect("every track is in the order once");
        list.remove(from);
        list.insert(to, (*id, *parent));
        changes.push(Change::Track(TrackAction::MoveTrack {
            id: *id,
            to: to as u32,
            parent: *parent,
        }));
    }
    let theirs = ears(template, &placed, song, &changes, fresh);
    changes.extend(theirs);
    Ok(Organized { landings, changes })
}

/// Why a template can't be used or added.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TemplateError {
    #[error("a template needs a track")]
    Empty,
    #[error("template track {} needs a name", key.0)]
    EmptyName { key: TemplateKey },
    #[error("template track {} comes before its folder", key.0)]
    FolderAfter { key: TemplateKey },
    #[error("template track {} sends to {}, which isn't another of its tracks", key.0, to.0)]
    NoSuchSend { key: TemplateKey, to: TemplateKey },
    #[error("template track {} feeds {}, which isn't another of its tracks", key.0, to.0)]
    NoSuchBus { key: TemplateKey, to: TemplateKey },
    #[error("there's already a track called {name} there")]
    NameTaken { name: String },
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
}

#[cfg(test)]
mod tests;
