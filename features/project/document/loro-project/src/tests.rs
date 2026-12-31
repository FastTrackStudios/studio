mod at_once;
mod chart_document;
mod judged;
mod midi_ports;
mod old_session_sync;
mod older_song;
mod reference;
mod revert;
mod two_people;
mod undo_together;

use super::*;

/// Reading the document out (to save it, to send it, to look at how it
/// was) is no edit: the step before is still there to take back.
#[test]
fn undo_outlives_every_way_of_reading_the_document() {
    type Read = fn(&LoroProject, &[u8]);
    let reads: [(&str, Read); 6] = [
        ("snapshot", |p, _| drop(p.snapshot())),
        ("shallow snapshot", |p, _| drop(p.shallow_snapshot())),
        ("missing from", |p, v| drop(p.missing_from(v))),
        ("updates since", |p, v| drop(p.updates_since(v))),
        ("state at", |p, v| assert!(p.state_at(v).is_some())),
        ("state", |p, _| drop(p.state())),
    ];
    let mut lost = Vec::new();
    for (name, read) in reads {
        let mut project = LoroProject::new(1);
        let add = |id: u64| {
            ProjectAction::from(track::TrackAction::AddTrack {
                track: Track::new(TrackId(id), "t"),
            })
        };
        project.execute_all(&[add(1)]).unwrap();
        let version = project.version();
        project.execute_all(&[add(2)]).unwrap();
        read(&project, &version);
        if project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).is_err() {
            lost.push(name);
        }
    }
    assert!(lost.is_empty(), "the undo stack was emptied by: {lost:?}");
}

/// A section dragged with a level of its own is one step: one undo has the
/// section and its level back where they were.
#[test]
fn one_undo_puts_a_dragged_section_and_its_own_level_back() {
    use automation::Span;
    use marker::{MarkId, MarkerAction, Region};
    use mixer::StripId;
    let mut project = LoroProject::new(1);
    let region = Region::new(MarkId(1), 8.0, 16.0, "Chorus");
    project
        .execute_all(&[
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Guitar"),
            }
            .into(),
            MarkerAction::AddRegion { region }.into(),
        ])
        .unwrap();
    let guitar = StripId::Track(TrackId(1));
    let level = project.state().set_fader_over(guitar, Some(1.5), &[Span { from: 8.0, to: 16.0 }]);
    project.execute_all(&[level.into()]).unwrap();
    let before = project.state();
    let change = MarkerAction::SetRegionBounds {
        id: MarkId(1),
        start: 10.0,
        end: 18.0,
    };
    let rides = before.rides_carried(std::slice::from_ref(&change)).expect("its level goes with it");
    project.execute_all(&[change.into(), rides.into()]).unwrap();
    let after = project.state();
    assert_eq!(after.fader_over(guitar, Span { from: 10.0, to: 18.0 }), Some(1.5));
    assert_ne!(after.automation, before.automation);
    let mut reopened = LoroProject::new(2);
    reopened.import_all(&[project.snapshot()]).unwrap();
    assert_eq!(reopened.state().automation, after.automation);
    assert_eq!(reopened.state().fader_over(guitar, Span { from: 10.0, to: 18.0 }), Some(1.5));
    project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(
        (project.state().marks, project.state().automation),
        (before.marks, before.automation)
    );
}
