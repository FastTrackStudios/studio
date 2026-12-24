//! Keying an effect from another track, asked from its insert ("Key from"):
//! a send from that track onto a pair of channels past the first, and the
//! effect told to listen to that pair, in one step. One source at a time:
//! another picked takes the first's place.
//!
//! What hears what is the engine's rule (`project-graph`'s `keyed`): a block
//! whose key is `sidechain:5-6` hears what lands on 5 and 6, one that only
//! says `sidechain` hears all of it, and where none says anything the first
//! that takes a key does. So when a second effect is given a key, one that
//! heard everything is held to what it had.

use effect_chains::Owner;
use plugin_host::Format;
use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, Send, SendId, Tap};
use signal::{Block, ChainAction};
use track::TrackId;

use crate::{
    Edit,
    inserts::Ask,
    list::Row,
    sends::{self, Target},
};

/// Our effects that take a key, as the engine's built-ins say (`key_in`).
const OURS: [&str; 5] = ["gate", "eq", "comp", "de-esser", "saturation"];
/// The most channels a track has.
const MOST_CHANNELS: u32 = 64;

/// Whether `block` may be keyed: ours by name; a hosted plug-in is asked
/// nothing here, and one without a sidechain plays on as it was.
fn takes_a_key(block: &Block) -> bool {
    let id = block.kind.processor();
    id.format != Format::BuiltIn || OURS.contains(&id.id.as_str())
}

/// The channels `block`'s key names (`sidechain:5-6`), if it names any.
fn named(block: &Block) -> Option<Channels> {
    let (first, last) = block.key.as_deref()?.strip_prefix("sidechain:")?.split_once('-')?;
    let (first, last) = (first.parse::<u32>().ok()?, last.parse::<u32>().ok()?);
    (1 <= first && first <= last).then(|| Channels {
        start: first - 1,
        count: last - first + 1,
    })
}

/// A key naming `channels`, as [`named`] reads it.
fn key_of(channels: Channels) -> String {
    format!("sidechain:{}-{}", channels.start + 1, channels.start + channels.count)
}

fn meet(a: Channels, b: Channels) -> bool {
    a.start < b.start + b.count && b.start < a.start + a.count
}

/// A send onto channels past a track's first pair.
#[derive(Clone, Copy)]
struct Aside {
    id: SendId,
    from: TrackId,
    onto: Channels,
}

fn asides(project: &ProjectState, track: TrackId) -> Vec<Aside> {
    let aside = |send: &Send| match send.to {
        Destination::Track { track: to, channels } if to == track && channels.start >= sends::ASIDE.start => send.audio.map(|_| Aside {
            id: send.id,
            from: send.from,
            onto: channels,
        }),
        _ => None,
    };
    project.routing.sends().iter().filter_map(aside).collect()
}

/// An effect of the track's that takes a key, and the sends it hears.
struct Keyed<'a> {
    layer: &'a str,
    block: &'a Block,
    hears: Vec<Aside>,
}

fn keyed(project: &ProjectState, track: TrackId) -> Vec<Keyed<'_>> {
    let Some(chain) = project.effects.chain(Owner::Track(track)) else {
        return Vec::new();
    };
    let asides = asides(project, track);
    let blocks: Vec<(&str, &Block)> = chain
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(|block| (layer.name.as_str(), block)))
        .filter(|(_, block)| takes_a_key(block))
        .collect();
    let said = blocks.iter().any(|(_, block)| block.key.is_some());
    let heard = |n: usize, block: &Block| match named(block) {
        Some(pair) => asides.iter().filter(|aside| meet(aside.onto, pair)).copied().collect(),
        None if block.key.is_some() || (!said && n == 0) => asides.clone(),
        None => Vec::new(),
    };
    blocks
        .iter()
        .enumerate()
        .map(|(n, (layer, block))| Keyed {
            layer,
            block,
            hears: heard(n, block),
        })
        .collect()
}

fn set_key(track: TrackId, of: &Keyed<'_>, key: Option<String>) -> ProjectAction {
    crate::inserts::effects(
        Owner::Track(track),
        ChainAction::SetBlockKey {
            layer: of.layer.to_owned(),
            block: of.block.id.clone(),
            key,
        },
    )
}

