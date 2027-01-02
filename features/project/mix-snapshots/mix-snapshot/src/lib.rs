//! Mix snapshots: a named capture of the mix, put back later whole or in
//! part. Values and pure functions, so the engine, the mixer view, the
//! command line and every test agree.
//!
//! - [`Snapshot`]: what was kept: for the tracks in its scope (and the
//!   master when it has none), each strip's volume, pan, width, mute, solo
//!   and polarity, every send from them, and every effect on their chains
//!   (on or bypassed, its parameter values, its plug-in state); only the
//!   [`Category`]s it was taken with. The old `MIX_SNAPSHOT`'s `Mix`
//!   (`engine-mix/src/mix_snapshot.rs:229` at `6985ad98f`), with SWS's nine
//!   categories and width.
//! - [`capture`]: the mix as it stands, as a snapshot.
//! - [`recall`]: **a snapshot put back is a list of ordinary mixer,
//!   routing and effect actions** ([`Change`]), one per thing that differs,
//!   so undo and sync need nothing special: the caller runs them with the
//!   snapshot action as one step. Sends are set again, added where missing
//!   and taken off where the snapshot has none from that track (the old
//!   `restore_sends`); what's gone since (a track, an effect) is named in
//!   [`Recall::missing`], not made again. An effect's number is used again
//!   once it's free: another effect that has it now, or one on another
//!   chain, is left alone, and the one kept is missing.
//! - [`go_back`]: a snapshot put back onto a song that went on since:
//!   [`recall`], but the tracks, sends and effects made after it was taken
//!   ([`Newer`]) are left as they are. `recall` is for hearing the mix as it
//!   was (a compare, a variant), where newer sends and effects are off.
//! - [`differences`]: what differs between two snapshots, or a snapshot and
//!   the mix (`MIX_DIFF`), as typed values.
//! - [`MixSnapshots`] and [`SnapshotAction`]: the song's snapshots in their
//!   order, the one last taken or put back (`head`), and an A/B compare.
//!   [`MixSnapshots::apply`] takes the mix as it stands ([`Mix`]) and gives
//!   the new snapshots and the changes to run.
//!
//! - [`Safe`]: the parts of a strip no snapshot changes, kept with the song.
//!
//! **Not here:** mix variants (`MIX_VARIANTS_*`: auditions of several
//! snapshots of one decision, blind labels, votes, loudness matching). They
//! are built from these pieces (a variant is a scoped snapshot; switching
//! is [`recall`] without an undo step) and belong to the `mix-variants`
//! contract beside this one.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod choices;
mod placed;
mod safe;
pub use choices::Choice;
pub use placed::Control;
pub use safe::Safe;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};

use effect_chains::{BlockId, Owner as Chain, ParamValue};
use effect_chains::{EffectChains, EffectsAction};
use mixer::{DualPan, Mixer, MixerAction, PanMode, StripId};
use routing::{Channels, Destination, Routing, RoutingAction, Send, SendId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::{Block, ChainAction, Since};
use track::{TrackId, Tracks};

/// One snapshot. Chosen by whoever takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SnapshotId(pub u64);

/// A part of the mix a snapshot keeps and a recall puts back (SWS
/// Snapshots' filters, the old `Only`), and width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Volume,
    Pan,
    Width,
    Mute,
    Solo,
    Polarity,
    Sends,
    FxEnabled,
    FxParams,
    FxState,
    Automation,
}

impl Category {
    pub const ALL: [Category; 11] = [
        Category::Volume,
        Category::Pan,
        Category::Width,
        Category::Mute,
        Category::Solo,
        Category::Polarity,
        Category::Sends,
        Category::FxEnabled,
        Category::FxParams,
        Category::FxState,
        Category::Automation,
    ];

    /// Every category.
    pub fn all() -> BTreeSet<Category> {
        Category::ALL.into()
    }

    /// The three about effects (the old word `fx`).
    pub fn fx() -> BTreeSet<Category> {
        [Category::FxEnabled, Category::FxParams, Category::FxState].into()
    }
}

/// A strip as a snapshot keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StripMix {
    #[serde(default)]
    pub volume_locked: bool,
    /// The level its fader was locked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_level: Option<mixer::LockedLevel>,
    pub gain: f64,
    pub pan: f64,
    pub width: f64,
    pub muted: bool,
    pub soloed: bool,
    pub inverted: bool,
    /// Its input trim, dB, part of its volume; none in a snapshot from
    /// before one was kept, which leaves the trim as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<f64>,
    /// How it pans, part of its pan; none as `trim` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panning: Option<Panning>,
}

/// How a strip pans besides where to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Panning {
    /// Its own mode, or the project's.
    #[serde(default)]
    pub mode: Option<PanMode>,
    /// Its own law, or the project's.
    #[serde(default)]
    pub law: Option<f64>,
    #[serde(default)]
    pub dual: DualPan,
}

/// Whether what two snapshots kept differs; what one of them didn't keep doesn't.
fn both_differ<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
    a.zip(b).is_some_and(|(a, b)| a != b)
}

impl StripMix {
    fn fader(&self) -> mixer::Fader {
        mixer::Fader {
            gain: self.gain,
            locked: self.volume_locked,
            level: self.locked_level,
        }
    }

    fn of(strip: &mixer::Strip) -> StripMix {
        StripMix {
            gain: strip.gain,
            volume_locked: strip.volume_locked,
            locked_level: strip.locked_level,
            pan: strip.pan,
            width: strip.width,
            muted: strip.muted,
            soloed: strip.soloed,
            inverted: strip.inverted,
            trim: Some(strip.trim),
            panning: Some(Panning {
                mode: strip.pan_mode,
                law: strip.pan_law,
                dual: strip.dual,
            }),
        }
    }
}

/// An effect as a snapshot keeps it: a block of its owner's chain, by its
/// number (the key in [`Snapshot::fx`]; a snapshot taken from slots has the
/// same numbers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FxMix {
    /// Whose chain it's in.
    pub chain: Chain,
    /// Its name then, to say which is missing.
    pub name: String,
    pub enabled: bool,
    /// The values set, by the block's parameter key (a numbered one is the
    /// effect's own index). Read from the old list of `{index, value}` too.
    #[serde(deserialize_with = "saved_params")]
    #[schemars(with = "BTreeMap<String, f64>")]
    pub params: BTreeMap<String, f64>,
    pub state: Option<String>,
    /// Which effect it was (`fts:comp`): a block numbered the same that's
    /// another now isn't it. None in a snapshot from before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processor: Option<String>,
    /// Which of its algorithms ran, with its parameters (none: the
    /// default); meant only where `processor` is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<String>,
    /// How much of it was heard, 0 to 1, with its parameters; none as
    /// `processor` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wet: Option<f64>,
}

impl FxMix {
    /// Whether `block`, on `chain`, is the effect this was kept from: its
    /// number alone may be another's by now.
    fn is_of(&self, chain: Chain, block: &Block) -> bool {
        self.chain == chain && self.is_the_effect(block)
    }

    /// Whether `block`, which has its number, is that effect, wherever it is.
    fn is_the_effect(&self, block: &Block) -> bool {
        self.processor.as_ref().is_none_or(|was| *was == block.kind.processor().to_string())
    }
}

/// A snapshot's values as saved: by key, or as slots kept them.
fn saved_params<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, f64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Keys(BTreeMap<String, f64>),
        Slots(Vec<ParamValue>),
    }
    Ok(match Saved::deserialize(deserializer)? {
        Saved::Keys(keys) => keys,
        Saved::Slots(values) => values.into_iter().map(|p| (p.index.to_string(), p.value)).collect(),
    })
}

// A tagged action buffers its snapshot before reading it. JSON map keys
// then arrive as text even when their type in the project is a number.
fn by_id<'de, D, K, V>(input: D, wrap: impl Fn(u64) -> K) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Ord,
    V: Deserialize<'de>,
{
    #[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
    #[serde(untagged)]
    enum Key {
        Number(u64),
        Text(String),
    }
    let mut result = BTreeMap::new();
    for (key, value) in BTreeMap::<Key, V>::deserialize(input)? {
        let id = match key {
            Key::Number(id) => id,
            Key::Text(text) => text.parse().map_err(serde::de::Error::custom)?,
        };
        if result.insert(wrap(id), value).is_some() {
            return Err(serde::de::Error::custom("duplicate snapshot key"));
        }
    }
    Ok(result)
}

fn strips_by_track<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BTreeMap<TrackId, StripMix>, D::Error> {
    by_id(input, TrackId)
}

