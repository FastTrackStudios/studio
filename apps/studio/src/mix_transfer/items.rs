//! Copy performances into existing strips without importing another mixer.
use super::*;
use item::{ItemId, KindData, KindValue};
use parameters::Holder;
use project::{Parts, lanes::Owner};
use std::collections::{BTreeMap, BTreeSet};
use track::Track;

fn points(map: &tempo_map::TempoMap) -> &[tempo_map::TempoPoint] {
    let points = map.points();
    match points {
        [first, rest @ ..]
            if first.at == 0.
                && first.bpm == map.bpm
                && first.signature.is_none_or(|s| s == map.signature)
                && first.shape == tempo_map::TempoShape::Hold =>
        {
            rest
        }
        _ => points,
    }
}

fn resolve(data: &mut KindData, folder: &Path, paths: &mut BTreeMap<String, String>) -> Result<(), String> {
    if let Some(KindValue::Text(path)) = data.get_mut("source") {
        if !paths.contains_key(path) {
            let file = folder.join(&*path);
            if !file.is_file() {
                return Err(format!("Missing recording {}", file.display()));
            }
            paths.insert(
                path.clone(),
                file.canonicalize().map_err(|e| e.to_string())?.to_string_lossy().into_owned(),
            );
        }
        *path = paths[path].clone();
    }
    Ok(())
}

