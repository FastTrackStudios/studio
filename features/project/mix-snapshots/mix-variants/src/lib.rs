//! Mix variants: several takes on one mix decision (four kick alignments,
//! three snare compressor settings), auditioned while the song plays,
//! blind if wanted, rated or picked, loudness-matched, and the winner kept.
//! Values and one pure [`MixVariants::apply`], so the engine, a variants
//! panel, the command line and every test agree.
//!
//! - [`VariantGroup`]: one decision. Its scope (tracks, each with what's
//!   inside it; none: the whole mix and the master) and its categories
//!   ([`Category`], as a snapshot's) hold for every variant.
//! - [`Variant`]: a scoped [`Snapshot`] with a name, a note, what was
//!   measured, its parent, its loudness and trim, and the votes on it.
//! - [`MixVariantAction`]: everything anyone does with them, and
//!   [`MixVariants::apply`]: what each does, when it's refused, and the
//!   ordinary mixer, routing and effect actions to run ([`Outcome`]).
//!
//! **Auditioning puts a variant on the live mix as no undo step.** The
//! first switch keeps the mix as it was (the audition's `before`); only a
//! keep is an undo step: `before` put back silently, then the winner put
//! on as one step, so undoing it returns to the mix before the audition
//! ([`Outcome::silent`] then [`Outcome::then`]). Ending without a keep puts
//! `before` back silently.
//!
//! **Blind** shuffles the variants behind labels A, B, C… and every read
//! ([`MixVariants::redacted`]) gives labels only until revealed (a reveal,
//! blind off, or a keep). Next and previous go in label order.
//!
//! **Loudness match**: each variant's integrated loudness is measured by
//! rendering it (render's job); [`MixVariantAction::SetMixVariantLoudness`]
//! takes the numbers and gives each the trim down to the quietest
//! ([`trims`]), applied to the scope's roots' faders (or the master) only
//! while auditioning, never kept.
//!
//! [`MixReadAction::CompareMixes`] compares any two of a snapshot, a
//! variant and the mix as it stands (`MIX_DIFF`).
//!
//! From the old `engine-mix/src/mix_variants.rs` at `6985ad98f`
//! (`MIX_VARIANTS_*`, `MIX_VARIANT_*`), its rules unchanged; ids chosen by
//! whoever adds a group or a variant instead of names as keys, and a typed
//! [`VariantChange`] instead of `{track, send, fx, …}` with strings.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use effect_chains::{BlockId, Owner as Chain, ParamValue};
use mix_snapshot::{Category, Change, Mix, MixSnapshots, Recall, Snapshot, SnapshotId, StripMix, capture, recall, subtree};
use mixer::{MAX_GAIN, MixerAction, StripId};
use routing::SendId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// A group of variants. Chosen by whoever starts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct VariantGroupId(pub u64);

/// A variant. Chosen by whoever adds it; unique across the song's groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct VariantId(pub u64);

/// Where a variant came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Parent {
    Snapshot(SnapshotId),
    Variant { group: VariantGroupId, variant: VariantId },
}

/// One take on the decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Variant {
    pub id: VariantId,
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// Any text: what the one who made it measured.
    #[serde(default)]
    pub measurements: String,
    #[serde(default)]
    pub parent: Option<Parent>,
    /// The mix it puts on: the group's scope and categories only.
    pub mix: Snapshot,
    /// Integrated loudness of the scope's output, LUFS, once matched
    /// (none: not measured, or silent).
    #[serde(default)]
    pub lufs: Option<f64>,
    /// The trim at the scope's output while auditioning, dB, once matched.
    #[serde(default)]
    pub trim_db: f64,
    /// 0 to 5.
    #[serde(default)]
    pub stars: u8,
    /// The group's one pick.
    #[serde(default)]
    pub picked: bool,
    #[serde(default)]
    pub comments: Vec<String>,
}

/// A blind audition: label `n` is `order[n]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Blind {
    pub order: Vec<VariantId>,
    /// The mapping is shown (labels kept).
    #[serde(default)]
    pub revealed: bool,
}

/// An audition in progress: the variant playing, the mix before it, and
/// the trim on the scope's output now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Audition {
    #[serde(default)]
    pub playing: Option<VariantId>,
    /// The scope's mix before the first switch, every category.
    pub before: Snapshot,
    #[serde(default)]
    pub trim_db: f64,
}

/// One decision and its variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VariantGroup {
    pub name: String,
    /// What is being decided.
    #[serde(default)]
    pub note: String,
    /// The tracks the scope was named by (each with what's inside it), or
    /// none: the whole mix and the master.
    #[serde(default)]
    pub roots: Option<BTreeSet<TrackId>>,
    /// The categories it varies.
    #[serde(default = "Category::all")]
    pub only: BTreeSet<Category>,
    /// In the order they were added (the labels' order unless blind).
    #[serde(default)]
    pub variants: Vec<Variant>,
    #[serde(default)]
    pub blind: Option<Blind>,
    /// The loudness trims are applied while auditioning.
    #[serde(default)]
    pub matched: bool,
    #[serde(default)]
    pub audition: Option<Audition>,
    /// The variant kept, once one is.
    #[serde(default)]
    pub kept: Option<VariantId>,
    #[serde(default)]
    pub ended: bool,
}