/// `of` no longer keyed: the sends only it hears taken off.
fn unkeyed(all: &[Keyed<'_>], of: &Keyed<'_>) -> Vec<ProjectAction> {
    let others = |send: SendId| {
        all.iter()
            .any(|each| each.block.id != of.block.id && each.hears.iter().any(|aside| aside.id == send))
    };
    let alone = of.hears.iter().filter(|aside| !others(aside.id));
    alone.map(|aside| RoutingAction::RemoveSend { id: aside.id }.into()).collect()
}

/// The channels from the first to the last that `hears` land on.
fn span(hears: &[Aside]) -> Option<Channels> {
    let start = hears.iter().map(|aside| aside.onto.start).min()?;
    let end = hears.iter().map(|aside| aside.onto.start + aside.onto.count).max()?;
    Some(Channels { start, count: end - start })
}

/// `of` keyed by `from`, and by nothing else.
fn keyed_from(project: &ProjectState, track: TrackId, all: &[Keyed<'_>], of: &Keyed<'_>, from: TrackId) -> Vec<ProjectAction> {
    let mut actions = unkeyed(all, of);
    // Each other effect, held to the channels it hears now.
    let mut taken = Vec::new();
    for other in all.iter().filter(|other| other.block.id != of.block.id) {
        let Some(pair) = named(other.block).or_else(|| span(&other.hears)) else {
            continue;
        };
        taken.push(pair);
        if named(other.block).is_none() {
            actions.push(set_key(track, other, Some(key_of(pair))));
        }
    }
    let pairs = (sends::ASIDE.start..MOST_CHANNELS)
        .step_by(2)
        .map(|start| Channels { start, count: 2 });
    let mut free = pairs.filter(|pair| !taken.iter().any(|other| meet(*pair, *other)));
    let Some(channels) = free.next() else { return Vec::new() };
    let send = Send {
        // As loud whatever the source's fader does.
        tap: Tap::PreFader,
        ..Send::new(sends::fresh(project), from, Destination::Track { track, channels })
    };
    actions.push(RoutingAction::AddSend { send }.into());
    actions.push(set_key(track, of, Some(key_of(channels))));
    actions
}

/// An insert's "Key from" list: every other track, the one keying it
/// checked, those that would feed back dim. None on an effect that takes no
/// key, or on the master, which nothing sends to.
pub(crate) fn rows(project: &ProjectState, owner: Owner, block: &Block) -> Option<Row<Ask>> {
    let Owner::Track(track) = owner else { return None };
    let all = keyed(project, track);
    let of = all.iter().find(|each| each.block.id == block.id)?;
    let sources: Vec<TrackId> = of.hears.iter().map(|aside| aside.from).collect();
    let id = sends::fresh(project);
    let to = Destination::Track {
        track,
        channels: sends::ASIDE,
    };
    let targets: Vec<Target> = sends::others(project, track, |from| Send::new(id, from, to));
    let off = || {
        let mut off = unkeyed(&all, of);
        off.push(set_key(track, of, None));
        Edit::Together(off)
    };
    let mut list = sends::track_rows(project, &targets, &|from| match sources.contains(&from) {
        true => (true, off()),
        false => (false, Edit::Together(keyed_from(project, track, &all, of, from))),
    });
    if !sources.is_empty() {
        list.insert(
            0,
            Row::Pick {
                label: "Nothing".into(),
                checked: false,
                edit: off(),
            },
        );
    }
    let names: Vec<&str> = sources
        .iter()
        .filter_map(|from| project.tracks.get(*from))
        .map(|track| track.name.as_str())
        .collect();
    let label = if names.is_empty() {
        "Key from".to_owned()
    } else {
        format!("Key from: {}", names.join(", "))
    };
    Some(Row::Sub(label, list.into_iter().map(|row| row.map(&Ask::Edit)).collect()))
}

#[cfg(test)]
#[path = "tests/keying.rs"]
mod tests;
