//! The master's list of mixes kept: the mix as it stands kept under the
//! next name, and each kept one put back, heard against the mix as it is,
//! kept over, or taken away. A mix put back is one step to undo.

use mix_snapshot::{SnapshotAction, SnapshotId};
use project::ProjectState;

use crate::Edit;
use crate::list::Row;

/// What the master's strip offers for the song's kept mixes.
#[must_use]
pub fn menu(project: &ProjectState) -> Vec<Row> {
    let kept = &project.snapshots;
    let pick = |label: &str, checked, action: SnapshotAction| Row::Pick {
        label: label.into(),
        checked,
        edit: Edit::Project(action.into()),
    };
    let id = SnapshotId(kept.all().map(|(id, _)| id.0).max().unwrap_or(0) + 1);
    let name = (1u32..)
        .map(|n| format!("Mix {n}"))
        .find(|name| kept.named(name).is_none())
        .unwrap_or_default();
    let keep = SnapshotAction::TakeSnapshot {
        id,
        name: name.clone(),
        scope: None,
        only: None,
        parent: None,
    };
    let heard = kept.comparing.as_ref().map(|(id, _)| *id);
    let mut list = vec![pick(&format!("Keep as {name}"), false, keep)];
    if kept.all().next().is_some() {
        list.push(Row::Separator);
    }
    // The newest first.
    let mut mixes: Vec<_> = kept.all().collect();
    mixes.reverse();
    list.extend(mixes.into_iter().map(|(id, snapshot)| {
        let mut rows = vec![
            pick("Go back to it", false, SnapshotAction::RecallSnapshot { id, only: None }),
            pick("Compare", heard == Some(id), SnapshotAction::CompareSnapshot { id }),
            pick("Keep the mix as it is now", false, SnapshotAction::UpdateSnapshot { id }),
            Row::Separator,
            pick("Delete", false, SnapshotAction::DeleteSnapshot { id }),
        ];
        match mix_snapshot::recall(snapshot, None, project.mix()).missing.len() {
            0 => {}
            1 => rows.insert(0, Row::Dim("1 thing in it is gone".into())),
            gone => rows.insert(0, Row::Dim(format!("{gone} things in it are gone"))),
        }
        Row::Sub(snapshot.name.clone(), rows)
    }));
    list
}

#[cfg(test)]
mod tests {
    use mixer::{MixerAction, StripId};
    use track::{Track, TrackAction, TrackId};

    use super::*;

    const VOX: TrackId = TrackId(1);

    /// The edit of the choice at `path`, the labels from the list down.
    fn picked(project: &ProjectState, path: &[&str]) -> ProjectState {
        let mut rows = menu(project);
        for name in path {
            match rows.into_iter().find(|row| row.label() == *name) {
                Some(Row::Sub(_, inside)) => rows = inside,
                Some(Row::Pick {
                    edit: Edit::Project(action),
                    ..
                }) => return project.apply(&action).expect("applies"),
                other => panic!("{name}: {other:?}"),
            }
        }
        panic!("{path:?} is a list")
    }

    #[test]
    fn a_mix_is_kept_heard_against_and_gone_back_to() {
        let volume = |project: &ProjectState| project.mixer.strip(VOX).gain;
        let at = |project: &ProjectState, gain| {
            let set = MixerAction::SetVolume {
                id: StripId::Track(VOX),
                gain,
            };
            project.apply(&set.into()).unwrap()
        };
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], []);
        assert_eq!(menu(&song).len(), 1, "nothing kept yet");
        let kept = picked(&at(&song, 0.5), &["Keep as Mix 1"]);
        let two = picked(&at(&kept, 0.25), &["Keep as Mix 2"]);
        let names: Vec<String> = menu(&two).iter().skip(2).map(|row| row.label().to_owned()).collect();
        assert_eq!(names, ["Mix 2", "Mix 1"], "the newest first");

        let heard = picked(&two, &["Mix 1", "Compare"]);
        assert_eq!(volume(&heard), 0.5);
        assert_eq!(volume(&picked(&heard, &["Mix 1", "Compare"])), 0.25, "and back");
        let back = picked(&two, &["Mix 1", "Go back to it"]);
        assert_eq!(volume(&back), 0.5);
        let over = picked(&at(&two, 0.75), &["Mix 1", "Keep the mix as it is now"]);
        assert_eq!(volume(&picked(&at(&over, 0.1), &["Mix 1", "Go back to it"])), 0.75);
        assert_eq!(menu(&picked(&two, &["Mix 2", "Delete"])).len(), 3);

        // What a kept mix has and the song no longer does is said.
        let gone = two.apply(&TrackAction::RemoveTrack { id: VOX }.into()).unwrap();
        let Some(Row::Sub(_, rows)) = menu(&gone).pop() else {
            panic!("Mix 1's list")
        };
        assert_eq!(rows[0].label(), "1 thing in it is gone");
    }
}
