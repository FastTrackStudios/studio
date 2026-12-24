//! The folder store keeps the room contract's promises, and its files read
//! as a person would write them.

use room::{Live, Loaded};

use super::*;

struct Rig {
    folder: tempfile::TempDir,
}

impl Default for Rig {
    fn default() -> Rig {
        Rig {
            folder: tempfile::tempdir().expect("a folder"),
        }
    }
}

impl room_conformance::Rig for Rig {
    type Store = RoomFiles;
    fn store(&mut self) -> RoomFiles {
        RoomFiles::new(self.folder.path().join("Rooms"))
    }
    fn reopen(&mut self) -> RoomFiles {
        RoomFiles::new(self.folder.path().join("Rooms"))
    }
}

room_conformance::suite!(Rig::default);

fn sunday() -> Room {
    Room {
        id: RoomId::parse("sunday-band-x7k2").expect("an id"),
        name: "Sunday band".into(),
        org: "grace".into(),
        live: Some(Live {
            leader: "Cody".into(),
            endpoint: "cody".into(),
            addrs: vec!["127.0.0.1:4100".into()],
            relays: Vec::new(),
        }),
        setlist: Some(Loaded::of_path("Setlists/Sunday.setlist", "Sunday")),
        guests: Vec::new(),
    }
}

#[test]
fn a_rooms_file_reads_back_as_the_room_it_was() {
    let room = sunday();
    let written = text(&room);
    assert!(
        written.starts_with("version 1\nid sunday-band-x7k2\nname \"Sunday band\"\norg \"grace\"\nlive {"),
        "{written}"
    );
    assert!(!written.contains("guests"), "nothing to say, nothing written");
    assert_eq!(room_of(&written), Ok(room));
}

#[test]
fn a_room_written_by_hand_reads() {
    let by_hand = "version 1\nid practice\nname Practice\norg grace\nsetlist {kind \"session\", path \"Songs/Hymn\", title \"Hymn\"}\n";
    let room = room_of(by_hand).expect("reads");
    assert_eq!(
        (room.name.as_str(), room.setlist.map(|s| s.title)),
        ("Practice", Some("Hymn".into()))
    );
}

#[test]
fn a_file_that_doesnt_read_is_said_and_the_others_still_load() {
    let folder = tempfile::tempdir().expect("a folder");
    let store = RoomFiles::new(folder.path());
    store
        .execute(RoomAction::CreateRoom {
            id: RoomId::parse("good").expect("an id"),
            name: "Good".into(),
            org: "grace".into(),
        })
        .expect("made");
    std::fs::write(folder.path().join("bad.room"), "version 1\nid bad\nnope 1\n").expect("our file");
    std::fs::write(folder.path().join("notes.txt"), "not a room").expect("our file");
    assert_eq!(store.rooms().rooms().len(), 1);
    let problems = store.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("bad.room") && problems[0].contains("nope"), "{problems:?}");
    assert_eq!(
        std::fs::read_to_string(folder.path().join("bad.room")).expect("kept"),
        "version 1\nid bad\nnope 1\n",
        "left as it was"
    );
}
