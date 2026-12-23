//! A gesture with its group: who moves, what each shows while it's held,
//! and the one edit it is.

use group::{GroupAction, GroupId, Role};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use track::TrackId;

use super::{BASS, DRUMS, KICK, SNARE};
use crate::hit::Drag;
use crate::{Edit, gang, gesture};

/// [`super::project`] with the kick, the snare and the bass a group, each
/// moving the others: the kick at half, the snare at a quarter, the bass at unity.
fn grouped() -> ProjectState {
    let id = GroupId(1);
    let join = |track| {
        ProjectAction::from(GroupAction::AddMember {
            id,
            track,
            role: Role::Both,
        })
    };
    let make = GroupAction::CreateGroup {
        id,
        name: "Low".into(),
        linked: None,
    };
    super::project()
        .apply_all(&[
            make.into(),
            join(KICK),
            join(SNARE),
            join(BASS),
            MixerAction::SetVolume {
                id: SNARE.into(),
                gain: 0.25,
            }
            .into(),
        ])
        .expect("groups")
}

fn gains(project: &ProjectState) -> [f64; 3] {
    [KICK, SNARE, BASS].map(|track| project.mixer.strip(track).gain)
}

#[test]
fn a_grouped_fader_asks_for_its_group_and_what_is_held_shows_where_each_lands() {
    let project = grouped();
    let edit = gang::edit(&project, gesture::set_volume(KICK.into(), 0.25), false);
    let Edit::Project(action @ ProjectAction::Grouped { .. }) = edit else {
        panic!("with its group: {edit:?}")
    };
    let after = project.apply(&action).expect("applies");
    assert_eq!(gains(&after), [0.25, 0.125, 0.5], "each half as loud: their offsets kept");
    let shown = gang::held(&project, KICK.into(), Drag::Volume, 0.25, false);
    let landed: Vec<(StripId, f64)> = [KICK, SNARE, BASS]
        .map(|track| (track.into(), after.mixer.strip(track).gain))
        .into();
    assert_eq!(shown, landed, "drawn while it's held where letting go puts it");
}

#[test]
fn alone_only_the_strip_itself_moves() {
    let project = grouped();
    let edit = gesture::set_volume(KICK.into(), 0.25);
    assert_eq!(gang::edit(&project, edit.clone(), true), edit);
    assert_eq!(gang::held(&project, KICK.into(), Drag::Volume, 0.25, true), [(KICK.into(), 0.25)]);
}

#[test]
fn a_strip_in_no_group_a_trim_and_what_no_group_links_are_as_they_were() {
    let project = grouped();
    for edit in [
        gesture::set_volume(DRUMS.into(), 0.5),
        gesture::set_volume(StripId::MASTER, 0.5),
        gesture::trim_of(KICK.into(), 3.0).expect("a track has a trim"),
    ] {
        assert_eq!(gang::edit(&project, edit.clone(), false), edit);
    }
    assert_eq!(gang::held(&project, KICK.into(), Drag::Trim, 3.0, false), [(KICK.into(), 3.0)]);
    let off = project.apply(&GroupAction::SetGanging { on: false }.into()).expect("switches");
    let edit = gesture::set_volume(KICK.into(), 0.25);
    assert_eq!(gang::edit(&off, edit.clone(), false), edit, "grouping switched off");
}

#[test]
fn a_button_and_a_pan_take_the_group_along() {
    let project = grouped();
    let muted = gang::action(
        &project,
        MixerAction::SetMute {
            id: SNARE.into(),
            muted: true,
        },
        false,
    );
    let after = project.apply(&muted).expect("mutes");
    assert_eq!([KICK, SNARE, BASS].map(|track: TrackId| after.mixer.strip(track).muted), [true; 3]);
    assert_eq!(
        gang::held(&project, SNARE.into(), Drag::Pan, 0.5, false),
        [(SNARE.into(), 0.5), (KICK.into(), 0.5), (BASS.into(), 0.5)]
    );
}
