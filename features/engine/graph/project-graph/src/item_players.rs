//! Give each audio item with inserts its own input to the track. Every
//! player is scheduled before playback. The insert keeps processing silence
//! after the clip ends so its tail mixes with later clips, and the normal
//! graph compensation aligns this path with the track's other players.
use item::ItemId;
use std::collections::BTreeMap;

use super::*;

/// Extra audio player addresses. The engine keys players by (track, kind).
/// Reserve unused numbers only for player nodes, never for strips, faders
/// or document tracks. Keep an item's address stable when a neighbour gains FX.
#[derive(Default)]
pub struct ItemPlayers {
    by_track: BTreeMap<TrackId, Vec<(TrackId, ItemId)>>,
    by_player: BTreeMap<TrackId, (TrackId, ItemId)>,
    separate: BTreeMap<ItemId, TrackId>,
}

impl ItemPlayers {
    pub fn new(project: &ProjectState) -> Self {
        let mut players = Self::default();
        for owned in project.effects.chains() {
            let Chain::Item(id) = owned.owner else { continue };
            let Some(item) = project.items.get(id).filter(|item| item.kind == "audio") else {
                continue;
            };
            if effects::of(&owned.chain, owned.owner).is_empty() {
                continue;
            }
            let mut address = TrackId(u64::MAX - id.0);
            while project.tracks.get(address).is_some() || players.by_player.contains_key(&address) {
                address.0 = address.0.wrapping_sub(1);
            }
            players.by_track.entry(item.track).or_default().push((address, id));
            players.by_player.insert(address, (item.track, id));
            players.separate.insert(id, address);
        }
        players
    }
    pub fn is_empty(&self) -> bool {
        self.by_player.is_empty()
    }

    pub fn on(&self, track: TrackId) -> &[(TrackId, ItemId)] {
        self.by_track.get(&track).map_or(&[], Vec::as_slice)
    }
    pub fn addresses(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.by_player.keys().copied()
    }

    pub fn schedules(&self) -> Schedules<'_> {
        Schedules {
            players: self,
            pending: BTreeMap::new(),
        }
    }

    /// Use this plan for both the graph and the schedules of its players.
    pub fn describe(&self, project: &ProjectState, makes: &Makes<'_>, device: bool) -> Description<Role> {
        build(project, makes, device, self)
    }
}

/// Split a track once, after comping, so neighbours still take part in
/// crossfades and each clip reaches precisely one player.
pub struct Schedules<'a> {
    players: &'a ItemPlayers,
    pending: BTreeMap<TrackId, Vec<item::Item>>,
}

impl Schedules<'_> {
    pub fn for_player(&mut self, address: TrackId, kind: &str, read: impl FnOnce(TrackId) -> Vec<item::Item>) -> Vec<item::Item> {
        if kind != "audio" || self.players.is_empty() {
            return read(address);
        }
        if let Some(items) = self.pending.remove(&address) {
            return items;
        }
        let track = self.players.by_player.get(&address).map_or(address, |&(real, _)| real);
        let separate = self.players.on(track);
        if separate.is_empty() {
            return read(track);
        }
        self.pending.insert(track, Vec::new());
        for &(player, _) in separate {
            self.pending.insert(player, Vec::new());
        }
        for item in read(track) {
            let player = self.players.separate.get(&item.id).copied().unwrap_or(track);
            self.pending.entry(player).or_default().push(item);
        }
        self.pending.remove(&address).unwrap_or_default()
    }
}