fn fx_by_block<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BTreeMap<BlockId, FxMix>, D::Error> {
    by_id(input, BlockId)
}

/// One snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    /// Absent from older songs. An empty capture means erase the scoped rides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rides: Option<Rides>,
    pub name: String,
    /// The tracks it covers (each folder with what's inside it), or none:
    /// the whole mix and the master.
    #[serde(default)]
    pub scope: Option<BTreeSet<TrackId>>,
    /// What it keeps.
    #[serde(default = "Category::all")]
    pub only: BTreeSet<Category>,
    /// The master's strip, when it has no scope.
    #[serde(default)]
    pub master: Option<StripMix>,
    #[serde(default, deserialize_with = "strips_by_track")]
    #[schemars(with = "BTreeMap<TrackId, StripMix>")]
    pub strips: BTreeMap<TrackId, StripMix>,
    /// Every send from a track it covers, with `Sends`.
    #[serde(default)]
    pub sends: Vec<Send>,
    /// Every effect on a chain it covers (the tracks', their input chains',
    /// and the master's when it has no scope), with any `Fx…` category.
    #[serde(default, deserialize_with = "fx_by_block")]
    #[schemars(with = "BTreeMap<BlockId, FxMix>")]
    pub fx: BTreeMap<BlockId, FxMix>,
    /// The tracks it covers that play into no folder and no master, with
    /// `Sends`: one played out of an output of its own instead. None in a
    /// snapshot from before it was kept, which leaves them as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parents_off: Option<BTreeSet<TrackId>>,
    /// The chains it covers bypassed whole, with `FxEnabled`; none as
    /// `parents_off` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chains_off: Option<BTreeSet<Chain>>,
    /// The snapshot it was taken from, if any.
    #[serde(default)]
    pub parent: Option<SnapshotId>,
    /// Where the song goes to it by itself, in time order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Placed>,
}

/// A place in the song where a snapshot is gone to. Only what moves
/// smoothly goes there (`placed::Control`): the switches stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    /// Seconds.
    pub at: f64,
    /// How long it takes to get there from `at`, seconds.
    pub glide: f64,
}

/// Envelopes and just the pools and placements they use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rides {
    pub envelopes: Vec<automation::Envelope>,
    pub items: automation::AutomationItems,
}

impl Snapshot {
    /// Restrict a recall further, never expanding what was stored.
    pub fn restricted(&self, tracks: &Tracks, roots: Option<&BTreeSet<TrackId>>) -> Self {
        let Some(roots) = roots else { return self.clone() };
        let mut narrowed = self.clone();
        let mut scope = subtree(tracks, roots);
        scope.retain(|id| self.strips.contains_key(id));
        narrowed.master = None;
        narrowed.strips.retain(|id, _| scope.contains(id));
        narrowed.sends.retain(|s| scope.contains(&s.from));
        narrowed.fx.retain(|_, fx| covers(Some(&scope), tracks, fx.chain));
        narrowed.scope = Some(scope);
        narrowed
    }
}

/// The mix as it stands: what a snapshot is taken from and put back onto.
#[derive(Debug, Clone, Copy)]
pub struct Mix<'a> {
    pub tracks: &'a Tracks,
    pub mixer: &'a Mixer,
    pub routing: &'a Routing,
    /// Every owner's effects, as signal chains.
    pub effects: &'a EffectChains,
}

/// `roots` and every track inside each, in track order (the old `subtree`).
pub fn subtree(tracks: &Tracks, roots: &BTreeSet<TrackId>) -> BTreeSet<TrackId> {
    tracks
        .all()
        .iter()
        .filter(|track| roots.iter().any(|root| tracks.is_within(track.id, *root)))
        .map(|track| track.id)
        .collect()
}

/// Whether a snapshot with `scope` covers `chain`.
fn covers(scope: Option<&BTreeSet<TrackId>>, tracks: &Tracks, chain: Chain) -> bool {
    match chain {
        Chain::Track(track) | Chain::Input(track) => tracks.get(track).is_some() && scope.is_none_or(|scope| scope.contains(&track)),
        Chain::Master => scope.is_none(),
        Chain::Item(_) | Chain::Monitoring | Chain::Mastering => false,
    }
}

/// The mix as it stands as snapshot `name`: `roots` (each with what's
/// inside it) or the whole mix, keeping `only` (none: everything).
pub fn capture(name: String, roots: Option<&BTreeSet<TrackId>>, only: Option<&BTreeSet<Category>>, mix: Mix) -> Snapshot {
    let scope = roots.map(|roots| subtree(mix.tracks, roots));
    let only = only.filter(|only| !only.is_empty()).cloned().unwrap_or_else(Category::all);
    let covered: Vec<TrackId> = mix
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|track| scope.as_ref().is_none_or(|scope| scope.contains(track)))
        .collect();
    let sends = if only.contains(&Category::Sends) {
        mix.routing
            .sends()
            .iter()
            .filter(|send| covered.contains(&send.from))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let fx = if only.is_disjoint(&Category::fx()) {
        BTreeMap::new()
    } else {
        mix.effects
            .chains()
            .iter()
            .filter(|owned| covers(scope.as_ref(), mix.tracks, owned.owner))
            .flat_map(|owned| {
                owned.chain.lanes.iter().flat_map(move |layer| {
                    layer.blocks.iter().filter_map(move |block| {
                        // A project's blocks are numbered (effect-chains' rule).
                        let id = block.id.parse().ok().map(BlockId)?;
                        Some((
                            id,
                            FxMix {
                                chain: owned.owner,
                                name: block.name.clone(),
                                enabled: !block.bypass,
                                params: block.params.clone(),
                                state: block.state.clone(),
                                processor: Some(block.kind.processor().to_string()),
                                algorithm: block.algorithm.clone(),
                                wet: Some(block.wet),
                            },
                        ))
                    })
                })
            })
            .collect()
    };
    let parents_off = only
        .contains(&Category::Sends)
        .then(|| covered.iter().copied().filter(|track| !mix.routing.parent_send(*track)).collect());
    let chains_off = only.contains(&Category::FxEnabled).then(|| {
        let chains = mix.effects.chains().iter();
        chains
            .filter(|owned| owned.chain.bypass && covers(scope.as_ref(), mix.tracks, owned.owner))
            .map(|owned| owned.owner)
            .collect()
    });
    Snapshot {
        rides: None,
        name,
        parents_off,
        chains_off,
        master: scope.is_none().then(|| StripMix::of(&mix.mixer.master)),
        strips: covered
            .iter()
            .map(|track| (*track, StripMix::of(&mix.mixer.strip(*track))))
            .collect(),
        sends,
        fx,
        scope,
        only,
        parent: None,
        placed: Vec::new(),
    }
}

/// One ordinary action a recall runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Change {
    Mixer(MixerAction),
    Routing(RoutingAction),
    Effects(EffectsAction),
}

/// Something a snapshot has that the mix no longer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    Track(TrackId),
    Send(SendId),
    Effect(BlockId),
}

/// What putting a snapshot back takes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recall {
    /// In order: strips, then sends (taken off, set, added), then effects
    /// (state, parameters, on or off).
    pub changes: Vec<Change>,
    pub missing: Vec<Missing>,
    /// The effects on now that were added since: bypassed by `changes`.
    pub switched_off: Vec<BlockId>,
    /// What was made since and `changes` leaves alone ([`go_back`]).
    pub newer: Newer,
    /// The kept sends that are there under another number, theirs being
    /// another send's now, or the send made again.
    pub renumbered: BTreeMap<SendId, SendId>,
}

impl Recall {
    /// This one, then `next`, worked out on the mix this one leaves: what's
    /// missing and what's newer are for `next`.
    fn then(self, mut next: Recall) -> Recall {
        let mut changes = self.changes;
        changes.append(&mut next.changes);
        Recall { changes, ..next }
    }
}

/// What a mix has that a snapshot of it hadn't: made after it was taken.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Newer {
    pub tracks: Vec<TrackId>,
    /// Sends from tracks the snapshot has.
    pub sends: Vec<SendId>,
    /// Effects on chains the snapshot has.
    pub effects: Vec<BlockId>,
}

impl Newer {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.sends.is_empty() && self.effects.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tracks.len() + self.sends.len() + self.effects.len()
    }
}

