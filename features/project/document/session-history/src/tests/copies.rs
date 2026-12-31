//! Copies of one song worked on apart for days, brought together again:
//! nothing of either is lost, nothing is there twice, the copy stays as it
//! was, and the song as it was before is one step back.

use std::fs;
use std::path::{Path, PathBuf};

use audio_item::AudioItem;
use history::{By, HistoryAction, HistoryStore as _, RestoreTo, Revision};
use item::{Item, ItemAction, ItemId};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use project_file::{ProjectFileAction, ProjectFiles as _, When};
use track::{Track, TrackAction, TrackId};

use crate::{CopyError, SessionHistory};

const DRUMS: TrackId = TrackId(1);
const VOCAL: TrackId = TrackId(2);

fn add(id: TrackId, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(id, name),
    }
    .into()
}

fn gain(id: TrackId, gain: f64) -> ProjectAction {
    MixerAction::SetVolume { id: id.into(), gain }.into()
}

fn plays(id: u64, source: &str) -> ProjectAction {
    let item = Item {
        data: AudioItem::new(source).to_data(),
        ..Item::new(ItemId(id), VOCAL, audio_item::KIND, id as f64, 1.0)
    };
    ItemAction::AddItem { item }.into()
}

fn opened(folder: &Path) -> SessionHistory {
    let session = SessionHistory::new(crate::fresh_peer());
    session.open(folder).unwrap();
    session
}

/// The song in `folder` opened, changed and closed.
fn worked_on(folder: &Path, actions: &[ProjectAction]) -> ProjectState {
    let session = opened(folder);
    session.execute_all(actions).unwrap();
    session.save().unwrap();
    session.finish();
    session.state()
}

/// A song with two tracks, saved, in `root`.
fn song(root: &Path) -> PathBuf {
    let folder = root.join("Song");
    let session = SessionHistory::new(1);
    session.create(&folder).unwrap();
    session.execute_all(&[add(DRUMS, "Drums"), add(VOCAL, "Vocal")]).unwrap();
    session.save().unwrap();
    session.finish();
    folder
}

/// `folder` copied whole, as a file manager or a drive does.
fn copied(folder: &Path, name: &str) -> PathBuf {
    let to = folder.with_file_name(name);
    fs::create_dir(&to).unwrap();
    for entry in fs::read_dir(folder).unwrap() {
        let from = entry.unwrap().path();
        if from.is_file() {
            fs::copy(&from, to.join(from.file_name().unwrap())).unwrap();
        }
    }
    fs::rename(to.join("Song.session"), to.join(format!("{name}.session"))).unwrap();
    to
}

/// The song in `folder` saved as a copy of its own.
fn saved_as(folder: &Path, name: &str) -> PathBuf {
    let to = folder.with_file_name(name);
    let session = opened(folder);
    let file = to.join(format!("{name}.session")).display().to_string();
    session.run(ProjectFileAction::SaveSession { to: Some(file) }, When(0)).unwrap();
    session.finish();
    // Opened there once: its history begins with the song as it was.
    opened(&to).finish();
    to
}

/// The song in `folder` with the copy in `from` brought in.
fn brought(folder: &Path, from: &Path) -> ProjectState {
    let session = opened(folder);
    session.take_copy(from, None).unwrap();
    session.save().unwrap();
    session.finish();
    session.state()
}

fn names(song: &ProjectState) -> Vec<&str> {
    song.tracks.all().iter().map(|track| track.name.as_str()).collect()
}

fn gain_of(song: &ProjectState, id: TrackId) -> f64 {
    song.mixer.strip(id).gain
}

