//! The folders on a disk: a library moved or copied opens unchanged, a
//! song whose folder is gone is "not here" without stopping its setlist,
//! old Studio's files load, and a file that doesn't read is a problem
//! beside everything that does.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{FolderStore, Folders, OLD_KEPT, files::Disk};
use people::{Person, Team, TeamId};
use setlist::{Availability, NotHere, Piece, SetlistAction, SetlistId, SetlistStore};
use song::{LibraryAction, Song, SongId};
use song_key::Key;

fn store(root: &Path) -> FolderStore {
    FolderStore::new(Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    })
}

/// A session folder as far as anyone looking at the disk can tell.
fn session_in(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    fs::write(folder.join(format!("{name}.session")), "version 1\n").unwrap();
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Two songs with sessions, a setlist of both with a key change.
fn library_in(root: &Path) -> FolderStore {
    let store = store(root);
    for title in ["Know Me", "Drive To LA"] {
        let song = Song {
            key: Some(Key::major(4)),
            length: Some(200.0),
            ..Song::titled(title)
        };
        store.change_library(LibraryAction::PutSong { song, folder: None }).unwrap();
        session_in(&root.join("Songs").join(title));
    }
    store
        .execute(SetlistAction::CreateSetlist {
            id: SetlistId("recital".into()),
            name: "JT's Recital".into(),
            details: Default::default(),
        })
        .unwrap();
    for song in ["know-me", "drive-to-la"] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: SetlistId("recital".into()),
                piece: Piece::song(SongId(song.into()), ""),
                at: None,
            })
            .unwrap();
    }
    store
        .execute(SetlistAction::SetEntryKey {
            setlist: SetlistId("recital".into()),
            entry: setlist::EntryId(2),
            key: Some(Key::major(2)),
        })
        .unwrap();
    store
}

#[test]
fn the_files_are_where_a_person_would_look() {
    let root = tempfile::tempdir().unwrap();
    library_in(root.path());
    assert!(root.path().join("Songs/Know Me/Know Me.song").is_file());
    assert!(root.path().join("Songs/Know Me/Know Me.session").is_file());
    assert!(root.path().join("Setlists/JT's Recital.setlist").is_file());
    let text = fs::read_to_string(root.path().join("Setlists/JT's Recital.setlist")).unwrap();
    assert!(text.contains("{id 2, song drive-to-la, title \"Drive To LA\", key D}"), "{text}");
    assert!(
        !text.contains(&root.path().display().to_string()),
        "no path on this disk is written"
    );
}

#[test]
fn a_library_copied_to_another_folder_opens_there_unchanged() {
    let first = tempfile::tempdir().unwrap();
    let here = library_in(first.path());
    let second = tempfile::tempdir().unwrap();
    copy_folder(first.path(), second.path());
    let there = store(second.path());
    assert_eq!(there.library(), here.library());
    assert_eq!(there.setlists(), here.setlists());
    assert!(there.problems().is_empty(), "{:?}", there.problems());
    let resolved = there.resolve(SetlistId("recital".into())).unwrap();
    for availability in &resolved.availability {
        let Availability::Here { folder, .. } = availability else {
            panic!("every song is here: {availability:?}");
        };
        assert!(Path::new(folder).starts_with(second.path()), "found in the copy: {folder}");
    }
    // And the copy is its own: a change there leaves the first alone.
    there
        .execute(SetlistAction::RenameSetlist {
            setlist: SetlistId("recital".into()),
            name: "Renamed".into(),
        })
        .unwrap();
    assert_eq!(here.setlists().get(&SetlistId("recital".into())).unwrap().name, "JT's Recital");
}

#[test]
fn a_song_whose_folder_is_gone_is_not_here_and_the_setlist_still_loads() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    // Its session gone (as on a disk that has the song file and not the
    // recording yet): the song file is kept, the session folder not.
    fs::remove_file(root.path().join("Songs/Know Me/Know Me.session")).unwrap();
    let resolved = store.resolve(SetlistId("recital".into())).unwrap();
    assert_eq!(
        resolved.availability[0],
        Availability::NotHere(NotHere::Missing {
            folder: root.path().join("Songs/Know Me").display().to_string()
        })
    );
    assert!(matches!(resolved.availability[1], Availability::Here { length: Some(200.0), .. }));
    assert_eq!(resolved.playable(), vec![setlist::EntryId(2)]);
    // The whole folder gone: the song is out of the library, and its entry says so.
    fs::remove_dir_all(root.path().join("Songs/Know Me")).unwrap();
    let resolved = store.resolve(SetlistId("recital".into())).unwrap();
    assert_eq!(resolved.availability[0], Availability::NotHere(NotHere::NotInLibrary));
    assert!(store.problems().is_empty());
}

