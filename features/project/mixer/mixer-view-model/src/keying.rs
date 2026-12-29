//! Keying an effect from another track, asked from its insert ("Key from"):
//! a send from that track onto a pair of channels past the first, and the
//! effect told to listen to that pair, in one step. One source at a time:
//! another picked takes the first's place.
//!
//! An effect of ours listens to itself until it's told to listen to its key
//! ([`switches`]), so both go together: the switch on with the key, off
//! without it. Off matters as much: a gate listening to a key nothing feeds
//! never opens. So a source deleted lets go of what it keyed
//! ([`sources_gone`]), and an effect copied or moved to another track is
//! keyed there by the same source, or by nothing ([`rekeyed`]).
//!
//! What hears what is the engine's rule (`project-graph`'s `keyed`): a block
//! whose key is `sidechain:5-6` hears what lands on 5 and 6, one that only
//! says `sidechain` hears all of it, and where none says anything the first
//! that takes a key does. So when a second effect is given a key, one that
//! heard everything is held to what it had.

use effect_chains::{EffectChains, Owner};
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

/// A parameter that says what its effect listens to, 1 its key and 0 itself:
/// its name, and its place in the effect's list.
struct Switch {
    name: String,
    place: usize,
}

impl Switch {
    fn new(name: impl Into<String>, place: usize) -> Self {
        Self { name: name.into(), place }
    }

    /// Whether `block` has it on. A song from before effects kept names has
    /// it under its place, which counts while nothing is said under its name
    /// (as in [`Block::held`]; from 0 to 1, a switch is the same there).
    fn is_on(&self, block: &Block) -> bool {
        let value = block.params.get(&self.name).or_else(|| block.params.get(&self.place.to_string()));
        value.is_some_and(|value| *value >= 0.5)
    }
}

/// The switches of ours. The saturator has none: its key is one of the
/// things its modulation follows. The places stay: the effects' lists only
/// grow at their ends.
fn switches(block: &Block) -> Vec<Switch> {
    let bands = |id: &'static str, count: usize, first: usize, apart: usize| {
        (0..count).map(move |band| Switch::new(format!("{id}_{}", band + 1), first + band * apart))
    };
    let id = block.kind.processor();
    match id.id.as_str() {
        _ if id.format != Format::BuiltIn => Vec::new(),
        "comp" => std::iter::once(Switch::new("scsrc", 64))
            .chain(bands("mb_scsrc", 6, 86, 15))
            .collect(),
        "gate" => vec![Switch::new("key", 8), Switch::new("sidechain", 14)],
        "de-esser" => vec![Switch::new("key", 10)],
        "eq" => bands("dynkey", 24, 73, 21).collect(),
        _ => Vec::new(),
    }
}

