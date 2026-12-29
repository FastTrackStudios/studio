//! The rows with plain values from the golden session and a scan made up
//! for it, every gesture as the actions it sends, a real look at a folder
//! on disk, and the bay drawn and pressed with no screen.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use actions::Action;
use audio_item::AudioItemAction;
use dioxus::prelude::*;
use headless_window::Headless;
use item::{ItemAction, ItemId};
use media::{Availability, MediaId};
use project::ProjectState;
use timeline::{Pick, TimelineAction};

use super::*;

fn golden() -> ProjectState {
    (*golden_session::project()).clone()
}

/// The golden session's first audio item's file, and that item.
fn first_audio(project: &ProjectState) -> (String, ItemId) {
    let item = project
        .items
        .all()
        .iter()
        .find(|item| item.kind == audio_item::KIND)
        .expect("an audio item");
    let audio = audio_item::AudioItem::from_data(&item.data).expect("its source");
    (audio.source.0, item.id)
}

/// `project` with `actions` done to it, as the one step they are.
fn after(project: &ProjectState, actions: &[Action]) -> ProjectState {
    let step: Vec<_> = actions
        .iter()
        .map(|action| action.project().expect("the project's, so one step"))
        .collect();
    project.apply_all(&step).expect("applies")
}

fn here(seconds: f64) -> Facts {
    Facts {
        availability: Availability::Here,
        info: Some(Header {
            seconds,
            channels: 2,
            rate: 48_000,
        }),
        size: Some(1_000_000),
    }
}

#[test]
fn every_file_the_song_plays_is_used_by_its_items_and_their_tracks() {
    let project = golden();
    let uses = uses(&project);
    assert!(uses.len() > 100, "the song plays hundreds of takes: {}", uses.len());
    for item in project.items.all().iter().filter(|item| item.kind == audio_item::KIND) {
        let Some(audio) = audio_item::AudioItem::from_data(&item.data) else {
            continue;
        };
        let usage = uses.get(&audio.source.0).expect("every audio item's file is listed");
        assert!(usage.items.contains(&item.id) && usage.tracks.contains(&item.track));
        assert_eq!(usage.kind, Some(Kind::Audio));
        assert!(usage.audio, "relinkable");
    }
}

#[test]
fn before_a_scan_every_used_file_is_a_row_still_being_checked() {
    let project = golden();
    let rows = rows(&project, &Scan::default());
    assert_eq!(rows.len(), uses(&project).len());
    assert!(
        rows.iter()
            .all(|row| row.used() && row.state == State::Checking && row.header.is_none())
    );
    let (file, _) = first_audio(&project);
    let row = rows.iter().find(|row| row.id == file).expect("its row");
    assert!(row.folder.ends_with("Media"), "{}", row.folder);
    assert_eq!(format!("{}/{}", row.folder, row.name), file);
}

#[test]
fn a_scan_says_whats_here_whats_not_and_what_nothing_uses() {
    let project = golden();
    let (file, _) = first_audio(&project);
    let mut scan = Scan {
        done: true,
        ..Scan::default()
    };
    scan.files.insert(file.clone(), here(12.5));
    let other = uses(&project).into_keys().find(|id| *id != file).expect("another file");
    scan.files.insert(
        other.clone(),
        Facts {
            availability: Availability::Offline,
            info: None,
            size: None,
        },
    );
    scan.unused.insert("Media/Old take.wav".into(), here(3.0));
    let rows = rows(&project, &scan);
    let row = |id: &str| rows.iter().find(|row| row.id == id).expect("its row").clone();
    assert_eq!(
        (row(&file).state, row(&file).header.map(|header| header.seconds)),
        (State::Online, Some(12.5))
    );
    assert_eq!(row(&other).state, State::Offline);
    let old = row("Media/Old take.wav");
    assert!(!old.used() && !old.relinkable);
    assert_eq!(
        rows.last().map(|row| row.id.as_str()),
        Some("Media/Old take.wav"),
        "the unused after the used"
    );
    assert_eq!(filtered(&rows, "", Show::Unused).len(), 1);
    assert_eq!(filtered(&rows, "", Show::Offline).len(), 1);
    assert_eq!(filtered(&rows, "OLD TAKE", Show::All).len(), 1);
    assert_eq!(filtered(&rows, "", Show::Video).len(), 0);
}