#[test]
fn a_session_folder_with_no_song_file_is_a_song() {
    let root = tempfile::tempdir().unwrap();
    session_in(&root.path().join("Songs/Live Set/know-me"));
    session_in(&root.path().join("Songs/Drive To LA - JT"));
    let library = store(root.path()).library();
    let know_me = library.get(&SongId("know-me".into())).expect("named for its folder");
    assert_eq!(know_me.song.title, "Know Me");
    assert_eq!(know_me.folder.as_str(), "Live Set/know-me");
    assert_eq!(library.get(&SongId("drive-to-la-jt".into())).unwrap().song.title, "Drive To LA");
    // Putting it writes its song file into its folder, where it is.
    let store = store(root.path());
    let song = Song {
        tempo: Some(70.0),
        ..know_me.song.clone()
    };
    store.change_library(LibraryAction::PutSong { song, folder: None }).unwrap();
    assert!(root.path().join("Songs/Live Set/know-me/know-me.song").is_file());
    // Taking out a song that is only its session folder is refused, and says how.
    let refused = store.change_library(LibraryAction::RemoveSong {
        id: SongId("drive-to-la-jt".into()),
    });
    assert!(matches!(refused, Err(setlist::SetlistError::Files { .. })), "{refused:?}");
}

#[test]
fn songs_with_a_folder_for_each_of_their_sessions_are_all_in_the_library_by_name() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("Setlists")).unwrap();
    for song in ["shore", "the river "] {
        let folder = root.path().join("Songs/The album").join(song);
        fs::create_dir_all(folder.join("Mix")).unwrap();
        fs::write(folder.join("Mix").join(format!("{song}.session")), "version 1\n").unwrap();
        session_in(&folder.join("Album"));
    }
    // The owner's own name for a file is the song's, its folder still its id.
    let jt = root.path().join("Songs/Drive To LA - JT");
    fs::create_dir_all(&jt).unwrap();
    fs::write(jt.join("Drive.session"), "version 1\n").unwrap();
    let store = store(root.path());
    let library = store.library();
    let listed: Vec<(&str, &str, &str)> = library
        .songs()
        .map(|placed| (placed.song.id.0.as_str(), placed.song.title.as_str(), placed.folder.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("album", "shore · Album", "The album/shore/Album"),
            ("drive-to-la-jt", "Drive", "Drive To LA - JT"),
            ("shore", "Shore", "The album/shore/Mix"),
            ("the-river", "The river", "The album/the river /Mix"),
            ("the-river-album", "the river · Album", "The album/the river /Album"),
        ]
    );
    assert!(store.problems().is_empty(), "{:?}", store.problems());
}

#[test]
fn an_old_setlist_file_loads_its_songs_by_folder_and_title() {
    let root = tempfile::tempdir().unwrap();
    session_in(&root.path().join("Songs/know-me"));
    session_in(&root.path().join("Songs/drive-to-la"));
    let old = root.path().join("Setlists/Recital/JT's Recital.setlist");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    let text = "# The recital.\n\n# Act I: “The Originals”\n../../Songs/know-me\n= Drive To La\n= Amazing Grace\n";
    fs::write(&old, text).unwrap();
    let store = store(root.path());
    let id = SetlistId("jt-s-recital".into());
    let resolved = store.resolve(id.clone()).unwrap();
    assert_eq!(resolved.setlist.name, "JT's Recital");
    assert_eq!(
        resolved.setlist.entries[0].piece,
        Piece::Section {
            name: "Act I: The Originals".into()
        }
    );
    assert_eq!(resolved.setlist.entries[1].song(), Some(&SongId("know-me".into())));
    assert_eq!(resolved.setlist.entries[2].song(), Some(&SongId("drive-to-la".into())));
    assert!(matches!(resolved.availability[1], Availability::Here { .. }));
    assert!(matches!(resolved.availability[2], Availability::Here { .. }));
    assert_eq!(resolved.availability[3], Availability::NotHere(NotHere::NotInLibrary));
    // Changing it writes this format, its old text kept beside it once.
    store
        .execute(SetlistAction::RenameSetlist {
            setlist: id.clone(),
            name: "Recital".into(),
        })
        .unwrap();
    assert_eq!(fs::read_to_string(old.with_extension(OLD_KEPT)).unwrap(), text);
    assert!(fs::read_to_string(&old).unwrap().starts_with("// A setlist"));
    assert_eq!(store.setlists().get(&id).unwrap().name, "Recital");
    assert_eq!(store.resolve(id).unwrap().setlist.entries.len(), 4);
}

