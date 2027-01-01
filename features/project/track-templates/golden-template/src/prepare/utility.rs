//! The Utility folder (#668): the tracks that carry information rather
//! than sound, the lighting's and the patch changes', together in one
//! folder below the music. Made when a song has such a track at its top
//! level, never empty.
//!
//! The chart's folder isn't in it: it's drawn twice as tall right after the
//! Guide, the whole chart on its row (#1139). A light show saved in a file
//! of its own still is (`session_text::light_show`): the show's tracks may
//! be in this folder beside the song's own.

use item::ItemId;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

/// The folder's name (`session_text::light_show::UTILITY`).
pub const FOLDER: &str = "Utility";
/// The lighting's own folder (`show_import::drum_markers::IGNITION`): its
/// lighting and what triggers it, a drum hit's MIDI.
const LIGHTING: &str = "Ignition";
/// The kinds that carry information (`lighting_item::KIND`,
/// `patch_change::KIND`).
const KINDS: [&str; 2] = ["lighting", "patch-change"];

/// Whether the track `id` is the Utility folder: at the top level, so
/// named, and nothing on it.
#[must_use]
pub fn is_folder(state: &ProjectState, id: TrackId) -> bool {
    state
        .tracks
        .get(id)
        .is_some_and(|t| t.parent.is_none() && t.name.trim().eq_ignore_ascii_case(FOLDER))
        && state.items.on(id).next().is_none()
}

/// Whether the track `id` carries information: the lighting's folder, or a
/// track with items (its own, or its folder's) that are all lighting or
/// patch changes.
#[must_use]
pub fn is_information(state: &ProjectState, id: TrackId) -> bool {
    let Some(track) = state.tracks.get(id) else { return false };
    if track.name.trim() == LIGHTING {
        return true;
    }
    let mut kinds = state
        .items
        .all()
        .iter()
        .filter(|item| item.track == id || state.tracks.is_within(item.track, id))
        .map(|item| item.kind.as_str())
        .peekable();
    kinds.peek().is_some() && kinds.all(|kind| KINDS.contains(&kind))
}

/// Every top-level information track moved into the Utility folder, made
/// when there's none, in the order they had: nothing when none is outside it.
/// `fresh` gives new ids.
#[must_use]
pub fn gather(state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> Vec<ProjectAction> {
    let tracks = state.tracks.all();
    let outside: Vec<TrackId> = tracks
        .iter()
        .filter(|t| t.parent.is_none() && !is_folder(state, t.id) && is_information(state, t.id))
        .map(|t| t.id)
        .collect();
    if outside.is_empty() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let folder = tracks.iter().find(|t| is_folder(state, t.id)).map_or_else(
        || {
            let id = loop {
                let id = fresh();
                if state.tracks.get(TrackId(id)).is_none() && state.items.get(ItemId(id)).is_none() {
                    break TrackId(id);
                }
            };
            actions.push(ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(id, FOLDER),
            }));
            id
        },
        |t| t.id,
    );
    // The list as it is to be: each moved with what's in it, after what the
    // folder has.
    let is_moving = |id: TrackId| outside.iter().any(|top| *top == id || state.tracks.is_within(id, *top));
    let was: Vec<(TrackId, Option<TrackId>)> = tracks
        .iter()
        .map(|t| (t.id, t.parent))
        .chain(state.tracks.get(folder).is_none().then_some((folder, None)))
        .collect();
    let mut order: Vec<(TrackId, Option<TrackId>)> = was.iter().copied().filter(|(id, _)| !is_moving(*id)).collect();
    let end = order
        .iter()
        .rposition(|(id, _)| *id == folder || state.tracks.is_within(*id, folder))
        .map_or(order.len(), |at| at + 1);
    let moving = was
        .iter()
        .filter(|(id, _)| is_moving(*id))
        .map(|(id, parent)| (*id, parent.or(Some(folder))));
    order.splice(end..end, moving);
    let mut state = match state.apply_all(&actions) {
        Ok(made) => made,
        Err(_) => return Vec::new(),
    };
    for (to, (id, parent)) in order.into_iter().enumerate() {
        if state.tracks.all().get(to).map(|t| (t.id, t.parent)) == Some((id, parent)) {
            continue;
        }
        let Ok(to) = u32::try_from(to) else { return Vec::new() };
        let step = ProjectAction::Track(TrackAction::MoveTrack { id, to, parent });
        match state.apply(&step) {
            Ok(next) => state = next,
            Err(_) => return Vec::new(),
        }
        actions.push(step);
    }
    actions
}
