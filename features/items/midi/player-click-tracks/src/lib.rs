//! [`player_click`] on a song's tracks. A click is any track with a click's
//! item on it, and a player's outputs are those the song says are for the
//! players' ears: what's between them, through sends and folders, is whose
//! click it is ([`heard`]). Asked for another subdivision ([`set`]), a click
//! one player hears is written again, and one that several hear is left to
//! the others.

#[cfg(test)]
mod tests;

use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemAction, ItemId};
use midi_conventions::Role;
use mixer::{MixerAction, StripId};
use player_click::{ClickError, Every, PlayersClick};
use project::{ProjectAction, ProjectState};
use routing::{Audience, Channels, Destination, RoutingAction, Send, SendId};
use signal::ChainAction;
use track::{Track, TrackAction, TrackId};

fn clicks_on(state: &ProjectState, track: TrackId) -> impl Iterator<Item = &Item> {
    state.items.on(track).filter(|item| Role::of(&item.data) == Some(Role::Click))
}

/// One way out of a click's track, and the players' outputs it comes to.
struct Way {
    /// The send it starts with; none: through its folder.
    first: Option<SendId>,
    /// Each with the track that goes to it.
    comes_to: Vec<(Channels, TrackId)>,
}

/// The players' outputs what leaves `from` by `first` comes to.
fn way(state: &ProjectState, from: TrackId, first: Option<SendId>) -> Way {
    let routing = &state.routing;
    let folder = |track: TrackId| state.tracks.get(track).and_then(|track| track.parent);
    let mut comes_to = Vec::new();
    let mut seen = vec![from];
    let mut left: Vec<TrackId> = Vec::new();
    let mut go = |at: TrackId, to: Destination, left: &mut Vec<TrackId>| match to {
        Destination::Track { track, .. } => left.push(track),
        Destination::Hardware { outputs } if routing.ears().audience(outputs) == Audience::Ears => comes_to.push((outputs, at)),
        Destination::Hardware { .. } => {}
    };
    match first.and_then(|id| routing.send(id)) {
        Some(send) => go(from, send.to, &mut left),
        None => left.extend(folder(from)),
    }
    while let Some(at) = left.pop() {
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        for send in routing.sends_from(at) {
            go(at, send.to, &mut left);
        }
        if routing.parent_send(at) {
            left.extend(folder(at));
        }
    }
    Way { first, comes_to }
}

/// Every way out of `track`.
fn ways(state: &ProjectState, track: TrackId) -> Vec<Way> {
    let folder = state.routing.parent_send(track).then_some(None);
    let sends = state.routing.sends_from(track).map(|send| Some(send.id));
    sends.chain(folder).map(|first| way(state, track, first)).collect()
}

fn count_of(ways: &[Way]) -> usize {
    let mut outputs: Vec<u32> = ways
        .iter()
        .flat_map(|way| &way.comes_to)
        .map(|(outputs, _)| outputs.start)
        .collect();
    outputs.sort_unstable();
    outputs.dedup();
    outputs.len()
}

/// The click each player hears, by their outputs. Outputs that no click
/// comes to aren't there.
pub fn heard(state: &ProjectState) -> Vec<PlayersClick> {
    let mut clicks: Vec<PlayersClick> = Vec::new();
    for track in state.tracks.all() {
        let Some(item) = clicks_on(state, track.id).next() else { continue };
        let ways = ways(state, track.id);
        let shared = count_of(&ways) > 1;
        for (outputs, by) in ways.iter().flat_map(|way| &way.comes_to) {
            if clicks.iter().any(|click| click.outputs == *outputs) {
                continue;
            }
            let name = match state.tracks.get(*by) {
                Some(bus) if bus.id != track.id => bus.name.clone(),
                Some(_) | None => format!("Outputs {}-{}", outputs.start + 1, outputs.start + outputs.count),
            };
            clicks.push(PlayersClick {
                outputs: *outputs,
                track: track.id,
                every: guide::every_of(&item.data),
                name,
                shared,
            });
        }
    }
    clicks.sort_by_key(|click| click.outputs.start);
    clicks
}