impl VariantGroup {
    pub fn new(name: impl Into<String>) -> VariantGroup {
        VariantGroup {
            name: name.into(),
            note: String::new(),
            roots: None,
            only: Category::all(),
            variants: Vec::new(),
            blind: None,
            matched: false,
            audition: None,
            kept: None,
            ended: false,
        }
    }

    /// Whether names (and everything that tells the variants apart) are
    /// hidden from reads.
    pub fn hidden(&self) -> bool {
        self.blind.as_ref().is_some_and(|blind| !blind.revealed)
    }

    pub fn variant(&self, id: VariantId) -> Option<&Variant> {
        self.variants.iter().find(|variant| variant.id == id)
    }

    fn variant_mut(&mut self, id: VariantId) -> &mut Variant {
        self.variants
            .iter_mut()
            .find(|variant| variant.id == id)
            .expect("a variant of the group")
    }

    /// The variants' ids in label order (A first).
    pub fn in_label_order(&self) -> Vec<VariantId> {
        match &self.blind {
            Some(blind) => blind.order.clone(),
            None => self.variants.iter().map(|variant| variant.id).collect(),
        }
    }

    /// Variant `id`'s label number (A is 0).
    pub fn label_of(&self, id: VariantId) -> Option<u32> {
        self.in_label_order().iter().position(|other| *other == id).map(|at| at as u32)
    }

    /// The variant playing, while auditioning.
    pub fn playing(&self) -> Option<VariantId> {
        self.audition.as_ref().and_then(|audition| audition.playing)
    }

    /// The picked variant.
    pub fn picked(&self) -> Option<VariantId> {
        self.variants.iter().find(|variant| variant.picked).map(|variant| variant.id)
    }

    /// The variant `which` names (the old `Group::resolve`).
    pub fn resolve(&self, which: Which) -> Result<VariantId, MixVariantError> {
        let order = self.in_label_order();
        if order.is_empty() {
            return Err(MixVariantError::NoVariants);
        }
        let count = order.len();
        match which {
            Which::Variant { id } => self
                .variant(id)
                .map(|variant| variant.id)
                .ok_or(MixVariantError::NoSuchVariant { id }),
            Which::Label { label } => order.get(label as usize).copied().ok_or(MixVariantError::NoSuchLabel { label }),
            Which::Next | Which::Previous => {
                let at = self.playing().and_then(|playing| order.iter().position(|id| *id == playing));
                let next = matches!(which, Which::Next);
                let label = match (at, next) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(at), true) => (at + 1) % count,
                    (Some(at), false) => (at + count - 1) % count,
                };
                Ok(order[label])
            }
        }
    }

    /// The variant `which` names, else the one playing.
    fn resolve_or_playing(&self, which: Option<Which>) -> Result<VariantId, MixVariantError> {
        match which {
            Some(which) => self.resolve(which),
            None => self.playing().ok_or(MixVariantError::NothingPlaying),
        }
    }

    /// Every track in scope, or none for the whole mix.
    fn scope(&self, mix: Mix) -> Option<BTreeSet<TrackId>> {
        self.roots.as_ref().map(|roots| subtree(mix.tracks, roots))
    }

    /// The strips the loudness trim is on: the roots' faders, or the
    /// master's when unscoped.
    fn trimmed(&self) -> Vec<StripId> {
        match &self.roots {
            Some(roots) => roots.iter().map(|track| StripId::Track(*track)).collect(),
            None => [StripId::MASTER].into(),
        }
    }
}

/// A label's letters: 0 is `A`, 25 `Z`, 26 `AA` (the old `label`).
pub fn label(n: u32) -> String {
    let mut n = n as usize;
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).expect("letters")
}

/// The label number `word` names: `A` is 0, `ab` 27 (the old `label_index`).
pub fn label_number(word: &str) -> Option<u32> {
    let word = word.trim();
    if word.is_empty() || !word.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut n: u64 = 0;
    for b in word.bytes() {
        n = n.checked_mul(26)?.checked_add(u64::from(b.to_ascii_uppercase() - b'A') + 1)?;
    }
    u32::try_from(n - 1).ok()
}