fn named(id: &str, seconds: Option<f64>, size: Option<u64>) -> MediaRow {
    MediaRow {
        id: format!("Media/{id}"),
        name: id.into(),
        folder: "Media".into(),
        kind: Kind::Audio,
        header: seconds.map(|seconds| Header {
            seconds,
            channels: 1,
            rate: 44_100,
        }),
        size,
        state: State::Online,
        items: vec![ItemId(1)],
        tracks: Vec::new(),
        relinkable: true,
    }
}

#[test]
fn sorting_puts_what_isnt_known_last_either_way() {
    let mut rows = vec![
        named("b.wav", Some(2.0), None),
        named("a.wav", None, Some(5)),
        named("c.wav", Some(1.0), Some(9)),
    ];
    let names = |rows: &[MediaRow]| rows.iter().map(|row| row.name.clone()).collect::<Vec<_>>();
    sort(&mut rows, Column::Length, true);
    assert_eq!(names(&rows), ["c.wav", "b.wav", "a.wav"]);
    sort(&mut rows, Column::Length, false);
    assert_eq!(names(&rows), ["b.wav", "c.wav", "a.wav"]);
    sort(&mut rows, Column::Size, false);
    assert_eq!(names(&rows), ["c.wav", "a.wav", "b.wav"]);
    sort(&mut rows, Column::Name, false);
    assert_eq!(names(&rows), ["c.wav", "b.wav", "a.wav"]);
}

#[test]
fn a_files_gestures_send_the_actions_for_its_items() {
    let project = golden();
    let (file, item) = first_audio(&project);
    let rows = rows(&project, &Scan::default());
    let row = rows.iter().find(|row| row.id == file).expect("its row");
    assert_eq!(
        select_items(row),
        Some(Action::from(TimelineAction::SelectItems {
            items: row.items.clone(),
            how: Pick::Only
        }))
    );
    assert!(row.items.contains(&item));
    let replaced = after(&project, &replace(&project.items, row, "Media/Other.wav"));
    assert!(!uses(&replaced).contains_key(&file) && uses(&replaced)["Media/Other.wav"].items.contains(&item));
    assert!(replace(&project.items, row, &file).is_empty(), "itself: nothing");
    let removed = remove_from_project(row);
    assert_eq!(removed.len(), row.items.len());
    assert!(removed.contains(&Action::from(ItemAction::RemoveItem { id: item })));
    assert!(!uses(&after(&project, &removed)).contains_key(&file), "nothing plays it any more");
    let unused = MediaRow {
        items: Vec::new(),
        relinkable: false,
        ..row.clone()
    };
    assert_eq!(select_items(&unused), None);
    assert!(replace(&project.items, &unused, "Media/Other.wav").is_empty());
}

/// Another recording has notes of its own; one that's only moved is the same.
#[test]
fn a_file_replaced_takes_its_tuned_notes_with_it_and_one_relinked_keeps_them() {
    let project = golden();
    let (file, item) = first_audio(&project);
    let mut data = project.items.get(item).expect("the item").data.clone();
    data.insert("tune:1".into(), item::KindValue::Text("0 1 57.4 0.9 shift=-0.4".into()));
    let project = after(&project, &[ItemAction::SetItemData { id: item, data }.into()]);
    let tuned = |project: &ProjectState| project.items.get(item).expect("the item").data.contains_key("tune:1");
    let rows = rows(&project, &Scan::default());
    let row = rows.iter().find(|row| row.id == file).expect("its row");
    assert!(!tuned(&after(&project, &replace(&project.items, row, "Media/Other.wav"))));
    let relink = AudioItemAction::Relink {
        from: MediaId(file),
        to: MediaId("Media/Other.wav".into()),
    };
    let moved: Vec<Action> = relink
        .to_item_actions(&project.items)
        .expect("it's played")
        .into_iter()
        .map(Action::from)
        .collect();
    assert!(tuned(&after(&project, &moved)));
}

/// The one folder nearly every file is in isn't said on each row: a file
/// from elsewhere is, by the end of its path.
#[test]
fn a_file_says_its_folder_only_when_its_not_the_usual_one() {
    let usual = "/home/me/Songs/One/Media";
    assert_eq!(place(usual, usual), "");
    assert_eq!(place("Media", usual), "Media");
    assert_eq!(place("/mnt/drive/Drums/Day 1", usual), "…/Drums/Day 1");
    let rows = rows(&golden(), &Scan::default());
    let most = rows.iter().filter(|row| row.folder == usual_folder(&rows)).count();
    assert!(most * 2 > rows.len(), "{most} of {}", rows.len());
}

