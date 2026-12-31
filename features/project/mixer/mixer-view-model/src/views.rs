//! Layouts use track identities. Recall changes the window alone.
use project::ProjectState;
use timeline::Timeline;
use track::{TrackId, TrackView};

/// Window-local choices. Track identities survive renames and reordering.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub width: Width,
    pub hide_rack: bool,
    pub hide_channel: bool,
    pub filter: String,
    pub view: Option<String>,
    pub pins: Vec<TrackId>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Width {
    #[default]
    Auto,
    Narrow,
    Wide,
}

impl Layout {
    pub fn bank(
        &self,
        project: &ProjectState,
        strips: &[crate::Strip],
        folded: &[TrackId],
        scope: Option<(TrackId, bool)>,
    ) -> (Vec<crate::Strip>, Vec<u32>) {
        let view = project.mixer.track_views.iter().find(|view| self.view.as_ref() == Some(&view.name));
        let filter = self.filter.trim().to_lowercase();
        let (rows, depths) = if scope.is_none()
            && let Some(view) = view
        {
            let mut rows = strips.to_vec();
            for row in &mut rows {
                if let mixer::StripId::Track(id) = row.id
                    && view.tracks.contains(&id)
                {
                    row.hidden_in_mixer = !view.mixer.contains(&id);
                }
            }
            crate::visible_in_mixer(&rows, &view.folded)
        } else {
            crate::spill::shown(project, strips, folded, scope)
        };
        if self.pins.is_empty() && filter.is_empty() {
            return (rows, depths);
        }
        rows.into_iter()
            .zip(depths)
            .filter(|(row, _)| {
                !matches!(row.id,mixer::StripId::Track(id) if self.pins.contains(&id))
                    && (scope.is_some() || filter.is_empty() || row.name.to_lowercase().contains(&filter))
            })
            .unzip()
    }
}

pub fn capture(project: &ProjectState, timeline: &Timeline, name: String) -> TrackView {
    let mut view = TrackView {
        name,
        folded: timeline.view.folded.clone(),
        ..Default::default()
    };
    for strip in crate::strips(project, Some(timeline)) {
        let mixer::StripId::Track(id) = strip.id else { continue };
        view.tracks.push(id);
        if !strip.hidden_in_arrangement {
            view.arrangement.push(id);
        }
        if !strip.hidden_in_mixer {
            view.mixer.push(id);
        }
    }
    view
}

pub fn presets(project: &ProjectState) -> Vec<TrackView> {
    let tracks = project.tracks.all();
    let folders: Vec<_> = tracks
        .iter()
        .filter(|t| tracks.iter().any(|child| child.parent == Some(t.id)))
        .collect();
    let make = |name: &str, focus: Option<TrackId>| {
        let shown: Vec<_> = tracks
            .iter()
            .filter(|t| match focus {
                None => t.parent.is_some() || folders.contains(t),
                Some(id) => t.id == id || project.tracks.is_within(t.id, id) || project.tracks.is_within(id, t.id),
            })
            .map(|t| t.id)
            .collect();
        TrackView {
            name: name.to_owned(),
            tracks: tracks.iter().map(|t| t.id).collect(),
            arrangement: shown.clone(),
            mixer: shown,
            folded: folders
                .iter()
                .filter(|t| !focus.is_some_and(|id| t.id == id || project.tracks.is_within(id, t.id)))
                .map(|t| t.id)
                .collect(),
        }
    };
    if folders.is_empty() {
        return Vec::new();
    }
    let mut views = vec![make("Overview", None)];
    for (name, aliases) in [
        ("Drums", &["drums", "drum", "kit"][..]),
        ("Bass", &["bass"]),
        ("Guitars", &["guitars", "guitar", "gtrs", "gtr"]),
        ("Keys", &["keys", "keyboards", "piano"]),
        ("Vocals", &["vocals", "vocal", "vox"]),
    ] {
        if let Some(folder) = folders
            .iter()
            .find(|t| aliases.iter().any(|alias| t.name.trim().eq_ignore_ascii_case(alias)))
        {
            views.push(make(name, Some(folder.id)));
        }
    }
    views
}

