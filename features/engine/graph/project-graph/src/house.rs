//! What only the players may hear (`routing::Ears`) kept out of the house in
//! the graph itself: a song's routing has no such way ([`routing::Routing`]
//! refuses it), and neither has anything the graph adds to it (a strip
//! soloed into what's listened to, the metronome).

use std::collections::BTreeSet;

use effect_chains::Owner;
use graph::{Changes, Connection, Description};
use project::ProjectState;
use routing::{Audience, Channels};
use track::TrackId;

use crate::{Role, effects};

/// What the graph's audio outlet is of the sound card.
const OUTLET: Channels = Channels::STEREO;

/// Whether `role` is one of the house's ears.
fn is_house(project: &ProjectState, role: &Role) -> bool {
    let heard = |outputs| project.routing.ears().audience(outputs) == Audience::House;
    match role {
        // The house's mix, whatever it's plugged into.
        Role::Master => true,
        Role::Outlet => heard(OUTLET),
        Role::Hardware { start, count, .. } => heard(Channels {
            start: *start,
            count: *count,
        }),
        _ => false,
    }
}

/// Whether what `connection` carries is heard past it: a sidechain isn't,
/// nor is the transport.
fn carries(connection: &Connection<Role>) -> bool {
    connection.from != Role::Transport && connection.input != "key"
}

/// Every node whose sound comes to the house.
fn heard_in_the_house(project: &ProjectState, description: &Description<Role>) -> BTreeSet<Role> {
    let mut heard: BTreeSet<Role> = description.nodes().iter().filter(|role| is_house(project, role)).copied().collect();
    let mut left: Vec<Role> = heard.iter().copied().collect();
    let mut into: std::collections::BTreeMap<Role, Vec<Role>> = std::collections::BTreeMap::new();
    for connection in description.connections().iter().filter(|connection| carries(connection)) {
        into.entry(connection.to).or_default().push(connection.from);
    }
    while let Some(at) = left.pop() {
        for from in into.get(&at).into_iter().flatten() {
            if heard.insert(*from) {
                left.push(*from);
            }
        }
    }
    heard
}

/// The track a node is part of.
fn track_of(project: &ProjectState, role: &Role) -> Option<TrackId> {
    let of_block = |id| match project.effects.block(id)?.0 {
        Owner::Track(track) => Some(track),
        _ => None,
    };
    match role {
        Role::Fader(track)
        | Role::PreFx(track)
        | Role::Trim(track)
        | Role::Player { track, .. }
        | Role::MidiInput(track)
        | Role::Input(track)
        | Role::MidiOutput(track)
        | Role::MidiOutlet(track)
        | Role::Click(track) => Some(*track),
        Role::Send(send) => project.routing.send(*send).map(|send| send.from),
        Role::Effect(effects::Effect::Block(id)) => of_block(*id),
        Role::Effect(effects::Effect::Chain(Owner::Track(track))) => Some(*track),
        Role::Phase(run) => of_block(run.last),
        _ => None,
    }
}

/// The connections by which what only the players may hear leaves its track
/// for the house; and the metronome's, once the players have outputs.
fn ways(project: &ProjectState, description: &Description<Role>) -> Vec<Connection<Role>> {
    let ears = project.routing.ears();
    if ears.is_empty() {
        return Vec::new();
    }
    let heard = heard_in_the_house(project, description);
    let theirs = |role: &Role| match role {
        Role::Metronome => !ears.outputs.is_empty(),
        role => track_of(project, role).is_some_and(|track| ears.tracks.contains(&track)),
    };
    description
        .connections()
        .iter()
        .filter(|connection| carries(connection) && theirs(&connection.from) && !theirs(&connection.to) && heard.contains(&connection.to))
        .cloned()
        .collect()
}

/// A node only the players may hear that comes to the house in `description`,
/// if any: none does in one made here.
#[must_use]
pub fn leak(project: &ProjectState, description: &Description<Role>) -> Option<Role> {
    ways(project, description).first().map(|connection| connection.from)
}

/// `description` with the metronome in the players' outputs, where they have
/// any, and no way to the house for what only they may hear.
pub(crate) fn keep(project: &ProjectState, mut description: Description<Role>, device: bool) -> Description<Role> {
    let ears = project.routing.ears();
    if ears.is_empty() {
        return description;
    }
    if device {
        // A pair at a time: the metronome is in stereo.
        for run in &ears.outputs {
            for start in (run.start..run.start + run.count).step_by(2) {
                let count = (run.start + run.count - start).min(2);
                if (Channels { start, count }) != OUTLET {
                    let role = Role::Hardware {
                        start,
                        count,
                        gain_bits: 1f32.to_bits(),
                        assignment: 0,
                    };
                    description.connect_ordered(Role::Metronome, "out", role, "in");
                }
            }
        }
    }
    let disconnect = ways(project, &description);
    if disconnect.is_empty() {
        return description;
    }
    description.with(&Changes {
        disconnect,
        connect: Vec::new(),
        add: Vec::new(),
        remove: Vec::new(),
    })
}