#[test]
fn a_file_that_doesnt_read_is_a_problem_beside_what_does() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    fs::write(
        root.path().join("Setlists/Broken.setlist"),
        "version 1\nid broken\nname x\nkind gig\n",
    )
    .unwrap();
    fs::create_dir_all(root.path().join("Songs/Bad")).unwrap();
    fs::write(root.path().join("Songs/Bad/Bad.song"), "version 1\nid bad\n").unwrap();
    let problems = store.problems();
    assert_eq!(problems.len(), 2, "{problems:?}");
    let broken = problems.iter().find(|p| p.path.ends_with("Broken.setlist")).unwrap();
    assert_eq!((broken.line, broken.column), (4, 6));
    assert!(problems.iter().any(|p| p.path.ends_with("Bad.song") && p.why.contains("title")));
    assert_eq!(store.setlists().setlists().count(), 1, "the good one still loads");
    assert_eq!(store.library().len(), 2);
}

#[test]
fn two_files_with_one_id_keep_the_first_and_say_so() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    fs::copy(
        root.path().join("Setlists/JT's Recital.setlist"),
        root.path().join("Setlists/Copy.setlist"),
    )
    .unwrap();
    assert_eq!(store.setlists().setlists().count(), 1);
    let problems = store.problems();
    assert!(problems[0].path.ends_with("JT's Recital.setlist") || problems[0].path.ends_with("Copy.setlist"));
    assert!(problems[0].why.contains("already has the id"));
}

#[test]
fn deleting_and_duplicating_change_the_files() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    store
        .execute(SetlistAction::DuplicateSetlist {
            setlist: SetlistId("recital".into()),
            id: SetlistId("recital-2".into()),
            name: "JT's Recital".into(),
        })
        .unwrap();
    assert!(root.path().join("Setlists/JT's Recital (2).setlist").is_file());
    store
        .execute(SetlistAction::DeleteSetlist {
            setlist: SetlistId("recital".into()),
        })
        .unwrap();
    assert!(!root.path().join("Setlists/JT's Recital.setlist").exists());
    assert_eq!(store.setlists().setlists().count(), 1);
}

#[test]
fn moving_a_song_to_another_folder_moves_its_file() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    let song = store.library().get(&SongId("know-me".into())).unwrap().song.clone();
    store
        .change_library(LibraryAction::PutSong {
            song,
            folder: Some(song::RelativePath::new("Archive/Know Me").unwrap()),
        })
        .unwrap();
    assert!(root.path().join("Songs/Archive/Know Me/Know Me.song").is_file());
    assert!(!root.path().join("Songs/Know Me/Know Me.song").exists());
    assert_eq!(
        store.library().get(&SongId("know-me".into())).unwrap().folder.as_str(),
        "Archive/Know Me"
    );
}

#[test]
fn a_song_that_cant_be_moved_stays_where_it_was() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    let song = store.library().get(&SongId("know-me".into())).unwrap().song.clone();
    // A file where the folder would go: nothing can be written under it.
    fs::write(root.path().join("Songs/Archive"), "").unwrap();
    let folder = Some(song::RelativePath::new("Archive/Know Me").unwrap());
    store.change_library(LibraryAction::PutSong { song, folder }).unwrap_err();
    assert!(root.path().join("Songs/Know Me/Know Me.song").is_file());
    assert!(store.library().get(&SongId("know-me".into())).is_some());
}