/// A shuffle of `0..count` from `seed`: Fisher–Yates on a xorshift, so
/// a seed shuffles alike everywhere (the old `shuffle`).
pub fn shuffle(count: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let mut x = seed | 1;
    for i in (1..order.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let j = (x % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
    order
}

/// The trims that bring each loudness down to the quietest, dB, and that
/// quietest: no loudness (silent, unmeasured) gets none (the old `trims`).
pub fn trims(lufs: &[Option<f64>]) -> (Option<f64>, Vec<f64>) {
    let target = lufs.iter().flatten().copied().filter(|l| l.is_finite()).reduce(f64::min);
    let trims = lufs
        .iter()
        .map(|l| match (l, target) {
            (Some(l), Some(target)) if l.is_finite() => target - l,
            _ => 0.0,
        })
        .collect();
    (target, trims)
}

/// A gain of `db` decibels: 10^(db/20).
pub fn db_to_gain(db: f64) -> f64 {
    if !db.is_finite() {
        return if db > 0.0 { f64::INFINITY } else { 0.0 };
    }
    exp(db * core::f64::consts::LN_10 / 20.0)
}

/// e to the `y`, by halving into its series' reach and squaring back:
/// enough for the trims' few tens of dB (no `libm` in a contract).
fn exp(y: f64) -> f64 {
    let (mut r, mut halvings) = (y, 0);
    while r.abs() > 0.5 {
        r /= 2.0;
        halvings += 1;
    }
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..20 {
        term *= r / f64::from(n);
        sum += term;
    }
    for _ in 0..halvings {
        sum *= sum;
    }
    sum
}

/// Which variant an action names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "which", rename_all = "snake_case")]
pub enum Which {
    Variant {
        id: VariantId,
    },
    /// By label number, label order: A is 0 (blind or not).
    Label {
        label: u32,
    },
    /// The next in label order after the one playing, round to the first.
    Next,
    /// The one before, round to the last.
    Previous,
}

/// What a variant is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum VariantBase {
    /// The mix as it stands.
    #[default]
    Mix,
    Snapshot {
        id: SnapshotId,
    },
    Variant {
        group: VariantGroupId,
        id: VariantId,
    },
}

/// A change to a variant's copy of the mix, never the live mix (the old
/// `SetOp`). A variant changes what it holds; it doesn't make sends or
/// effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum VariantChange {
    Strip {
        track: TrackId,
        /// Volume as a gain (1 unchanged).
        #[serde(default)]
        gain: Option<f64>,
        /// Volume up or down by this many dB, after `gain`.
        #[serde(default)]
        nudge_db: Option<f64>,
        /// −1 … 1; clamped.
        #[serde(default)]
        pan: Option<f64>,
        #[serde(default)]
        muted: Option<bool>,
        #[serde(default)]
        soloed: Option<bool>,
        #[serde(default)]
        inverted: Option<bool>,
    },
    Send {
        id: SendId,
        #[serde(default)]
        gain: Option<f64>,
        #[serde(default)]
        nudge_db: Option<f64>,
        #[serde(default)]
        pan: Option<f64>,
        #[serde(default)]
        muted: Option<bool>,
    },
    Effect {
        id: BlockId,
        #[serde(default)]
        enabled: Option<bool>,
        /// Values set; any other is kept.
        #[serde(default)]
        params: Vec<ParamValue>,
    },
}

/// Every variant group of the song, in the order they were started, and
/// the active one (what next, previous and pick act on). Kept with the
/// song (the old ext section `fts.mix`, `variants:<group>`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MixVariants {
    #[serde(default)]
    groups: BTreeMap<VariantGroupId, VariantGroup>,
    #[serde(default)]
    order: Vec<VariantGroupId>,
    #[serde(default)]
    pub active: Option<VariantGroupId>,
}

/// A variant put on the mix as an undo step after [`Outcome::silent`]
/// ran: recall `snapshot`, its categories narrowed to `only`, onto the mix
/// as it is then ([`mix_snapshot::recall`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Put {
    pub snapshot: Snapshot,
    pub only: BTreeSet<Category>,
}

/// What an action comes to.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub variants: MixVariants,
    /// Run on the mix as no undo step (an audition's switches, its end).
    pub silent: Recall,
    /// Then, a keep: put on as one undo step.
    pub then: Option<Put>,
}

impl MixVariants {
    /// The groups in the order they were started.
    pub fn all(&self) -> impl Iterator<Item = (VariantGroupId, &VariantGroup)> {
        self.order.iter().map(|id| (*id, &self.groups[id]))
    }

    pub fn get(&self, id: VariantGroupId) -> Option<&VariantGroup> {
        self.groups.get(&id)
    }

    /// The group called `name`.
    pub fn named(&self, name: &str) -> Option<VariantGroupId> {
        self.all().find(|(_, group)| group.name == name).map(|(id, _)| id)
    }

    /// The variant `id` of any group, and its group.
    pub fn variant(&self, id: VariantId) -> Option<(VariantGroupId, &Variant)> {
        self.all()
            .find_map(|(group_id, group)| group.variant(id).map(|variant| (group_id, variant)))
    }