#[test]
fn three_copies_apart_for_days_are_one_song_again_in_whatever_order_they_meet() {
    for order in [[1, 2], [2, 1]] {
        let root = tempfile::tempdir().unwrap();
        let home = song(root.path());
        let copies = [home.clone(), copied(&home, "On the plane"), copied(&home, "At the studio")];
        worked_on(&copies[0], &[gain(DRUMS, 0.5)]);
        worked_on(&copies[1], &[gain(VOCAL, 0.25), add(TrackId(3), "Choir")]);
        // The same number for another track: both stay.
        worked_on(&copies[2], &[add(TrackId(3), "Strings"), plays(9, "take.wav")]);

        for from in order {
            brought(&home, &copies[from]);
        }
        let all = opened(&home).state();
        assert_eq!((gain_of(&all, DRUMS), gain_of(&all, VOCAL)), (0.5, 0.25), "each one's fader");
        let mut tracks = names(&all);
        tracks.sort_unstable();
        assert_eq!(tracks, ["Choir", "Drums", "Strings", "Vocal"]);
        assert_eq!(all.items.all().len(), 1);

        // The others take it home, by way of each other.
        assert_eq!(brought(&copies[1], &home), all);
        assert_eq!(brought(&copies[2], &copies[1]), all);
        assert_eq!(brought(&home, &copies[2]), all, "and nothing is there twice");
    }
}

/// A copy goes on being worked on without what was brought in elsewhere: what
/// it does to its own track is never done to another one of that number.
#[test]
fn a_number_given_twice_is_never_the_wrong_track() {
    let root = tempfile::tempdir().unwrap();
    let home = song(root.path());
    let [first, second] = ["First", "Second"].map(|name| copied(&home, name));
    worked_on(&home, &[add(TrackId(3), "Bass")]);
    worked_on(&first, &[add(TrackId(3), "Choir")]);
    worked_on(&second, &[add(TrackId(3), "Strings")]);
    let of = |song: &ProjectState, name: &str| {
        let track = song.tracks.all().iter().find(|track| track.name == name).expect("it's there").id;
        gain_of(song, track)
    };
    brought(&home, &first);
    // Its own track again, which the song has a second time.
    worked_on(&first, &[gain(TrackId(3), 0.5)]);
    let both = brought(&home, &first);
    assert_eq!((of(&both, "Choir"), of(&both, "Bass")), (0.5, 1.0));

    // Another copy's takes the number now.
    let all = brought(&home, &second);
    assert_eq!((of(&all, "Choir"), of(&all, "Bass"), of(&all, "Strings")), (0.5, 1.0, 1.0));
    worked_on(&first, &[gain(VOCAL, 0.25)]);
    assert_eq!(gain_of(&brought(&home, &first), VOCAL), 0.25, "anything else comes in");
    worked_on(&first, &[gain(TrackId(3), 0.75)]);
    let session = opened(&home);
    let was = session.state();
    let refused = session.take_copy(&first, None);
    assert!(matches!(refused, Err(CopyError::Renumbered { .. })), "{refused:?}");
    assert_eq!(session.state(), was);
    session.finish();

    // With the song brought into it first it has one number for each again.
    let there = brought(&second, &home);
    assert_eq!(there.tracks.all().len(), 5);
    worked_on(&second, &[gain(TrackId(3), 0.25)]);
    assert_eq!(of(&brought(&home, &second), "Strings"), 0.25);
}

#[test]
fn a_saved_copy_brings_back_only_what_was_done_in_it_however_often() {
    let root = tempfile::tempdir().unwrap();
    let home = song(root.path());
    let copy = saved_as(&home, "Mix two");
    worked_on(&copy, &[gain(VOCAL, 0.25), add(TrackId(3), "Choir")]);
    worked_on(&home, &[gain(DRUMS, 0.5), add(TrackId(4), "Bass")]);

    let session = opened(&home);
    let looked = session.look_at_copy(&copy).unwrap();
    assert!(looked.steps >= 1 && !looked.is_nothing_new());
    assert_eq!(names(&session.state()), ["Drums", "Vocal", "Bass"], "only looked at");
    session.take_copy(&copy, Some(&looked.seen())).unwrap();
    let both = session.state();
    assert_eq!((gain_of(&both, DRUMS), gain_of(&both, VOCAL)), (0.5, 0.25));
    assert_eq!(both.tracks.all().len(), 4);

    // Changed here since, and the copy again with one thing more.
    session.execute_all(&[gain(TrackId(3), 0.75)]).unwrap();
    assert!(session.look_at_copy(&copy).unwrap().is_nothing_new(), "it was all taken in");
    worked_on(&copy, &[gain(VOCAL, 0.125)]);
    session.take_copy(&copy, None).unwrap();
    let again = session.state();
    assert_eq!((gain_of(&again, VOCAL), gain_of(&again, TrackId(3))), (0.125, 0.75));
    assert_eq!(again.tracks.all().len(), 4, "nothing twice");
    session.save().unwrap();
    session.finish();

    // And the other way: the copy takes the song it was made from.
    let there = brought(&copy, &home);
    assert_eq!(there.tracks.all().len(), 4);
    assert_eq!(gain_of(&there, DRUMS), 0.5);
}