/// What `mix` has that `snapshot` hadn't, where a recall of `roots`' tracks
/// (none: all it has) and the categories `only` (none: all) would touch it.
/// A send made again on the same way is the one it was, and one it had that
/// goes another way since is still that one. So is what keys an effect: one
/// source, whichever track it comes from. Where a track's sound goes is a
/// setting it always had: a send that is its way out is newer only where it
/// goes to a track made since.
pub fn newer(snapshot: &Snapshot, roots: Option<&BTreeSet<TrackId>>, only: Option<&BTreeSet<Category>>, mix: Mix) -> Newer {
    let within = roots.map(|roots| subtree(mix.tracks, roots));
    let within = |track: TrackId| within.as_ref().is_none_or(|within| within.contains(&track));
    let only = only.filter(|only| !only.is_empty());
    // An envelope is of the send or the effect it's on.
    let touched = |category| {
        let asked = |category| only.is_none_or(|only| only.contains(&category));
        snapshot.only.contains(&category)
            && (asked(category) || asked(Category::Automation) && snapshot.only.contains(&Category::Automation))
    };
    let mut out = Newer::default();
    // One about some tracks doesn't know which others there were.
    if snapshot.scope.is_none() {
        let all = mix.tracks.all().iter().map(|track| track.id);
        out.tracks = all.filter(|id| within(*id) && !snapshot.strips.contains_key(id)).collect();
    }
    if touched(Category::Sends) {
        let wanted: Vec<&Send> = snapshot.sends.iter().filter(|want| within(want.from)).collect();
        let again = elsewhere(&wanted, mix, |_| true);
        let sends = mix.routing.sends().iter();
        out.sends = sends
            .filter(|send| snapshot.strips.contains_key(&send.from) && within(send.from))
            .filter(|send| {
                let to_newer = send
                    .to_track_id()
                    .is_some_and(|to| snapshot.scope.is_none() && !snapshot.strips.contains_key(&to));
                let way_out = is_way_out(send, mix.routing.sends(), !mix.routing.parent_send(send.from));
                match stands(send, &wanted, &again, mix) {
                    Stands::Kept | Stands::InPlaceOf(_) => false,
                    Stands::Since => to_newer || !way_out,
                }
            })
            .map(|send| send.id)
            .collect();
    }
    if touched(Category::FxEnabled) {
        let there = |chain: Chain| match chain {
            Chain::Track(track) | Chain::Input(track) => snapshot.strips.contains_key(&track) && within(track),
            _ => roots.is_none() && covers(snapshot.scope.as_ref(), mix.tracks, chain),
        };
        for owned in mix.effects.chains().iter().filter(|owned| there(owned.owner)) {
            let blocks = owned.chain.lanes.iter().flat_map(|layer| &layer.blocks);
            out.effects.extend(blocks.filter_map(|block| {
                let id = block.id.parse().ok().map(BlockId)?;
                snapshot.fx.get(&id).is_none_or(|was| !was.is_of(owned.owner, block)).then_some(id)
            }));
        }
    }
    out
}

/// Whether two sends go from the same track to the same place.
fn same_way(a: &Send, b: &Send) -> bool {
    a.from == b.from && a.to == b.to
}

/// Whether both tracks of a kept send are still there.
fn comes_back(want: &Send, mix: Mix) -> bool {
    let to = want.to_track_id();
    mix.tracks.get(want.from).is_some() && to.is_none_or(|to| mix.tracks.get(to).is_some())
}

/// Whether `send`, one of `sends`, is its track's way out, in place of its
/// folder or the master (`off` when it plays into neither): said to be, or
/// the one of them that could be.
fn is_way_out(send: &Send, sends: &[Send], off: bool) -> bool {
    let its_tracks = sends.iter().filter(|other| other.from == send.from);
    send.output == Some(true) || off && routing::way_out(its_tracks).is_some_and(|way| way.id == send.id)
}

/// The sends `snapshot` kept that were the way out of `track`, where it
/// played into neither its folder nor the master.
fn ways_out(snapshot: &Snapshot, track: TrackId) -> impl Iterator<Item = &Send> {
    let sends = &snapshot.sends;
    sends.iter().filter(move |want| want.from == track && is_way_out(want, sends, true))
}

/// The track and the channels past its first pair that `send` lands on, as
/// what keys an effect does.
fn aside(send: &Send) -> Option<(TrackId, Channels)> {
    match send.to {
        Destination::Track { track, channels } if channels.start >= Channels::STEREO.count && send.audio.is_some() => {
            Some((track, channels))
        }
        _ => None,
    }
}

/// Whether what `a` keys, `b` keys too.
fn same_key(a: &Send, b: &Send) -> bool {
    let both = aside(a).zip(aside(b));
    both.is_some_and(|((a_track, a), (b_track, b))| a_track == b_track && a.meet(b))
}

/// What a send of the mix is to a snapshot's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    /// One it has, by its number or made again.
    Kept,
    /// Another source where this one keyed an effect.
    InPlaceOf(SendId),
    /// None it has.
    Since,
}

/// What `send` is to the kept sends `wanted`, of which those in `again` are
/// there under other numbers.
fn stands(send: &Send, wanted: &[&Send], again: &BTreeMap<SendId, SendId>, mix: Mix) -> Stands {
    if again.values().any(|now| *now == send.id) || wanted.iter().any(|want| want.id == send.id && same_way(want, send)) {
        return Stands::Kept;
    }
    let there = |want: &Send| again.contains_key(&want.id) || mix.routing.send(want.id).is_some_and(|is| same_way(is, want));
    // A deleted send's number can be reused by an unrelated parallel send.
    let keyed = wanted
        .iter()
        .find(|want| same_key(want, send) && !there(want) && comes_back(want, mix));
    keyed.map_or(Stands::Since, |want| Stands::InPlaceOf(want.id))
}

/// Those of the kept sends `wanted` that are in `mix` under another number,
/// by their own, of those `given_up` says to look for: theirs is no longer
/// their own.
fn elsewhere(wanted: &[&Send], mix: Mix, given_up: impl Fn(&Send) -> bool) -> BTreeMap<SendId, SendId> {
    let kept = |is: &Send| wanted.iter().any(|want| want.id == is.id && same_way(want, is));
    let mut found: BTreeMap<SendId, SendId> = BTreeMap::new();
    for want in wanted {
        if mix.routing.send(want.id).is_some_and(|is| same_way(is, want)) || !given_up(want) {
            continue;
        }
        let free = |is: &&Send| same_way(is, want) && !kept(is) && found.values().all(|taken| *taken != is.id);
        if let Some(is) = mix.routing.sends().iter().find(free) {
            found.insert(want.id, is.id);
        }
    }
    found
}

/// The actions that put `snapshot` back onto `mix`: only its scope, only
/// its categories narrowed by `only` (none: all of them), one action per
/// thing that differs. Running them makes a [`capture`] of the same scope
/// and categories equal the snapshot, except for what's [`Missing`], and for
/// an effect added since, which it wasn't heard with: bypassed.
///
/// The mix as it was, to be heard so: a send added since is taken off, too.
/// To go on working from a snapshot, [`go_back`].
pub fn recall(snapshot: &Snapshot, only: Option<&BTreeSet<Category>>, mix: Mix) -> Recall {
    put_back(snapshot, only, None, 0, mix)
}

/// [`recall`] of `roots`' tracks (none: all it has) that leaves what was
/// made since as it is: those tracks, sends and effects are nothing of the
/// snapshot's, and nobody asked for them to go. [`Recall::newer`] says what.
pub fn go_back(snapshot: &Snapshot, roots: Option<&BTreeSet<TrackId>>, only: Option<&BTreeSet<Category>>, mix: Mix) -> Recall {
    go_back_past(snapshot, roots, only, 0, mix)
}

/// [`go_back`], a send that needs another number getting one past `past`.
fn go_back_past(snapshot: &Snapshot, roots: Option<&BTreeSet<TrackId>>, only: Option<&BTreeSet<Category>>, past: u64, mix: Mix) -> Recall {
    let newer = newer(snapshot, roots, only, mix);
    let mut out = put_back(&snapshot.restricted(mix.tracks, roots), only, Some(&newer), past, mix);
    out.newer = newer;
    out
}

