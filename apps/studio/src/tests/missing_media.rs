//! The line that says a song's files were found or are missing, the folder
//! chooser, and an imported song's first save.

use std::path::Path;

use audio_item::AudioItem;
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemAction, ItemId, KindValue};
use media_finding::{Finding, Found};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, engine};
use crate::folder_pick::{For, Pick, folders_in};
use crate::missing_media::says;

#[test]
fn the_line_counts_what_was_found_and_what_is_still_missing() {
    let finding = |found: usize, missing: usize| Finding {
        found: (0..found)
            .map(|n| Found {
                from: format!("/a/{n}.wav"),
                to: format!("/b/{n}.wav"),
            })
            .collect(),
        missing: (0..missing).map(|n| format!("/c/{n}.wav")).collect(),
    };
    assert_eq!(says(&finding(0, 0)), None);
    assert_eq!(says(&finding(88, 0)).as_deref(), Some("88 missing files found"));
    assert_eq!(says(&finding(1, 0)).as_deref(), Some("1 missing file found"));
    assert_eq!(says(&finding(85, 3)).as_deref(), Some("85 missing files found · 3 still missing"));
    assert_eq!(says(&finding(0, 1)).as_deref(), Some("1 missing file"));
}

#[test]
fn a_first_save_takes_a_new_folder_of_the_songs_name() {
    let save = |name: &str| {
        Pick {
            what: For::FirstSave { name: name.into() },
            at: "/songs".into(),
        }
        .takes()
    };
    assert_eq!(save(" Unbreakable ").as_deref(), Some(Path::new("/songs/Unbreakable")));
    for unsound in ["", "  ", "..", "a/b"] {
        assert_eq!(save(unsound), None, "{unsound:?}");
    }
    assert_eq!(
        Pick {
            what: For::MissingMedia,
            at: "/songs".into()
        }
        .takes()
        .as_deref(),
        Some(Path::new("/songs"))
    );
}

#[test]
fn only_folders_are_listed_by_name_and_hidden_ones_left_out() {
    let root = tempfile::tempdir().unwrap();
    for name in ["beta", "Alpha", ".hidden"] {
        std::fs::create_dir(root.path().join(name)).unwrap();
    }
    std::fs::write(root.path().join("song.wav"), b"").unwrap();
    assert_eq!(folders_in(root.path()), ["Alpha", "beta"]);
    assert!(folders_in(Path::new("/nowhere/at/all")).is_empty());
}

/// A missing file found in the folder chosen is played, as a step this
/// window undoes; Save then asks where, and saves there.
#[test]
fn a_file_found_is_this_windows_step_and_the_first_save_asks_where() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    std::fs::create_dir(folder.join("Media")).unwrap();
    let file = folder.join("Media/Kick.wav");
    std::fs::write(&file, b"RIFF").unwrap();
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let mut item = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 0.0, 1.0);
    item.data = AudioItem::new("/gone/Media/Kick.wav").to_data();
    window.does(|screen| {
        screen.run_actions(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Kick"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ]);
    });
    room.pump();
    window.settle();
    let source = |window: &mut Window| {
        window.does(
            |screen| match screen.project.peek().items.get(ItemId(1)).unwrap().data.get(audio_item::SOURCE) {
                Some(KindValue::Text(source)) => source.clone(),
                other => panic!("no source: {other:?}"),
            },
        )
    };

    window.does(|screen| screen.folder_picked(&For::MissingMedia, &folder));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while window.does(|screen| screen.missing_media.peek().is_none()) {
        assert!(
            std::time::Instant::now() < until,
            "the engine never answered: {:?}",
            window.does(|screen| screen.refused.peek().clone())
        );
        room.pump();
        // A frame: when a window takes the engine's answers in.
        window.tick();
    }
    assert_eq!(source(&mut window), file.display().to_string());
    assert_eq!(
        window.does(|screen| says(screen.missing_media.peek().as_ref().unwrap())).as_deref(),
        Some("1 missing file found")
    );
    window.does(|screen| screen.run_named("history.undo"));
    window.settle();
    assert_eq!(source(&mut window), "/gone/Media/Kick.wav");
    assert!(window.html().contains(">1 missing file<"), "undone, it is missing again");

    // Once what was just undone is written.
    let mut until = |window: &mut Window, what: &str, there: &dyn Fn(&mut Window) -> bool| {
        let begun = std::time::Instant::now();
        while !there(window) {
            let refused = window.does(|screen| screen.refused.peek().clone());
            assert!(begun.elapsed() < std::time::Duration::from_secs(20), "{what}: {refused:?}");
            room.pump();
            window.tick();
            window.settle();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    window.does(|screen| screen.run_named("project_file.save_session"));
    until(&mut window, "asked where", &|window| {
        window.does(|screen| screen.picking.peek().is_some())
    });
    let pick = window.does(|screen| screen.picking.peek().clone()).expect("asked where");
    assert!(matches!(pick.what, For::FirstSave { .. }));
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
    let to = folder.join("Kick song");
    window.does(|screen| screen.folder_picked(&pick.what, &to));
    until(&mut window, "saved", &|_| to.is_dir());
}

#[test]
fn open_project_lists_only_songs_and_reaper_projects() {
    let root = tempfile::tempdir().unwrap();
    for name in ["mix.RPP", "Song.session", ".hidden.rpp", "take.wav", "mix.rpp-bak"] {
        std::fs::write(root.path().join(name), b"").unwrap();
    }
    std::fs::create_dir(root.path().join("folder.rpp")).unwrap();
    let files = crate::folder_pick::projects_in(root.path());
    assert_eq!(files, [root.path().join("mix.RPP"), root.path().join("Song.session")]);
    for path in files {
        assert_eq!(
            Pick {
                what: For::OpenProject,
                at: path.clone()
            }
            .takes(),
            Some(path)
        );
    }
    assert!(
        Pick {
            what: For::OpenProject,
            at: root.path().to_path_buf()
        }
        .takes()
        .is_none()
    );
}