    /// The groups from whatever a merged document holds: each id once, a
    /// variant id in one group only, a blind order fixed to hold exactly
    /// the group's variants, the active group one that's there.
    pub fn from_parts(groups: impl IntoIterator<Item = (VariantGroupId, VariantGroup)>, active: Option<VariantGroupId>) -> MixVariants {
        let mut out = MixVariants::default();
        let mut seen = BTreeSet::new();
        for (id, mut group) in groups {
            if out.groups.contains_key(&id) {
                continue;
            }
            group.variants.retain(|variant| seen.insert(variant.id));
            if let Some(blind) = &mut group.blind {
                let ids: BTreeSet<VariantId> = group.variants.iter().map(|variant| variant.id).collect();
                let mut placed = BTreeSet::new();
                blind.order.retain(|id| ids.contains(id) && placed.insert(*id));
                blind
                    .order
                    .extend(group.variants.iter().map(|variant| variant.id).filter(|id| !placed.contains(id)));
            }
            out.order.push(id);
            out.groups.insert(id, group);
        }
        out.active = active.filter(|active| out.groups.contains_key(active));
        out
    }

    /// The actions that make these groups from none, in order (an
    /// audition in progress isn't kept).
    pub fn building_actions(&self) -> Vec<MixVariantAction> {
        self.all()
            .map(|(id, group)| MixVariantAction::RestoreMixVariantGroup {
                id,
                group: VariantGroup {
                    audition: None,
                    ..group.clone()
                },
                active: self.active == Some(id),
            })
            .collect()
    }

    /// What every read gives: a blind group's variants in label order,
    /// with no name, note, parent, measurements, loudness, trim or mix
    /// until revealed. Nobody reads the mapping while it is hidden.
    pub fn redacted(&self) -> MixVariants {
        let mut out = self.clone();
        for group in out.groups.values_mut() {
            if !group.hidden() {
                continue;
            }
            let order = group.in_label_order();
            group.variants.sort_by_key(|variant| order.iter().position(|id| *id == variant.id));
            for variant in &mut group.variants {
                variant.name.clear();
                variant.note.clear();
                variant.measurements.clear();
                variant.parent = None;
                variant.lufs = None;
                variant.trim_db = 0.0;
                variant.mix = Snapshot {
                    rides: None,
                    name: String::new(),
                    scope: None,
                    only: BTreeSet::new(),
                    master: None,
                    strips: BTreeMap::new(),
                    sends: Vec::new(),
                    fx: BTreeMap::new(),
                    parents_off: None,
                    chains_off: None,
                    parent: None,
                    placed: Vec::new(),
                };
            }
            if let Some(audition) = &mut group.audition {
                audition.trim_db = 0.0;
            }
        }
        out
    }

    fn group_id(&self, group: Option<VariantGroupId>) -> Result<VariantGroupId, MixVariantError> {
        match group.or(self.active) {
            Some(id) if self.groups.contains_key(&id) => Ok(id),
            Some(id) => Err(MixVariantError::NoSuchGroup { id }),
            None => Err(MixVariantError::NoActiveGroup),
        }
    }

