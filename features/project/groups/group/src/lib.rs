//! Track groups and VCAs: which tracks move together, and which faders
//! act on others' sound. Values and pure functions, so the engine, the
//! mixer view, the track panel and every test agree.
//!
//! - [`Groups`]: REAPER's 128 group slots ([`GroupId`]), each a [`Group`]
//!   with a name, the parameters it links ([`Family`]) and its members,
//!   each with a [`Role`] (lead, follow, or both: REAPER's "mutual") and
//!   its [`Modifier`]s. The old `daw_proto::TrackGrouping` matrix
//!   (`track/track.rs:283` at `6985ad98f`), held by group instead of by
//!   track, so a group can be named, linked and switched off in one place.
//! - [`GroupAction`] and [`Groups::apply`]: everything anyone can do to
//!   groups, and when it's refused.
//! - [`Groups::ganged`]: **the gang rule.** A mixer action on a track that
//!   leads a linked parameter becomes that action plus one for every
//!   track that follows it there (the old engine's `group_followers`,
//!   `standalone/src/track.rs:42`): volume moves by the same ratio (dB
//!   offset, kept when one of them reaches the top: the group stops there
//!   together), pan and width by the same amount, buttons to the same state;
//!   a member with the reverse modifier moves the other way. Only direct
//!   followers: a follower's own followers don't move (REAPER's and the
//!   old engine's rule), so mutual groups can't run away.
//! - [`Groups::vca`], [`Groups::mix`] and [`Groups::matrix`]: **the VCA
//!   rule.** A VCA follower's level is its fader times every VCA lead's
//!   above it, and nothing else of a lead's reaches it: not its pan, not
//!   its mute button (REAPER 7, measured: a lead panned hard left, or
//!   muted, leaves its followers as they were; the old engine's
//!   `render/node.rs:775` added the pan and muted them). The leads' volume
//!   and mute envelopes do reach them; the engine plays those. Nothing
//!   about the follower's controls moves. The engine and the mixer view both call `mix` or
//!   `matrix` here instead of the mixer's own, and so agree.
//!
//! **Where this differs from the old engine:** VCAs nest (a VCA lead may
//! follow another VCA, as REAPER allows); the old engine applied one level.
//! So a VCA loop is refused ([`GroupError::VcaLoop`]), and a member can't
//! both lead and follow a VCA: the old engine counted such a track as its
//! own lead and squared its fader. A new group links every family but the
//! VCA unless told otherwise (old Studio's "mutual group" linked all ten).
//! `enabled` and [`Groups::ganging`] switch gangs off; a VCA is level, not
//! a gesture, so it always applies (the old engine's `grouping::enabled`
//! only gated `group_followers` too).
//!
//! **Not here:** the automation-mode and media-edit families are kept and
//! answered by [`Groups::followers`]; their actions belong to `automation`
//! and the item contracts, whose callers gang through `followers`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod reaper;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec,
    vec::Vec,
};

use mixer::{MAX_GAIN, Matrix, Mix, Mixer, MixerAction, Pass, StripId};
use routing::Routing;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

pub use reaper::{FIELDS, Flags, from_flags, to_flags};

/// How many group slots there are (REAPER 7.23 and later).
pub const SLOTS: u32 = 128;

/// A group: its slot, 1 to [`SLOTS`], as REAPER numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct GroupId(pub u32);

/// A parameter a group can link: REAPER's ten flag families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Volume,
    /// The lead's fader and mute act on the followers' sound, without
    /// moving their controls.
    Vca,
    Pan,
    Width,
    Mute,
    Solo,
    RecordArm,
    Polarity,
    AutomationMode,
    MediaEdit,
}

impl Family {
    pub const ALL: [Family; 10] = [
        Family::Volume,
        Family::Vca,
        Family::Pan,
        Family::Width,
        Family::Mute,
        Family::Solo,
        Family::RecordArm,
        Family::Polarity,
        Family::AutomationMode,
        Family::MediaEdit,
    ];

    /// What a new group links: every family but the VCA.
    pub fn gang() -> BTreeSet<Family> {
        Family::ALL.into_iter().filter(|family| *family != Family::Vca).collect()
    }
}

