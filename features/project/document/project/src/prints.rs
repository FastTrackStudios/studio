//! Post-insert prints replace the sources and inserts, leaving their fader live.
use crate::ProjectState;
use alloc::{collections::BTreeSet, vec, vec::Vec};
use item::{Item, ItemAction, ItemId, KindValue};
use track::TrackId;

pub fn printed(i: &Item) -> bool {
    i.kind == "audio" && i.data.get("freeze_post_fx") == Some(&KindValue::Flag(true))
}
pub fn stale(i: &Item) -> bool {
    i.data.get("print_stale") == Some(&KindValue::Flag(true))
}

pub fn path(song: &ProjectState, start: TrackId) -> BTreeSet<TrackId> {
    let mut seen = BTreeSet::new();
    let mut queue = vec![start];
    while let Some(t) = queue.pop() {
        if !seen.insert(t) {
            continue;
        }
        if song.routing.parent_send(t)
            && let Some(p) = song.tracks.get(t).and_then(|t| t.parent)
        {
            queue.push(p)
        }
        queue.extend(
            song.routing
                .sends_from(t)
                .filter(|s| s.audio.is_some())
                .filter_map(|s| s.to_track_id()),
        );
    }
    seen
}

pub fn returns(song: &ProjectState, start: TrackId) -> Vec<&Item> {
    path(song, start)
        .into_iter()
        .flat_map(|id| song.items.on(id))
        .filter(|i| printed(i))
        .collect()
}

/// A live path may overlap another. Restore only the last user's return,
/// and never enable something the user had muted by hand.
pub fn owners(i: &Item) -> BTreeSet<u64> {
    match i.data.get("live_from") {
        Some(KindValue::Text(s)) => s.split_whitespace().filter_map(|n| n.parse().ok()).collect(),
        _ => BTreeSet::new(),
    }
}
pub fn switch(song: &ProjectState, start: TrackId, live: bool) -> Vec<ItemAction> {
    use alloc::string::ToString;
    let mut out = vec![];
    let prints = if live {
        returns(song, start)
    } else {
        song.items
            .all()
            .iter()
            .filter(|i| printed(i) && owners(i).contains(&start.0))
            .collect()
    };
    for i in prints {
        let mut set = owners(i);
        if live {
            if i.muted && set.is_empty() {
                continue;
            }
            set.insert(start.0);
        } else {
            set.remove(&start.0);
        }
        let mut data = i.data.clone();
        if set.is_empty() {
            data.remove("live_from");
        } else {
            data.insert(
                "live_from".into(),
                KindValue::Text(set.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")),
            );
        }
        if data != i.data {
            out.push(ItemAction::SetItemData { id: i.id, data })
        }
        if i.muted == set.is_empty() {
            out.push(ItemAction::SetItemMute {
                id: i.id,
                muted: !set.is_empty(),
            })
        }
    }
    out
}

impl ProjectState {
    /// Added, changed and removed items, in id order. Both lists already
    /// have that order, so each item need only be compared once.
    pub fn changed_items(&self, after: &Self) -> Vec<ItemId> {
        after.items.changed_since(&self.items).into_owned()
    }
}

/// Mark existing returns in the same document transaction as the source edit.
/// Give the writer the same item changes, including the returns just marked.
pub fn mark_changes(before: &ProjectState, after: &mut ProjectState) -> Result<Vec<ItemId>, item::ItemError> {
    let mut ids = before.changed_items(after);
    let processors_changed = before.effects != after.effects || before.compings != after.compings;
    let mut changed = BTreeSet::new();
    let mut faders = BTreeSet::new();
    for (a, b) in [(before, &*after), (&*after, before)] {
        // Both ends of a move matter, including a source now gone.
        for id in &ids {
            if let Some(i) = a.items.get(*id).filter(|i| !printed(i)) {
                changed.insert(i.track);
            }
        }
        if processors_changed {
            // Look at owners that actually have inserts or takes. The
            // reverse pass below also covers owners that lost their last one.
            for owned in a.effects.chains() {
                if let effect_chains::Owner::Item(id) = owned.owner
                    && b.effects.chain(owned.owner) != Some(&owned.chain)
                    && let Some(item) = a.items.get(id).filter(|i| !printed(i))
                {
                    changed.insert(item.track);
                }
            }
            for owned in a.compings.all() {
                if let crate::lanes::Owner::Item(id) = owned.owner
                    && b.compings.get(owned.owner) != Some(&owned.comping)
                    && let Some(item) = a.items.get(id).filter(|i| !printed(i))
                {
                    changed.insert(item.track);
                }
            }
        }
        for t in a.tracks.all() {
            let id = t.id;
            let owner = effect_chains::Owner::Track(id);
            let x = a.mixer.strip(id);
            let y = b.mixer.strip(id);
            if x.trim != y.trim
                || a.effects.chain(owner) != b.effects.chain(owner)
                || a.compings.get(crate::lanes::Owner::Track(id)) != b.compings.get(crate::lanes::Owner::Track(id))
            {
                changed.insert(id);
            }
            if x.gain != y.gain
                || x.pan != y.pan
                || x.muted != y.muted
                || x.inverted != y.inverted
                || x.width != y.width
                || a.routing.parent_send(id) != b.routing.parent_send(id)
                || Some(t.parent) != b.tracks.get(id).map(|u| u.parent)
                || placed(a, id).ne(placed(b, id))
            {
                faders.insert(id);
            }
            if !a.routing.receives(id).eq(b.routing.receives(id)) {
                changed.insert(id);
            }
        }
        if a.automation != b.automation || a.automation_items != b.automation_items {
            for e in a.automation.envelopes() {
                if (b.automation.get(e.id) != Some(e) || a.automation_items != b.automation_items)
                    && let Some(automation::ModeOwner::Track(t)) = a.mode_owner(&e.target)
                {
                    if matches!(e.target.holder, parameters::Holder::Track(_)) {
                        faders.insert(t);
                    } else {
                        changed.insert(t);
                    }
                }
            }
        }
    }
    let mut dirty = BTreeSet::new();
    for song in [before, &*after] {
        for &id in &changed {
            dirty.extend(path(song, id))
        }
        for &id in &faders {
            dirty.extend(path(song, id).into_iter().filter(|t| *t != id))
        }
    }
    let tempo_changed = before.tempo != after.tempo;
    if dirty.is_empty() && !tempo_changed {
        return Ok(ids);
    }
    let updates: Vec<_> = after
        .items
        .all()
        .iter()
        // By its track first: reading every item's fields to find the prints
        // was 17 ms of each move in a song of 25,000 items.
        .filter(|i| (tempo_changed || dirty.contains(&i.track)) && printed(i) && !stale(i) && before.items.get(i.id).is_some_and(printed))
        .map(|i| {
            let mut data = i.data.clone();
            ids.push(i.id);
            data.insert("print_stale".into(), KindValue::Flag(true));
            ItemAction::SetItemData { id: i.id, data }
        })
        .collect();
    after.items.apply_each(&updates)?;
    if !updates.is_empty() {
        ids.sort_unstable();
        ids.dedup();
    }
    Ok(ids)
}

/// What the mix snapshots placed in the song do to `track`'s fader.
fn placed(song: &ProjectState, track: track::TrackId) -> impl Iterator<Item = Option<Vec<curve::Point>>> + '_ {
    use automation::Target;
    [Target::Volume(track), Target::Pan(track), Target::Width(track)]
        .into_iter()
        .map(|target| song.placed_ride(&target.address()))
}

