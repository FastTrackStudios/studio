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

/// The kick's envelope is written, the others' faders are their own: let go,
/// each of those keeps where it was moved to. And a leader ridden moves its
/// group by as much as it's heard to move.
#[test]
fn of_a_group_half_written_the_rest_keep_their_new_levels() {
    use crate::rides::Ride;
    let project = grouped();
    let before = gains(&project);
    let ride = Ride {
        first: false,
        on: (KICK.into(), Drag::Volume),
        value: before[0] * 0.5,
        envelope: 0.5,
    };
    // Heard half as loud.
    let held = |seen| gang::held_riding(&project, &[ride], KICK.into(), Drag::Volume, seen, false);
    let moved = held(before[0] * 0.25);
    let halved = before.map(|gain| gain * 0.5);
    assert_eq!(moved.iter().map(|moved| moved.own).collect::<Vec<_>>(), halved.map(Some));
    assert_eq!((moved[0].seen, moved[0].told), (before[0] * 0.25, Some(0.25)));
    assert_eq!((moved[1].seen, moved[1].told), (halved[1], Some(halved[1])));

    let edit = gang::let_go(&project, &moved, Drag::Volume, &[KICK.into()], false).expect("the others");
    let Edit::Together(actions) = edit else {
        panic!("one step: {edit:?}")
    };
    let after = project.apply_all(&actions).expect("applies");
    assert_eq!(gains(&after), [before[0], halved[1], halved[2]]);
    let edit = gang::let_go(&project, &moved, Drag::Volume, &[], false).expect("all of them");
    let Edit::Project(action) = edit else { panic!("one: {edit:?}") };
    assert_eq!(gains(&project.apply(&action).expect("applies")), halved);
    let all: Vec<StripId> = moved.iter().map(|moved| moved.id).collect();
    assert_eq!(gang::let_go(&project, &moved, Drag::Volume, &all, false), None);
}

/// A ride 40 dB down is lifted to where the hand has it, past what the
/// strip's own level reaches.
#[test]
fn a_ride_is_lifted_as_far_as_the_hand_goes() {
    use crate::rides::Ride;
    let project = grouped();
    let level = gains(&project)[0];
    let ride = Ride {
        first: false,
        on: (KICK.into(), Drag::Volume),
        value: level * 0.01,
        envelope: 0.01,
    };
    let moved = gang::held_riding(&project, &[ride], KICK.into(), Drag::Volume, level, true);
    assert_eq!((moved[0].seen, moved[0].told), (level, Some(1.0)));
    assert_eq!(
        moved[0].own,
        Some(mixer::MAX_GAIN),
        "let go unwritten, no further than a fader goes"
    );
}

/// A fader pulled down to silence under a ride comes up again as its own
/// level: what's written to the envelope isn't heard through silence.
#[test]
fn a_silent_fader_under_a_ride_is_raised_as_its_own() {
    use crate::rides::Ride;
    let silent = MixerAction::SetVolume {
        id: KICK.into(),
        gain: 0.0,
    };
    let project = grouped().apply(&silent.into()).expect("down");
    let ride = Ride {
        first: false,
        on: (KICK.into(), Drag::Volume),
        value: 0.0,
        envelope: 0.5,
    };
    let moved = gang::held_riding(&project, &[ride], KICK.into(), Drag::Volume, 0.25, true);
    assert_eq!((moved[0].seen, moved[0].own, moved[0].told), (0.25, Some(0.5), None));
}