#[test]
fn a_song_file_that_doesnt_read_is_never_written_over() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    let theirs = root.path().join("Songs/Late Train/Late Train.song");
    fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    fs::write(&theirs, "version 99\nfrom a newer Studio\n").unwrap();
    // Neither a new song there, nor one moved there, takes its place.
    let new = Song::titled("Late Train");
    store
        .change_library(LibraryAction::PutSong { song: new, folder: None })
        .unwrap_err();
    let song = store.library().get(&SongId("know-me".into())).unwrap().song.clone();
    let folder = Some(song::RelativePath::new("Late Train").unwrap());
    store.change_library(LibraryAction::PutSong { song, folder }).unwrap_err();
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "version 99\nfrom a newer Studio\n");
    assert!(root.path().join("Songs/Know Me/Know Me.song").is_file());
}

#[test]
fn an_event_its_people_and_teams_are_files_a_person_would_find() {
    use setlist::{Event, EventId, Lineup, Position, Slot, SlotItem};
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    for (key, name) in [("amy-north", "Amy North"), ("tess-vale", "Tess Vale")] {
        store
            .execute(SetlistAction::PutPerson {
                person: Person::named(key, name),
            })
            .unwrap();
    }
    let team = Team {
        id: TeamId::new("tech"),
        name: "Tech".into(),
        people: vec![people::PersonKey::new("tess-vale").into()],
        notes: String::new(),
        org: None,
    };
    store.execute(SetlistAction::PutTeam { team }).unwrap();
    let event = Event {
        crew: Lineup {
            positions: vec![Position::held("foh", "tess-vale")],
            players: Vec::new(),
        },
        order: vec![Slot {
            items: vec![
                SlotItem::Set {
                    setlist: SetlistId("recital".into()),
                },
                SlotItem::Open { name: "Band 2b".into() },
            ],
            ..Slot::default()
        }],
        ..Event::named("spring", "Spring Recital")
    };
    store.execute(SetlistAction::PutEvent { event: event.clone() }).unwrap();
    store
        .execute(SetlistAction::SetLineup {
            setlist: SetlistId("recital".into()),
            lineup: Lineup {
                positions: vec![Position::held("vocals", "amy-north")],
                players: Vec::new(),
            },
        })
        .unwrap();
    let setlists = root.path().join("Setlists");
    assert!(setlists.join("People/amy-north.person").is_file());
    assert!(setlists.join("Teams/tech.team").is_file());
    let event_text = fs::read_to_string(setlists.join("Spring Recital.event")).unwrap();
    assert!(event_text.contains("{set recital} {open \"Band 2b\"}"), "{event_text}");
    let set_text = fs::read_to_string(setlists.join("JT's Recital.setlist")).unwrap();
    assert!(
        set_text.contains("event spring\n") && set_text.contains("{seat vocals, person amy-north}"),
        "{set_text}"
    );
    // Read back from the files alone, the same.
    let again = store.setlists();
    assert_eq!(again.event(&EventId("spring".into())), Some(&event));
    assert_eq!(again.people().count(), 2);
    assert!(store.problems().is_empty(), "{:?}", store.problems());
}

/// Someone added under a key whose file is there but doesn't read (another
/// Studio's newer form, a slip of the hand) gets a file beside it.
#[test]
fn a_new_persons_file_never_replaces_one_that_doesnt_read() {
    let root = tempfile::tempdir().unwrap();
    let store = store(root.path());
    let people = root.path().join("Setlists/People");
    fs::create_dir_all(&people).unwrap();
    let broken = "version 2\nkey amy-north\nname \"Amy North\"\nphone 5\n";
    fs::write(people.join("amy-north.person"), broken).unwrap();
    store
        .execute(SetlistAction::PutPerson {
            person: Person::named("amy-north", "Amy North"),
        })
        .unwrap();
    assert_eq!(fs::read_to_string(people.join("amy-north.person")).unwrap(), broken);
    assert!(people.join("amy-north (2).person").is_file());
    assert_eq!(store.setlists().people().count(), 1);
}

