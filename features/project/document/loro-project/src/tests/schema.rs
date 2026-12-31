//! One song between apps of different ages: what a newer one adds is left
//! alone, and what an older one can't write, it doesn't.

use mixer::MixerAction;
use track::TrackAction;

use super::*;

fn track(id: u64, name: &str) -> ProjectAction {
    let track = Track::new(TrackId(id), name);
    TrackAction::AddTrack { track }.into()
}

fn volume(id: u64, gain: f64) -> ProjectAction {
    let id = TrackId(id).into();
    MixerAction::SetVolume { id, gain }.into()
}

/// A copy of `song`, as `peer`.
fn copy(song: &LoroProject, peer: u64) -> LoroProject {
    LoroProject::restore(peer, &[song.snapshot()]).expect("a copy")
}

fn bring(from: &LoroProject, to: &mut LoroProject) {
    if let Some(update) = from.updates_since(&to.version()).expect("a version") {
        to.receive(&[update]).expect("changes");
    }
}

fn song() -> LoroProject {
    let mut song = LoroProject::new(1);
    song.execute_all(&[track(1, "Kick"), track(2, "Snare")]).unwrap();
    song
}

#[test]
fn a_song_says_which_layout_wrote_it_and_undo_leaves_nothing() {
    let song = song();
    assert_eq!((song.written_in(), song.newer()), (SCHEMA, None));
    // One from before its layout had a number, edited here.
    song.doc.get_map(FORMAT).delete(WRITTEN).unwrap();
    song.doc.commit();
    let mut old = copy(&song, 2);
    assert_eq!((old.written_in(), old.newer()), (1, None));
    let was = old.state();
    old.execute_all(&[volume(1, 0.5)]).unwrap();
    assert_eq!(old.written_in(), SCHEMA);
    old.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(old.state(), was);
}

/// An older app in the session as the newer one upgrades the song: it goes on
/// showing everything, writes nothing, and says why.
#[test]
fn an_app_too_old_to_write_a_song_shows_it_and_refuses_every_edit() {
    let mut newer = song();
    let mut older = copy(&newer, 2);
    older.execute_all(&[volume(2, 0.7)]).unwrap();
    bring(&older, &mut newer);
    newer.require(SCHEMA + 1, 1);
    newer.doc.get_map(TRACKS).delete("2").unwrap();
    newer.doc.commit();
    bring(&newer, &mut older);

    let needs = SCHEMA + 1;
    assert_eq!(older.newer(), Some(Newer { needs, is_readable: true }));
    let at = older.version();
    for edit in [
        volume(1, 0.2),
        ProjectAction::History(HistoryAction::Undo),
        ProjectAction::History(HistoryAction::Redo),
    ] {
        assert_eq!(older.execute_all(&[edit]), Err(ProjectRefusal::SchemaTooNew { needs }.into()));
    }
    assert!(older.mend(&[volume(1, 0.2)]).is_err());
    // What the newer one does next is still taken in and shown.
    newer
        .doc
        .get_map(TRACKS)
        .get("1")
        .unwrap()
        .into_container()
        .unwrap()
        .into_map()
        .unwrap()
        .insert("name", "Kick in")
        .unwrap();
    newer.doc.commit();
    bring(&newer, &mut older);
    assert_eq!(older.state().tracks.get(TrackId(1)).unwrap().name, "Kick in");
    assert!(newer.updates_since(&older.version()).unwrap().is_none());
    assert!(
        older.updates_since(&newer.version()).unwrap().is_none(),
        "nothing written of its own"
    );
    assert_ne!(older.version(), at);

    newer.require(1, SCHEMA + 1);
    assert_eq!(copy(&newer, 3).newer(), Some(Newer { needs, is_readable: false }));
}

/// What a newer app adds that this one has no name for is there after this
/// one's edits of the same track, and its undo.
#[test]
fn what_a_newer_app_added_outlives_an_older_ones_edits() {
    let newer = song();
    let kick = |song: &LoroProject| {
        song.doc
            .get_map(TRACKS)
            .get("1")
            .unwrap()
            .into_container()
            .unwrap()
            .into_map()
            .unwrap()
    };
    kick(&newer).insert("warmth", 0.4).unwrap();
    newer.doc.get_map("of tomorrow").insert("1", "kept").unwrap();
    newer.doc.get_map(FORMAT).insert(WRITTEN, SCHEMA + 1).unwrap();
    newer.doc.commit();
    let mut older = copy(&newer, 2);
    assert_eq!(older.newer(), None, "it only adds");
    let rename = TrackAction::RenameTrack {
        id: TrackId(1),
        name: "Kick in".into(),
    };
    older.execute_all(&[volume(1, 0.5), rename.into()]).unwrap();
    older.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    let mut newer = newer;
    bring(&older, &mut newer);
    for song in [&older, &newer] {
        assert_eq!(kick(song).get("warmth").unwrap().get_deep_value(), LoroValue::Double(0.4));
        assert_eq!(
            song.doc.get_map("of tomorrow").get("1").unwrap().get_deep_value(),
            LoroValue::from("kept")
        );
        assert_eq!(song.written_in(), SCHEMA + 1);
    }
}
