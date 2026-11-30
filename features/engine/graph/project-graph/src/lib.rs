//! The graph a project plays through, as a [`graph::Description`]: a pure
//! function of the project, so the engine's assembly only makes what it
//! names and applies the [`graph::Changes`] from one to the next.
//!
//! ```text
//! transport ──timeline──▶ metronome ─────────────────────────────────────────▶ outlet
//!           ──timeline──▶ player (per track, per kind) ──▶ effects ──▶ fader ──▶ its folder's entry, or the master
//! master's effects ──▶ master ──▶ outlet
//! ```
//!
//! - **A track** is a [`Role::Player`] for each kind of item the engine
//!   plays, into its effect chain ([`Role::Effect`], in chain order, the
//!   ones that sound: enabled, online, and ones the engine can make), into
//!   its [`Role::Fader`].
//! - **Where a fader goes** is `mixer`'s rule and the old engine's `share`:
//!   while its parent send is on, into its folder's **entry** (the first of
//!   the folder's effects, else its fader) or, at the top, the master's
//!   entry; nowhere while it's off. While something is soloed, a track that
//!   only feeds a soloed bus (`Pass::Feed`) goes nowhere and a soloed
//!   track with no way out (`Pass::Monitor`) goes straight to the master.
//! - **Not yet** (each is a missing processor, not a missing rule): sends
//!   (`routing`'s sends aren't played), an item's own effects, a track's
//!   input and the monitoring chain (heard while recording or monitoring,
//!   never rendered).
//!
//! Moved from `apps/studio-engine` (`Mix::follow`, `route` and `strip`),
//! where it was spread over the code that made the processors.

use fx_chain::{Chain, Slot, SlotId};
use graph::Description;
use mixer::Pass;
use project::ProjectState;
use track::TrackId;

/// What a node is for: the assembly makes each one's processor from this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// The transport: its `timeline` drives every player and the metronome.
    Transport,
    Metronome,
    /// The master's fader, into the outlet.
    Master,
    /// What the device plays.
    Outlet,
    /// A track's fader (volume, pan, mute).
    Fader(TrackId),
    /// The player for one kind of item on one track.
    Player { track: TrackId, kind: &'static str },
    /// An effect in a chain.
    Effect(SlotId),
}

/// What the engine can make, beside the roles it always has.
pub struct Makes<'a> {
    /// The kinds of item that have a player, in the order they're made.
    pub players: &'a [&'static str],
    /// Whether the engine can make this effect.
    pub effect: &'a dyn Fn(&Slot) -> bool,
}

impl<'a> Makes<'a> {
    /// No effects: the engine before plug-in hosting.
    pub const fn players(players: &'a [&'static str]) -> Makes<'a> {
        Makes {
            players,
            effect: &|_| false,
        }
    }
}

/// The nodes and connections every engine has, whatever the project: the
/// transport into the metronome, the metronome and the master into the
/// outlet.
pub fn fixed() -> Description<Role> {
    let mut description = Description::new();
    description
        .node(Role::Transport)
        .node(Role::Metronome)
        .node(Role::Master)
        .node(Role::Outlet)
        .connect(Role::Transport, "timeline", Role::Metronome, "timeline")
        .connect(Role::Metronome, "out", Role::Outlet, "in")
        .connect(Role::Master, "out", Role::Outlet, "in");
    description
}

/// The graph `project` plays through, on an engine that `makes` these.
/// Nodes are in the order they're best made (each track's fader, then its
/// players, then its effects), connections in the order they merge.
pub fn describe(project: &ProjectState, makes: &Makes<'_>) -> Description<Role> {
    let mut description = fixed();
    let sounding = |chain: Chain| -> Vec<SlotId> {
        project
            .fx
            .slots(chain)
            .iter()
            .filter(|slot| slot.enabled && !slot.offline && (makes.effect)(slot))
            .map(|slot| slot.id)
            .collect()
    };
    let entry = |chain: Chain, fader: Role| sounding(chain).first().map_or(fader, |slot| Role::Effect(*slot));

    let master_effects = sounding(Chain::Master);
    chain(&mut description, &master_effects, Role::Master);
    let master_entry = entry(Chain::Master, Role::Master);

    for track in project.tracks.all() {
        let fader = Role::Fader(track.id);
        description.node(fader);
        for kind in makes.players {
            description.node(Role::Player { track: track.id, kind });
        }
        let effects = sounding(Chain::Track(track.id));
        let into = effects.first().map_or(fader, |slot| Role::Effect(*slot));
        for kind in makes.players {
            let player = Role::Player { track: track.id, kind };
            description
                .connect(Role::Transport, "timeline", player, "timeline")
                .connect(player, "out", into, "in");
        }
        chain(&mut description, &effects, fader);
    }

    let passes = project.mixer.passes(&project.tracks, &project.routing);
    for (n, track) in project.tracks.all().iter().enumerate() {
        let pass = passes.as_ref().map_or(Pass::On, |passes| passes[n]);
        let parent = track
            .parent
            .filter(|parent| project.tracks.get(*parent).is_some())
            .map(|parent| entry(Chain::Track(parent), Role::Fader(parent)));
        let share = match pass {
            Pass::Monitor => Some(master_entry),
            Pass::Feed => None,
            Pass::On | Pass::Off if project.routing.parent_send(track.id) => Some(parent.unwrap_or(master_entry)),
            Pass::On | Pass::Off => None,
        };
        if let Some(share) = share {
            description.connect(Role::Fader(track.id), "out", share, "in");
        }
    }
    description
}

/// `effects` in order, the last into `then`.
fn chain(description: &mut Description<Role>, effects: &[SlotId], then: Role) {
    for (n, slot) in effects.iter().enumerate() {
        let next = effects.get(n + 1).map_or(then, |next| Role::Effect(*next));
        description.connect(Role::Effect(*slot), "out", next, "in");
    }
}

#[cfg(test)]
mod tests;
