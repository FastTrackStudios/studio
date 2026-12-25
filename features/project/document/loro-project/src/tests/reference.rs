//! The mix's reference, kept with the song's mixer settings.

use mixer::MixerAction;
use project::ProjectAction;
use track::{Track, TrackAction, TrackId};

use crate::LoroProject;

fn add(id: u64) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), "Track"),
    }
    .into()
}

/// One removes the track as the other makes it the reference: the next
/// track to take its number isn't one.
#[test]
fn a_reference_whose_track_went_doesnt_pass_to_the_next_of_its_number() {
    let mut ours = LoroProject::new(1);
    ours.execute_all(&[add(1), add(2)]).expect("two tracks");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    ours.execute_all(&[TrackAction::RemoveTrack { id: TrackId(2) }.into()])
        .expect("one goes");
    let chosen = MixerAction::SetReference { track: Some(TrackId(2)) };
    let chose = theirs.execute_all(&[chosen.into()]).expect("a track there");
    assert_eq!(theirs.state().mixer.reference, Some(TrackId(2)));
    ours.import_all(&[chose]).expect("theirs, here");
    assert_eq!(ours.state().mixer.reference, None);
    ours.execute_all(&[add(2)]).expect("another");
    assert_eq!(ours.state().mixer.reference, None);
    let mut third = LoroProject::new(3);
    third.import_all(&[ours.snapshot()]).expect("the song");
    assert_eq!(third.state().mixer.reference, None);
}