#[test]
fn a_fader_only_invalidates_returns_downstream_of_its_track() {
    use track::Track;
    let tracks = [
        Track::new(TrackId(1), "Bus"),
        Track {
            parent: Some(TrackId(1)),
            ..Track::new(TrackId(2), "Input")
        },
        Track::new(TrackId(3), "Other"),
    ];
    let items = (1..=3).map(|id| {
        let mut item = Item::new(ItemId(id), TrackId(id), "audio", 0., 1.);
        item.data.insert("freeze_post_fx".into(), KindValue::Flag(true));
        item
    });
    let song = ProjectState::from_parts(tracks, items);
    let move_fader = |id| {
        let mut after = song.apply(&mixer::MixerAction::SetVolume { id, gain: 0.6 }.into()).unwrap();
        mark_changes(&song, &mut after).unwrap();
        after
    };
    assert!(move_fader(mixer::StripId::MASTER).items.shares(&song.items));
    let moved = move_fader(TrackId(2).into());
    assert_eq!(
        [1, 2, 3].map(|id| stale(moved.items.get(ItemId(id)).unwrap())),
        [true, false, false]
    );
}

#[test]
fn a_move_writes_only_its_item_and_the_prints_at_both_ends() {
    let tracks = (1..=3).map(|id| track::Track::new(TrackId(id), "Track"));
    let items = (1..=5).map(|id| {
        let mut i = Item::new(ItemId(id), TrackId(id.min(3)), "audio", 0., 1.);
        if id <= 3 {
            i.data.insert("freeze_post_fx".into(), KindValue::Flag(true));
        }
        i
    });
    let song = ProjectState::from_parts(tracks, items);
    let mut moved = song
        .apply(
            &ItemAction::MoveItem {
                id: ItemId(4),
                track: TrackId(1),
                position: 2.,
            }
            .into(),
        )
        .unwrap();
    let ids = mark_changes(&song, &mut moved).unwrap();
    assert_eq!(ids, [ItemId(1), ItemId(3), ItemId(4)]);
    assert_eq!(ids, song.changed_items(&moved));
    assert_eq!(ids, moved.changed_items(&song));
}

#[test]
fn the_item_difference_includes_insertions_and_removals_between_kept_items_and_at_the_ends() {
    let song = |ids: &[u64]| {
        ProjectState::from_parts(
            [track::Track::new(TrackId(1), "Track")],
            ids.iter().map(|&id| Item::new(ItemId(id), TrackId(1), "audio", 0., 1.)),
        )
    };
    let a = song(&[1, 3, 5, 7, 9]);
    let b = song(&[2, 3, 4, 7, 8]);
    let ids = [1, 2, 4, 5, 8, 9].map(ItemId);
    assert_eq!(a.changed_items(&b), ids);
    assert_eq!(b.changed_items(&a), ids);
    assert!(a.changed_items(&a).is_empty());
}
