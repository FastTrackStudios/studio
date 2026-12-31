//! What is heard of a song in a set: its reference recording alone, in
//! reference mode ([`reference_playback`]), and in its entry's key
//! ([`in_key`]), on a computer, a phone and in a browser; and nothing of its
//! sound where another app plays it ([`without_its_sound`]). Values only: the
//! project itself never changes.

use std::collections::BTreeSet;

use item::Items;
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use song_key::{Key, KeyChange, SongKeyAction};
use track::TrackId;

/// Whether a track's own name makes it a guide: the click, count-ins and
/// spoken cues a band plays to (`Guide`, `Click`, `Count-in`, `Cues`, any
/// case), or tagged `+G:GUIDE` or `+G:CLICK`.
fn names_a_guide(name: &str) -> bool {
    let plain: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let upper = name.to_ascii_uppercase();
    [
        "guide",
        "guides",
        "guidetrack",
        "click",
        "clicks",
        "clicktrack",
        "countin",
        "count",
        "cue",
        "cues",
    ]
    .contains(&plain.as_str())
        || upper.contains("+G:GUIDE")
        || upper.contains("+G:CLICK")
}

/// The reference tracks of `project`: each track named or tagged a
/// reference, and every track in one (a `Reference` folder's children).
pub fn reference_tracks(project: &ProjectState) -> BTreeSet<TrackId> {
    song_base::reference_tracks(&project.tracks)
}

/// The guide tracks of `project`, as [`reference_tracks`]: each named or
/// tagged a guide, and every track in a guide folder.
pub fn guide_tracks(project: &ProjectState) -> BTreeSet<TrackId> {
    song_base::tracks_named(&project.tracks, names_a_guide)
}

/// What the engine plays of `project` in reference mode: only the
/// reference tracks' sound, heard even where the session mutes them (the
/// tracks and the folders they're in unmuted), every item of a kind that
/// `sounds` (audio, MIDI) on any other track left out, so it's never
/// loaded or streamed. Everything else (lighting, video, the chart,
/// markers, the buses a reference is sent through) is the session's.
/// `None` when no reference track has anything that sounds: the song is
/// heard as its session says. With `guide`, its guide tracks are heard
/// too. Never a step in the song's history.
pub fn heard_by_reference(project: &ProjectState, sounds: impl Fn(&str) -> bool, guide: bool) -> Option<ProjectState> {
    let reference = reference_tracks(project);
    let all = project.items.all();
    if !all.iter().any(|item| reference.contains(&item.track) && sounds(&item.kind)) {
        return None;
    }
    let mut kept = reference;
    if guide {
        kept.extend(guide_tracks(project));
    }
    let mut heard = project.clone();
    heard.items = Items::from_items(all.iter().filter(|item| kept.contains(&item.track) || !sounds(&item.kind)).cloned());
    // Each track kept, and the folders it's in, heard.
    let mut unmute: BTreeSet<TrackId> = BTreeSet::new();
    for id in &kept {
        let mut at = Some(*id);
        while let Some(one) = at.filter(|one| unmute.insert(*one)) {
            at = project.tracks.get(one).and_then(|track| track.parent);
        }
    }
    for id in unmute {
        if heard.mixer.strip(id).muted {
            let action = ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(id),
                muted: false,
            });
            // A track that's there can always be unmuted.
            if let Ok(unmuted) = heard.apply(&action) {
                heard = unmuted;
            }
        }
    }
    Some(heard)
}

/// What the engine plays of `project` in reference mode, a playback
/// session: [`heard_by_reference`] (the song as its session says when it
/// has no reference), with no effect at all on any track, input, item or
/// the master, so no plug-in is ever made. Only the engine's copy: the
/// saved chains are the session's, back as they were when reference mode
/// is off.
pub fn reference_playback(project: &ProjectState, sounds: impl Fn(&str) -> bool, guide: bool) -> ProjectState {
    let mut heard = heard_by_reference(project, sounds, guide).unwrap_or_else(|| project.clone());
    heard.effects = Default::default();
    heard
}

/// What an engine plays of `project` while another app on this computer has
/// it open and plays its sound: nothing of a kind that `sounds` (audio,
/// MIDI) and no effect anywhere, so nothing is loaded or made for it;
/// everything else (lighting, video, the chart, markers) is the session's.
#[must_use]
pub fn without_its_sound(project: &ProjectState, sounds: impl Fn(&str) -> bool) -> ProjectState {
    let mut heard = project.clone();
    heard.items = Items::from_items(project.items.all().iter().filter(|item| !sounds(&item.kind)).cloned());
    heard.effects = Default::default();
    heard
}

/// The actions that put `project` in `key`: none when it's in it already;
/// the whole song's key changed (its items and chart moved with it) when
/// it has a key; when it has none, `own` (the song's key, from its file)
/// set first as its key from the start. None at all when neither says
/// what key the song is in: there's nothing to move from.
pub fn key_actions(project: &ProjectState, own: Option<Key>, key: Key) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    let from = match project.key.key() {
        Some(from) => from,
        None => match own {
            Some(own) => {
                actions.push(ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                    change: KeyChange { at: 0.0, key: own },
                }));
                own
            }
            None => return Vec::new(),
        },
    };
    if from.root != key.root {
        actions.push(ProjectAction::SongKey(SongKeyAction::ChangeSongKey {
            root: key.root,
            sharps: key.sharps,
        }));
    }
    actions
}

/// `project` as an entry of a set in `key` plays it ([`key_actions`]); as it
/// is when it can't be moved.
#[must_use]
pub fn in_key(project: &ProjectState, own: Option<Key>, key: Key) -> ProjectState {
    moved(project, own, key).unwrap_or_else(|| project.clone())
}

/// Standalone players have no document to transpose the notation for
/// them. Keep this temporary copy intact if any part of the move fails.
fn moved(project: &ProjectState, own: Option<Key>, key: Key) -> Option<ProjectState> {
    let from = project.key.key().or(own)?;
    let by = song_key::interval(from.root, key.root) as i8;
    let mut song = project.apply_all(&key_actions(project, own, key)).ok()?;
    if by == 0 {
        return Some(song);
    }
    if let Some(text) = &mut song.chart.text {
        *text = chart_editing::transpose(text, by).ok()?;
    }
    if project.chart.document.is_some() || chart_editing::chart_item(project).is_some() {
        let action = chart::ChartAction::TransposeChart { semitones: by, bars: None };
        // Keep the existing regions, tempo, item spans and track layout.
        for edit in session_chart::edit(project, &action).ok()? {
            match &edit {
                ProjectAction::SongChart(song_chart::SongChartAction::SetDocument { .. }) => {}
                ProjectAction::Item(item::ItemAction::SetItemData { id, .. })
                    if matches!(
                        midi_conventions::Role::of(&project.items.get(*id)?.data),
                        Some(midi_conventions::Role::Chart | midi_conventions::Role::ChartPart)
                    ) => {}
                _ => continue,
            }
            song = song.apply(&edit).ok()?;
        }
    }
    Some(song)
}

#[cfg(test)]
mod tests;
