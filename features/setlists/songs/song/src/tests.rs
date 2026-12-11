use alloc::{string::ToString, vec};

use super::*;

fn path(text: &str) -> RelativePath {
    RelativePath::new(text).unwrap()
}

fn know_me() -> Song {
    Song {
        artist: Some("JT".into()),
        key: Some(Key::major(4)),
        tempo: Some(72.0),
        ..Song::titled("Know Me")
    }
}

#[test]
fn a_relative_path_stays_inside_its_folder() {
    assert_eq!(path("Songs/Know Me/").as_str(), "Songs/Know Me");
    assert!(path(".").is_here());
    for (text, why) in [
        ("", PathProblem::Empty),
        ("/home/me/Songs", PathProblem::Absolute),
        ("C:/Songs", PathProblem::Absolute),
        ("Songs\\Know Me", PathProblem::Backslash),
        ("../Songs", PathProblem::OutOfTheFolder),
        ("Songs/./x", PathProblem::OutOfTheFolder),
        ("Songs//x", PathProblem::OutOfTheFolder),
    ] {
        assert_eq!(RelativePath::new(text).unwrap_err().why, why, "{text}");
    }
    assert_eq!(path("Songs").join(&path("Live")).as_str(), "Songs/Live");
    assert_eq!(path("Songs").join(&RelativePath::here()).as_str(), "Songs");
    assert_eq!(RelativePath::here().join(&path("Live")).as_str(), "Live");
    // From JSON, the same rule.
    assert!(serde_json::from_str::<RelativePath>("\"../x\"").is_err());
}

#[test]
fn ids_and_slugs() {
    assert_eq!(SongId::from_title("Drive To LA!"), Some(SongId("drive-to-la".into())));
    assert_eq!(SongId::from_title("—"), None);
    assert!(SongId("df5b7031-b10a-44db-ac67-45af7bdcb8d6".into()).is_valid());
    assert!(!SongId("a b".into()).is_valid());
    assert!(!SongId(String::new()).is_valid());
    assert!(!SongId("x".repeat(ID_MAX + 1)).is_valid());
}

#[test]
fn putting_a_song_in_places_it_in_a_folder_named_for_its_title() {
    let library = Library::default().apply(&LibraryAction::PutSong { song: know_me(), folder: None }).unwrap();
    let placed = library.get(&SongId("know-me".into())).unwrap();
    assert_eq!(placed.folder.as_str(), "Know Me");
    assert_eq!(placed.session_folder(None).unwrap(), Some(path("Know Me")));
}

#[test]
fn putting_a_song_again_changes_it_where_it_is() {
    let library = Library::default()
        .apply(&LibraryAction::PutSong {
            song: know_me(),
            folder: Some(path("Songs/know-me")),
        })
        .unwrap();
    let changed = Song { tempo: Some(80.0), title: "Know Me (Live)".into(), ..know_me() };
    let library = library.apply(&LibraryAction::PutSong { song: changed.clone(), folder: None }).unwrap();
    assert_eq!(library.len(), 1);
    let placed = library.get(&changed.id).unwrap();
    assert_eq!(placed.folder.as_str(), "Songs/know-me");
    assert_eq!(placed.song, changed);
}

#[test]
fn a_song_that_isnt_one_is_refused() {
    let refused = |song: Song| Library::default().apply(&LibraryAction::PutSong { song, folder: None }).unwrap_err();
    assert_eq!(refused(Song { id: SongId("a b".into()), ..know_me() }), SongError::NotAnId { id: "a b".into() });
    assert_eq!(refused(Song { title: "  ".into(), ..know_me() }), SongError::NoTitle);
    assert_eq!(refused(Song { tempo: Some(0.0), ..know_me() }), SongError::NotATempo { bpm: 0.0 });
    assert_eq!(refused(Song { tempo: Some(f64::NAN), ..know_me() }).to_string(), "NaN isn't a tempo (above 0, at most 999 BPM)");
    assert_eq!(refused(Song { length: Some(-1.0), ..know_me() }), SongError::NotALength { seconds: -1.0 });
    assert_eq!(refused(Song { energy: 6, ..know_me() }), SongError::NotAnEnergy { energy: 6 });
    assert_eq!(refused(Song { key: Some(Key::major(12)), ..know_me() }), SongError::NoSuchRoot { root: 12 });
    assert_eq!(refused(Song { colour: Some(0x100_0000), ..know_me() }), SongError::NotAColour { colour: 0x100_0000 });
    let live = |name: &str| Arrangement { name: name.into(), session: path("Live") };
    assert_eq!(refused(Song { arrangements: vec![live(" ")], ..know_me() }), SongError::UnnamedArrangement);
    assert_eq!(
        refused(Song { arrangements: vec![live("Live"), live("Live")], ..know_me() }),
        SongError::RepeatedArrangement { name: "Live".into() }
    );
    assert_eq!(refused(Song { title: "...".into(), id: SongId("x".into()), ..know_me() }), SongError::NoFolder);
}

