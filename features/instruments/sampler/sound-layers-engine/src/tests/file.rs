use sound_layers::{Instrument, LayerChange};

use super::support::{FIRST, Packs, drum_of, set, struck};
use crate::{FileError, open, save};

#[test]
fn a_saved_kit_opens_and_sounds_the_same() {
    let packs = Packs::new();
    let kit = set(&drum_of(&["thud", "crack"]), FIRST, LayerChange::ShiftMs(-39.0 / 48.0));
    let path = packs.path("My kit.json");
    save(&path, &drum_of(&["crack"])).expect("a first version");
    save(&path, &kit).expect("over the first");
    let opened = open(&path).expect("what was saved");
    assert_eq!(opened, kit);
    assert_eq!(struck(&packs, &opened, 100), struck(&packs, &kit, 100));
    let left: Vec<_> = std::fs::read_dir(packs.path(""))
        .expect("the folder")
        .flatten()
        .map(|file| file.file_name())
        .collect();
    assert!(!left.iter().any(|name| name.to_string_lossy().ends_with(".writing")));
}

#[test]
fn a_kit_that_could_not_be_opened_again_never_replaces_the_one_on_disk() {
    let packs = Packs::new();
    let path = packs.path("kit.json");
    let good = drum_of(&["thud"]);
    save(&path, &good).expect("a good one");
    let mut bad: Instrument = good.clone();
    bad.next_id = 0;
    assert!(matches!(save(&path, &bad), Err(FileError::Refused(_))));
    assert_eq!(open(&path).expect("still there"), good);
}

#[test]
fn what_is_no_kit_is_refused() {
    let packs = Packs::new();
    assert!(matches!(open(&packs.path("nowhere.json")), Err(FileError::Io(_))));
    assert!(matches!(open(&packs.path("thud.styx")), Err(FileError::NotOne(_))));
    let path = packs.path("newer.json");
    std::fs::write(&path, r#"{"format":99,"instrument":{"name":"","parts":[],"next_id":0}}"#).expect("write");
    assert!(matches!(open(&path), Err(FileError::Refused(_))));
}
