//! Opening a profile never loses one he tuned.

use crate::{load_profile, open_profile, save_profile};
use signal_performance::Profile;

fn starter() -> Profile {
    signal_performance::worship_bass("/signal/captures")
}

fn beside(dir: &std::path::Path, part: &str) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().contains(part))
        .count()
}

#[test]
fn no_file_is_the_starter_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Worship Bass.json");
    assert_eq!(open_profile(&path, starter()), starter());
    assert_eq!(load_profile(&path).unwrap(), starter());
}

#[test]
fn a_tuned_profile_opens_as_it_was_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Worship Bass.json");
    let mut tuned = starter();
    tuned.tempo_bpm = 71.0;
    tuned.stacks[0].patches[0].chain.lanes[0].blocks[0]
        .params
        .insert("threshold".into(), -48.0);
    save_profile(&path, &tuned).unwrap();
    assert_eq!(open_profile(&path, starter()), tuned);
    assert_eq!(beside(dir.path(), ".bak-") + beside(dir.path(), ".bad-"), 0, "nothing kept aside");
}

#[test]
fn an_unreadable_profile_is_kept_aside_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Worship Bass.json");
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(open_profile(&path, starter()), starter());
    assert_eq!(beside(dir.path(), ".bad-"), 1);
}

/// Signal's own rig with a stack taken out is the player's edit, not an old
/// starter: it opens as it was saved.
#[test]
fn the_starter_rig_edited_opens_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Worship Bass.json");
    let mut edited = starter();
    let last = edited.stacks.last().expect("a stack").id.clone();
    edited.edit(signal_performance::ProfileEdit::DeleteStack { stack: last }).unwrap();
    save_profile(&path, &edited).unwrap();
    assert_eq!(open_profile(&path, starter()), edited);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing kept aside");
}