    /// The groups after `action` on the mix as it stands (and the song's
    /// snapshots, a variant's base), with the changes to run, or why it's
    /// refused.
    pub fn apply(&self, action: &MixVariantAction, mix: Mix, snapshots: &MixSnapshots) -> Result<Outcome, MixVariantError> {
        let mut next = self.clone();
        let mut silent = Recall::default();
        let mut then = None;
        match action {
            MixVariantAction::CreateMixVariantGroup {
                id,
                name,
                note,
                scope,
                only,
                again,
            } => {
                if self.groups.contains_key(id) {
                    return Err(MixVariantError::GroupExists { id: *id });
                }
                check_group_name(name)?;
                if let Some(track) = scope.iter().flatten().find(|track| mix.tracks.get(**track).is_none()) {
                    return Err(MixVariantError::NoSuchTrack { track: *track });
                }
                if let Some(old) = self.named(name) {
                    if !*again {
                        return Err(MixVariantError::GroupNameTaken);
                    }
                    if let Some(audition) = &self.groups[&old].audition {
                        silent = recall(&audition.before, None, mix);
                    }
                    next.groups.remove(&old);
                    next.order.retain(|other| *other != old);
                }
                let mut group = VariantGroup::new(name.clone());
                group.note.clone_from(note);
                group.roots.clone_from(scope);
                group.only = only.clone().filter(|only| !only.is_empty()).unwrap_or_else(Category::all);
                next.groups.insert(*id, group);
                next.order.push(*id);
                next.active = Some(*id);
            }
            MixVariantAction::AddMixVariant {
                group,
                id,
                name,
                note,
                measurements,
                from,
                set,
            } => {
                let group_id = self.group_id(*group)?;
                let g = &self.groups[&group_id];
                check_variant_name(name)?;
                let replaced = g.variants.iter().find(|variant| variant.name == *name).map(|variant| variant.id);
                if let Some((_, taken)) = self.variant(*id)
                    && Some(taken.id) != replaced
                {
                    return Err(MixVariantError::VariantExists { id: *id });
                }
                let scope = g.scope(mix);
                let (base, parent) = match from {
                    VariantBase::Mix => (
                        capture(name.clone(), g.roots.as_ref(), Some(&g.only), mix),
                        snapshots.head.map(Parent::Snapshot),
                    ),
                    VariantBase::Snapshot { id } => {
                        let snapshot = snapshots.get(*id).ok_or(MixVariantError::NoSuchSnapshot { id: *id })?;
                        (rescope(snapshot, scope.as_ref(), &g.only), Some(Parent::Snapshot(*id)))
                    }
                    VariantBase::Variant { group, id } => {
                        let variant = self
                            .groups
                            .get(group)
                            .and_then(|g| g.variant(*id))
                            .ok_or(MixVariantError::NoSuchVariant { id: *id })?;
                        (
                            rescope(&variant.mix, scope.as_ref(), &g.only),
                            Some(Parent::Variant {
                                group: *group,
                                variant: *id,
                            }),
                        )
                    }
                };
                let mut copy = base;
                copy.name.clone_from(name);
                for change in set {
                    change_copy(&mut copy, change)?;
                }
                let g = next.groups.get_mut(&group_id).expect("there");
                match replaced {
                    // A variant of that name is replaced in its place,
                    // keeping its id, its label and the votes on it.
                    Some(old) => {
                        let variant = g.variant_mut(old);
                        variant.note.clone_from(note);
                        variant.measurements.clone_from(measurements);
                        variant.parent = parent;
                        variant.mix = copy;
                        variant.lufs = None;
                        variant.trim_db = 0.0;
                    }
                    None => {
                        g.variants.push(Variant {
                            id: *id,
                            name: name.clone(),
                            note: note.clone(),
                            measurements: measurements.clone(),
                            parent,
                            mix: copy,
                            lufs: None,
                            trim_db: 0.0,
                            stars: 0,
                            picked: false,
                            comments: Vec::new(),
                        });
                        if let Some(blind) = &mut g.blind {
                            blind.order.push(*id);
                        }
                    }
                }
                g.ended = false;
                next.active = Some(group_id);
            }
            MixVariantAction::SwitchMixVariant { group, to } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                let id = g.resolve(*to)?;
                silent = play(g, id, mix);
            }
            MixVariantAction::RateMixVariant {
                group,
                variant,
                stars,
                pick,
                comment,
            } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                let id = g.resolve_or_playing(*variant)?;
                if let Some(stars) = stars {
                    if *stars > 5 {
                        return Err(MixVariantError::StarsOutOfRange { stars: *stars });
                    }
                    g.variant_mut(id).stars = *stars;
                }
                if let Some(pick) = pick {
                    if *pick {
                        for other in &mut g.variants {
                            other.picked = false;
                        }
                    }
                    g.variant_mut(id).picked = *pick;
                }
                if let Some(comment) = comment.as_deref().map(str::trim).filter(|comment| !comment.is_empty()) {
                    g.variant_mut(id).comments.push(comment.into());
                }
            }
            MixVariantAction::SetMixVariantsBlind { group, on, seed } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                g.blind = on.then(|| Blind {
                    order: shuffle(g.variants.len(), *seed).into_iter().map(|at| g.variants[at].id).collect(),
                    revealed: false,
                });
            }
            MixVariantAction::RevealMixVariants { group } => {
                let group_id = self.group_id(*group)?;
                let blind = next
                    .groups
                    .get_mut(&group_id)
                    .expect("there")
                    .blind
                    .as_mut()
                    .ok_or(MixVariantError::NotBlind)?;
                blind.revealed = true;
            }
            MixVariantAction::SetMixVariantLoudness { group, lufs } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                if let Some(id) = lufs.keys().find(|id| g.variant(**id).is_none()) {
                    return Err(MixVariantError::NoSuchVariant { id: *id });
                }
                let measured: Vec<Option<f64>> = g.variants.iter().map(|variant| lufs.get(&variant.id).copied().flatten()).collect();
                let (_, trims) = trims(&measured);
                for ((variant, lufs), trim) in g.variants.iter_mut().zip(measured).zip(trims) {
                    variant.lufs = lufs;
                    variant.trim_db = trim;
                }
                g.matched = true;
                if let Some(playing) = g.playing() {
                    silent = play(g, playing, mix);
                }
            }
            MixVariantAction::UnmatchMixVariants { group } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                g.matched = false;
                if let Some(playing) = g.playing() {
                    silent = play(g, playing, mix);
                }
            }
            MixVariantAction::KeepMixVariant { group, variant } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                let id = match variant {
                    Some(which) => g.resolve(*which)?,
                    None => g.picked().or(g.playing()).ok_or(MixVariantError::NothingToKeep)?,
                };
                if let Some(audition) = g.audition.take() {
                    silent = recall(&audition.before, None, mix);
                }
                then = Some(Put {
                    snapshot: g.variant(id).expect("resolved").mix.clone(),
                    only: g.only.clone(),
                });
                g.kept = Some(id);
                if let Some(blind) = &mut g.blind {
                    blind.revealed = true;
                }
            }
            MixVariantAction::EndMixVariants { group, drop } => {
                let group_id = self.group_id(*group)?;
                let g = next.groups.get_mut(&group_id).expect("there");
                if let Some(audition) = g.audition.take() {
                    silent = recall(&audition.before, None, mix);
                }
                g.ended = true;
                if *drop {
                    next.groups.remove(&group_id);
                    next.order.retain(|other| *other != group_id);
                    if next.active == Some(group_id) {
                        next.active = None;
                    }
                }
            }
            MixVariantAction::SetActiveMixVariantGroup { group } => {
                next.active = Some(self.group_id(Some(*group))?);
            }
            MixVariantAction::RestoreMixVariantGroup { id, group, active } => {
                if self.groups.contains_key(id) {
                    return Err(MixVariantError::GroupExists { id: *id });
                }
                check_group_name(&group.name)?;
                if self.named(&group.name).is_some() {
                    return Err(MixVariantError::GroupNameTaken);
                }
                if let Some(variant) = group.variants.iter().find(|variant| self.variant(variant.id).is_some()) {
                    return Err(MixVariantError::VariantExists { id: variant.id });
                }
                let restored = MixVariants::from_parts([(*id, group.clone())], None);
                next.groups.extend(restored.groups);
                next.order.push(*id);
                if *active {
                    next.active = Some(*id);
                }
            }
        }
        Ok(Outcome {
            variants: next,
            silent,
            then,
        })
    }
}