#[test]
fn a_folder_holds_one_song() {
    let library = Library::default().apply(&LibraryAction::PutSong { song: know_me(), folder: None }).unwrap();
    let other = Song::titled("Other");
    assert_eq!(
        library.apply(&LibraryAction::PutSong { song: other, folder: Some(path("Know Me")) }),
        Err(SongError::FolderTaken { folder: path("Know Me"), song: SongId("know-me".into()) })
    );
}

#[test]
fn removing_a_song_takes_it_out_and_a_missing_one_is_refused() {
    let library = Library::default().apply(&LibraryAction::PutSong { song: know_me(), folder: None }).unwrap();
    let id = SongId("know-me".into());
    let emptied = library.apply(&LibraryAction::RemoveSong { id: id.clone() }).unwrap();
    assert!(emptied.is_empty());
    assert_eq!(emptied.apply(&LibraryAction::RemoveSong { id: id.clone() }), Err(SongError::NoSuchSong { id }));
}

#[test]
fn an_arrangement_plays_from_its_own_session() {
    let song = Song {
        arrangements: vec![Arrangement { name: "Live".into(), session: path("Live") }],
        ..know_me()
    };
    let placed = Placed { folder: path("Songs/Know Me"), song };
    assert_eq!(placed.session_folder(Some("Live")).unwrap(), Some(path("Songs/Know Me/Live")));
    assert_eq!(
        placed.session_folder(Some("Acoustic")),
        Err(SongError::NoSuchArrangement { song: SongId("know-me".into()), name: "Acoustic".into() })
    );
    let unrecorded = Placed { song: Song { session: None, ..know_me() }, ..placed };
    assert_eq!(unrecorded.session_folder(None).unwrap(), None);
}

#[test]
fn finding_songs_by_title_and_search() {
    let library = Library::from_songs([
        Placed { folder: path("a"), song: know_me() },
        Placed { folder: path("b"), song: Song::titled("Drive To LA") },
    ]);
    assert_eq!(library.titled("know me").unwrap().song.id, SongId("know-me".into()));
    let found: Vec<&str> = library.search("jt").map(|p| p.song.title.as_str()).collect();
    assert_eq!(found, vec!["Know Me"]);
    assert_eq!(library.search("LA").count(), 1);
}

#[test]
fn two_songs_with_one_id_keep_the_first() {
    let library = Library::from_songs([
        Placed { folder: path("a"), song: know_me() },
        Placed { folder: path("b"), song: know_me() },
    ]);
    assert_eq!(library.len(), 1);
    assert_eq!(library.get(&SongId("know-me".into())).unwrap().folder.as_str(), "a");
}

#[test]
fn folder_names_leave_out_what_disks_cant_hold() {
    assert_eq!(folder_for("AC/DC: Live?").unwrap().as_str(), "ACDC Live");
    assert_eq!(folder_for(" .x. ").unwrap().as_str(), "x");
    assert_eq!(folder_for("/:"), None);
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["put_song", "remove_song"] {
        assert!(schema.contains(name), "{name}");
    }
}

/// Old Studio's `title_color`, colour for colour (worked out by its own
/// formula, rounding as `f64::round` does).
#[test]
fn a_titles_colour_is_old_studios() {
    assert_eq!(crate::title_colour("Silent Night"), 0x39d052);
    assert_eq!(crate::title_colour("Sleigh Ride"), 0x6939d0);
    assert_eq!(crate::title_colour("This Christmas"), 0x39d096);
    assert_eq!(crate::title_colour("  joy to the world (unspeakable joy) "), 0x87d039);
}

#[test]
fn a_song_is_said_to_be_by_its_artist_and_by_nobody_again() {
    let song = Song::titled("Drive To LA");
    let id = song.id.clone();
    let library = Library::default().apply(&LibraryAction::PutSong { song, folder: None }).unwrap();
    let by = library
        .apply(&LibraryAction::SetArtist { id: id.clone(), artist: Some("  Nights Out ".into()) })
        .unwrap();
    assert_eq!(by.get(&id).unwrap().song.artist.as_deref(), Some("Nights Out"));
    let nobody = by.apply(&LibraryAction::SetArtist { id: id.clone(), artist: Some("  ".into()) }).unwrap();
    assert_eq!(nobody.get(&id).unwrap().song.artist, None);
    let missing = SongId("nope".into());
    assert_eq!(
        library.apply(&LibraryAction::SetArtist { id: missing.clone(), artist: None }),
        Err(SongError::NoSuchSong { id: missing })
    );
}