/// Put `snapshot` back; with `newer`, all of that is left as it is.
fn put_back(snapshot: &Snapshot, only: Option<&BTreeSet<Category>>, newer: Option<&Newer>, past: u64, mix: Mix) -> Recall {
    let only: BTreeSet<Category> = match only.filter(|only| !only.is_empty()) {
        Some(only) => snapshot.only.intersection(only).copied().collect(),
        None => snapshot.only.clone(),
    };
    let mut out = Recall::default();
    if let Some(master) = &snapshot.master {
        out.changes
            .extend(strip_changes(StripId::MASTER, &StripMix::of(&mix.mixer.master), master, &only));
    }
    for (track, want) in &snapshot.strips {
        if mix.tracks.get(*track).is_none() {
            out.missing.push(Missing::Track(*track));
            continue;
        }
        out.changes
            .extend(strip_changes((*track).into(), &StripMix::of(&mix.mixer.strip(*track)), want, &only));
    }
    let routing = if only.contains(&Category::Sends) {
        sends(snapshot, mix, newer, past, &mut out)
    } else {
        // An automation-only recall still needs the current number of a
        // send that was removed and made again.
        if only.contains(&Category::Automation) {
            let wanted: Vec<_> = snapshot.sends.iter().collect();
            out.renumbered = elsewhere(&wanted, mix, |_| true);
        }
        mix.routing.clone()
    };
    if !only.is_disjoint(&Category::fx()) {
        for (id, want) in &snapshot.fx {
            // Another effect in its place: its settings aren't for it.
            let there = mix.effects.block(id.0).filter(|(owner, _, block)| want.is_of(*owner, block));
            let Some((owner, layer, block)) = there else {
                out.missing.push(Missing::Effect(*id));
                continue;
            };
            let on = |action: ChainAction| Change::Effects(EffectsAction { owner, action });
            let (layer, name) = (String::from(layer), block.id.clone());
            let params = only.contains(&Category::FxParams);
            let new_state = only.contains(&Category::FxState) && block.state != want.state;
            if new_state {
                // Loading a state clears every value set over it.
                out.changes.push(on(ChainAction::SetBlockState {
                    layer: layer.clone(),
                    block: name.clone(),
                    state: want.state.clone(),
                }));
            }
            let algorithm = match want.processor {
                Some(_) => &want.algorithm,
                None => &block.algorithm,
            };
            if params {
                if block.algorithm != *algorithm {
                    out.changes.push(on(ChainAction::SetBlockAlgorithm {
                        layer: layer.clone(),
                        block: name.clone(),
                        algorithm: algorithm.clone(),
                    }));
                }
                if let Some(wet) = want.wet.filter(|wet| *wet != block.wet) {
                    out.changes.push(on(ChainAction::SetBlockWet {
                        layer: layer.clone(),
                        block: name.clone(),
                        wet,
                    }));
                }
                // A delay kept before it opened synced: what it left out is
                // its old times, not today's.
                let mut kept = Block {
                    params: want.params.clone(),
                    ..Block::new(name.clone(), block.kind.clone())
                };
                kept.algorithm.clone_from(algorithm);
                kept.state_delay_times(Since::Before);
                if let Chain::Track(track) = owner
                    && !is_fed(track, block, &routing, mix.effects)
                {
                    leave_deaf_to_its_key(&mut kept, block);
                }
                let want = &kept.params;
                if !new_state {
                    for key in block.params.keys().filter(|key| !want.contains_key(*key)) {
                        out.changes.push(on(ChainAction::ResetBlockParameter {
                            layer: layer.clone(),
                            block: name.clone(),
                            parameter: key.clone(),
                        }));
                    }
                }
                for (key, value) in want {
                    if new_state || block.params.get(key) != Some(value) {
                        out.changes.push(on(ChainAction::SetBlockParameter {
                            layer: layer.clone(),
                            block: name.clone(),
                            parameter: key.clone(),
                            value: *value,
                        }));
                    }
                }
            }
            if only.contains(&Category::FxEnabled) && block.bypass == want.enabled {
                out.changes.push(on(ChainAction::BypassBlock {
                    layer: layer.clone(),
                    block: name.clone(),
                    bypass: !want.enabled,
                }));
            }
        }
    }
    if only.contains(&Category::FxEnabled) {
        on_and_off(snapshot, mix, newer, &mut out);
    }
    out
}

/// Whether anything is heard at the key of `block`, an effect of `track`'s:
/// a layer of its chain, or what's sent past the track's first pair onto the
/// channels it names. An effect with no key hears that where none there has
/// one and it's the first that takes one.
fn is_fed(track: TrackId, block: &Block, routing: &Routing, effects: &EffectChains) -> bool {
    let sent = routing.sends().iter().filter_map(aside).filter(|(to, _)| *to == track);
    let sent: Vec<Channels> = sent.map(|(_, channels)| channels).collect();
    if let Some((start, count)) = block.key_channels() {
        return sent.iter().any(|channels| channels.meet(Channels { start, count }));
    }
    if block.key.is_some() {
        return block.keyed_by_a_layer() || !sent.is_empty();
    }
    let chain = effects.chain(Chain::Track(track)).into_iter();
    let blocks = chain.flat_map(|chain| &chain.lanes).flat_map(|layer| &layer.blocks);
    let take_one: Vec<&Block> = blocks.filter(|block| block.takes_a_key()).collect();
    let first = take_one.first().is_some_and(|first| first.id == block.id);
    !sent.is_empty() && first && take_one.iter().all(|block| block.key.is_none())
}

/// `kept` not told to listen to its key where `now` isn't: nothing feeds it
/// any more, and a gate listening to silence never opens.
fn leave_deaf_to_its_key(kept: &mut Block, now: &Block) {
    for switch in now.key_switches() {
        if switch.is_on(now) || !switch.is_on(kept) {
            continue;
        }
        for key in [switch.place.to_string(), switch.name] {
            match now.params.get(&key) {
                Some(value) => kept.params.insert(key, *value),
                None => kept.params.remove(&key),
            };
        }
    }
}

/// What a snapshot kept no settings for: each effect added since bypassed,
/// and each chain bypassed whole or not, as it was then. With `newer`, those
/// effects, and a chain that has only such, are left.
fn on_and_off(snapshot: &Snapshot, mix: Mix, newer: Option<&Newer>, out: &mut Recall) {
    let covered = |chain: Chain| match chain {
        // One made since is nothing of the snapshot's.
        Chain::Track(track) | Chain::Input(track) => snapshot.strips.contains_key(&track),
        _ => covers(snapshot.scope.as_ref(), mix.tracks, chain),
    };
    for owned in mix.effects.chains().iter().filter(|owned| covered(owned.owner)) {
        let mut blocks = owned.chain.lanes.iter().flat_map(|layer| &layer.blocks);
        let since = |block: &Block| newer.is_some_and(|newer| newer.effects.iter().any(|id| id.0.to_string() == block.id));
        if blocks.clone().next().is_some() && blocks.all(since) {
            continue;
        }
        let on = |action: ChainAction| {
            Change::Effects(EffectsAction {
                owner: owned.owner,
                action,
            })
        };
        for layer in &owned.chain.lanes {
            for block in layer.blocks.iter().filter(|block| !block.bypass) {
                let id = block.id.parse().ok().map(BlockId);
                if let Some(id) = id.filter(|id| newer.is_none() && !snapshot.fx.contains_key(id)) {
                    out.switched_off.push(id);
                    out.changes.push(on(ChainAction::BypassBlock {
                        layer: layer.name.clone(),
                        block: block.id.clone(),
                        bypass: true,
                    }));
                }
            }
        }
        if let Some(off) = &snapshot.chains_off {
            let bypass = off.contains(&owned.owner);
            if owned.chain.bypass != bypass {
                out.changes.push(on(ChainAction::BypassChain { bypass }));
            }
        }
    }
}