pub(crate) fn plan(
    source: &ProjectState,
    target: &ProjectState,
    path: &str,
    mapping: &Mapping,
    archive: &[TrackId],
) -> Result<transfer::Plan, String> {
    if source.tempo.bpm != target.tempo.bpm
        || source.tempo.signature != target.tempo.signature
        || points(&source.tempo) != points(&target.tempo)
    {
        return Err("Tempo or meter changes differ. Align the songs first.".into());
    }
    let folder = Path::new(path.trim()).parent().ok_or("Choose a source file")?;
    let mut dest = Parts::from(target.clone());
    let mut map = mapping.clone();
    let replaced: BTreeSet<_> = map.values().copied().collect();
    if replaced.len() != map.len() || replaced.iter().any(|id| target.tracks.get(*id).is_none()) {
        return Err("Choose a different existing destination for each track".into());
    }
    let mut last = dest.tracks.iter().map(|e| e.track.id.0).max().unwrap_or_default();
    if !archive.is_empty() {
        last = last.checked_add(1).ok_or("No available track ID")?;
        let parent = TrackId(last);
        let mut entry = project::TrackEntry::from(Track::new(parent, "from the comped file"));
        entry.strip.muted = true;
        dest.tracks.push(entry);
        for id in archive {
            let track = source.tracks.get(*id).ok_or("Unknown source track")?;
            last = last.checked_add(1).ok_or("No available track ID")?;
            let mut added = Track::new(TrackId(last), track.name.clone());
            added.parent = Some(parent);
            if map.insert(*id, added.id).is_some() {
                return Err("Choose either a destination or a muted copy".into());
            }
            dest.tracks.push(added.into());
        }
    }
    if map.keys().any(|id| source.tracks.get(*id).is_none()) {
        return Err("Unknown source track".into());
    }
    let mut next = dest.items.iter().map(|i| i.id.0).max().unwrap_or_default();
    let mut group = dest.items.iter().filter_map(|i| i.group).max().unwrap_or_default();
    let mut envelope = dest.envelopes.iter().map(|e| e.id.0).max().unwrap_or_default();
    let removed: BTreeSet<_> = dest.items.iter().filter(|i| replaced.contains(&i.track)).map(|i| i.id).collect();
    dest.items.retain(|i| !removed.contains(&i.id));
    dest.compings.retain(|c| match c.owner {
        Owner::Track(t) => !replaced.contains(&t),
        Owner::Item(i) => !removed.contains(&i),
    });
    let ride = |h: &Holder| match h {
        Holder::Item(i) | Holder::Take { item: i, .. } => Some(ItemId(*i)),
        _ => None,
    };
    let dropped: BTreeSet<_> = dest
        .envelopes
        .iter()
        .filter(|e| ride(&e.target.holder).is_some_and(|id| removed.contains(&id)))
        .map(|e| e.id)
        .collect();
    dest.envelopes.retain(|e| !dropped.contains(&e.id));
    if dest.automation_items.items().iter().any(|a| dropped.contains(&a.envelope)) {
        return Err("Destination has pooled item automation".into());
    }
    let mut ids = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut groups = BTreeMap::new();
    for original in source.items.all() {
        let Some(&track) = map.get(&original.track) else { continue };
        let mut item = original.clone();
        item.track = track;
        next = next.checked_add(1).ok_or("No available item ID")?;
        item.id = ItemId(next);
        ids.insert(original.id, item.id);
        if let Some(old) = item.group {
            if let std::collections::btree_map::Entry::Vacant(e) = groups.entry(old) {
                group = group.checked_add(1).ok_or("No available group ID")?;
                e.insert(group);
            }
            item.group = Some(groups[&old]);
        }
        resolve(&mut item.data, folder, &mut paths)?;
        for take in &mut item.takes {
            resolve(&mut take.data, folder, &mut paths)?;
        }
        dest.items.push(item);
    }
    for c in source.compings.all() {
        let owner = match c.owner {
            Owner::Track(t) => map.get(&t).copied().map(Owner::Track),
            Owner::Item(i) => ids.get(&i).copied().map(Owner::Item),
        };
        if let Some(owner) = owner {
            dest.compings.push(project::lanes::OwnedComping {
                owner,
                comping: c.comping.clone(),
            });
        }
    }
    for e in source.automation.envelopes() {
        let Some(id) = ride(&e.target.holder).and_then(|i| ids.get(&i)) else {
            continue;
        };
        if source.automation_items.items().iter().any(|a| a.envelope == e.id) {
            return Err("Source has pooled item automation".into());
        }
        let mut new = e.clone();
        envelope = envelope.checked_add(1).ok_or("No available envelope ID")?;
        new.id = automation::EnvelopeId(envelope);
        match &mut new.target.holder {
            Holder::Item(i) | Holder::Take { item: i, .. } => *i = id.0,
            _ => unreachable!("only item and take rides selected"),
        }
        dest.envelopes.push(new);
    }
    if ids.is_empty() {
        return Err("Select tracks containing items".into());
    }
    let wanted = ProjectState::from(dest);
    let actions = session_text::changes(target, &wanted);
    if target.apply_all(&actions).map_err(|e| e.to_string())? != wanted {
        return Err("This selection cannot be transferred completely".into());
    }
    Ok(transfer::Plan {
        actions,
        notices: vec![format!(
            "Matching tempo · {} items replace {} · {} recordings · {} muted copies",
            ids.len(),
            removed.len(),
            paths.len(),
            archive.len()
        )],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use item::Item;
    #[test]
    fn transfer_items_keeps_timing_and_refuses_mismatched_maps() {
        let id = TrackId(1);
        let mut clip = Item::new(ItemId(1), id, "midi", 2., 3.);
        clip.fade_in.seconds = 0.03;
        clip.offset = 1.;
        let mut source = ProjectState::from_parts([Track::new(id, "Kit")], [clip.clone()]);
        let target = ProjectState::from_parts([Track::new(TrackId(2), "Kit")], []);
        let mapping = Mapping::from([(id, TrackId(2))]);
        let copy = plan(&source, &target, "song.session", &mapping, &[]).unwrap();
        let after = target.apply_all(&copy.actions).unwrap();
        clip.track = TrackId(2);
        assert_eq!(after.items.all(), [clip]);
        assert_eq!(after.tracks, target.tracks);
        let copy = plan(&source, &target, "song.session", &Mapping::new(), &[id]).unwrap();
        let after = target.apply_all(&copy.actions).unwrap();
        assert!(after.mixer.strip(TrackId(3)).muted);
        assert_eq!(after.tracks.get(TrackId(4)).unwrap().parent, Some(TrackId(3)));
        assert!(plan(&source, &target, "song.session", &mapping, &[id]).is_err());
        source.tempo.bpm += 1.;
        assert!(plan(&source, &target, "song.session", &mapping, &[]).is_err());
    }
}
