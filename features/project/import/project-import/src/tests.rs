use super::*;

#[derive(Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
enum Place {
    Track { track: usize },
}

#[test]
fn what_wasnt_carried_keeps_its_json_and_its_words() {
    let entry = NotCarried::of(&Place::Track { track: 2 }, &"tempo", &"track 2: its tempo");
    assert_eq!(entry.place, serde_json::json!({ "place": "track", "track": 2 }));
    assert_eq!(entry.what, serde_json::json!("tempo"));
    assert_eq!(entry.to_string(), "track 2: its tempo");
}

#[test]
fn a_file_is_whose_its_ending_says() {
    use ImportSource::*;
    for (name, source) in [
        ("Song.RPP", Some(Reaper)),
        ("Song.als", Some(Ableton)),
        ("Song.ptx", Some(ProTools)),
        ("Song.PTF", Some(ProTools)),
        ("Song.pts", Some(ProTools)),
        ("Song.logicx", Some(Logic)),
        ("Song.aaf", Some(Aaf)),
        ("Song.dawproject", Some(Dawproject)),
        ("Song.session", None),
        ("Song.rpp-bak", None),
        ("Song.wav", None),
        ("als", None),
        ("Song", None),
    ] {
        assert_eq!(ImportSource::of(Path::new(name)), source, "{name}");
    }
}

#[test]
fn only_a_logic_project_is_a_folder() {
    let folder = std::env::temp_dir().join(format!("project-import-{}", std::process::id()));
    let (logic, set) = (folder.join("Song.logicx"), folder.join("Song.als"));
    std::fs::create_dir_all(&logic).unwrap();
    std::fs::create_dir_all(&set).unwrap();
    std::fs::write(folder.join("Real.als"), "").unwrap();
    let at = |path: &Path| ImportSource::at(path);
    let found = [at(&logic), at(&set), at(&folder.join("Real.als")), at(&folder.join("Gone.als"))];
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(found, [Some(ImportSource::Logic), None, Some(ImportSource::Ableton), None]);
}
