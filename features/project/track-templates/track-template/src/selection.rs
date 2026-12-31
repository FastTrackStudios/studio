//! Chosen tracks filed into a template, everything else left as it is
//! ([`crate::organize`] is the whole song's): each goes in the folder its
//! name lands in, made (with the template's look) when it isn't there. A
//! name that matches nothing stays where it is, and no effect, level or
//! route is touched.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use mixer::MixerAction;
use track::{Track, TrackAction, TrackId, Tracks};

use crate::{Change, Fresh, Landing, Song, TemplateError, TemplateKey, TrackTemplate, land};

/// `chosen` filed into `template`'s folders, as ordinary actions: nothing
/// for the tracks already where they go, nor for those that match nothing.
/// A folder goes where the first track in it was.
///
/// # Errors
/// The template can't be used, or a chosen track isn't there.
pub fn file(template: &TrackTemplate, song: Song, chosen: &[TrackId], fresh: Fresh) -> Result<Vec<Change>, TemplateError> {
    template.check()?;
    if let Some(track) = chosen.iter().find(|track| song.tracks.get(**track).is_none()) {
        return Err(TemplateError::NoSuchTrack { track: *track });
    }
    let mut made = folders_there(template, song.tracks);
    // A track that is one of the template's folders isn't filed into itself.
    let folders: BTreeSet<TrackId> = made.values().copied().collect();
    let filed = song
        .tracks
        .all()
        .iter()
        .filter(|track| chosen.contains(&track.id) && !folders.contains(&track.id));
    let landings = land(template, filed.map(|track| (track.id, track.name.as_str())));

    let mut changes = Vec::new();
    let mut parents: BTreeMap<TrackId, Option<TrackId>> = song.tracks.all().iter().map(|track| (track.id, track.parent)).collect();
    let mut order: Vec<TrackId> = song.tracks.all().iter().map(|track| track.id).collect();
    let mut moving: BTreeSet<TrackId> = BTreeSet::new();
    for (id, landing) in landings {
        let folder = match landing {
            // One that has a folder already goes in it.
            Landing::Fill(key) if made.contains_key(&key) => Some(key),
            Landing::Fill(key) => template.folder_of(key),
            Landing::Inside(key) => Some(key),
            Landing::Unsorted => continue,
        };
        let mut parent = None;
        for key in folders_to(template, folder) {
            parent = Some(*made.entry(key).or_insert_with(|| {
                let new = TrackId(fresh());
                let want = template.track(key);
                changes.push(Change::Track(TrackAction::AddTrack {
                    track: Track {
                        parent,
                        ..Track::new(new, want.name.clone())
                    },
                }));
                if want.look.color.is_some() {
                    changes.push(Change::Mixer(MixerAction::SetColor {
                        id: new,
                        color: want.look.color,
                    }));
                }
                if want.look.icon.is_some() {
                    changes.push(Change::Mixer(MixerAction::SetIcon {
                        id: new,
                        icon: want.look.icon.clone(),
                    }));
                }
                let at = order.iter().position(|there| *there == id).expect("it's in the song");
                order.insert(at, new);
                parents.insert(new, parent);
                moving.insert(new);
                new
            }));
        }
        // A folder is never filed inside itself.
        let loops = parent.is_some_and(|parent| parent == id || song.tracks.is_within(parent, id));
        if parents[&id] != parent && !loops {
            parents.insert(id, parent);
            // After what's in the folder already.
            order.retain(|there| *there != id);
            order.push(id);
            moving.extend(
                song.tracks
                    .all()
                    .iter()
                    .map(|track| track.id)
                    .filter(|track| song.tracks.is_within(*track, id)),
            );
        }
    }
    changes.extend(moves(song.tracks, &parents, &order, &moving));
    Ok(changes)
}

/// The template's folders the song has already: a folder called the same
/// in the same place.
fn folders_there(template: &TrackTemplate, tracks: &Tracks) -> BTreeMap<TemplateKey, TrackId> {
    let all = tracks.all();
    let mut there: BTreeMap<TemplateKey, TrackId> = BTreeMap::new();
    for key in template.in_order().into_iter().filter(|key| !template.track(*key).transparent) {
        let parent = match template.folder_of(key).map(|folder| there.get(&folder)) {
            None => None,
            Some(Some(folder)) => Some(*folder),
            Some(None) => continue,
        };
        let is_it = |track: &&Track| {
            track.parent == parent && template.is_called(key, &track.name) && all.iter().any(|inside| inside.parent == Some(track.id))
        };
        if let Some(track) = all.iter().find(is_it) {
            there.insert(key, track.id);
        }
    }
    there
}

/// `folder` and the folders it's in, outermost first.
fn folders_to(template: &TrackTemplate, folder: Option<TemplateKey>) -> Vec<TemplateKey> {
    let mut path: Vec<TemplateKey> = core::iter::successors(folder, |key| template.folder_of(*key)).collect();
    path.reverse();
    path
}

/// The moves that put every track under its new parent: only the tracks
/// `moving` are moved, so the rest keep their order.
fn moves(tracks: &Tracks, parents: &BTreeMap<TrackId, Option<TrackId>>, order: &[TrackId], moving: &BTreeSet<TrackId>) -> Vec<Change> {
    fn walk(parent: Option<TrackId>, parents: &BTreeMap<TrackId, Option<TrackId>>, order: &[TrackId], out: &mut Vec<TrackId>) {
        for id in order.iter().filter(|id| parents[*id] == parent) {
            out.push(*id);
            walk(Some(*id), parents, order, out);
        }
    }
    let mut wanted = Vec::with_capacity(order.len());
    walk(None, parents, order, &mut wanted);

    // As the adds leave it: the new ones at the bottom.
    let old = tracks.all().iter().map(|track| (track.id, track.parent));
    let new = parents.keys().filter(|id| tracks.get(**id).is_none()).map(|id| (*id, parents[id]));
    let mut list: Vec<(TrackId, Option<TrackId>)> = old.chain(new).collect();
    let mut changes = Vec::new();
    // Each right after what comes before it, from the top: what isn't
    // moved is in order already.
    for (n, id) in wanted.iter().enumerate().filter(|(_, id)| moving.contains(id)) {
        let from = list.iter().position(|(there, _)| there == id).expect("listed");
        let was = list.remove(from);
        let to = match n.checked_sub(1) {
            None => 0,
            Some(before) => list.iter().position(|(there, _)| *there == wanted[before]).expect("listed") + 1,
        };
        list.insert(to, (*id, parents[id]));
        if from != to || was.1 != parents[id] {
            changes.push(Change::Track(TrackAction::MoveTrack {
                id: *id,
                to: to as u32,
                parent: parents[id],
            }));
        }
    }
    changes
}

/// The look a track called `name` takes from `template`: the nearest
/// colour and icon on the way to where it lands.
#[must_use]
pub fn look_of(template: &TrackTemplate, name: &str) -> mixer::Look {
    let path = template.find(name).unwrap_or_default();
    let nearest = |key: &TemplateKey| &template.track(*key).look;
    mixer::Look {
        color: path.iter().rev().find_map(|key| nearest(key).color),
        icon: path.iter().rev().find_map(|key| nearest(key).icon.clone()),
        ..mixer::Look::default()
    }
}