impl<'a> Mix<'a> {
    /// This one's tracks with the mix `changed`, from [`after`].
    fn with(self, changed: &'a (Mixer, Routing, EffectChains)) -> Mix<'a> {
        Mix {
            tracks: self.tracks,
            mixer: &changed.0,
            routing: &changed.1,
            effects: &changed.2,
        }
    }
}

/// What ends hearing `heard` on `mix`, which was `before`: each thing as it
/// was, but one that isn't as `heard` left it. Somebody has changed that
/// since, and it stays as they have it.
fn unheard(heard: &Snapshot, before: &Snapshot, mix: Mix) -> Recall {
    let kept = |mix: Mix| capture(String::new(), before.scope.as_ref(), Some(&before.only), mix);
    let was = after(mix, &recall(before, None, mix).changes);
    let was = mix.with(&was);
    let left = after(was, &recall(heard, None, was).changes);
    let (left, now) = (kept(mix.with(&left)), kept(mix));

    let mut want = before.clone();
    if let (Some(want), Some(left), Some(now)) = (&mut want.master, &left.master, &now.master) {
        want.keep_changed(left, now);
    }
    for (track, want) in &mut want.strips {
        if let (Some(left), Some(now)) = (left.strips.get(track), now.strips.get(track)) {
            want.keep_changed(left, now);
        }
    }
    let send = |of: &Snapshot, id: SendId| of.sends.iter().find(|send| send.id == id).cloned();
    let ids: BTreeSet<SendId> = before.sends.iter().chain(&now.sends).map(|send| send.id).collect();
    let sends = ids
        .into_iter()
        .filter_map(|id| match (send(before, id), send(&left, id), send(&now, id)) {
            // The one it was all along: each value its own.
            (Some(before), Some(left), Some(now)) if same_way(&before, &left) && same_way(&left, &now) => Some(Send {
                gain: changed(before.gain, &left.gain, now.gain),
                pan: changed(before.pan, &left.pan, now.pan),
                muted: changed(before.muted, &left.muted, now.muted),
                mono: changed(before.mono, &left.mono, now.mono),
                inverted: changed(before.inverted, &left.inverted, now.inverted),
                tap: changed(before.tap, &left.tap, now.tap),
                audio: changed(before.audio, &left.audio, now.audio),
                midi: changed(before.midi, &left.midi, now.midi),
                ..now
            }),
            // Another by that number, taken off or added.
            (before, left, now) => changed(before, &left, now),
        });
    want.sends = sends.collect();
    each_changed(&mut want.parents_off, &left.parents_off, &now.parents_off);
    each_changed(&mut want.chains_off, &left.chains_off, &now.chains_off);
    for (id, now) in &now.fx {
        match (want.fx.get_mut(id), left.fx.get(id)) {
            (Some(want), Some(left)) => want.keep_changed(left, now),
            (Some(_), None) => {}
            // Added while it was heard: somebody's, as they have it.
            (None, _) => {
                want.fx.insert(*id, now.clone());
            }
        }
    }
    recall(&want, None, mix)
}

/// `now` where it isn't `left`, else `want`.
fn changed<T: PartialEq>(want: T, left: &T, now: T) -> T {
    if now == *left { want } else { now }
}

/// [`changed`] for each one that's in a set or not.
fn each_changed<T: Ord + Copy>(want: &mut Option<BTreeSet<T>>, left: &Option<BTreeSet<T>>, now: &Option<BTreeSet<T>>) {
    let (Some(want), Some(left), Some(now)) = (want, left, now) else {
        return;
    };
    want.retain(|one| now.contains(one) || !left.contains(one));
    want.extend(now.difference(left));
}

impl StripMix {
    /// Take from `now` what isn't as it was `left`.
    fn keep_changed(&mut self, left: &StripMix, now: &StripMix) {
        *self = StripMix {
            volume_locked: changed(self.volume_locked, &left.volume_locked, now.volume_locked),
            locked_level: changed(self.locked_level, &left.locked_level, now.locked_level),
            gain: changed(self.gain, &left.gain, now.gain),
            pan: changed(self.pan, &left.pan, now.pan),
            width: changed(self.width, &left.width, now.width),
            muted: changed(self.muted, &left.muted, now.muted),
            soloed: changed(self.soloed, &left.soloed, now.soloed),
            inverted: changed(self.inverted, &left.inverted, now.inverted),
            trim: changed(self.trim, &left.trim, now.trim),
            panning: changed(self.panning, &left.panning, now.panning),
        };
    }
}

impl FxMix {
    /// Take from `now` what isn't as it was `left`, each value its own.
    fn keep_changed(&mut self, left: &FxMix, now: &FxMix) {
        self.enabled = changed(self.enabled, &left.enabled, now.enabled);
        self.wet = changed(self.wet, &left.wet, now.wet);
        if now.state != left.state || now.algorithm != left.algorithm {
            // Values are set over a state, and are an algorithm's own:
            // another's go with it.
            self.state.clone_from(&now.state);
            self.algorithm.clone_from(&now.algorithm);
            self.params.clone_from(&now.params);
            return;
        }
        for key in left.params.keys().chain(now.params.keys()) {
            let value = now.params.get(key);
            if value == left.params.get(key) {
                continue;
            }
            match value {
                Some(value) => self.params.insert(key.clone(), *value),
                None => self.params.remove(key),
            };
        }
    }
}

fn strip_changes(id: StripId, is: &StripMix, want: &StripMix, only: &BTreeSet<Category>) -> Vec<Change> {
    let mut out: Vec<MixerAction> = Vec::new();
    let has = |category| only.contains(&category);
    if has(Category::Volume) {
        out.extend(mixer::restore_volume(id, is.fader(), want.fader()));
    }
    if let StripId::Track(track) = id
        && has(Category::Volume)
        && let Some(db) = want.trim.filter(|_| both_differ(is.trim.as_ref(), want.trim.as_ref()))
    {
        out.push(MixerAction::SetTrim { id: track, db });
    }
    if has(Category::Pan) && is.pan != want.pan {
        out.push(MixerAction::SetPan { id, pan: want.pan });
    }
    if let Some((is, want)) = is.panning.zip(want.panning).filter(|_| has(Category::Pan)) {
        if is.mode != want.mode {
            out.push(MixerAction::SetPanMode { id, mode: want.mode });
        }
        if is.law != want.law {
            out.push(MixerAction::SetPanLaw { id, law: want.law });
        }
        if is.dual != want.dual {
            let DualPan { left, right } = want.dual;
            out.push(MixerAction::SetDualPan { id, left, right });
        }
    }
    if has(Category::Width) && is.width != want.width {
        out.push(MixerAction::SetWidth { id, width: want.width });
    }
    if has(Category::Mute) && is.muted != want.muted {
        out.push(MixerAction::SetMute { id, muted: want.muted });
    }
    if has(Category::Polarity) && is.inverted != want.inverted {
        out.push(MixerAction::SetPolarity {
            id,
            inverted: want.inverted,
        });
    }
    if let StripId::Track(track) = id
        && has(Category::Solo)
        && is.soloed != want.soloed
    {
        out.push(MixerAction::SetSolo {
            id: track,
            soloed: want.soloed,
        });
    }
    out.into_iter().map(Change::Mixer).collect()
}

/// Changes to the sends, each tried on what the ones before it leave.
struct Trial<'a> {
    tracks: &'a Tracks,
    routing: Routing,
    changes: Vec<Change>,
}

impl Trial<'_> {
    /// Whether `action` can be done: then it's one of the changes.
    fn run(&mut self, action: RoutingAction) -> bool {
        let Ok(routing) = self.routing.apply(self.tracks, &action) else {
            return false;
        };
        self.routing = routing;
        self.changes.push(Change::Routing(action));
        true
    }
}

