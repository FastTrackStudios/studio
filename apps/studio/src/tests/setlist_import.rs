//! `studio import-setlist` run again over what it wrote.

use std::path::Path;

use setlist::{SetlistAction, SetlistId, SetlistStore as _};

use super::common::engine;
use crate::setlist_import::{Options, run};

const NOTE: &str = "---
sets:
- name: First
title: Carols
type: setlist
---
# Carols

## First

```studio-setlist
1 | Silent Night | Songs/Silent Night/Silent Night.md | A · 83 bpm · 3/4
2 | Joy | Songs/Joy/Joy.md | D · 128.0 bpm · 4/4
```
";

const RPP: &str = r#"<REAPER_PROJECT 0.1 "7.0/x64" 0
  TEMPO 83 3 4 0
  <TRACK
    NAME Reference
  >
>
"#;

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn imported_again_it_keeps_what_was_worked_on_since() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    write(&vault.join("Setlists/Carols.md"), NOTE);
    for title in ["Silent Night", "Joy"] {
        write(&vault.join(format!("Songs/{title}/{title}.rpp")), RPP);
    }
    let options = Options {
        note: vault.join("Setlists/Carols.md"),
        to: dir.path().join("out"),
        ..Options::default()
    };
    let platform = studio_config::Platform {
        data_dir: Some(dir.path().join("data")),
        ..Default::default()
    };
    let config = || studio_config::load(&|_| None, &platform, &|_| Ok(None)).unwrap();
    let import = |options: &Options| run(&engine(), &config(), options).unwrap();
    import(&options);
    let session = |title: &str| options.to.join(format!("Songs/{title}/{title}.session"));
    let read = |title: &str| std::fs::read_to_string(session(title)).unwrap();
    let made = read("Joy");

    // One song and its details worked on, the other as it was made; the setlist renamed.
    write(&session("Joy"), "edited");
    let (set, joy) = (SetlistId("carols".into()), song::SongId("joy".into()));
    let store = || {
        let engine = engine();
        engine.open_library(&studio_config::Config {
            songs: options.to.join("Songs"),
            setlists: options.to.join("Setlists"),
            ..config()
        });
        engine.setlist_store().unwrap()
    };
    let named = || store().setlists().get(&set).unwrap().name.clone();
    let details = || store().library().get(&joy).unwrap().song.clone();
    let first = details();
    assert!(first.key.is_some(), "its details come from the note: {first:?}");
    let renamed = SetlistAction::RenameSetlist {
        setlist: set.clone(),
        name: "Carols, my order".into(),
    };
    store().execute(renamed).unwrap();
    let ours = song::Song {
        artist: Some("Us".into()),
        ..first.clone()
    };
    let changed = song::LibraryAction::PutSong {
        song: ours.clone(),
        folder: None,
    };
    store().change_library(changed).unwrap();

    let report = import(&options);
    assert_eq!((read("Joy").as_str(), read("Silent Night")), ("edited", made.clone()), "{report}");
    assert_eq!((named().as_str(), details()), ("Carols, my order", ours));
    assert_eq!(report.matches("KEPT").count(), 3, "{report}");

    import(&Options {
        replace: true,
        ..options.clone()
    });
    assert_eq!((read("Joy"), named(), details()), (made, "Carols".into(), first), "asked for");
}
