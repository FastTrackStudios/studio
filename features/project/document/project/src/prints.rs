//! Post-insert prints replace the sources and inserts, leaving their fader live.
use crate::ProjectState;
use alloc::{collections::BTreeSet, vec, vec::Vec};
use item::{Item, ItemAction, KindValue};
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

/// Mark existing returns in the same document transaction as the source edit.
/// Loading a complete song adds the prints themselves, so has no prior source.
pub fn mark_changes(before: &ProjectState, after: &mut ProjectState) -> Result<(), item::ItemError> {
    if !before.items.all().iter().any(printed) {
        return Ok(());
    }
    let mut changed = BTreeSet::new();
    let mut faders = BTreeSet::new();
    for (a, b) in [(before, &*after), (&*after, before)] {
        if !a.items.shares(&b.items) {
            for i in a.items.all().iter().filter(|i| !printed(i)) {
                if b.items.get(i.id) != Some(i) {
                    changed.insert(i.track);
                }
            }
        }
        if a.effects != b.effects || a.compings != b.compings {
            for i in a.items.all().iter().filter(|i| !printed(i)) {
                let inserts = effect_chains::Owner::Item(i.id);
                let takes = crate::lanes::Owner::Item(i.id);
                if a.effects.chain(inserts) != b.effects.chain(inserts) || a.compings.get(takes) != b.compings.get(takes) {
                    changed.insert(i.track);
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
    let updates: Vec<_> = after
        .items
        .all()
        .iter()
        .filter(|i| {
            printed(i)
                && !stale(i)
                && before.items.get(i.id).is_some_and(printed)
                && (dirty.contains(&i.track) || before.tempo != after.tempo)
        })
        .map(|i| {
            let mut data = i.data.clone();
            data.insert("print_stale".into(), KindValue::Flag(true));
            ItemAction::SetItemData { id: i.id, data }
        })
        .collect();
    after.items.apply_each(&updates)
}