/// The click on `outputs` going `every` from now on: the actions that do it,
/// as one step; none where it goes so already.
///
/// # Errors
/// The outputs aren't a player's, no click comes to them, or it comes by a
/// way other players hear theirs by.
pub fn set(
    state: &ProjectState,
    outputs: Channels,
    every: Every,
    fresh: &mut dyn FnMut() -> u64,
) -> Result<Vec<ProjectAction>, ClickError> {
    if state.routing.ears().audience(outputs) != Audience::Ears {
        return Err(ClickError::NotAPlayers { outputs });
    }
    let click = heard(state)
        .into_iter()
        .find(|click| click.outputs == outputs)
        .ok_or(ClickError::NoClick { outputs })?;
    if click.every == every {
        return Ok(Vec::new());
    }
    if click.shared {
        return own(state, &click, every, fresh);
    }
    let mut actions = Vec::new();
    for item in clicks_on(state, click.track) {
        actions.push(ItemAction::RemoveItem { id: item.id }.into());
        actions.extend(again(state, item, click.track, every, fresh));
    }
    Ok(actions)
}

/// `item`'s click over the same stretch, going `every`, on `track`.
fn again(state: &ProjectState, item: &Item, track: TrackId, every: Every, fresh: &mut dyn FnMut() -> u64) -> Option<ProjectAction> {
    let written = guide::click_over(item.position, item.position + item.length, &state.tempo, every)?;
    Some(
        ItemAction::AddItem {
            item: written.item(ItemId(fresh()), track),
        }
        .into(),
    )
}

/// A click for the player who hears the shared `click`: its track again
/// beside it, on their way alone, and the shared one's way to them taken off.
fn own(state: &ProjectState, click: &PlayersClick, every: Every, fresh: &mut dyn FnMut() -> u64) -> Result<Vec<ProjectAction>, ClickError> {
    let from = state.tracks.get(click.track).expect("heard just now");
    let ways = ways(state, click.track);
    let way = ways
        .iter()
        .find(|way| way.comes_to.iter().any(|(outputs, _)| *outputs == click.outputs))
        .expect("heard just now");
    let send = way.first.and_then(|id| state.routing.send(id));
    let send = match send {
        Some(send) if way.comes_to.len() == 1 => send.clone(),
        Some(send) => {
            return Err(ClickError::WayShared {
                through: send.to_track_id().unwrap_or(click.track),
            });
        }
        None => {
            return Err(ClickError::WayShared {
                through: from.parent.unwrap_or(click.track),
            });
        }
    };
    let id = TrackId(fresh());
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track {
                parent: from.parent,
                ..Track::new(id, format!("Click {}", click.name))
            },
        }
        .into(),
    ];
    let strip = state.mixer.strip(from.id);
    let color = state.mixer.look(from.id).color;
    actions.push(
        MixerAction::SetVolume {
            id: StripId::Track(id),
            gain: strip.gain,
        }
        .into(),
    );
    if strip.muted {
        actions.push(
            MixerAction::SetMute {
                id: StripId::Track(id),
                muted: true,
            }
            .into(),
        );
    }
    if color.is_some() {
        actions.push(MixerAction::SetColor { id, color }.into());
    }
    if let Some(chain) = state.effects.chain(Owner::Track(from.id)) {
        let mut chain = chain.clone();
        for block in chain.lanes.iter_mut().flat_map(|layer| layer.blocks.iter_mut()) {
            block.id = fresh().to_string();
        }
        actions.push(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(id),
            action: ChainAction::ReplaceChain { chain },
        }));
    }
    let sent = Send {
        id: SendId(fresh()),
        from: id,
        ..send
    };
    for action in [
        RoutingAction::SetParentSend { track: id, on: false },
        RoutingAction::RemoveSend { id: send.id },
        RoutingAction::AddSend { send: sent },
        RoutingAction::SetEarsOnly { track: id, on: true },
    ] {
        actions.push(action.into());
    }
    actions.extend(clicks_on(state, from.id).filter_map(|item| again(state, item, id, every, fresh)));
    Ok(actions)
}