/// The sends from the tracks a snapshot covers, put back: taken off where
/// it has none, set where both have one, added where it's missing. Those of
/// `newer` stay. A track plays into its folder or the master as it did, and
/// also where what it went out through can't be there again: it would be
/// silent. The routing this makes.
fn sends(snapshot: &Snapshot, mix: Mix, newer: Option<&Newer>, past: u64, out: &mut Recall) -> Routing {
    let covered =
        |track: &TrackId| snapshot.strips.contains_key(track) || snapshot.scope.as_ref().is_some_and(|scope| scope.contains(track));
    let stays = |send: &Send| newer.is_some_and(|newer| newer.sends.contains(&send.id));
    let wanted: Vec<&Send> = snapshot.sends.iter().collect();
    // One whose number another's send has by now: put back before under a
    // new number, it's there already. Where newer ones stay, so is one that
    // was taken off and made again.
    let mut renumbered = elsewhere(&wanted, mix, |want| {
        newer.is_some() || mix.routing.send(want.id).is_some_and(|is| !covered(&is.from))
    });
    let mut trial = Trial {
        tracks: mix.tracks,
        routing: mix.routing.clone(),
        changes: Vec::new(),
    };
    let mut in_place = Vec::new();
    for send in mix.routing.sends() {
        let ours = covered(&send.from);
        match stands(send, &wanted, &renumbered, mix) {
            Stands::Kept => {}
            // Off once the kept one is there again; so is one from a track
            // made since.
            Stands::InPlaceOf(kept) if newer.is_some() => {
                if ours || snapshot.scope.is_none() {
                    in_place.push((send.id, kept));
                }
            }
            _ if ours && !stays(send) => {
                trial.run(RoutingAction::RemoveSend { id: send.id });
            }
            _ => {}
        }
    }
    let kept_off = |track: TrackId| snapshot.parents_off.as_ref().is_some_and(|off| off.contains(&track));
    // One whose sound goes to a newer track goes on there, and nowhere else:
    // it would be heard twice.
    let moved_on = |track: TrackId| {
        let off = !mix.routing.parent_send(track);
        let mut sends = mix.routing.sends_from(track);
        sends.any(|send| stays(send) && is_way_out(send, mix.routing.sends(), off))
    };
    let tracks: Vec<TrackId> = snapshot
        .strips
        .keys()
        .copied()
        .filter(|track| mix.tracks.get(*track).is_some())
        .collect();
    // Out of its folder and the master; into them again last, once every
    // send that has gone is off, so none closes a loop.
    for track in tracks.iter().copied().filter(|track| kept_off(*track)) {
        let ways: Vec<&Send> = ways_out(snapshot, track).collect();
        let heard = ways.is_empty() || ways.iter().any(|way| comes_back(way, mix));
        if heard && mix.routing.parent_send(track) {
            trial.run(RoutingAction::SetParentSend { track, on: false });
        }
    }
    let mut adds = Vec::new();
    for want in &snapshot.sends {
        if !comes_back(want, mix) {
            out.missing.push(Missing::Send(want.id));
            continue;
        }
        let id = renumbered.get(&want.id).copied().unwrap_or(want.id);
        let Some(is) = mix.routing.send(id).filter(|is| same_way(is, want)) else {
            if !(is_way_out(want, &snapshot.sends, kept_off(want.from)) && moved_on(want.from)) {
                adds.push(want);
            }
            continue;
        };
        let mut set = |differs: bool, action: RoutingAction| {
            if differs {
                trial.run(action);
            }
        };
        set(is.gain != want.gain, RoutingAction::SetSendLevel { id, gain: want.gain });
        set(is.pan != want.pan, RoutingAction::SetSendPan { id, pan: want.pan });
        set(is.muted != want.muted, RoutingAction::SetSendMute { id, muted: want.muted });
        set(is.mono != want.mono, RoutingAction::SetSendMono { id, mono: want.mono });
        set(
            is.inverted != want.inverted,
            RoutingAction::SetSendPolarity {
                id,
                inverted: want.inverted,
            },
        );
        set(is.tap != want.tap, RoutingAction::SetSendTap { id, tap: want.tap });
        if let Some(output) = routing::said_output(is.output, want.output) {
            set(true, RoutingAction::SetSendOutput { id, output });
        }
        set(
            is.audio != want.audio,
            RoutingAction::SetSendChannels {
                id,
                audio: want.audio,
                to: None,
            },
        );
        set(is.midi != want.midi, RoutingAction::SetSendMidi { id, midi: want.midi });
    }
    // Past every number there is, or was.
    let taken = mix.routing.sends().iter().chain(&snapshot.sends).map(|send| send.id.0);
    let mut last = taken.max().unwrap_or(0).max(past);
    let mut added: BTreeSet<SendId> = BTreeSet::new();
    for want in adds {
        let mut send = want.clone();
        // Its number is another's by now, one that stays: beside it.
        if trial.routing.send(want.id).is_some() {
            last = last.saturating_add(1);
            send.id = SendId(last);
        }
        let id = send.id;
        // One that would close a loop through what was made or moved since
        // can't be: it's missing, and the rest is put back.
        if !trial.run(RoutingAction::AddSend { send }) {
            out.missing.push(Missing::Send(want.id));
            continue;
        }
        added.insert(want.id);
        if id != want.id {
            renumbered.insert(want.id, id);
        }
    }
    for (id, _) in in_place.into_iter().filter(|(_, kept)| added.contains(kept)) {
        trial.run(RoutingAction::RemoveSend { id });
    }
    for track in tracks {
        if trial.routing.parent_send(track) || moved_on(track) {
            continue;
        }
        let there = |want: &Send| {
            let id = renumbered.get(&want.id).copied().unwrap_or(want.id);
            trial.routing.send(id).is_some_and(|is| same_way(is, want))
        };
        let on = match &snapshot.parents_off {
            Some(off) if off.contains(&track) => {
                let ways: Vec<&Send> = ways_out(snapshot, track).collect();
                !ways.is_empty() && !ways.iter().any(|way| there(way))
            }
            Some(_) => true,
            // It isn't said how the track played: as it does, unless its way
            // out went and no kept one took its place.
            None => {
                let mut sends = mix.routing.sends_from(track);
                let went = sends.any(|send| {
                    let there = trial.routing.send(send.id).is_some_and(|is| same_way(is, send));
                    !there && is_way_out(send, mix.routing.sends(), true)
                });
                let mut back = wanted.iter().filter(|want| want.from == track && added.contains(&want.id));
                went && !back.any(|want| want.output == Some(true) || want.could_be_output() && want.as_loud())
            }
        };
        // One moved since into a folder it's sent to would feed itself: left out.
        if on {
            trial.run(RoutingAction::SetParentSend { track, on: true });
        }
    }
    out.changes.append(&mut trial.changes);
    out.renumbered = renumbered;
    trial.routing
}

/// The mix once `changes` ran on it: its strips, sends and effects. One it
/// refuses changes nothing here, and is refused where it's run.
fn after(mix: Mix, changes: &[Change]) -> (Mixer, Routing, EffectChains) {
    let (mut mixer, mut routing, mut effects) = (mix.mixer.clone(), mix.routing.clone(), mix.effects.clone());
    for change in changes {
        match change {
            Change::Mixer(action) => mixer = mixer.apply(mix.tracks, action).unwrap_or(mixer),
            Change::Routing(action) => routing = routing.apply(mix.tracks, action).unwrap_or(routing),
            Change::Effects(action) => effects = effects.apply(action, |_| true).unwrap_or(effects),
        }
    }
    (mixer, routing, effects)
}

/// One thing that differs between two mixes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Strip(StripId),
    Send(SendId),
    Effect(BlockId),
}

/// What differs: in which category, of what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Difference {
    pub category: Category,
    pub subject: Subject,
}