/// A ridden pan takes its group along by as much as it's moved, and is
/// written as it's seen; let go unwritten, only the others keep it.
#[test]
fn a_ridden_pan_takes_its_group_along() {
    use crate::rides::Ride;
    let project = grouped();
    let ride = Ride {
        first: false,
        on: (KICK.into(), Drag::Pan),
        value: -0.5,
        envelope: -0.5,
    };
    let moved = gang::held_riding(&project, &[ride], KICK.into(), Drag::Pan, -0.25, false);
    let seen: Vec<_> = moved.iter().map(|moved| (moved.seen, moved.own, moved.told)).collect();
    assert_eq!(
        seen,
        [
            (-0.25, None, Some(-0.25)),
            (0.25, Some(0.25), Some(0.25)),
            (0.25, Some(0.25), Some(0.25))
        ]
    );
    let edit = gang::let_go(&project, &moved, Drag::Pan, &[], false).expect("the others");
    let Edit::Together(actions) = edit else {
        panic!("one step: {edit:?}")
    };
    assert_eq!(actions.len(), 2);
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

#[test]
fn mixer_selection_moves_once_and_leaves_other_tracks_alone() {
    let song = grouped();
    let selected = [KICK, SNARE, DRUMS];
    let moved = gang::held_selection(&song, &[], KICK.into(), Drag::Volume, 0.25, false, &selected);
    assert_eq!(moved.len(), 4);
    let Edit::Together(step) = gang::release(&song, &moved, Drag::Volume, &[], false, &selected).unwrap() else {
        panic!()
    };
    let after = song.apply_all(&step).unwrap();
    assert_eq!(after.mixer.strip(SNARE).gain, 0.125);
    assert_eq!(after.mixer.strip(DRUMS).gain, 0.5);
    for action in [
        MixerAction::SetTrim { id: KICK, db: -3.0 },
        MixerAction::SetMute {
            id: KICK.into(),
            muted: true,
        },
        MixerAction::SetSolo { id: KICK, soloed: true },
    ] {
        let edit = Edit::Project(action.into());
        assert_eq!(gang::selected(&song, &selected, edit.clone(), true), edit);
        let Edit::Together(step) = gang::selected(&song, &selected, edit, false) else {
            panic!()
        };
        assert!(song.apply_all(&step).is_ok());
        assert!(step.len() >= 3);
    }
    assert_eq!(
        crate::select_name(KICK, true, false, Some(DRUMS), &[KICK, SNARE, DRUMS]),
        (
            timeline::TimelineAction::SelectTracks {
                tracks: selected.to_vec(),
                how: timeline::Pick::Add
            },
            DRUMS
        )
    );
}

/// A double click on one of several selected faders: each goes to 0 dB,
/// not as far as that one went. The bass, grouped with the kick and not
/// selected, goes as far as the kick does.
#[test]
fn putting_one_selected_strip_back_puts_each_of_them_back() {
    let song = grouped();
    let selected = [KICK, SNARE, DRUMS];
    for drag in [Drag::Volume, Drag::Pan, Drag::Width, Drag::Trim] {
        let start = if matches!(drag, Drag::Volume | Drag::Width) { 1.0 } else { 0.0 };
        let asked = crate::gesture::set(drag, KICK.into(), start).unwrap();
        let away =
            [(KICK, 0.5), (SNARE, 0.5), (DRUMS, 0.5), (BASS, 0.25)].map(|(id, value)| match crate::gesture::set(drag, id.into(), value) {
                Some(Edit::Project(action)) => action,
                other => panic!("{other:?}"),
            });
        let song = song.apply_all(&away).unwrap();
        let Edit::Together(step) = gang::put_back(&song, &selected, KICK.into(), drag, asked.clone()) else {
            panic!("one step")
        };
        let after = song.apply_all(&step).unwrap();
        let now = |id: TrackId| {
            let strip = after.mixer.strip(id);
            match drag {
                Drag::Volume => strip.gain,
                Drag::Pan => strip.pan,
                Drag::Width => strip.width,
                _ => strip.trim,
            }
        };
        for id in selected {
            assert_eq!(now(id), start, "{drag:?} of {id:?}");
        }
        let along = match drag {
            Drag::Volume => 0.5,
            Drag::Pan => -0.25,
            Drag::Width => 0.75,
            _ => 0.25,
        };
        assert_eq!(now(BASS), along, "{drag:?} of the group");
        // One that isn't selected goes back as it did, with its group.
        assert_eq!(
            gang::put_back(&song, &[SNARE, DRUMS], KICK.into(), drag, asked.clone()),
            gang::edit(&song, asked, false)
        );
    }
}

/// The snare is as loud as a fader goes, and put back itself: it stops the
/// bass no more than it stops the kick.
#[test]
fn a_selected_strip_at_the_top_holds_none_of_its_group_back() {
    let set = |id: TrackId, gain| MixerAction::SetVolume { id: id.into(), gain }.into();
    let song = grouped().apply_all(&[set(SNARE, mixer::MAX_GAIN), set(BASS, 0.25)]).unwrap();
    let asked = gesture::set_volume(KICK.into(), 1.0);
    let Edit::Together(step) = gang::put_back(&song, &[KICK, SNARE], KICK.into(), Drag::Volume, asked) else {
        panic!("one step")
    };
    assert_eq!(gains(&song.apply_all(&step).unwrap()), [1.0, 1.0, 0.5]);
}

#[test]
fn volume_lock_refuses_drag_reset_and_typing_and_skips_linked_followers() {
    let id = KICK.into();
    let Edit::Project(lock) = gesture::toggle_volume_lock(id, false) else {
        panic!("lock action")
    };
    let song = grouped().apply(&lock).unwrap();
    let strip = crate::strips(&song, None).into_iter().find(|s| s.id == id).unwrap();
    assert!(strip.volume_locked);
    let preview = gang::held_riding(&song, &[], id, Drag::Volume, 0.1, false);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].seen, 0.5);
    assert_eq!(preview[0].told, None);
    for edit in [
        gesture::drag_volume(id, 0.5, 80., 40., false, gesture::Feel::DEFAULT),
        gesture::reset(Drag::Volume, &strip).unwrap(),
        crate::entry::typed(crate::hit::Entry::Volume, &strip, "-9").unwrap(),
        gang::let_go(&song, &preview, Drag::Volume, &[], false).unwrap(),
    ] {
        let Edit::Project(action) = edit else { panic!("project action") };
        assert_eq!(song.apply(&action).unwrap_err().to_string(), "Locked");
    }
    let Edit::Project(linked) = gang::edit(&song, gesture::set_volume(BASS.into(), 0.5), false) else {
        panic!("group")
    };
    assert_eq!(gains(&song.apply(&linked).unwrap()), [0.5, 0.125, 0.5]);
}