/// Put variant `id` of `g` on the live mix: the audition begun if it
/// isn't (the scope's mix kept as `before`), its categories recalled, and
/// the loudness trim on the scope's output when matched.
fn play(g: &mut VariantGroup, id: VariantId, mix: Mix) -> Recall {
    let audition = g.audition.get_or_insert_with(|| Audition {
        playing: None,
        before: capture(String::new(), g.roots.as_ref(), None, mix),
        trim_db: 0.0,
    });
    let applied = audition.trim_db;
    let variant = g.variants.iter().find(|variant| variant.id == id).expect("resolved");
    let trim = if g.matched { variant.trim_db } else { 0.0 };
    let mut out = recall(&variant.mix, Some(&g.only), mix);
    if trim != 0.0 || applied != 0.0 {
        let holds_volume = g.only.contains(&Category::Volume);
        for strip in g.trimmed() {
            let held = match strip {
                StripId::Track(track) => variant.mix.strips.get(&track),
                StripId::Master(_) => variant.mix.master.as_ref(),
            };
            // The fader as the variant has it, or (not varied) as it is
            // without the trim already on it.
            let base = match held.filter(|_| holds_volume) {
                Some(held) => held.gain,
                None => {
                    let live = match strip {
                        StripId::Track(track) => mix.mixer.strip(track).gain,
                        StripId::Master(_) => mix.mixer.master.gain,
                    };
                    live / db_to_gain(applied)
                }
            };
            let gain = (base * db_to_gain(trim)).clamp(0.0, MAX_GAIN);
            out.changes
                .retain(|change| !matches!(change, Change::Mixer(MixerAction::SetVolume { id, .. }) if *id == strip));
            out.changes.push(Change::Mixer(MixerAction::SetVolume { id: strip, gain }));
        }
    }
    let audition = g.audition.as_mut().expect("begun");
    audition.playing = Some(id);
    audition.trim_db = trim;
    out
}

/// `snapshot` cut to `scope` (none: as it is) and `only` (the old `rescope`).
pub fn rescope(snapshot: &Snapshot, scope: Option<&BTreeSet<TrackId>>, only: &BTreeSet<Category>) -> Snapshot {
    let mut out = snapshot.clone();
    if let Some(scope) = scope {
        out.master = None;
        out.strips.retain(|track, _| scope.contains(track));
        out.sends.retain(|send| scope.contains(&send.from));
        out.fx
            .retain(|_, fx| matches!(fx.chain, Chain::Track(track) | Chain::Input(track) if scope.contains(&track)));
        if let Some(off) = &mut out.parents_off {
            off.retain(|track| scope.contains(track));
        }
        if let Some(off) = &mut out.chains_off {
            off.retain(|chain| matches!(chain, Chain::Track(track) | Chain::Input(track) if scope.contains(track)));
        }
        out.scope = Some(scope.clone());
    }
    out.only = out.only.intersection(only).copied().collect();
    out
}