/// Two machines each gave a person of their own the same account, and both
/// files synced in: both load (a lineup may name either), and it's said.
#[test]
fn two_people_with_one_account_is_a_problem() {
    let root = tempfile::tempdir().unwrap();
    let store = store(root.path());
    let people = root.path().join("Setlists/People");
    fs::create_dir_all(&people).unwrap();
    for (key, name) in [("amy", "Amy"), ("amy-north", "Amy North")] {
        fs::write(
            people.join(format!("{key}.person")),
            format!("version 2\nkey {key}\nname \"{name}\"\naccount u-amy\n"),
        )
        .unwrap();
    }
    assert_eq!(store.setlists().people().count(), 2);
    let problems = store.problems();
    assert!(
        problems
            .iter()
            .any(|one| one.path.ends_with("amy-north.person") && one.why.contains("`amy` has the same account")),
        "{problems:?}"
    );
}

#[test]
fn an_old_series_file_is_read_and_written_back_as_an_event() {
    use setlist::{Date, Details, EventId};
    let root = tempfile::tempdir().unwrap();
    let store = store(root.path());
    let setlists = root.path().join("Setlists");
    fs::create_dir_all(&setlists).unwrap();
    let old =
        "// A recurring event: its meetings are setlists.\nversion 1\nid main\nname \"Main Service\"\ndays (sunday)\nroom Sanctuary\n";
    fs::write(setlists.join("main.series"), old).unwrap();
    let event = store.setlists().event(&EventId("main".into())).cloned().expect("read as an event");
    assert!(event.is_recurring());
    // A meeting of it, as before.
    store
        .execute(SetlistAction::CreateSetlist {
            id: SetlistId("x".into()),
            name: String::new(),
            details: Details {
                event: Some(event.id.clone()),
                date: Some(Date {
                    year: 2027,
                    month: 1,
                    day: 3,
                }),
                ..Details::default()
            },
        })
        .unwrap();
    assert_eq!(
        store.setlists().get(&SetlistId("main_2027-01-03".into())).unwrap().details.venue,
        "Sanctuary"
    );
    // Changed: written as an event, the old text kept.
    let changed = setlist::Event {
        notes: "Communion first Sunday".into(),
        ..event
    };
    store.execute(SetlistAction::PutEvent { event: changed.clone() }).unwrap();
    assert!(setlists.join("main.event").is_file());
    assert!(!setlists.join("main.series").exists());
    assert_eq!(fs::read_to_string(setlists.join("main.series.v0")).unwrap(), old);
    assert_eq!(store.setlists().event(&changed.id), Some(&changed));
}

#[test]
fn each_publish_is_a_file_kept_as_sent_and_goes_with_its_setlist() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    let recital = SetlistId("recital".into());
    let publish = |note: &str| SetlistAction::PublishSetlist {
        setlist: recital.clone(),
        note: note.into(),
        by: None,
        date: None,
    };
    store.execute(publish("First draft")).unwrap();
    store
        .execute(SetlistAction::MoveEntry {
            setlist: recital.clone(),
            entry: setlist::EntryId(2),
            to: 0,
        })
        .unwrap();
    store.execute(publish("Swapped them")).unwrap();
    let published = root.path().join("Setlists/Published/recital");
    assert!(published.join("1.setlist").is_file() && published.join("2.setlist").is_file());

    let setlists = store.setlists();
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    assert_eq!(setlists.setlists().count(), 1, "a revision isn't a setlist of its own");
    let first = setlists.revision(&recital, Some(1)).unwrap();
    assert_eq!(first.entries[0].id, setlist::EntryId(1), "revision 1 as it was sent");
    assert_eq!(first.details.published.as_ref().unwrap().note, "First draft");
    assert!(!setlists.unpublished(&recital));
    assert!(
        fs::read_to_string(root.path().join("Setlists/JT's Recital.setlist"))
            .unwrap()
            .contains("published {revision 2, note \"Swapped them\"}")
    );

    // One that doesn't read (a newer version's): its number is published
    // again, and what it says is kept.
    fs::write(published.join("2.setlist"), "a newer version's").unwrap();
    store.execute(publish("Once more")).unwrap();
    assert!(fs::read_to_string(published.join("2.setlist")).unwrap().contains("Once more"));
    assert_eq!(fs::read_to_string(published.join("2.setlist.unread")).unwrap(), "a newer version's");
    fs::remove_file(published.join("2.setlist.unread")).unwrap();

    store.execute(SetlistAction::DeleteSetlist { setlist: recital.clone() }).unwrap();
    assert!(!published.exists(), "a deleted setlist's revisions go with it");
}