/// What differs from `a` to `b` in the categories both keep, narrowed by
/// `only` (none: all of them) (`MIX_DIFF`), in order. Something only one
/// of them has differs; to compare with the mix as it stands, [`capture`]
/// it with `a`'s scope and categories first.
pub fn differences(a: &Snapshot, b: &Snapshot, only: Option<&BTreeSet<Category>>) -> Vec<Difference> {
    let mut kept: BTreeSet<Category> = a.only.intersection(&b.only).copied().collect();
    if let Some(only) = only.filter(|only| !only.is_empty()) {
        kept.retain(|category| only.contains(category));
    }
    let mut out = BTreeSet::new();
    let mut note = |category: Category, subject: Subject, differs: bool| {
        if differs && kept.contains(&category) {
            out.insert(Difference { category, subject });
        }
    };
    let strips = |snapshot: &Snapshot| -> BTreeMap<StripId, StripMix> {
        snapshot
            .master
            .iter()
            .map(|master| (StripId::MASTER, *master))
            .chain(snapshot.strips.iter().map(|(track, strip)| (StripId::Track(*track), *strip)))
            .collect()
    };
    let (sa, sb) = (strips(a), strips(b));
    for id in sa.keys().chain(sb.keys()).collect::<BTreeSet<_>>() {
        let subject = Subject::Strip(*id);
        match (sa.get(id), sb.get(id)) {
            (Some(x), Some(y)) => {
                note(
                    Category::Volume,
                    subject,
                    x.volume_locked != y.volume_locked
                        || x.locked_level != y.locked_level
                        || x.gain != y.gain
                        || both_differ(x.trim.as_ref(), y.trim.as_ref()),
                );
                note(
                    Category::Pan,
                    subject,
                    x.pan != y.pan || both_differ(x.panning.as_ref(), y.panning.as_ref()),
                );
                note(Category::Width, subject, x.width != y.width);
                note(Category::Mute, subject, x.muted != y.muted);
                note(Category::Solo, subject, x.soloed != y.soloed);
                note(Category::Polarity, subject, x.inverted != y.inverted);
            }
            _ => {
                for category in [
                    Category::Volume,
                    Category::Pan,
                    Category::Width,
                    Category::Mute,
                    Category::Solo,
                    Category::Polarity,
                ] {
                    note(category, subject, true);
                }
            }
        }
    }
    let sends = |snapshot: &Snapshot| -> BTreeMap<SendId, Send> { snapshot.sends.iter().map(|send| (send.id, send.clone())).collect() };
    let (da, db) = (sends(a), sends(b));
    for id in da.keys().chain(db.keys()).collect::<BTreeSet<_>>() {
        note(Category::Sends, Subject::Send(*id), da.get(id) != db.get(id));
    }
    if let Some((x, y)) = a.parents_off.as_ref().zip(b.parents_off.as_ref()) {
        for track in x.symmetric_difference(y) {
            note(Category::Sends, Subject::Strip((*track).into()), true);
        }
    }
    if let Some((x, y)) = a.chains_off.as_ref().zip(b.chains_off.as_ref()) {
        for chain in x.symmetric_difference(y) {
            let strip = match chain {
                Chain::Track(track) | Chain::Input(track) => StripId::Track(*track),
                _ => StripId::MASTER,
            };
            note(Category::FxEnabled, Subject::Strip(strip), true);
        }
    }
    for id in a.fx.keys().chain(b.fx.keys()).collect::<BTreeSet<_>>() {
        let subject = Subject::Effect(*id);
        match (a.fx.get(id), b.fx.get(id)) {
            (Some(x), Some(y)) => {
                note(Category::FxEnabled, subject, x.enabled != y.enabled);
                let known = x.processor.is_some() && y.processor.is_some();
                let another = known && (x.processor != y.processor || x.algorithm != y.algorithm);
                note(
                    Category::FxParams,
                    subject,
                    x.params != y.params || another || both_differ(x.wet.as_ref(), y.wet.as_ref()),
                );
                note(Category::FxState, subject, x.state != y.state);
            }
            // In one of them alone, and off there: both sound the same.
            (x, y) => {
                let heard = x.or(y).is_some_and(|one| one.enabled);
                for category in Category::fx() {
                    note(category, subject, heard);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// The song's snapshots, kept with it (the old ext section `fts.mix`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MixSnapshots {
    #[serde(default)]
    // A project copy shares the saved mixes. A snapshot edit detaches
    // the index and just the entries that change, including their FX.
    snapshots: Arc<BTreeMap<SnapshotId, Arc<Snapshot>>>,
    /// Their order, as a list shows them.
    #[serde(default)]
    order: Vec<SnapshotId>,
    /// What no snapshot changes, in strip order.
    #[serde(default, skip_serializing_if = "no_safes")]
    safes: Arc<Vec<Safe>>,
    /// The one last taken, put back or updated (`head`).
    #[serde(default)]
    pub head: Option<SnapshotId>,
    /// While comparing: the snapshot being heard, and the mix as it was
    /// before (the B to its A).
    #[serde(default)]
    pub comparing: Option<(SnapshotId, Snapshot)>,
}

#[expect(clippy::ptr_arg, reason = "serde hands over the field")]
fn no_safes(safes: &Arc<Vec<Safe>>) -> bool {
    safes.is_empty()
}

impl MixSnapshots {
    /// The project supplies the automation owned by the captured strips.
    pub fn keep_rides(&mut self, id: SnapshotId, rides: Rides) {
        if let Some(s) = Arc::make_mut(&mut self.snapshots).get_mut(&id) {
            Arc::make_mut(s).rides = Some(rides)
        }
    }

    /// The snapshots in their order.
    pub fn all(&self) -> impl Iterator<Item = (SnapshotId, &Snapshot)> {
        self.order.iter().map(|id| (*id, self.snapshots[id].as_ref()))
    }

    pub fn get(&self, id: SnapshotId) -> Option<&Snapshot> {
        self.snapshots.get(&id).map(Arc::as_ref)
    }

    /// Every kept mix, and the one a compare goes back to: what still has
    /// the numbers of tracks, sends and effects deleted since, which nothing
    /// new may get.
    pub fn held(&self) -> impl Iterator<Item = &Snapshot> {
        let before = self.comparing.iter().map(|(_, before)| before);
        self.snapshots.values().map(Arc::as_ref).chain(before)
    }

    /// What ends the compare that's on: the mix as it was before it, with
    /// what was changed meanwhile. Nothing with none on.
    fn ending(&self, mix: Mix) -> Recall {
        let Some((heard, before)) = &self.comparing else {
            return Recall::default();
        };
        match self.get(*heard) {
            Some(heard) => unheard(&self.but_safe(heard, mix), before, mix),
            // Replaced by another of its name meanwhile.
            None => recall(before, None, mix),
        }
    }

    /// The one called `name`.
    pub fn named(&self, name: &str) -> Option<SnapshotId> {
        self.all().find(|(_, snapshot)| snapshot.name == name).map(|(id, _)| id)
    }

    /// The actions that make these snapshots from none: each kept as it
    /// is, in order. (The head and a compare in progress aren't kept.)
    pub fn building_actions(&self) -> Vec<SnapshotAction> {
        self.all()
            .map(|(id, snapshot)| SnapshotAction::KeepSnapshot {
                id,
                snapshot: snapshot.clone(),
                head: self.head == Some(id),
            })
            .chain(self.safes.iter().map(|safe| SnapshotAction::SetRecallSafe {
                strips: [safe.strip].into(),
                only: safe.only.clone(),
            }))
            .collect()
    }

    /// The snapshots from whatever a merged document holds: each id once,
    /// each named, each name once (the first keeps it, as the actions
    /// refuse a name taken or empty), the order fixed to hold exactly the
    /// snapshots there are.
    pub fn from_parts(snapshots: impl IntoIterator<Item = (SnapshotId, Snapshot)>, head: Option<SnapshotId>) -> MixSnapshots {
        let mut out = MixSnapshots::default();
        for (id, snapshot) in snapshots {
            if !out.snapshots.contains_key(&id) && check_name(&snapshot.name).is_ok() && out.named(&snapshot.name).is_none() {
                out.order.push(id);
                Arc::make_mut(&mut out.snapshots).insert(id, Arc::new(snapshot));
            }
        }
        out.head = head.filter(|head| out.snapshots.contains_key(head));
        out
    }

    /// These, comparing as `comparing` says, if that snapshot is there.
    #[must_use]
    pub fn comparing(mut self, comparing: Option<(SnapshotId, Snapshot)>) -> MixSnapshots {
        self.comparing = comparing.filter(|(id, _)| self.snapshots.contains_key(id));
        self
    }

    /// The snapshots after `action` on the mix as it stands, and the
    /// changes to run on the mix with it (as one step), or why it's refused.
    pub fn apply(&self, action: &SnapshotAction, mix: Mix) -> Result<(MixSnapshots, Recall), SnapshotError> {
        let mut next = self.clone();
        let mut recalled = Recall::default();
        let get = |id: SnapshotId| self.get(id).ok_or(SnapshotError::NoSuchSnapshot { id });
        let hearing = |id: SnapshotId| self.comparing.as_ref().is_some_and(|(heard, _)| *heard == id);
        // A send put back under another number gets one no kept mix has.
        let past = || self.held().flat_map(|kept| &kept.sends).map(|send| send.id.0).max().unwrap_or(0);
        match action {
            SnapshotAction::TakeSnapshot {
                id,
                name,
                scope,
                only,
                parent,
            } => {
                if self.snapshots.contains_key(id) {
                    return Err(SnapshotError::SnapshotExists { id: *id });
                }
                check_name(name)?;
                if let Some(track) = scope.iter().flatten().find(|track| mix.tracks.get(**track).is_none()) {
                    return Err(SnapshotError::NoSuchTrack { track: *track });
                }
                if let Some(parent) = parent {
                    get(*parent)?;
                }
                let mut snapshot = capture(name.clone(), scope.as_ref(), only.as_ref(), mix);
                snapshot.parent = parent.or(self.head);
                // A snapshot of that name is replaced, in its place.
                let at = match self.named(name) {
                    Some(old) => {
                        snapshot.placed.clone_from(&get(old)?.placed);
                        Arc::make_mut(&mut next.snapshots).remove(&old);
                        let at = next.order.iter().position(|id| *id == old).expect("ordered");
                        next.order.remove(at);
                        at
                    }
                    None => next.order.len(),
                };
                next.order.insert(at, *id);
                Arc::make_mut(&mut next.snapshots).insert(*id, Arc::new(snapshot));
                next.head = Some(*id);
            }
            SnapshotAction::RecallSnapshot { id, only, scope } => {
                let snapshot = get(*id)?;
                // While comparing, the mix it goes back from is one's own,
                // not the one heard.
                let ended = self.ending(mix);
                let own = after(mix, &ended.changes);
                let own = mix.with(&own);
                let back = go_back_past(&self.but_safe(snapshot, own), scope.as_ref(), only.as_ref(), past(), own);
                recalled = ended.then(back);
                next.head = Some(*id);
                next.comparing = None;
            }
            SnapshotAction::UpdateSnapshot { id } => {
                let old = get(*id)?;
                let roots = old.scope.clone();
                let mut snapshot = capture(old.name.clone(), roots.as_ref(), Some(&old.only), mix);
                snapshot.parent = old.parent;
                snapshot.placed.clone_from(&old.placed);
                Arc::make_mut(&mut next.snapshots).insert(*id, Arc::new(snapshot));
                next.head = Some(*id);
            }
            SnapshotAction::RenameSnapshot { id, name } => {
                get(*id)?;
                check_name(name)?;
                if self.named(name).is_some_and(|other| other != *id) {
                    return Err(SnapshotError::NameTaken);
                }
                let saved = Arc::make_mut(&mut next.snapshots).get_mut(id).expect("there");
                Arc::make_mut(saved).name.clone_from(name);
            }
            SnapshotAction::DeleteSnapshot { id } => {
                get(*id)?;
                Arc::make_mut(&mut next.snapshots).remove(id);
                next.order.retain(|other| other != id);
                if next.head == Some(*id) {
                    next.head = None;
                }
                if hearing(*id) {
                    recalled = self.ending(mix);
                    next.comparing = None;
                }
                for snapshot in Arc::make_mut(&mut next.snapshots).values_mut() {
                    if snapshot.parent == Some(*id) {
                        Arc::make_mut(snapshot).parent = None;
                    }
                }
            }
            SnapshotAction::MoveSnapshot { id, to } => {
                get(*id)?;
                let count = self.order.len() as u32;
                if *to >= count {
                    return Err(SnapshotError::OutOfRange { to: *to, count });
                }
                next.order.retain(|other| other != id);
                next.order.insert(*to as usize, *id);
            }
            SnapshotAction::PlaceSnapshot { id, at, glide } => {
                get(*id)?;
                next.place(*id, Placed { at: *at, glide: *glide })?;
            }
            SnapshotAction::MovePlacedSnapshot { at, to, glide } => {
                let (id, was) = next.lift(*at)?;
                let glide = glide.unwrap_or(was.glide);
                next.place(id, Placed { at: *to, glide })?;
            }
            SnapshotAction::RemovePlacedSnapshot { at } => {
                next.lift(*at)?;
            }
            SnapshotAction::SetRecallSafe { strips, only } => next.set_safe(strips, only, mix)?,
            // What it writes is automation: the project's.
            SnapshotAction::WriteSnapshot { id, from, to, .. } => {
                get(*id)?;
                if !(from.is_finite() && to.is_finite() && *from >= 0.0 && from < to) {
                    return Err(SnapshotError::BadStretch { from: *from, to: *to });
                }
            }
            SnapshotAction::KeepSnapshot { id, snapshot, head } => {
                if self.snapshots.contains_key(id) {
                    return Err(SnapshotError::SnapshotExists { id: *id });
                }
                check_name(&snapshot.name)?;
                if self.named(&snapshot.name).is_some() {
                    return Err(SnapshotError::NameTaken);
                }
                next.order.push(*id);
                Arc::make_mut(&mut next.snapshots).insert(*id, Arc::new(snapshot.clone()));
                if *head {
                    next.head = Some(*id);
                }
            }
            SnapshotAction::CompareSnapshot { id } => {
                let snapshot = get(*id)?;
                let ended = self.ending(mix);
                if hearing(*id) {
                    // Pressed again: back to the mix as it was, with what
                    // was changed meanwhile.
                    recalled = ended;
                    next.comparing = None;
                } else {
                    // Another while comparing: it's heard over the mix as it was,
                    // not over the one heard till now, and it may cover more.
                    let own = after(mix, &ended.changes);
                    let own = mix.with(&own);
                    let before = capture(String::new(), snapshot.scope.as_ref(), Some(&snapshot.only), own);
                    recalled = ended.then(put_back(&self.but_safe(snapshot, own), None, None, past(), own));
                    next.comparing = Some((*id, before));
                }
            }
        }
        Ok((next, recalled))
    }
}

fn check_name(name: &str) -> Result<(), SnapshotError> {
    if name.trim().is_empty() {
        Err(SnapshotError::EmptyName)
    } else {
        Ok(())
    }
}

/// Everything anyone can do to the song's snapshots. As JSON an action is
/// `{"action": "recall_snapshot", "id": 2, "only": ["volume"]}`.
///
/// Covers the old `MIX_SNAPSHOT` (take: `scope`, `only`, `parent`; a name
/// taken again replaces it), `MIX_RESTORE` (recall, `only`), and `MIX_DIFF`
/// ([`differences`], a read). Update, rename, delete, order and compare are
/// SWS Snapshots' and the brief's; the old engine had none of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SnapshotAction {
    /// Keep the mix as it stands: `scope`'s tracks (each with what's
    /// inside it) or everything, `only` these categories (none: all).
    TakeSnapshot {
        id: SnapshotId,
        name: String,
        #[serde(default)]
        scope: Option<BTreeSet<TrackId>>,
        #[serde(default)]
        only: Option<BTreeSet<Category>>,
        #[serde(default)]
        parent: Option<SnapshotId>,
    },
    /// Put a snapshot back: its scope, its categories narrowed by `only`.
    /// Tracks, sends and effects made since it was taken stay as they are.
    /// While comparing, the mix as it was is back first.
    RecallSnapshot {
        id: SnapshotId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<BTreeSet<TrackId>>,
        #[serde(default)]
        only: Option<BTreeSet<Category>>,
    },
    /// Keep the mix as it stands in a snapshot, same scope and categories.
    UpdateSnapshot { id: SnapshotId },
    /// Rename a snapshot.
    RenameSnapshot { id: SnapshotId, name: String },
    /// Take a snapshot away; the mix stays as it is. The one being compared
    /// is let go of first, and the mix is as it was before.
    DeleteSnapshot { id: SnapshotId },
    /// Move a snapshot to place `to` in the list (0 is first).
    MoveSnapshot { id: SnapshotId, to: u32 },
    /// Have the song go to a snapshot by itself at `at` seconds, over
    /// `glide` seconds: levels, pans, widths and sends, in playback and in a
    /// render. What has an envelope follows its envelope. One place holds
    /// one snapshot.
    PlaceSnapshot {
        id: SnapshotId,
        at: f64,
        #[serde(default)]
        glide: f64,
    },
    /// The snapshot placed at `at`, at `to` instead, over `glide` seconds
    /// (none: as long as it took).
    MovePlacedSnapshot {
        at: f64,
        to: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        glide: Option<f64>,
    },
    /// Take the place at `at` away; the snapshot stays.
    RemovePlacedSnapshot { at: f64 },
    /// Hear a snapshot against the mix as it was; again, back.
    CompareSnapshot { id: SnapshotId },
    /// Have no snapshot change `only` of these strips, whether it's recalled,
    /// compared or placed in the song; with none, nothing of them is safe any
    /// more. All about a strip's effects is safe together.
    SetRecallSafe {
        strips: BTreeSet<StripId>,
        only: BTreeSet<Category>,
    },
    /// Write a snapshot's values into the envelopes of the controls that
    /// follow one, from `from` to `to` seconds: levels, pans, widths and
    /// sends. The curve outside stays as it is, and so do what's safe, what
    /// automation items play on and what has no envelope.
    WriteSnapshot {
        id: SnapshotId,
        from: f64,
        to: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<BTreeSet<TrackId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<BTreeSet<Category>>,
    },
    /// Keep a snapshot as it is, at the end of the list: what a project
    /// is built or imported with.
    KeepSnapshot {
        id: SnapshotId,
        snapshot: Snapshot,
        /// It's the head (the one last taken or put back).
        #[serde(default)]
        head: bool,
    },
}

/// Why a snapshot action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SnapshotError {
    #[error("there's no snapshot {}", id.0)]
    NoSuchSnapshot { id: SnapshotId },
    #[error("snapshot {} is already there", id.0)]
    SnapshotExists { id: SnapshotId },
    #[error("a snapshot needs a name")]
    EmptyName,
    #[error("another snapshot has that name")]
    NameTaken,
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("place {to} is past the end of {count}")]
    OutOfRange { to: u32, count: u32 },
    #[error("a snapshot is already placed at {at} s")]
    PlaceTaken { at: f64 },
    #[error("no snapshot is placed at {at} s")]
    NothingPlaced { at: f64 },
    #[error("a snapshot can't be placed at {at} s over {glide} s")]
    BadPlace { at: f64, glide: f64 },
    #[error("a snapshot can't be written from {from} s to {to} s")]
    BadStretch { from: f64, to: f64 },
}

/// The JSON Schema of [`SnapshotAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SnapshotAction)
}

#[cfg(test)]
mod tests;
