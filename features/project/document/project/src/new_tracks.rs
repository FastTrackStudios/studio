//! What a track is called when it's added beside one of the same name.

use track::TrackAction;

use crate::{ProjectAction, ProjectState};

impl ProjectState {
    /// Numbers each track `actions` add whose folder has one with exactly
    /// its name by then (`Kick 2`): beside each other the two would look the
    /// same. In another folder a name is free: every drum has its own `SUM`.
    pub fn number_new_tracks(&self, actions: &mut [ProjectAction]) {
        let adds = |action: &ProjectAction| matches!(action, ProjectAction::Track(TrackAction::AddTrack { .. }));
        if !actions.iter().any(adds) {
            return;
        }
        // As each of `actions` leaves them: one removed or renamed on the
        // way leaves its name free.
        let mut tracks = self.tracks.clone();
        for action in actions {
            let ProjectAction::Track(action) = action else { continue };
            if let TrackAction::AddTrack { track } = action
                && !track.name.trim().is_empty()
            {
                let folder = track.parent;
                let taken = |name: &str| tracks.all().iter().any(|other| other.parent == folder && other.name == name);
                track.name = track::free_name(&track.name, taken);
            }
            // One that's refused is refused where it is made.
            let Ok(next) = tracks.apply(action) else { return };
            tracks = next;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{string::String, vec, vec::Vec};

    use track::{Track, TrackAction::*, TrackId, Tracks};

    use super::*;

    fn track(id: u64, name: &str, folder: Option<u64>) -> Track {
        Track {
            parent: folder.map(TrackId),
            ..Track::new(TrackId(id), name)
        }
    }

    /// The names of the tracks `actions` add to Drums (1), a folder with
    /// Drum samples (2) and an unnamed track (3) in it.
    fn added(actions: Vec<TrackAction>) -> Vec<String> {
        let song = ProjectState {
            tracks: Tracks::from_tracks([track(1, "Drums", None), track(2, "Drum samples", Some(1)), track(3, "", Some(1))]),
            ..ProjectState::default()
        };
        let mut actions: Vec<ProjectAction> = actions.into_iter().map(ProjectAction::Track).collect();
        song.number_new_tracks(&mut actions);
        actions
            .into_iter()
            .filter_map(|action| match action {
                ProjectAction::Track(AddTrack { track }) => Some(track.name),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_track_named_as_one_in_its_folder_is_numbered() {
        let add = |id| AddTrack {
            track: track(id, "Drum samples", Some(1)),
        };
        assert_eq!(added(vec![add(4)]), ["Drum samples 2"]);
        assert_eq!(added(vec![add(4), add(5)]), ["Drum samples 2", "Drum samples 3"]);
    }

    #[test]
    fn a_name_free_in_its_folder_is_kept() {
        let elsewhere = AddTrack {
            track: track(4, "Drum samples", None),
        };
        let unnamed = AddTrack {
            track: track(5, "", Some(1)),
        };
        let other = AddTrack {
            track: track(6, "drum samples", Some(1)),
        };
        assert_eq!(added(vec![elsewhere, unnamed, other]), ["Drum samples", "", "drum samples"]);
    }

    #[test]
    fn a_name_given_up_on_the_way_is_free() {
        let again = || AddTrack {
            track: track(4, "Drum samples", Some(1)),
        };
        let renamed = RenameTrack {
            id: TrackId(2),
            name: "Old samples".into(),
        };
        assert_eq!(added(vec![RemoveTrack { id: TrackId(2) }, again()]), ["Drum samples"]);
        assert_eq!(added(vec![renamed, again()]), ["Drum samples"]);
    }
}