#[test]
fn a_rename_keeps_the_folder_and_extension_and_refuses_a_path() {
    let row = named("Kick In.wav", None, None);
    assert_eq!(renamed(&row, " Kick Inside "), Some("Media/Kick Inside.wav".into()));
    assert_eq!(renamed(&row, "Kick.aif"), Some("Media/Kick.aif".into()));
    assert_eq!(renamed(&row, "Kick In.wav"), None, "its own name");
    assert_eq!(renamed(&row, "../Kick"), None);
    assert_eq!(renamed(&row, ""), None);
}

#[test]
fn lengths_sizes_and_rates_read_as_a_person_says_them() {
    assert_eq!(clock(205.44), "3:25.4");
    assert_eq!(clock(3723.0), "1:02:03");
    assert_eq!(size(210_000_000), "210 MB");
    assert_eq!(size(1_400_000_000), "1.4 GB");
    assert_eq!(rate(48_000), "48 kHz");
    assert_eq!(rate(44_100), "44.1 kHz");
}

/// A folder of its own for one test, gone when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("media-bay-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path); // Left by a run that crashed: fine if there's none.
        std::fs::create_dir_all(path.join("Media")).expect("a temporary folder");
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0); // A temporary folder: nothing to do if it's gone.
    }
}

/// A WAV file of `frames` frames of 16-bit stereo at 48 kHz, all silence.
fn wav(frames: u32) -> Vec<u8> {
    let data = frames * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.resize(bytes.len() + data as usize, 0);
    bytes
}

#[test]
fn a_look_at_the_disk_reads_headers_and_finds_the_unused() {
    let folder = Folder::new("scan");
    let media = folder.0.join("Media");
    std::fs::write(media.join("Kick.wav"), wav(24_000)).expect("written");
    std::fs::write(media.join("Old take.wav"), wav(48_000)).expect("written");
    std::fs::write(media.join(".hidden.wav"), wav(1)).expect("written");
    std::fs::write(media.join("Kick.wav.reapeaks"), b"peaks").expect("written");
    let used = vec!["Media/Kick.wav".to_owned(), "Media/Gone.wav".to_owned()];
    let scan = disk::scan(&folder.0, &used, &|id: &str| {
        if id.ends_with("Kick.wav") {
            Availability::Here
        } else {
            Availability::Offline
        }
    });
    assert!(scan.done);
    let kick = &scan.files["Media/Kick.wav"];
    assert_eq!(
        kick.info,
        Some(Header {
            seconds: 0.5,
            channels: 2,
            rate: 48_000
        })
    );
    assert_eq!(kick.size, Some(44 + 96_000));
    assert_eq!(
        scan.files["Media/Gone.wav"],
        Facts {
            availability: Availability::Offline,
            info: None,
            size: None
        }
    );
    assert_eq!(
        scan.unused.keys().cloned().collect::<Vec<_>>(),
        ["Media/Old take.wav"],
        "no hidden file, no peaks, nothing used"
    );
    assert_eq!(scan.unused["Media/Old take.wav"].info.map(|info| info.seconds), Some(1.0));
}

#[test]
fn a_file_is_renamed_never_over_another_and_only_inside_the_folder() {
    let folder = Folder::new("rename");
    let media = folder.0.join("Media");
    std::fs::write(media.join("a.wav"), wav(1)).expect("written");
    std::fs::write(media.join("b.wav"), wav(1)).expect("written");
    assert_eq!(
        disk::rename(&folder.0, "Media/a.wav", "Media/b.wav", &[]),
        Err(disk::DiskError::Exists { id: "Media/b.wav".into() })
    );
    assert!(matches!(
        disk::rename(&folder.0, "Media/a.wav", "../a.wav", &[]),
        Err(disk::DiskError::Outside { .. })
    ));
    assert_eq!(disk::rename(&folder.0, "Media/a.wav", "Media/c.wav", &[]), Ok(()));
    assert!(media.join("c.wav").exists() && !media.join("a.wav").exists());
}