#[test]
fn tags_are_kept_lowercase_once_and_a_stage_is_set_and_cleared() {
    let song = Song::titled("Track 3");
    let id = song.id.clone();
    let library = Library::default().apply(&LibraryAction::PutSong { song, folder: Some(path("Crescendum/Track 3")) }).unwrap();
    let tagged = library.apply(&LibraryAction::SetTags { id: id.clone(), tags: vec![" Studio ".to_string(), "studio".to_string(), String::new(), "Crescendum".to_string()] }).unwrap();
    assert_eq!(tagged.songs.get(&id).unwrap().song.tags, ["studio", "crescendum"]);
    let mixing = tagged.apply(&LibraryAction::SetStage { id: id.clone(), stage: Some(Stage::Mixing) }).unwrap();
    assert_eq!(mixing.songs.get(&id).unwrap().song.stage, Some(Stage::Mixing));
    let cleared = mixing.apply(&LibraryAction::SetStage { id: id.clone(), stage: None }).unwrap();
    assert_eq!(cleared.songs.get(&id).unwrap().song.stage, None);
    assert_eq!(Stage::named(" MIXING "), Some(Stage::Mixing));
}

fn note(section: Option<&str>, bar: Option<u32>, text: &str) -> SongNote {
    SongNote { section: section.map(Into::into), bar, text: text.into() }
}

#[test]
fn a_song_s_notes_read_as_notes_with_their_anchors_and_old_text_is_kept() {
    let notes = "Bring the capo\n[Bridge] drums too loud in the monitors\n[bar 12] cut on the 1\n[Bridge, bar 3] watch the key change\n\n[bar 0] not a bar";
    assert_eq!(
        parse_notes(notes),
        vec![
            note(None, None, "Bring the capo"),
            note(Some("Bridge"), None, "drums too loud in the monitors"),
            note(None, Some(12), "cut on the 1"),
            note(Some("Bridge"), Some(3), "watch the key change"),
            note(Some("bar 0"), None, "not a bar"),
        ]
    );
    // Written after what is there, whose lines stay exactly as they were.
    let after = with_note(notes, &note(Some("Chorus"), None, "  more   vocal "), false).unwrap();
    let kept: Vec<&str> = notes.lines().filter(|line| !line.trim().is_empty()).collect();
    assert_eq!(after.lines().take(kept.len()).collect::<Vec<_>>(), kept, "every line as it was");
    assert!(after.ends_with("\n[Chorus] more vocal"), "{after}");
}

#[test]
fn a_note_replaces_the_one_at_its_anchor_and_only_that_one() {
    let notes = "[Bridge] too loud\n[Bridge, bar 3] a bar of it\nwhole song";
    let after = with_note(notes, &note(Some("bridge"), None, "fixed"), true).unwrap();
    assert_eq!(after, "[Bridge, bar 3] a bar of it\nwhole song\n[bridge] fixed");
    assert_eq!(with_note(notes, &note(None, None, "the set is long"), true).unwrap(), "[Bridge] too loud\n[Bridge, bar 3] a bar of it\nthe set is long");
    let read: Vec<_> = parse_notes(&after).into_iter().filter(|n| n.is_at(Some("Bridge"), None)).collect();
    assert_eq!(read.len(), 2, "{read:?}");
    assert_eq!(parse_notes(&after).into_iter().filter(|n| n.is_at(None, Some(3))).count(), 1);
}

#[test]
fn a_note_that_is_not_one_is_refused() {
    assert_eq!(with_note("", &note(None, None, "  "), false), Err(SongError::EmptyNote));
    assert_eq!(with_note("", &note(Some("A, B"), None, "x"), false), Err(SongError::NotAnAnchor { section: "A, B".into() }));
    assert_eq!(with_note("", &note(Some(" "), None, "x"), false), Err(SongError::NotAnAnchor { section: " ".into() }));
    assert_eq!(with_note("", &note(None, Some(0), "x"), false), Err(SongError::NotABar));
    let read: SongNotesAction = serde_json::from_str(r#"{"action":"read","song":"fire","section":"Bridge"}"#).unwrap();
    assert_eq!(read, SongNotesAction::Read { song: "fire".into(), section: Some("Bridge".into()), bar: None });
    let write: SongNotesAction = serde_json::from_str(r#"{"action":"write","song":"fire","text":"x","bar":4}"#).unwrap();
    assert_eq!(write, SongNotesAction::Write { song: "fire".into(), text: "x".into(), section: None, bar: Some(4), replace: false });
}