#[test]
fn the_copy_stays_as_it_was_and_the_song_goes_back_in_one_step() {
    let root = tempfile::tempdir().unwrap();
    let home = song(root.path());
    for copy in [copied(&home, "Whole"), saved_as(&home, "Saved")] {
        let theirs = worked_on(&copy, &[gain(VOCAL, 0.25)]);
        let session = opened(&home);
        let was = session.state();
        let taken = session.take_copy(&copy, None).unwrap();
        assert_eq!(gain_of(&session.state(), VOCAL), 0.25);
        let to = RestoreTo::Step {
            revision: Revision(taken.before),
        };
        let back = HistoryAction::RestoreHistory { to };
        session.apply(back, By::default(), history::When(0)).unwrap();
        assert_eq!(session.state(), was);
        session.finish();
        assert_eq!(opened(&copy).state(), theirs, "nothing is written in the copy");
    }
}

#[test]
fn what_isnt_a_copy_of_the_song_is_refused_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let home = song(root.path());
    let other = root.path().join("Other");
    let another = SessionHistory::new(2);
    another.create(&other).unwrap();
    another.execute_all(&[add(TrackId(70), "Another song's")]).unwrap();
    another.save().unwrap();
    another.finish();
    let text_only = root.path().join("Text");
    fs::create_dir(&text_only).unwrap();
    fs::copy(home.join("Song.session"), text_only.join("Text.session")).unwrap();
    let copy = copied(&home, "Copy");
    worked_on(&copy, &[gain(VOCAL, 0.25)]);

    let session = opened(&home);
    let was = session.state();
    assert!(matches!(session.look_at_copy(&home), Err(CopyError::SameSong)));
    assert!(matches!(session.look_at_copy(&other), Err(CopyError::NotACopy)));
    assert!(matches!(session.look_at_copy(&text_only), Err(CopyError::NoHistory)));
    let nowhere = root.path().join("Nowhere");
    assert!(matches!(session.look_at_copy(&nowhere), Err(CopyError::NoSuchSong { .. })));
    assert!(!nowhere.exists(), "looking makes nothing");
    let seen = session.look_at_copy(&copy).unwrap().seen();
    worked_on(&copy, &[gain(VOCAL, 0.5)]);
    assert!(matches!(session.take_copy(&copy, Some(&seen)), Err(CopyError::Changed)));
    assert_eq!(session.state(), was);
}

#[test]
fn sound_recorded_in_the_copy_comes_along_beside_one_of_the_same_name() {
    let root = tempfile::tempdir().unwrap();
    let home = song(root.path());
    let copy = copied(&home, "Copy");
    let file = |folder: &Path, name: &str, says: &str| fs::write(folder.join(name), says).unwrap();
    file(&home, "Vocal 1.wav", "recorded here");
    file(&copy, "Vocal 1.wav", "recorded there");
    file(&copy, "Vocal 2.wav", "another there");
    worked_on(&home, &[plays(1, "Vocal 1.wav")]);
    worked_on(&copy, &[plays(2, "Vocal 1.wav"), plays(3, "Vocal 2.wav"), plays(4, "gone.wav")]);

    let session = opened(&home);
    assert_eq!(session.take_copy(&copy, None).unwrap().media, 2);
    let state = session.state();
    let heard = |id: u64| {
        let item = state.items.get(ItemId(id)).unwrap();
        let source = AudioItem::from_data(&item.data).unwrap().source.0;
        fs::read_to_string(home.join(source)).ok()
    };
    assert_eq!(heard(1).as_deref(), Some("recorded here"));
    assert_eq!(heard(2).as_deref(), Some("recorded there"));
    assert_eq!(heard(3).as_deref(), Some("another there"));
    assert_eq!(heard(4), None, "missing there, missing here");
    assert!(session.look_at_copy(&copy).unwrap().is_nothing_new());
}