/// A member's part in one family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Moving it moves the followers.
    Lead,
    /// Moved by a lead.
    Follow,
    /// Both: REAPER's mutual membership, every member moving every other.
    Both,
}

impl Role {
    pub fn leads(self) -> bool {
        matches!(self, Role::Lead | Role::Both)
    }

    pub fn follows(self) -> bool {
        matches!(self, Role::Follow | Role::Both)
    }
}

/// A member's per-group switches that aren't a role (REAPER's flags 15–18
/// and 23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    /// Following, its volume moves the other way.
    VolumeReverse,
    /// Following, its pan moves the other way.
    PanReverse,
    /// Following, its width moves the other way.
    WidthReverse,
    /// While it follows in this group, it doesn't also lead.
    NoLeadWhenFollow,
    /// Its VCA acts before its effects rather than at its fader.
    VcaPreFx,
    /// Following, its volume gives back its share of what the moved one
    /// takes: a balance group, whose members' moves add up to nothing. Ours,
    /// not one of REAPER's flags.
    VolumeBalance,
}

/// One track's membership of a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    /// Its role in every linked family, except as `except` says.
    pub role: Role,
    /// Families where its role differs: another role, or none (not a
    /// member in that family).
    #[serde(default)]
    pub except: BTreeMap<Family, Option<Role>>,
    #[serde(default)]
    pub modifiers: BTreeSet<Modifier>,
}

impl Member {
    /// A member with `role` in every linked family.
    pub fn new(role: Role) -> Member {
        Member {
            role,
            except: BTreeMap::new(),
            modifiers: BTreeSet::new(),
        }
    }
}

/// One group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Group {
    #[serde(default)]
    pub name: String,
    /// Whether it gangs. A VCA applies either way.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The parameters it links.
    #[serde(default = "Family::gang")]
    pub linked: BTreeSet<Family>,
    #[serde(default)]
    pub members: BTreeMap<TrackId, Member>,
}

fn yes() -> bool {
    true
}

impl Group {
    /// An empty group linking every family but the VCA.
    pub fn new(name: impl Into<String>) -> Group {
        Group {
            name: name.into(),
            enabled: true,
            linked: Family::gang(),
            members: BTreeMap::new(),
        }
    }

    /// `track`'s role in `family` here, or none.
    pub fn role(&self, track: TrackId, family: Family) -> Option<Role> {
        if !self.linked.contains(&family) {
            return None;
        }
        let member = self.members.get(&track)?;
        member.except.get(&family).copied().unwrap_or(Some(member.role))
    }

    /// Whether `track` leads `family` here, the no-lead-when-follow
    /// modifier counted.
    fn leads(&self, track: TrackId, family: Family) -> bool {
        let Some(role) = self.role(track, family) else { return false };
        let quiet = role == Role::Both
            && self
                .members
                .get(&track)
                .is_some_and(|member| member.modifiers.contains(&Modifier::NoLeadWhenFollow));
        role.leads() && !quiet
    }

    /// The exceptions a member needs no longer: for families not linked,
    /// or the same as its role.
    fn tidy(&mut self) {
        let linked = self.linked.clone();
        for member in self.members.values_mut() {
            let role = member.role;
            member
                .except
                .retain(|family, except| linked.contains(family) && *except != Some(role));
        }
    }
}

/// Every group, and whether gangs move at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Groups {
    #[serde(default)]
    groups: BTreeMap<GroupId, Group>,
    /// Whether moving a grouped control moves its group: REAPER's grouping
    /// override, the old `SESSION_GROUPING`. Kept with the song.
    #[serde(default = "yes")]
    pub ganging: bool,
}

impl Default for Groups {
    fn default() -> Groups {
        Groups {
            groups: BTreeMap::new(),
            ganging: true,
        }
    }
}

/// What a track's VCA leads do to its sound, together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vca {
    /// Every lead's volume, multiplied.
    pub gain: f64,
    /// It acts before the track's effects (the pre-FX modifier).
    pub pre_fx: bool,
}

impl Vca {
    /// No lead.
    pub const NONE: Vca = Vca { gain: 1.0, pre_fx: false };
}