#[test]
fn a_revision_in_the_wrong_place_is_a_problem() {
    let root = tempfile::tempdir().unwrap();
    let store = library_in(root.path());
    store
        .execute(SetlistAction::PublishSetlist {
            setlist: SetlistId("recital".into()),
            note: String::new(),
            by: None,
            date: None,
        })
        .unwrap();
    let published = root.path().join("Setlists/Published/recital");
    fs::copy(published.join("1.setlist"), published.join("7.setlist")).unwrap();
    let problems = store.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(store.setlists().revisions(&SetlistId("recital".into())).len(), 1);
}

/// The disk, counting the folders read.
#[derive(Default)]
struct Counting(std::sync::atomic::AtomicUsize);

impl Counting {
    fn read_since(&self) -> usize {
        self.0.swap(0, std::sync::atomic::Ordering::Relaxed)
    }
}

impl text_files::Files for Counting {
    fn entries(&self, folder: &Path) -> std::io::Result<Vec<PathBuf>> {
        Disk.entries(folder)
    }
    fn listed(&self, folder: &Path) -> std::io::Result<Vec<(PathBuf, Option<bool>)>> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Disk.listed(folder)
    }
    fn changed(&self, folder: &Path) -> Option<std::time::SystemTime> {
        Disk.changed(folder)
    }
    fn is_file(&self, path: &Path) -> bool {
        Disk.is_file(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        Disk.is_dir(path)
    }
    fn read(&self, path: &Path) -> std::io::Result<String> {
        Disk.read(path)
    }
    fn write(&self, path: &Path, text: &str) -> std::io::Result<()> {
        Disk.write(path, text)
    }
    fn remove(&self, path: &Path) -> std::io::Result<()> {
        Disk.remove(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        Disk.rename(from, to)
    }
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        Disk.copy(from, to)
    }
    fn remove_empty_folder(&self, folder: &Path) {
        Disk.remove_empty_folder(folder);
    }
}

/// One press in a setlist reads the songs three times, and a songs folder
/// holds a hundred thousand files: the window stood still for seconds.
#[test]
fn a_folder_is_read_again_only_once_something_in_it_came_or_went() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    session_in(&songs.join("Shore"));
    session_in(&songs.join("Band/River"));
    fs::create_dir_all(songs.join("Band/Media")).unwrap();
    fs::write(songs.join("Band/Media/take.wav"), "").unwrap();
    // As they are an hour later.
    let settle = |folder: &str| {
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::open(songs.join(folder)).unwrap().set_modified(hour_ago).unwrap();
    };
    for folder in ["", "Shore", "Band", "Band/River", "Band/Media"] {
        settle(folder);
    }
    let folders = Folders {
        songs: songs.clone(),
        setlists: root.path().join("Setlists"),
    };
    let store = FolderStore::over(folders, Counting::default());
    let titles = || {
        let library = store.library();
        let mut titles: Vec<String> = library.songs().map(|placed| placed.song.title.clone()).collect();
        titles.sort();
        titles
    };
    assert_eq!(titles(), ["River", "Shore"]);
    assert_eq!(store.files().read_since(), 5);
    assert_eq!(titles(), ["River", "Shore"]);
    assert_eq!(store.files().read_since(), 0, "nothing changed");

    session_in(&songs.join("Band/Lake"));
    assert_eq!(titles(), ["Lake", "River", "Shore"], "a song put there is found at once");
    settle("Band");
    settle("Band/Lake");
    assert_eq!(titles(), ["Lake", "River", "Shore"]);
    store.files().read_since();
    fs::remove_dir_all(songs.join("Shore")).unwrap();
    assert_eq!(titles(), ["Lake", "River"], "so is one taken away");
    assert_eq!(store.files().read_since(), 1, "the folder that changed");
}