/// An undo to before a rename plays the file by its old name, so that name
/// stays that file's, and isn't one nothing uses.
#[test]
fn a_file_the_song_plays_keeps_its_old_name_beside_the_new() {
    let folder = Folder::new("renamed");
    let media = folder.0.join("Media");
    std::fs::write(media.join("Vox-01.wav"), wav(1)).expect("written");
    let used = ids(&["Media/Vox-01.wav"]);
    assert_eq!(disk::rename(&folder.0, "Media/Vox-01.wav", "Media/Vox keep.wav", &used), Ok(()));
    for name in ["Vox-01.wav", "Vox keep.wav"] {
        assert_eq!(std::fs::read(media.join(name)).expect("there"), wav(1), "{name}");
    }
    let used = ids(&["Media/Vox keep.wav"]);
    let scan = disk::scan(&folder.0, &used, &|_| Availability::Here);
    assert!(scan.unused.is_empty(), "{:?}", scan.unused);
    assert_eq!(
        disk::rename(&folder.0, "Media/Vox keep.wav", "Media/Vox-01.wav", &used),
        Ok(()),
        "and back"
    );
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn whats_put_aside_is_still_there_and_never_over_another() {
    let folder = Folder::new("aside");
    let media = folder.0.join("Media");
    for (name, seconds) in [("a.wav", 1), ("b.wav", 1)] {
        std::fs::write(media.join(name), wav(seconds)).expect("written");
    }
    let done = disk::put_aside(&folder.0, &ids(&["Media/a.wav", "/etc/passwd", "../x.wav"]), &[]);
    assert_eq!(done[0].1, Ok(()));
    for refused in &done[1..] {
        assert!(matches!(refused.1, Err(disk::DiskError::Outside { .. })), "{refused:?}");
    }
    let aside = folder.0.join(media::ASIDE);
    assert!(aside.join("Media/a.wav").exists() && !media.join("a.wav").exists() && media.join("b.wav").exists());
    // Another of the same name keeps it, in a folder of its own.
    std::fs::write(media.join("a.wav"), wav(2)).expect("written");
    assert_eq!(disk::put_aside(&folder.0, &ids(&["Media/a.wav"]), &[])[0].1, Ok(()));
    assert_eq!(std::fs::read(aside.join("Media/a.wav")).expect("read"), wav(1));
    assert_eq!(std::fs::read(aside.join("2/Media/a.wav")).expect("read"), wav(2));
    // Found again and played from there, the others put aside are left be.
    let scan = disk::scan(&folder.0, &ids(&["Unused Media/Media/a.wav"]), &|_| Availability::Here);
    assert_eq!(scan.unused.keys().collect::<Vec<_>>(), ["Media/b.wav"]);
}

/// "Find" names a file by its whole path, inside the song's folder too: it
/// was listed as unused, and deleted.
#[test]
fn a_file_the_song_names_by_its_whole_path_is_used() {
    let folder = Folder::new("whole");
    let media = folder.0.join("Media");
    std::fs::write(media.join("Take.wav"), wav(1)).expect("written");
    std::fs::write(media.join("Old.wav"), wav(1)).expect("written");
    let used = [media.join("Take.wav").display().to_string()];
    let scan = disk::scan(&folder.0, &used, &|_| Availability::Here);
    assert_eq!(scan.unused.keys().collect::<Vec<_>>(), ["Media/Old.wav"]);
    // Asked for by a list made before the song played it.
    let done = disk::put_aside(&folder.0, &ids(&["Media/Take.wav"]), &used);
    assert_eq!(
        done[0].1,
        Err(disk::DiskError::Used {
            id: "Media/Take.wav".into()
        })
    );
    assert!(media.join("Take.wav").exists());
}

/// Two songs whose `Media` is one folder: what this one doesn't play, the
/// other may.
#[cfg(unix)]
#[test]
fn nothing_in_a_media_folder_linked_from_elsewhere_is_unused() {
    let (song, shared) = (Folder::new("linked"), Folder::new("shared"));
    std::fs::remove_dir(song.0.join("Media")).expect("an empty folder");
    std::os::unix::fs::symlink(shared.0.join("Media"), song.0.join("Media")).expect("linked");
    let theirs = shared.0.join("Media/Theirs.wav");
    std::fs::write(&theirs, wav(1)).expect("written");
    let scan = disk::scan(&song.0, &[], &|_| Availability::Here);
    assert!(scan.unused.is_empty(), "{:?}", scan.unused);
    let done = disk::put_aside(&song.0, &ids(&["Media/Theirs.wav"]), &[]);
    assert!(matches!(done[0].1, Err(disk::DiskError::Outside { .. })), "{done:?}");
    let renamed = disk::rename(&song.0, "Media/Theirs.wav", "Media/Mine.wav", &[]);
    assert!(matches!(renamed, Err(disk::DiskError::Outside { .. })), "{renamed:?}");
    assert!(theirs.exists());
}

/// A stretched item keeps its phase with another file, which is used too.
#[test]
fn a_stretched_items_guide_is_used() {
    let mut project = golden();
    let (_, item) = first_audio(&project);
    let guided = project.items.get(item).expect("the item").clone();
    let mut data = guided.data.clone();
    data.insert("guide".into(), item::KindValue::Text("Media/Guide.wav".into()));
    project = project
        .apply_all(&[ItemAction::SetItemData { id: item, data }.into()])
        .expect("applies");
    assert_eq!(uses(&project)["Media/Guide.wav"].items, [item]);
}

#[derive(Clone, Default)]
struct Sent {
    actions: Rc<RefCell<Vec<Vec<Action>>>>,
    renames: Rc<RefCell<Vec<(String, String)>>>,
    deletes: Rc<RefCell<Vec<Vec<String>>>>,
}

impl PartialEq for Sent {
    fn eq(&self, other: &Sent) -> bool {
        Rc::ptr_eq(&self.actions, &other.actions)
    }
}

#[derive(Props, Clone, PartialEq)]
struct BenchProps {
    scan: Scan,
    sent: Sent,
}

#[allow(non_snake_case)]
fn Bench(props: BenchProps) -> Element {
    let Sent { actions, renames, deletes } = props.sent.clone();
    rsx! {
        div { style: "width:1100px; height:700px; display:flex;",
            MediaBay {
                project: golden(),
                scan: props.scan.clone(),
                execute: move |sent: Vec<Action>| actions.borrow_mut().push(sent),
                on_rename: move |asked: (String, String)| renames.borrow_mut().push(asked),
                on_delete: move |asked: Vec<String>| deletes.borrow_mut().push(asked),
            }
        }
    }
}

fn mounted(scan: Scan) -> (Headless, Sent) {
    let sent = Sent::default();
    let vdom = VirtualDom::new_with_props(Bench, BenchProps { scan, sent: sent.clone() });
    let mut window = Headless::new(vdom, (1100, 700), 0.0);
    window.settle(0.0);
    (window, sent)
}

fn press(window: &mut Headless, selector: &str, at: f64) {
    let point = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    window.down(point, at);
    window.up(point, at + 10.0);
}

#[test]
fn the_bay_draws_the_songs_files_and_selects_the_items_of_the_one_picked() {
    let project = golden();
    let (file, _) = first_audio(&project);
    let mut sorted = rows(&project, &Scan::default());
    sort(&mut sorted, Column::Name, true);
    let first = sorted[0].clone();
    let (mut window, sent) = mounted(Scan::default());
    let tree = window.tree().snapshot();
    assert!(tree.contains(&format!("{} files", sorted.len())), "{tree}");
    assert!(tree.contains("looking at the disk"), "no scan yet");
    assert!(!file.is_empty());
    press(&mut window, &format!("[data-media-row=\"{}\"]", first.id), 10.0);
    press(&mut window, "[data-media-select]", 600.0);
    assert_eq!(
        *sent.actions.borrow(),
        vec![vec![Action::from(TimelineAction::SelectItems {
            items: first.items.clone(),
            how: Pick::Only
        })]]
    );
}

#[test]
fn a_file_nothing_uses_is_put_aside_only_when_asked_twice() {
    let mut scan = Scan {
        done: true,
        ..Scan::default()
    };
    scan.unused.insert("Media/Old take.wav".into(), here(3.0));
    let (mut window, sent) = mounted(scan);
    press(&mut window, "[data-choice=media-show-Unused]", 10.0);
    // A selector's spaces split it: one inside a value is written as a no-break space.
    press(&mut window, "[data-media-row=\"Media/Old\u{a0}take.wav\"]", 600.0);
    press(&mut window, "[data-media-delete]", 1200.0);
    assert!(sent.deletes.borrow().is_empty(), "the first press only asks");
    press(&mut window, "[data-media-delete]", 1800.0);
    assert_eq!(*sent.deletes.borrow(), vec![vec!["Media/Old take.wav".to_owned()]]);
    assert!(sent.actions.borrow().is_empty(), "the session isn't touched");
}
