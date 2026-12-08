//! Each song of a copy of a setlist's songs, its history against its own
//! text: what opening it restores, and what its last save wrote. A song
//! whose history holds another song's regions, markers or items (two
//! songs' documents merged by a session before `session-link` tagged its
//! frames) shows them here. On a copy: opening writes to the history.
//!
//! `SONGS_COPY=/tmp/…/Songs cargo test -p session-history --test survey -- --ignored --nocapture`

use std::{collections::BTreeSet, fs, path::Path};

use project::ProjectState;
use session_history::SessionHistory;

/// The song's last saved text, read as opening reads it.
fn text_of(folder: &Path) -> Option<ProjectState> {
    let file = fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|e| e == "session"))?;
    let text = fs::read_to_string(file).ok()?;
    let actions = session_text::import(&text, &ProjectState::default()).ok()?;
    ProjectState::default().apply_all(&actions).ok()
}

fn names(project: &ProjectState) -> (BTreeSet<String>, BTreeSet<String>) {
    let regions = project.marks.regions().iter().map(|region| region.name.clone()).collect();
    let markers = project
        .marks
        .markers()
        .iter()
        .map(|marker| format!("{}@{:.3}", marker.name, marker.at))
        .collect();
    (regions, markers)
}

#[test]
#[ignore = "needs a copy of a setlist's songs, named by SONGS_COPY"]
fn every_songs_history_against_its_text() {
    let Ok(songs) = std::env::var("SONGS_COPY") else { return };
    let mut folders: Vec<_> = fs::read_dir(&songs)
        .expect("the songs")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(text) = text_of(&folder) else {
            println!("{name}: no text");
            continue;
        };
        let session = SessionHistory::new(1);
        let opened = match session.open(&folder) {
            Ok(opened) => opened,
            Err(why) => {
                println!("{name}: doesn't open: {why}");
                continue;
            }
        };
        let history = session.state();
        let ((text_regions, text_markers), (regions, markers)) = (names(&text), names(&history));
        let extra_regions: Vec<_> = regions.difference(&text_regions).cloned().collect();
        let extra_markers = markers.difference(&text_markers).count();
        let text_items: BTreeSet<_> = text.items.all().iter().map(|item| item.id).collect();
        let extra_items = history.items.all().iter().filter(|item| !text_items.contains(&item.id)).count();
        println!(
            "{name}: {opened:?}; text {} tracks {} items {} markers {} regions; history {} tracks {} items {} markers {} regions; not in its text: {extra_items} items, {extra_markers} markers, regions {extra_regions:?}",
            text.tracks.all().len(),
            text.items.all().len(),
            text.marks.markers().len(),
            text.marks.regions().len(),
            history.tracks.all().len(),
            history.items.all().len(),
            history.marks.markers().len(),
            history.marks.regions().len(),
        );
    }
}