/// A track that moves with a gesture, and whether it moves the other way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Follower {
    pub track: TrackId,
    pub reversed: bool,
    /// Its volume makes up its share of the move ([`Modifier::VolumeBalance`]).
    pub balances: bool,
}

/// Below this gain a fader is out of a balance group: it is not moved, nor
/// does its first move back up move the others.
const OUT: f64 = 1e-5;

/// A fader pulled to nothing counts as moved down to here (-60 dB), and a
/// fader making room for another goes no lower.
const BOTTOM: f64 = 1e-3;

/// `x`'s `n`th root (Newton's, `core` having no powers).
fn root(x: f64, n: usize) -> f64 {
    let n = n.max(1) as i32;
    let mut y = if x > 1.0 { x } else { 1.0 };
    for _ in 0..200 {
        let power = (1..n).fold(1.0, |power, _| power * y);
        let next = (f64::from(n - 1) * y + x / power) / f64::from(n);
        if (next - y).abs() <= 1e-15 * y {
            return next;
        }
        y = next;
    }
    y
}

/// The 128 slots in old Studio's instrument partition (`groups.rs`,
/// `group_apply_naming`): each band's name and its first and last slot.
pub const BANDS: [(&str, u32, u32); 9] = [
    ("Drums", 1, 10),
    ("Bass", 11, 20),
    ("Electric Gtr", 21, 40),
    ("Acoustic Gtr", 41, 60),
    ("Keys", 61, 70),
    ("Synths", 71, 80),
    ("Lead Vocal", 81, 100),
    ("Background Vox", 101, 120),
    ("Spare", 121, 128),
];

impl Groups {
    /// The groups to use from whatever a merged document or an importer
    /// holds, against `tracks`: a slot out of range and a member that
    /// isn't a track are dropped, exceptions tidied, and a VCA edge that
    /// would close a loop is dropped (the later group's, by slot).
    pub fn from_parts(groups: impl IntoIterator<Item = (GroupId, Group)>, ganging: bool, tracks: &Tracks) -> Groups {
        let mut out = Groups {
            groups: BTreeMap::new(),
            ganging,
        };
        for (id, mut group) in groups {
            if !(1..=SLOTS).contains(&id.0) {
                continue;
            }
            group.members.retain(|track, _| tracks.get(*track).is_some());
            group.tidy();
            let mut tried = out.clone();
            tried.groups.insert(id, group.clone());
            if tried.vca_loop().is_some() {
                for member in group.members.values_mut() {
                    member.except.insert(Family::Vca, None);
                }
                group.tidy();
            }
            out.groups.insert(id, group);
        }
        out
    }

    pub fn get(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(&id)
    }

