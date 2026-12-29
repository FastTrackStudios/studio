//! What a long press offers, where the desktop has a key for it: each is
//! what that key's command asks for now, and one with nothing to do isn't
//! offered.

use key_bindings::Command;
use project::ProjectState;
use timeline::Timeline;

use crate::Edit;
use crate::commands::{Asked, Now, resolve};

/// One line of the menu, and what choosing it sends, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub command: Command,
    pub label: &'static str,
    pub edits: Vec<Edit>,
}

/// For the items selected.
#[must_use]
pub fn for_items(project: &ProjectState, timeline: &Timeline) -> Vec<Offer> {
    let selected: Vec<&item::Item> = timeline.presence.items.iter().filter_map(|id| project.items.get(*id)).collect();
    if selected.is_empty() {
        return Vec::new();
    }
    let cursor = timeline.presence.edit_cursor;
    let crossed = selected.iter().any(|item| item.position < cursor && cursor < item.end());
    let several = selected.len() > 1;
    let muted = selected.iter().all(|item| item.muted);
    let lines = [
        (crossed, Command::SplitAtCursor, "Split at the playhead"),
        (true, Command::DuplicateItems, "Duplicate"),
        (true, Command::MuteSelectedItems, if muted { "Unmute" } else { "Mute" }),
        (crossed, Command::FadeInToCursor, "Fade in to the playhead"),
        (crossed, Command::FadeOutFromCursor, "Fade out from the playhead"),
        (several, Command::JoinItems, "Join"),
        (true, Command::DeleteSelectedItems, "Delete"),
    ];
    offered(lines, project, timeline)
}

/// For a place on empty lanes or the ruler, `at` seconds into the song.
#[must_use]
pub fn for_place(project: &ProjectState, timeline: &Timeline, at: f64) -> Vec<Offer> {
    let mut there = timeline.clone();
    there.presence.edit_cursor = at;
    offered([(true, Command::InsertMarker, "Marker here")], project, &there)
}

fn offered(lines: impl IntoIterator<Item = (bool, Command, &'static str)>, project: &ProjectState, timeline: &Timeline) -> Vec<Offer> {
    let lines = lines.into_iter().filter(|(possible, ..)| *possible);
    lines
        .map(|(_, command, label)| Offer {
            command,
            label,
            edits: asked(command, project, timeline),
        })
        .filter(|offer| !offer.edits.is_empty())
        .collect()
}

/// What the command's key would send, with nothing playing: at the edit
/// cursor, which is where a finger put the playhead.
fn asked(command: Command, project: &ProjectState, timeline: &Timeline) -> Vec<Edit> {
    let now = Now {
        project,
        timeline,
        playing: false,
        looping: false,
        metronome: false,
        playhead: timeline.presence.edit_cursor,
        loop_range: None,
        held: &[],
        held_from: None,
    };
    let edits = resolve(command, &now).into_iter().filter_map(|asked| match asked {
        Asked::Edit(edit) => Some(edit),
        _ => None,
    });
    edits.collect()
}

#[cfg(test)]
mod tests {
    use audio_item::AudioItem;
    use item::{ItemAction, ItemId};
    use marker::MarkerAction;
    use project::ProjectAction;
    use track::{Track, TrackAction, TrackId};

    use super::*;

    const RIFF: ItemId = ItemId(11);

    /// One track with an item on it, 2 s to 6 s, selected; the playhead at `cursor`.
    fn song(cursor: f64) -> (ProjectState, Timeline) {
        let track = Track::new(TrackId(2), "Bass");
        let item = AudioItem::new("bass.wav").item(RIFF, TrackId(2), 2.0, 4.0);
        let actions: [ProjectAction; 2] = [TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()];
        let project = ProjectState::default().apply_all(&actions).expect("the project builds");
        let mut timeline = Timeline::default();
        timeline.presence.items = vec![RIFF];
        timeline.presence.edit_cursor = cursor;
        (project, timeline)
    }

    fn offered((project, timeline): &(ProjectState, Timeline)) -> Vec<Command> {
        for_items(project, timeline).into_iter().map(|offer| offer.command).collect()
    }

    #[test]
    fn nothing_selected_offers_nothing() {
        let (project, _) = song(3.0);
        assert_eq!(offered(&(project, Timeline::default())), []);
    }

    #[test]
    fn a_split_and_the_fades_are_offered_where_the_playhead_is_in_the_item() {
        let anywhere = [Command::DuplicateItems, Command::MuteSelectedItems, Command::DeleteSelectedItems];
        assert_eq!(offered(&song(1.0)), anywhere, "before it");
        let inside = offered(&song(3.0));
        assert!(
            inside.contains(&Command::SplitAtCursor) && inside.contains(&Command::FadeInToCursor),
            "{inside:?}"
        );
        assert!(!inside.contains(&Command::JoinItems), "one alone has nothing to join");
    }

    #[test]
    fn a_marker_is_offered_at_the_place_not_at_the_playhead() {
        let (project, timeline) = song(3.0);
        let offers = for_place(&project, &timeline, 7.5);
        let edits: Vec<&Edit> = offers.iter().flat_map(|offer| &offer.edits).collect();
        let [Edit::Project(ProjectAction::Marker(MarkerAction::AddMarker { marker }))] = edits[..] else {
            panic!("a marker: {edits:?}")
        };
        assert_eq!(marker.at, 7.5);
    }
}