/// `change` made to a variant's copy.
fn change_copy(copy: &mut Snapshot, change: &VariantChange) -> Result<(), MixVariantError> {
    match change {
        VariantChange::Strip {
            track,
            gain,
            nudge_db,
            pan,
            muted,
            soloed,
            inverted,
        } => {
            let strip: &mut StripMix = copy
                .strips
                .get_mut(track)
                .ok_or(MixVariantError::NotInVariant { what: Held::Track(*track) })?;
            strip.gain = level(strip.gain, *gain, *nudge_db)?;
            if let Some(pan) = pan {
                strip.pan = pan.clamp(-1.0, 1.0);
            }
            if let Some(muted) = muted {
                strip.muted = *muted;
            }
            if let Some(soloed) = soloed {
                strip.soloed = *soloed;
            }
            if let Some(inverted) = inverted {
                strip.inverted = *inverted;
            }
        }
        VariantChange::Send {
            id,
            gain,
            nudge_db,
            pan,
            muted,
        } => {
            let send = copy
                .sends
                .iter_mut()
                .find(|send| send.id == *id)
                .ok_or(MixVariantError::NotInVariant { what: Held::Send(*id) })?;
            send.gain = level(send.gain, *gain, *nudge_db)?;
            if let Some(pan) = pan {
                send.pan = pan.clamp(-1.0, 1.0);
            }
            if let Some(muted) = muted {
                send.muted = *muted;
            }
        }
        VariantChange::Effect { id, enabled, params } => {
            let fx = copy
                .fx
                .get_mut(id)
                .ok_or(MixVariantError::NotInVariant { what: Held::Effect(*id) })?;
            if let Some(enabled) = enabled {
                fx.enabled = *enabled;
            }
            for param in params {
                if !param.value.is_finite() {
                    return Err(MixVariantError::NotAValue { value: param.value });
                }
                fx.params.insert(alloc::string::ToString::to_string(&param.index), param.value);
            }
        }
    }
    Ok(())
}

/// A level set to `gain`, then nudged by `nudge_db`.
fn level(now: f64, gain: Option<f64>, nudge_db: Option<f64>) -> Result<f64, MixVariantError> {
    let mut out = gain.unwrap_or(now);
    if let Some(db) = nudge_db {
        out *= db_to_gain(db);
    }
    if (0.0..=MAX_GAIN).contains(&out) {
        Ok(out)
    } else {
        Err(MixVariantError::GainOutOfRange { gain: out })
    }
}

/// A group name has no `:`, `/` or new line (a variant is named
/// `group:name` wherever a snapshot is), and isn't `current` (the old
/// `create`'s rule).
fn check_group_name(name: &str) -> Result<(), MixVariantError> {
    let name = name.trim();
    if name.is_empty() || name.contains([':', '/', '\n']) || name.eq_ignore_ascii_case("current") {
        Err(MixVariantError::BadGroupName)
    } else {
        Ok(())
    }
}

/// A variant name has no `/` or new line.
fn check_variant_name(name: &str) -> Result<(), MixVariantError> {
    if name.trim().is_empty() || name.contains(['/', '\n']) {
        Err(MixVariantError::BadVariantName)
    } else {
        Ok(())
    }
}