/// Slots 1–6 always refer to the same family, even on a song missing one.
/// User views start at 7, in save order.
pub fn slot(project: &ProjectState, slot: u8) -> Option<TrackView> {
    if slot >= 7 {
        return project.mixer.track_views.get(usize::from(slot - 7)).cloned();
    }
    let name = ["Overview", "Drums", "Bass", "Guitars", "Keys", "Vocals"].get(usize::from(slot.checked_sub(1)?))?;
    presets(project).into_iter().find(|view| &view.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, Tracks};

    #[test]
    fn saved_visibility_filter_and_pins_leave_the_arrangement_alone() {
        let mut song = ProjectState::from_parts(
            [
                Track::new(TrackId(1), "Keys"),
                Track::new(TrackId(2), "Key bus"),
                Track::new(TrackId(3), "Click"),
            ],
            [],
        );
        let mut view = capture(&song, &Timeline::default(), "Band".into());
        view.mixer.retain(|id| *id != TrackId(3));
        song.mixer.track_views.push(view);
        let rows = crate::strips(&song, None);
        let mut layout = Layout {
            view: Some("Band".into()),
            pins: vec![TrackId(2)],
            ..Default::default()
        };
        let (shown, depths) = layout.bank(&song, &rows, &[], None);
        assert_eq!(depths, [0]);
        assert_eq!(shown[0].name, "Keys");
        layout.filter = "CLICK".into();
        assert!(layout.bank(&song, &rows, &[], None).0.is_empty());
        layout.view = None;
        assert_eq!(layout.bank(&song, &rows, &[], None).0[0].name, "Click");
        assert_eq!(crate::visible(&rows, &[]).0.len(), 3);
    }

    #[test]
    fn track_views_recall_only_the_window_and_keep_new_tracks() {
        let row = |id, name: &str, parent: Option<u64>| Track {
            parent: parent.map(TrackId),
            ..Track::new(TrackId(id), name)
        };
        let mut project = ProjectState {
            tracks: Tracks::from_tracks([
                row(1, "Keys", None),
                row(2, "Piano", Some(1)),
                row(3, "Left", Some(2)),
                row(4, "Click", None),
            ]),
            ..Default::default()
        };
        let overview = slot(&project, 1).unwrap();
        assert_eq!(overview.arrangement, [TrackId(1), TrackId(2), TrackId(3)]);
        assert_eq!(overview.folded, [TrackId(1), TrackId(2)]);
        let view = slot(&project, 5).unwrap();
        assert_eq!(view.folded, [TrackId(2)]);
        assert!(slot(&project, 2).is_none());
        let action = timeline::TimelineAction::ApplyTrackView { layout: Some(view) };
        assert!(!action.is_presence());
        let local = Timeline::default().apply(&action).unwrap();
        let saved = capture(&project, &local, "Band".into());
        assert_eq!(saved.mixer, [TrackId(1), TrackId(2), TrackId(3)]);
        project.mixer.track_views.push(saved.clone());
        assert_eq!(slot(&project, 7), Some(saved));
        let strips = crate::strips(&project, Some(&local));
        assert_eq!(crate::visible_in_mixer(&strips, &local.view.folded).0.len(), 2);
        assert_eq!(crate::visible(&strips, &local.view.folded).0.len(), 2);
        assert!(!project.mixer.look(TrackId(4)).hidden_in_mixer);
        project.tracks = project
            .tracks
            .apply(&track::TrackAction::AddTrack {
                track: row(5, "New", None),
            })
            .unwrap();
        assert!(!crate::strips(&project, Some(&local))[4].hidden_in_mixer);
    }
}

#[test]
fn row_filter_intersects_recalled_visibility_and_leaves_mixer_alone() {
    use timeline::{Timeline, TimelineAction};
    let song = ProjectState::from_parts(
        [
            track::Track::new(TrackId(1), "Bass DI"),
            track::Track::new(TrackId(2), "Bass Amp"),
            track::Track::new(TrackId(3), "Keys"),
        ],
        [],
    );
    let filtered = Timeline::default()
        .apply(&TimelineAction::SetTrackFilter { pattern: "b?ss *".into() })
        .unwrap();
    let rows = |t: &Timeline| crate::strips(&song, Some(t));
    assert_eq!(crate::visible(&rows(&filtered), &[]).0.len(), 2);
    let layout = TrackView {
        name: "Band".into(),
        tracks: vec![TrackId(1), TrackId(2), TrackId(3)],
        arrangement: vec![TrackId(1), TrackId(3)],
        mixer: vec![TrackId(2), TrackId(3)],
        folded: vec![],
    };
    let recalled = filtered.apply(&TimelineAction::ApplyTrackView { layout: Some(layout) }).unwrap();
    let visible = crate::visible(&rows(&recalled), &[]).0;
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].name, "Bass DI");
    assert_eq!(crate::visible_in_mixer(&rows(&recalled), &[]).0.len(), 2);
    let clear = recalled.apply(&TimelineAction::SetTrackFilter { pattern: String::new() }).unwrap();
    assert_eq!(crate::visible(&rows(&clear), &[]).0.len(), 2);
    assert!(crate::matches_track_name("Trompétte", "PÉT"));
    assert!(!crate::matches_track_name("Bass DI", "*amp"));
}
