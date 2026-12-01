//! Writes the old-session fixtures with old Studio's own writers
//! (6985ad98f), called as a library. `cargo run -- <fixtures folder>`
//! (`just old-session-fixtures`). Each fixture is a song folder, as old
//! Studio left one:
//!
//! - `one-file/Small Song/Small Song.session`: the one-file song (the
//!   store, its `main` branch the engine's project, the session in its
//!   `session` part), as `song_file::new_song` makes one;
//! - `pair/Small Song/`: the old pair, the engine's store and
//!   `Small Song.fts-session` (the session's document file, ARCHDOC);
//! - `pair-snapshot/Small Song/`: the pair before that, the session a bare
//!   Loro snapshot (what `SessionFile::open_or_import` brought in);
//! - `styx/Small Song/Small Song.session/`: the Styx folder (manifest and
//!   `objects/`), as `DawProject::import_rpp_file` and `save` made one
//!   from `styx-source.RPP`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use session_format::store::{MAIN, SESSION, Store};
use session_sync::model::*;

include!("../../song.rs");

const TITLE: &str = "Small Song";

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("usage: old-session-fixture-writer <fixtures folder>"));
    let one_file = out.join("one-file").join(TITLE);
    let pair = out.join("pair").join(TITLE);
    let pair_snapshot = out.join("pair-snapshot").join(TITLE);
    let styx = out.join("styx").join(TITLE);
    for folder in [&one_file, &pair, &pair_snapshot, &styx] {
        assert!(!folder.exists(), "{} is there already: remove it first", folder.display());
        std::fs::create_dir_all(folder).unwrap();
    }

    store(&one_file, true);
    store(&pair, false);
    session_file(&pair, true);
    store(&pair_snapshot, false);
    session_file(&pair_snapshot, false);
    styx_folder(&styx, &out.join("styx-source.RPP"));
    println!("written under {}", out.display());
}

/// `<folder>/Small Song.session`: the store, built in a scratch folder (as
/// `new_song` does, so only the one file comes over), the song's project
/// on `main` and, with `with_session`, its session in the `session` part.
fn store(folder: &Path, with_session: bool) {
    let scratch = std::env::temp_dir().join(format!("old-session-fixture-{}-{}", std::process::id(), with_session));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let built = scratch.join(format!("{TITLE}.session"));
    {
        let store = Store::open(&built).unwrap();
        let comp_state = store.put_blob("fx", COMP_STATE).unwrap();
        let engine = session_sync::SessionDoc::new();
        engine.write(&song(&comp_state), "fixture").unwrap();
        let updates = engine.updates_since(&Default::default()).unwrap();
        store.append_update(MAIN, "Small Song", &updates).unwrap();
        store.ensure_song_id().unwrap();
        if with_session {
            store.compact_part(SESSION, MAIN, &seeded(&engine)).unwrap();
        }
        store.close().unwrap();
    }
    std::fs::copy(&built, folder.join(format!("{TITLE}.session"))).unwrap();
    std::fs::remove_dir_all(&scratch).unwrap();
}

/// The session seeded from the project, as `song_file` seeds one.
fn seeded(engine: &session_sync::SessionDoc) -> loro::LoroDoc {
    let project = loro::LoroDoc::new();
    project.import(&engine.snapshot().unwrap()).unwrap();
    song_file::convert::session_from_project(&project).unwrap()
}

/// `<folder>/Small Song.fts-session`: the session's document file
/// (`archdoc`), or a bare Loro snapshot (the form before it).
fn session_file(folder: &Path, archdoc: bool) {
    let engine = session_sync::SessionDoc::new();
    engine.write(&song("unused"), "fixture").unwrap();
    let seeded = seeded(&engine);
    let snapshot = seeded.export(loro::ExportMode::Snapshot).unwrap();
    let path = folder.join(format!("{TITLE}.fts-session"));
    if archdoc {
        let file = fts_session::file::SessionFile::import(&path, &snapshot).unwrap();
        file.save().unwrap();
    } else {
        std::fs::write(&path, &snapshot).unwrap();
    }
}

/// `<folder>/Small Song.session/`: the Styx folder made from `source`.
fn styx_folder(folder: &Path, source: &Path) {
    use dawfile_reaper::session::RppProject as _;
    let (mut project, _report) = session_format::DawProject::import_rpp_file(source).unwrap();
    project.save(folder.join(format!("{TITLE}.session"))).unwrap();
}