/// Everything anyone can do with mix variants. As JSON an action is
/// `{"action": "switch_mix_variant", "to": {"which": "next"}}`.
///
/// Covers `MIX_VARIANTS_CREATE`, `MIX_VARIANT_ADD`, `MIX_VARIANT_SWITCH`
/// (and `_NEXT`, `_PREV`: [`Which::Next`], [`Which::Previous`]),
/// `MIX_VARIANT_RATE` (and `_PICK`: `pick: true` on the one playing),
/// `MIX_VARIANTS_BLIND` (`on` and `reveal` split in two),
/// `MIX_VARIANTS_MATCH` (the loudness measured, given here),
/// `MIX_VARIANT_KEEP` and `MIX_VARIANTS_END`. `MIX_VARIANTS_STATE` is a
/// read of [`MixVariants::redacted`]. A group left out of an action is the
/// active one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum MixVariantAction {
    /// Start a group: `scope` (each with what's inside it; none: the whole
    /// mix and the master) and `only` (none: every category) hold for
    /// every variant. A group of that name is replaced with `again`, else
    /// refused. It becomes the active group.
    CreateMixVariantGroup {
        id: VariantGroupId,
        name: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        scope: Option<BTreeSet<TrackId>>,
        #[serde(default)]
        only: Option<BTreeSet<Category>>,
        #[serde(default)]
        again: bool,
    },
    /// Add a variant: `from` (the mix as it stands, a snapshot, another
    /// variant) cut to the group's scope and categories, with `set` made
    /// to the copy alone. A variant of that name is replaced in its place.
    AddMixVariant {
        #[serde(default)]
        group: Option<VariantGroupId>,
        id: VariantId,
        name: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        measurements: String,
        #[serde(default)]
        from: VariantBase,
        #[serde(default)]
        set: Vec<VariantChange>,
    },
    /// Put a variant on the live mix while it plays, as no undo step; the
    /// first switch begins the audition.
    SwitchMixVariant {
        #[serde(default)]
        group: Option<VariantGroupId>,
        to: Which,
    },
    /// Vote on a variant (none named: the one playing): stars 0 to 5, the
    /// group's one pick (`false` takes it back), a comment added.
    RateMixVariant {
        #[serde(default)]
        group: Option<VariantGroupId>,
        #[serde(default)]
        variant: Option<Which>,
        #[serde(default)]
        stars: Option<u8>,
        #[serde(default)]
        pick: Option<bool>,
        #[serde(default)]
        comment: Option<String>,
    },
    /// Blind on (shuffled by `seed`, the same shuffle everywhere) or off.
    SetMixVariantsBlind {
        #[serde(default)]
        group: Option<VariantGroupId>,
        on: bool,
        #[serde(default)]
        seed: u64,
    },
    /// Show a blind group's mapping, keeping its labels.
    RevealMixVariants {
        #[serde(default)]
        group: Option<VariantGroupId>,
    },
    /// Each variant's measured loudness (none: silent): each gets the trim
    /// down to the quietest, applied while auditioning.
    SetMixVariantLoudness {
        #[serde(default)]
        group: Option<VariantGroupId>,
        #[serde(deserialize_with = "loudness_by_id")]
        lufs: BTreeMap<VariantId, Option<f64>>,
    },
    /// Stop applying the loudness trims.
    UnmatchMixVariants {
        #[serde(default)]
        group: Option<VariantGroupId>,
    },
    /// Keep a variant (none named: the pick, else the one playing): the
    /// mix before the audition put back silently, then the variant put on
    /// as one undo step, without its trim. Reveals a blind group.
    KeepMixVariant {
        #[serde(default)]
        group: Option<VariantGroupId>,
        #[serde(default)]
        variant: Option<Which>,
    },
    /// End the audition: the mix before it put back silently. `drop`
    /// deletes the group.
    EndMixVariants {
        #[serde(default)]
        group: Option<VariantGroupId>,
        #[serde(default)]
        drop: bool,
    },
    /// Make a group the one next, previous and pick act on.
    SetActiveMixVariantGroup { group: VariantGroupId },
    /// Keep a group as it is, at the end: what a project is built or
    /// imported with.
    RestoreMixVariantGroup {
        id: VariantGroupId,
        group: VariantGroup,
        #[serde(default)]
        active: bool,
    },
}

/// What a variant's copy is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    Track(TrackId),
    Send(SendId),
    Effect(BlockId),
}

/// Why a mix variant action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MixVariantError {
    #[error("there's no variant group {}", id.0)]
    NoSuchGroup { id: VariantGroupId },
    #[error("no variant group is active: say which")]
    NoActiveGroup,
    #[error("variant group {} is already there", id.0)]
    GroupExists { id: VariantGroupId },
    #[error("a group name has no `:`, `/` or new line, and isn't `current`")]
    BadGroupName,
    #[error("there's a group of that name already (`again` replaces it)")]
    GroupNameTaken,
    #[error("a variant name has no `/` or new line")]
    BadVariantName,
    #[error("variant {} is already there", id.0)]
    VariantExists { id: VariantId },
    #[error("there's no variant {}", id.0)]
    NoSuchVariant { id: VariantId },
    #[error("the group has no variants yet")]
    NoVariants,
    #[error("no variant has label {label}")]
    NoSuchLabel { label: u32 },
    #[error("say which variant: none is playing")]
    NothingPlaying,
    #[error("say which variant: none is picked or playing")]
    NothingToKeep,
    #[error("{stars} stars: 0 to 5")]
    StarsOutOfRange { stars: u8 },
    #[error("the group isn't blind")]
    NotBlind,
    #[error("there's no snapshot {}", id.0)]
    NoSuchSnapshot { id: SnapshotId },
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("the variant doesn't hold {what:?}: a variant changes what it holds, it doesn't make sends or effects")]
    NotInVariant { what: Held },
    #[error("a gain of {gain} is out of range")]
    GainOutOfRange { gain: f64 },
    #[error("{value} isn't a value")]
    NotAValue { value: f64 },
}

/// The JSON Schema of [`MixVariantAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MixVariantAction)
}

mod compare;

pub use self::compare::{MixReadAction, MixRef, read_action_schema};

/// An internally tagged action buffers its fields before decoding them.
/// At that point JSON object keys are strings, even for numeric IDs.
fn loudness_by_id<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BTreeMap<VariantId, Option<f64>>, D::Error> {
    #[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
    #[serde(untagged)]
    enum Key {
        Id(VariantId),
        Text(String),
    }
    let mut result = BTreeMap::new();
    for (key, value) in BTreeMap::<Key, Option<f64>>::deserialize(input)? {
        let id = match key {
            Key::Id(id) => id,
            Key::Text(text) => VariantId(text.parse().map_err(serde::de::Error::custom)?),
        };
        if result.insert(id, value).is_some() {
            return Err(serde::de::Error::custom("duplicate variant id"));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