    /// Every group, by slot.
    pub fn all(&self) -> impl Iterator<Item = (GroupId, &Group)> {
        self.groups.iter().map(|(id, group)| (*id, group))
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The first slot from `first` to `last` with no group in it.
    pub fn first_free(&self, first: u32, last: u32) -> Option<GroupId> {
        (first.max(1)..=last.min(SLOTS))
            .map(GroupId)
            .find(|id| !self.groups.contains_key(id))
    }

    /// The actions that make these groups from none.
    pub fn building_actions(&self) -> Vec<GroupAction> {
        let mut out: Vec<GroupAction> = self
            .all()
            .map(|(id, group)| GroupAction::PutGroup { id, group: group.clone() })
            .collect();
        if !self.ganging {
            out.push(GroupAction::SetGanging { on: false });
        }
        out
    }

    /// The groups without `track`: what removing a track does here.
    pub fn without_track(&self, track: TrackId) -> Groups {
        let mut next = self.clone();
        for group in next.groups.values_mut() {
            group.members.remove(&track);
        }
        next
    }

    /// The tracks that move when `origin`'s `family` control is moved, in
    /// track-id order: every member that follows `family` in an enabled
    /// group where `origin` leads it. None while ganging is off.
    pub fn followers(&self, origin: TrackId, family: Family) -> Vec<Follower> {
        if !self.ganging {
            return Vec::new();
        }
        let reverse = match family {
            Family::Volume => Some(Modifier::VolumeReverse),
            Family::Pan => Some(Modifier::PanReverse),
            Family::Width => Some(Modifier::WidthReverse),
            _ => None,
        };
        let mut out: BTreeMap<TrackId, (bool, bool)> = BTreeMap::new();
        for group in self.groups.values().filter(|group| group.enabled && group.leads(origin, family)) {
            for (track, member) in &group.members {
                if *track != origin && group.role(*track, family).is_some_and(Role::follows) {
                    let reversed = reverse.is_some_and(|reverse| member.modifiers.contains(&reverse));
                    let balances = family == Family::Volume && member.modifiers.contains(&Modifier::VolumeBalance);
                    out.entry(*track).or_insert((reversed, balances));
                }
            }
        }
        out.into_iter()
            .map(|(track, (reversed, balances))| Follower { track, reversed, balances })
            .collect()
    }

    /// `action` with what it does to `origin`'s followers: the action
    /// first, then one per follower, each in its range. Volumes stop
    /// together, the origin's too, when the first of them reaches
    /// [`MAX_GAIN`], so a group pushed into the top keeps its balance; a pan
    /// or a width stops alone (overheads panned hard apart must not hold the
    /// rest). An action on the master, or on nothing a group links, is
    /// itself alone. In a balance group ([`Modifier::VolumeBalance`]) the
    /// others move against it, so what one takes the rest give back.
    pub fn ganged(&self, mixer: &Mixer, action: &MixerAction) -> Vec<MixerAction> {
        self.ganged_selection(mixer, action, &[])
    }

    /// Temporary followers for a mixer selection. Explicit group modifiers
    /// win where the two overlap. No group slot or document change needed.
    pub fn ganged_selection(&self, mixer: &Mixer, action: &MixerAction, selected: &[TrackId]) -> Vec<MixerAction> {
        let followers = |origin, family| {
            let mut linked = self.followers(origin, family);
            if selected.contains(&origin) {
                for &track in selected {
                    if track != origin && !linked.iter().any(|f| f.track == track) {
                        linked.push(Follower {
                            track,
                            reversed: false,
                            balances: false,
                        });
                    }
                }
            }
            linked
        };
        let mut out = vec![action.clone()];
        match action {
            MixerAction::SetVolume {
                id: StripId::Track(origin),
                gain,
            } => {
                if mixer.strip(*origin).volume_locked {
                    return out;
                }
                let old = mixer.strip(*origin).gain;
                // Pulled to nothing, the others go as far below hearing as it
                // does, and come back from there with it: silence is no
                // place to lose their balance. One heard while it's silent
                // isn't moved by its coming up.
                let (silent, was_silent) = (*gain <= OUT, old <= OUT);
                let base = old.max(OUT);
                let asked = gain.max(OUT) / base;
                let turned = |follower: &Follower| follower.reversed && !silent && !was_silent;
                let (balancing, followers): (Vec<_>, Vec<_>) = followers(*origin, Family::Volume)
                    .into_iter()
                    .filter(|follower| !mixer.strip(follower.track).volume_locked)
                    .map(|follower| (follower, mixer.strip(follower.track).gain))
                    .partition(|(follower, _)| follower.balances);
                let mut followers = followers;
                followers.retain(|(_, now)| !was_silent || *now <= BOTTOM);
                // As far as the first follower to reach the top lets it go:
                // one going up with it, or a reversed one as it goes down.
                // A volume the mixer refuses is left as it is, for it to refuse.
                let moves = !silent && *gain <= MAX_GAIN;
                let ratio = followers
                    .iter()
                    .filter(|(_, now)| moves && *now > 1e-12)
                    .fold(asked, |ratio, (follower, now)| {
                        if turned(follower) {
                            ratio.max(now / MAX_GAIN)
                        } else {
                            ratio.min(MAX_GAIN / now)
                        }
                    });
                if ratio != asked {
                    out[0] = MixerAction::SetVolume {
                        id: StripId::Track(*origin),
                        gain: base * ratio,
                    };
                }
                // Each of a balance group still in takes an equal share, in dB,
                // of the move the other way.
                let balancing: Vec<_> = balancing.into_iter().filter(|(_, now)| *now > OUT).collect();
                if old > OUT && !balancing.is_empty() {
                    let share = root(old.max(BOTTOM) / (old * ratio).max(BOTTOM), balancing.len());
                    for (Follower { track, .. }, now) in balancing {
                        // Making up for one pulled out never boosts it past unity.
                        let gain = (now * share).clamp(BOTTOM.min(now), now.max(1.0));
                        out.push(MixerAction::SetVolume { id: track.into(), gain });
                    }
                }
                for (follower, now) in followers {
                    let next = if turned(&follower) { now / ratio } else { now * ratio };
                    out.push(MixerAction::SetVolume {
                        id: follower.track.into(),
                        gain: next.clamp(0.0, MAX_GAIN),
                    });
                }
            }
            MixerAction::SetPan {
                id: StripId::Track(origin),
                pan,
            } => {
                let delta = pan - mixer.strip(*origin).pan;
                for Follower { track, reversed, .. } in self.followers(*origin, Family::Pan) {
                    let moved = mixer.strip(track).pan + if reversed { -delta } else { delta };
                    out.push(MixerAction::SetPan {
                        id: track.into(),
                        pan: moved.clamp(-1.0, 1.0),
                    });
                }
            }
            MixerAction::SetWidth {
                id: StripId::Track(origin),
                width,
            } => {
                let delta = width - mixer.strip(*origin).width;
                for Follower { track, reversed, .. } in self.followers(*origin, Family::Width) {
                    let moved = mixer.strip(track).width + if reversed { -delta } else { delta };
                    out.push(MixerAction::SetWidth {
                        id: track.into(),
                        width: moved.clamp(-1.0, 1.0),
                    });
                }
            }
            MixerAction::SetMute {
                id: StripId::Track(origin),
                muted,
            } => {
                for Follower { track, .. } in followers(*origin, Family::Mute) {
                    out.push(MixerAction::SetMute {
                        id: track.into(),
                        muted: *muted,
                    });
                }
            }
            MixerAction::SetPolarity {
                id: StripId::Track(origin),
                inverted,
            } => {
                for Follower { track, .. } in self.followers(*origin, Family::Polarity) {
                    out.push(MixerAction::SetPolarity {
                        id: track.into(),
                        inverted: *inverted,
                    });
                }
            }
            MixerAction::SetSolo { id: origin, soloed } => {
                for Follower { track, .. } in followers(*origin, Family::Solo) {
                    out.push(MixerAction::SetSolo {
                        id: track,
                        soloed: *soloed,
                    });
                }
            }
            MixerAction::SetRecordArm { id: origin, armed } => {
                for Follower { track, .. } in self.followers(*origin, Family::RecordArm) {
                    out.push(MixerAction::SetRecordArm { id: track, armed: *armed });
                }
            }
            MixerAction::SetVolume { .. }
            | MixerAction::SetPan { .. }
            | MixerAction::SetWidth { .. }
            | MixerAction::SetMute { .. }
            | MixerAction::SetPolarity { .. }
            | MixerAction::SoloOnly { .. }
            | MixerAction::ClearSolo
            | MixerAction::MuteAll { .. }
            | MixerAction::ArmAll { .. }
            | MixerAction::SetMonitoring { .. }
            | MixerAction::SetRecord { .. }
            | MixerAction::SetInput { .. }
            | MixerAction::SetMidiOutput { .. }
            | MixerAction::SetPanMode { .. }
            | MixerAction::SetPanLaw { .. }
            | MixerAction::SetDualPan { .. }
            | MixerAction::SetSoloSafe { .. }
            | MixerAction::SetParentOffset { .. }
            | MixerAction::SetDefaultPanning { .. }
            | MixerAction::SetSoloMode { .. }
            | MixerAction::SetExclusiveSolo { .. }
            | MixerAction::SetColor { .. }
            | MixerAction::SetIcon { .. }
            | MixerAction::SetVolumeLocked { .. }
            | MixerAction::SetTrim { .. }
            | MixerAction::SetNotes { .. }
            | MixerAction::SetShownInArrangement { .. }
            | MixerAction::SetShownInMixer { .. }
            | MixerAction::SetMasterOutputs { .. }
            | MixerAction::SetTrackViews { .. }
            | MixerAction::SetReference { .. } => {}
        }
        out
    }

    /// The tracks whose VCA `track` follows, directly.
    fn vca_leads_of(&self, track: TrackId) -> BTreeSet<TrackId> {
        let mut out = BTreeSet::new();
        for group in self.groups.values() {
            if group.role(track, Family::Vca).is_some_and(Role::follows) {
                out.extend(
                    group
                        .members
                        .keys()
                        .copied()
                        .filter(|lead| group.role(*lead, Family::Vca).is_some_and(Role::leads)),
                );
            }
        }
        out
    }

    /// Every VCA lead above `track`: its leads, theirs, and so on, each
    /// once. `track` itself only if there's a loop (which `apply` refuses).
    pub fn vca_leads(&self, track: TrackId) -> BTreeSet<TrackId> {
        let mut seen = BTreeSet::new();
        let mut todo: Vec<TrackId> = self.vca_leads_of(track).into_iter().collect();
        while let Some(lead) = todo.pop() {
            if seen.insert(lead) {
                todo.extend(self.vca_leads_of(lead));
            }
        }
        seen
    }

    /// A track on a VCA loop, if there is one.
    pub fn vca_loop(&self) -> Option<TrackId> {
        let members: BTreeSet<TrackId> = self.groups.values().flat_map(|group| group.members.keys().copied()).collect();
        members.into_iter().find(|track| self.vca_leads(*track).contains(track))
    }

    /// What `track`'s VCA leads do to its sound: every lead above it (see
    /// [`vca_leads`](Self::vca_leads)), each counted once, its strip's
    /// volume multiplied in (its pan and mute button don't reach them).
    pub fn vca(&self, mixer: &Mixer, track: TrackId) -> Vca {
        let leads = self.vca_leads(track);
        let pre_fx = self.groups.values().any(|group| {
            group.role(track, Family::Vca).is_some_and(Role::follows)
                && group
                    .members
                    .get(&track)
                    .is_some_and(|member| member.modifiers.contains(&Modifier::VcaPreFx))
        });
        leads.iter().fold(Vca { pre_fx, ..Vca::NONE }, |vca, lead| Vca {
            gain: vca.gain * mixer.strip(*lead).gain,
            pre_fx,
        })
    }

    /// [`Mixer::mix`] with the VCA rule: what `track`'s fader and its VCA
    /// leads do to its sound. The engine and the mixer view use this.
    pub fn mix(&self, mixer: &Mixer, tracks: &Tracks, routing: &Routing, track: TrackId) -> Mix {
        let Some((sign, strip)) = self.effective(mixer, tracks, routing, track) else {
            return Mix::SILENT;
        };
        Mix::of(sign * strip.gain, strip.pan)
    }

    /// [`Mixer::matrix`] with the VCA rule.
    pub fn matrix(&self, mixer: &Mixer, tracks: &Tracks, routing: &Routing, track: TrackId) -> Matrix {
        let Some((sign, strip)) = self.effective(mixer, tracks, routing, track) else {
            return Matrix::SILENT;
        };
        mixer.panning(&strip).matrix().scaled(sign * strip.gain)
    }

    /// The strip as heard, with its polarity's sign; none when silent.
    fn effective(&self, mixer: &Mixer, tracks: &Tracks, routing: &Routing, track: TrackId) -> Option<(f64, mixer::Strip)> {
        let strip = mixer.strip(track);
        let vca = self.vca(mixer, track);
        if tracks.get(track).is_none() || strip.muted || mixer.pass(tracks, routing, track) == Pass::Off {
            return None;
        }
        let sign = if strip.inverted { -1.0 } else { 1.0 };
        Some((
            sign,
            mixer::Strip {
                gain: strip.gain * vca.gain,
                ..strip
            },
        ))
    }

    /// The groups after `action` with these `tracks`, or why it's refused.
    pub fn apply(&self, tracks: &Tracks, action: &GroupAction) -> Result<Groups, GroupError> {
        let mut next = self.clone();
        let track_exists = |track: TrackId| {
            if tracks.get(track).is_some() {
                Ok(())
            } else {
                Err(GroupError::NoSuchTrack { track })
            }
        };
        match action {
            GroupAction::CreateGroup { id, name, linked } => {
                if !(1..=SLOTS).contains(&id.0) {
                    return Err(GroupError::SlotOutOfRange { id: *id });
                }
                if self.groups.contains_key(id) {
                    return Err(GroupError::GroupExists { id: *id });
                }
                let linked = linked.clone().unwrap_or_else(Family::gang);
                next.groups.insert(
                    *id,
                    Group {
                        linked,
                        ..Group::new(name.clone())
                    },
                );
            }
            GroupAction::DeleteGroup { id } => {
                next.groups.remove(id).ok_or(GroupError::NoSuchGroup { id: *id })?;
            }
            GroupAction::RenameGroup { id, name } => group(&mut next, *id)?.name.clone_from(name),
            GroupAction::SetGroupEnabled { id, enabled } => group(&mut next, *id)?.enabled = *enabled,
            GroupAction::SetLinked { id, linked } => {
                let group = group(&mut next, *id)?;
                group.linked.clone_from(linked);
                group.tidy();
            }
            GroupAction::AddMember { id, track, role } => {
                track_exists(*track)?;
                let group = group(&mut next, *id)?;
                if group.members.contains_key(track) {
                    return Err(GroupError::MemberExists { id: *id, track: *track });
                }
                group.members.insert(*track, Member::new(*role));
            }
            GroupAction::RemoveMember { id, track } => {
                group(&mut next, *id)?
                    .members
                    .remove(track)
                    .ok_or(GroupError::NotMember { id: *id, track: *track })?;
            }
            GroupAction::SetMemberRole { id, track, family, role } => {
                let group = group(&mut next, *id)?;
                if let Some(family) = family
                    && !group.linked.contains(family)
                {
                    return Err(GroupError::NotLinked { id: *id, family: *family });
                }
                let member = group
                    .members
                    .get_mut(track)
                    .ok_or(GroupError::NotMember { id: *id, track: *track })?;
                match (family, role) {
                    (None, Some(role)) => member.role = *role,
                    (None, None) => return Err(GroupError::NoRole),
                    (Some(family), role) => {
                        member.except.insert(*family, *role);
                    }
                }
                group.tidy();
            }
            GroupAction::SetModifier { id, track, modifier, on } => {
                let member = group(&mut next, *id)?
                    .members
                    .get_mut(track)
                    .ok_or(GroupError::NotMember { id: *id, track: *track })?;
                if *on {
                    member.modifiers.insert(*modifier);
                } else {
                    member.modifiers.remove(modifier);
                }
            }
            GroupAction::AssignVca { id, track, lead } => {
                track_exists(*track)?;
                let group = group(&mut next, *id)?;
                group.linked.insert(Family::Vca);
                let role = if *lead { Role::Lead } else { Role::Follow };
                let linked = group.linked.clone();
                let member = group.members.entry(*track).or_insert_with(|| Member {
                    // A new member is in the VCA alone.
                    except: linked.iter().map(|family| (*family, None)).collect(),
                    ..Member::new(role)
                });
                member.except.insert(Family::Vca, Some(role));
                group.tidy();
            }
            GroupAction::UnassignVca { id, track } => {
                let group = group(&mut next, *id)?;
                if group.role(*track, Family::Vca).is_none() {
                    return Err(GroupError::NotMember { id: *id, track: *track });
                }
                let member = group
                    .members
                    .get_mut(track)
                    .ok_or(GroupError::NotMember { id: *id, track: *track })?;
                member.except.insert(Family::Vca, None);
                let linked = group.linked.clone();
                group.tidy();
                // In nothing now: no longer a member.
                if linked.iter().all(|family| group.role(*track, *family).is_none()) {
                    group.members.remove(track);
                }
            }
            GroupAction::SetGanging { on } => next.ganging = *on,
            GroupAction::PutGroup { id, group } => {
                if !(1..=SLOTS).contains(&id.0) {
                    return Err(GroupError::SlotOutOfRange { id: *id });
                }
                if let Some(track) = group.members.keys().find(|track| tracks.get(**track).is_none()) {
                    return Err(GroupError::NoSuchTrack { track: *track });
                }
                let mut group = group.clone();
                group.tidy();
                next.groups.insert(*id, group);
            }
        }
        if let Some(track) = next.vca_loop() {
            return Err(GroupError::VcaLoop { track });
        }
        Ok(next)
    }
}

fn group(groups: &mut Groups, id: GroupId) -> Result<&mut Group, GroupError> {
    groups.groups.get_mut(&id).ok_or(GroupError::NoSuchGroup { id })
}

/// Everything anyone can do to groups. As JSON an action is
/// `{"action": "add_member", "id": 3, "track": 7, "role": "follow"}`.
///
/// Covers the old Tracks service's group calls (`set_group_name`,
/// `set_group_membership`, `set_group_flags`, `set_group_modifier`,
/// `first_free_group_slot` as [`Groups::first_free`]), `SESSION_GROUPING`,
/// and the `FTS_SESSION_GROUP_APPLY_NAMING` / `GROUP_ASSIGN_*` actions
/// (each a [`CreateGroup`](GroupAction::CreateGroup) in its band of
/// [`BANDS`] and [`AddMember`](GroupAction::AddMember)s with
/// [`Role::Both`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum GroupAction {
    /// Make a group in an empty slot (1 to 128), linking `linked` (none
    /// given: every family but the VCA).
    CreateGroup {
        id: GroupId,
        #[serde(default)]
        name: String,
        #[serde(default)]
        linked: Option<BTreeSet<Family>>,
    },
    /// Take a group away; its tracks stay.
    DeleteGroup { id: GroupId },
    /// Rename a group.
    RenameGroup { id: GroupId, name: String },
    /// Let a group gang, or not. Its VCA applies either way.
    SetGroupEnabled { id: GroupId, enabled: bool },
    /// The parameters a group links.
    SetLinked { id: GroupId, linked: BTreeSet<Family> },
    /// Add a track to a group with one role in every linked family.
    AddMember { id: GroupId, track: TrackId, role: Role },
    /// Take a track out of a group.
    RemoveMember { id: GroupId, track: TrackId },
    /// A member's role: in every linked family (`family` none), or in one
    /// (`role` none takes it out of that family).
    SetMemberRole {
        id: GroupId,
        track: TrackId,
        #[serde(default)]
        family: Option<Family>,
        #[serde(default)]
        role: Option<Role>,
    },
    /// Switch one of a member's modifiers.
    SetModifier {
        id: GroupId,
        track: TrackId,
        modifier: Modifier,
        on: bool,
    },
    /// Make a track a VCA lead (`lead`) or follower in a group, linking
    /// the VCA there.
    AssignVca { id: GroupId, track: TrackId, lead: bool },
    /// Take a track out of a group's VCA.
    UnassignVca { id: GroupId, track: TrackId },
    /// Whether moving a grouped control moves its group.
    SetGanging { on: bool },
    /// Put a whole group in a slot, replacing what's there: what a project
    /// is built or imported with.
    PutGroup { id: GroupId, group: Group },
}

/// Why a group action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum GroupError {
    #[error("there's no group {}", id.0)]
    NoSuchGroup { id: GroupId },
    #[error("group {} is already there", id.0)]
    GroupExists { id: GroupId },
    #[error("there are groups 1 to {SLOTS}, not {}", id.0)]
    SlotOutOfRange { id: GroupId },
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("track {} is already in group {}", track.0, id.0)]
    MemberExists { id: GroupId, track: TrackId },
    #[error("track {} isn't in group {}", track.0, id.0)]
    NotMember { id: GroupId, track: TrackId },
    #[error("group {} doesn't link {family:?}", id.0)]
    NotLinked { id: GroupId, family: Family },
    #[error("a member needs a role")]
    NoRole,
    #[error("track {} would be its own VCA lead", track.0)]
    VcaLoop { track: TrackId },
}

/// The JSON Schema of [`GroupAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(GroupAction)
}

#[cfg(test)]
mod tests;