/// Whether `block` listens to its key, should it have one.
fn listens(block: &Block) -> bool {
    let switches = switches(block);
    switches.is_empty() || switches.iter().any(|switch| switch.is_on(block))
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

/// `block` told to listen to its key; one that has a switch on already is
/// left as it was set (one band of an EQ keyed, the rest not).
fn told(owner: Owner, layer: &str, block: &Block) -> Option<ProjectAction> {
    (!listens(block)).then(|| {
        crate::inserts::effects(
            owner,
            ChainAction::EditBlock {
                layer: layer.to_owned(),
                block: block.id.clone(),
                changes: switches(block).into_iter().map(|switch| (switch.name, 1.0)).collect(),
                editor: None,
            },
        )
    })
}

/// `block` with no key, listening to itself.
fn left_alone(owner: Owner, layer: &str, block: &Block) -> Vec<ProjectAction> {
    let off = |switch: Switch| {
        let (layer, id) = (layer.to_owned(), block.id.clone());
        // Its name taken away would let what's kept under its place through.
        if block.params.contains_key(&switch.place.to_string()) {
            ChainAction::EditBlock {
                layer,
                block: id,
                changes: [(switch.name, 0.0)].into(),
                editor: None,
            }
        } else {
            ChainAction::ResetBlockParameter {
                layer,
                block: id,
                parameter: switch.name,
            }
        }
    };
    let on = switches(block).into_iter().filter(|switch| switch.is_on(block));
    let key = block.key.is_some().then(|| ChainAction::SetBlockKey {
        layer: layer.to_owned(),
        block: block.id.clone(),
        key: None,
    });
    let actions = key.into_iter().chain(on.map(off));
    actions.map(|action| crate::inserts::effects(owner, action)).collect()
}

/// `of` no longer keyed: the sends only it hears taken off.
fn unkeyed(all: &[Keyed<'_>], of: &Keyed<'_>) -> Vec<ProjectAction> {
    let alone = only_heard_by(all, of);
    alone.into_iter().map(|id| RoutingAction::RemoveSend { id }.into()).collect()
}

/// The sends nothing but `of` hears.
fn only_heard_by(all: &[Keyed<'_>], of: &Keyed<'_>) -> Vec<SendId> {
    let others = |send: SendId| {
        all.iter()
            .any(|each| each.block.id != of.block.id && each.hears.iter().any(|aside| aside.id == send))
    };
    of.hears.iter().map(|aside| aside.id).filter(|send| !others(*send)).collect()
}

/// The channels from the first to the last that `hears` land on.
fn span(hears: &[Aside]) -> Option<Channels> {
    let start = hears.iter().map(|aside| aside.onto.start).min()?;
    let end = hears.iter().map(|aside| aside.onto.start + aside.onto.count).max()?;
    Some(Channels { start, count: end - start })
}

/// `of` keyed by `from`, and by nothing else.
fn keyed_from(project: &ProjectState, track: TrackId, all: &[Keyed<'_>], of: &Keyed<'_>, from: TrackId) -> Vec<ProjectAction> {
    let gone = only_heard_by(all, of);
    let onto = keyed_onto(project, track, all, of, from, &gone);
    if onto.is_empty() {
        return onto;
    }
    unkeyed(all, of).into_iter().chain(onto).collect()
}

/// `of` keyed by `from` on a pair of channels nothing lands on once the
/// sends `gone` are. Nothing at all with no pair free.
fn keyed_onto(
    project: &ProjectState,
    track: TrackId,
    all: &[Keyed<'_>],
    of: &Keyed<'_>,
    from: TrackId,
    gone: &[SendId],
) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    let asides = asides(project, track);
    let mut taken: Vec<Channels> = asides
        .iter()
        .filter(|aside| !gone.contains(&aside.id))
        .map(|aside| aside.onto)
        .collect();
    // Each other effect, held to the channels it hears now.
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
        ..Send::new(sends::fresh(project), from, Destination::Track { track, channels }).beside()
    };
    actions.push(RoutingAction::AddSend { send }.into());
    actions.push(set_key(track, of, Some(key_of(channels))));
    actions.extend(told(Owner::Track(track), of.layer, of.block));
    actions
}

/// Whether `block` was given a key, or told to listen to one. One that only
/// hears a send because it's the first to take a key wasn't: that send may
/// be another pair of the track's sound.
fn is_keyed(block: &Block) -> bool {
    block.key.is_some() || (!switches(block).is_empty() && listens(block))
}

/// The tracks that key an effect of `owner`'s.
fn sources(project: &ProjectState, owner: Owner, block: &Block) -> Vec<TrackId> {
    let Owner::Track(track) = owner else { return Vec::new() };
    let all = keyed(project, track);
    let of = all.into_iter().find(|each| each.block.id == block.id);
    of.map(|of| of.hears.iter().map(|aside| aside.from).collect()).unwrap_or_default()
}

/// What taking these effects off `owner`'s chain takes off with them: the
/// sends nothing else there hears.
pub(crate) fn sends_gone(project: &ProjectState, owner: Owner, blocks: &[&Block]) -> Vec<ProjectAction> {
    let Owner::Track(track) = owner else { return Vec::new() };
    let going = |each: &Keyed<'_>| is_keyed(each.block) && blocks.iter().any(|block| block.id == each.block.id);
    let (going, staying): (Vec<_>, Vec<_>) = keyed(project, track).into_iter().partition(going);
    let mut sends: Vec<SendId> = going.iter().flat_map(|each| &each.hears).map(|aside| aside.id).collect();
    sends.sort();
    sends.dedup();
    sends.retain(|send| !staying.iter().any(|each| each.hears.iter().any(|aside| aside.id == *send)));
    sends.into_iter().map(|id| RoutingAction::RemoveSend { id }.into()).collect()
}

/// `placing` put copies of (or moved) effects from one chain onto others:
/// it, and what makes each `(block of the song, its chain, its id there)`
/// keyed where it now is by what keyed it before, or by nothing where that
/// can't reach it.
pub(crate) fn rekeyed(
    project: &ProjectState,
    placing: Vec<ProjectAction>,
    placed: &[(&Block, Owner, Owner, String)],
) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    // An effect there that hears its key without saying which: said now, or
    // the one placed would hear it too.
    let mut onto: Vec<TrackId> = Vec::new();
    for (block, _, to, _) in placed {
        if let Owner::Track(track) = to
            && is_keyed(block)
            && !onto.contains(track)
        {
            onto.push(*track);
        }
    }
    for track in &onto {
        let implicit = keyed(project, *track).into_iter().filter(|each| each.block.key.is_none());
        for each in implicit {
            actions.extend(span(&each.hears).map(|pair| set_key(*track, &each, Some(key_of(pair)))));
        }
    }
    actions.extend(placing);
    if !placed.iter().any(|(block, ..)| is_keyed(block)) {
        return actions;
    }
    // Refused already, it's refused when it's run, with its reason.
    let Ok(mut now) = concerned(project, placed).apply_all(&actions) else {
        return actions;
    };
    for (block, from, to, id) in placed.iter().filter(|(block, ..)| is_keyed(block)) {
        let Some((_, layer, there)) = id.parse().ok().and_then(|id| now.effects.block(id)) else {
            continue;
        };
        if from == to {
            // Beside the one it's a copy of, it hears what that one does.
            if let Owner::Track(track) = *to
                && block.key.is_none()
                && let Some(of) = keyed(project, track).iter().find(|each| each.block.id == block.id)
                && let Some(pair) = span(&of.hears)
            {
                let beside = Keyed {
                    layer,
                    block: there,
                    hears: Vec::new(),
                };
                actions.push(set_key(track, &beside, Some(key_of(pair))));
            }
            continue;
        }
        let source = sources(project, *from, block).first().copied().filter(|_| listens(block));
        let keyed_there = || {
            let Owner::Track(track) = *to else { return None };
            let from = source.filter(|from| *from != track)?;
            let all = keyed(&now, track);
            let of = all.iter().find(|each| each.block.id == *id)?;
            let onto = keyed_onto(&now, track, &all, of, from, &[]);
            let then = (!onto.is_empty()).then(|| now.apply_all(&onto).ok()).flatten()?;
            Some((onto, then))
        };
        if let Some((onto, then)) = keyed_there() {
            actions.extend(onto);
            now = then;
        } else {
            let alone = left_alone(*to, layer, there);
            now = now.apply_all(&alone).unwrap_or(now);
            actions.extend(alone);
        }
    }
    actions
}

/// The part of the song that placing effects is worked out on: its tracks
/// and items, its routing, and the chains they go from and to. The whole
/// song copied at each step held a long list up as it opened.
fn concerned(project: &ProjectState, placed: &[(&Block, Owner, Owner, String)]) -> ProjectState {
    let chains = project.effects.chains().iter();
    let chains = chains.filter(|owned| placed.iter().any(|(_, from, to, _)| [*from, *to].contains(&owned.owner)));
    ProjectState {
        tracks: project.tracks.clone(),
        items: project.items.clone(),
        routing: project.routing.clone(),
        effects: EffectChains::from_parts(chains.cloned(), |_| true),
        ..ProjectState::default()
    }
}

/// An effect made another (`replacing`) keeps its key if the new one takes
/// one, and lets its sends go if not.
pub(crate) fn replaced(project: &ProjectState, owner: Owner, block: &Block, replacing: ProjectAction) -> Vec<ProjectAction> {
    if !is_keyed(block) {
        return vec![replacing];
    }
    let heard = !sources(project, owner, block).is_empty();
    let mut actions = vec![replacing];
    let Some((now, id)) = project.apply_all(&actions).ok().zip(block.id.parse().ok()) else {
        return actions;
    };
    let Some((_, layer, new)) = now.effects.block(id) else {
        return actions;
    };
    if heard && takes_a_key(new) {
        actions.extend(told(owner, layer, new));
    } else {
        actions.extend(sends_gone(project, owner, &[block]));
        actions.extend(left_alone(owner, layer, new));
    }
    actions
}

/// `loading` put a preset's effects in a chain, set as where they were
/// saved: it, and what makes each listen as its track has it. One keyed here
/// stays keyed; one saved keyed that nothing feeds here listens to itself.
#[must_use]
pub fn loaded(project: &ProjectState, loading: Vec<ProjectAction>) -> Vec<ProjectAction> {
    let mut actions = loading;
    // Refused already, it's refused when it's run, with its reason.
    let Ok(now) = project.apply_all(&actions) else {
        return actions;
    };
    // A key can be a layer of the chain itself, which came with it.
    let within = |block: &Block| block.key.as_deref().is_some_and(|key| !key.starts_with("sidechain"));
    let changed = |owned: &&effect_chains::OwnedChain| project.effects.chain(owned.owner) != Some(&owned.chain);
    for owned in now.effects.chains().iter().filter(changed) {
        let fed: Vec<&str> = match owned.owner {
            Owner::Track(track) => keyed(&now, track)
                .into_iter()
                .filter(|each| !each.hears.is_empty())
                .map(|each| each.block.id.as_str())
                .collect(),
            _ => Vec::new(),
        };
        for layer in &owned.chain.lanes {
            for block in layer.blocks.iter().filter(|block| !within(block)) {
                let was = block.id.parse().ok().and_then(|id| project.effects.block(id));
                let was = was.filter(|(owner, ..)| *owner == owned.owner).map(|(.., was)| was);
                if was == Some(block) {
                    continue;
                }
                if !fed.contains(&block.id.as_str()) {
                    if is_keyed(block) {
                        actions.extend(left_alone(owned.owner, &layer.name, block));
                    }
                } else if was.is_some_and(|was| is_keyed(was) && listens(was)) {
                    actions.extend(told(owned.owner, &layer.name, block));
                }
            }
        }
    }
    actions
}

/// What only send `id` keyed lets go of its key: run with its removal.
pub(crate) fn send_gone(project: &ProjectState, id: SendId) -> Vec<ProjectAction> {
    let to = project.routing.send(id).and_then(Send::to_track_id);
    let unfed = |each: &Keyed<'_>| is_keyed(each.block) && !each.hears.is_empty() && each.hears.iter().all(|aside| aside.id == id);
    to.into_iter()
        .flat_map(|track| {
            let unfed = keyed(project, track).into_iter().filter(unfed);
            unfed.flat_map(move |each| left_alone(Owner::Track(track), each.layer, each.block))
        })
        .collect()
}

/// What the tracks `going` were the only ones to key lets go of its key:
/// run with their deletion, or a gate they opened never opens again.
#[must_use]
pub fn sources_gone(project: &ProjectState, going: &[TrackId]) -> Vec<ProjectAction> {
    let gone = |each: &Keyed<'_>| !each.hears.is_empty() && each.hears.iter().all(|aside| going.contains(&aside.from));
    let staying = project
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|track| !going.contains(track));
    let let_go = |track: TrackId| {
        let unfed = keyed(project, track).into_iter().filter(gone);
        unfed.flat_map(move |each| left_alone(Owner::Track(track), each.layer, each.block))
    };
    staying.flat_map(let_go).collect()
}

/// The closed picker needs the sources already connected, without
/// checking a proposed routing change for every track in the project.
pub fn key_title(project: &ProjectState, slot: u64) -> Option<String> {
    let (Owner::Track(track), _, block) = project.effects.block(slot)? else {
        return None;
    };
    let all = keyed(project, track);
    let of = all.iter().find(|each| each.block.id == block.id)?;
    Some(source_title(project, &listening_to(of)))
}

fn listening_to(of: &Keyed<'_>) -> Vec<TrackId> {
    // A send alone doesn't key a processor set to its internal detector.
    if listens(of.block) {
        of.hears.iter().map(|aside| aside.from).collect()
    } else {
        Vec::new()
    }
}

fn source_title(project: &ProjectState, sources: &[TrackId]) -> String {
    let names: Vec<&str> = sources
        .iter()
        .filter_map(|from| project.tracks.get(*from))
        .map(|track| track.name.as_str())
        .collect();
    if names.is_empty() {
        "Key from".to_owned()
    } else {
        format!("Key from: {}", names.join(", "))
    }
}

/// An insert's "Key from" list: every other track, the one keying it
/// checked, those that would feed back dim. None on an effect that takes no
/// key, or on the master, which nothing sends to.
pub(crate) fn rows(project: &ProjectState, owner: Owner, block: &Block) -> Option<Row<Ask>> {
    let Owner::Track(track) = owner else { return None };
    let all = keyed(project, track);
    let of = all.iter().find(|each| each.block.id == block.id)?;
    let sources = listening_to(of);
    let label = source_title(project, &sources);
    let id = sends::fresh(project);
    let to = Destination::Track {
        track,
        channels: sends::ASIDE,
    };
    let targets: Vec<Target> = sends::others(project, track, |from| Send::new(id, from, to));
    let off = || {
        let mut off = unkeyed(&all, of);
        off.extend(left_alone(owner, of.layer, of.block));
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
    Some(Row::Sub(label, list.into_iter().map(|row| row.map(&Ask::Edit)).collect()))
}

#[cfg(test)]
#[path = "tests/keying.rs"]
mod tests;
