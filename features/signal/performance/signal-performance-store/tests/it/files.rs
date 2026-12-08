//! Profiles, setups, captures and presets on disk.

use signal_performance::{PerformAction, RigFiles, presets::BlockPreset, setup::owners_default};
use signal_performance_store::{Files, home, load_profile, load_setup, profile_path, save_profile, save_setup, setup_path};

fn starter() -> signal_performance::Profile {
    signal_performance::worship_bass("/signal/captures")
}

#[test]
fn a_profile_saved_then_loaded_round_trips_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles/Worship Bass.json");
    let mut profile = starter();
    profile.apply(PerformAction::Press { switch: 1, hold: false }).unwrap();
    save_profile(&path, &profile).unwrap();
    assert!(!path.with_extension("json.tmp").exists());
    assert_eq!(load_profile(&path).unwrap(), profile);
}

#[test]
fn a_setup_saved_then_loaded_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("setup.json");
    let setup = owners_default();
    save_setup(&path, &setup).unwrap();
    assert_eq!(load_setup(&path).unwrap(), setup);
}

/// His tuned profile is where signal-live kept it: these paths must not move.
#[test]
fn the_profile_and_setup_stay_under_signals_home() {
    let path = profile_path("Worship Bass");
    assert!(path.starts_with(home().join("profiles")));
    assert!(path.ends_with("Worship Bass.json"));
    assert!(home().ends_with("Library/Application Support/Signal/Studio"));
    assert_eq!(setup_path(), home().join("setup.json"));
    assert!(
        signal_performance_store::starter()
            .blocks()
            .iter()
            .filter_map(|b| b.state.as_deref())
            .all(|state| state.starts_with(&*home().join("captures").display().to_string()))
    );
}

#[test]
fn captures_and_profiles_are_listed_in_order_and_neighbours_found() {
    let dir = tempfile::tempdir().unwrap();
    for (folder, file) in [
        ("Pedal B", "two.nam"),
        ("Pedal A", "one.nam"),
        ("Pedal A", "zero.NAM"),
        ("Pedal A", "notes.txt"),
    ] {
        std::fs::create_dir_all(dir.path().join("captures").join(folder)).unwrap();
        std::fs::write(dir.path().join("captures").join(folder).join(file), "{}").unwrap();
    }
    std::fs::create_dir_all(dir.path().join("profiles")).unwrap();
    std::fs::write(dir.path().join("profiles/Second.json"), "{}").unwrap();
    std::fs::write(dir.path().join("profiles/First.json"), "{}").unwrap();
    let files = Files::under(dir.path().to_owned(), dir.path().join("profiles/First.json"));
    let captures = files.captures();
    let names: Vec<(&str, &str)> = captures
        .iter()
        .map(|(folder, path)| (folder.as_str(), path.rsplit('/').next().unwrap()))
        .collect();
    assert_eq!(names, [("Pedal A", "one.nam"), ("Pedal A", "zero.NAM"), ("Pedal B", "two.nam")]);
    assert_eq!(files.profiles(), ["First", "Second"]);
    assert_eq!(files.captures_beside(&captures[0].1).len(), 2);
}

#[test]
fn presets_go_through_the_service_and_its_refusals_are_the_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files::under(dir.path().to_owned(), dir.path().join("p.json"));
    let preset = BlockPreset {
        params: [("gain".to_owned(), 2.0)].into(),
        bypass: true,
    };
    files.save_preset("eq", "Warm", &preset).unwrap();
    assert_eq!(files.presets("eq"), ["Warm"]);
    assert_eq!(files.load_preset("eq", "Warm").unwrap(), preset);
    files.save_preset("eq", "Cold", &preset).unwrap();
    assert_eq!(
        files.rename_preset("eq", "Warm", "Cold"),
        Err(signal_performance::PresetError::Taken { name: "Cold".into() })
    );
    assert_eq!(
        files.save_preset("eq", "a/b", &preset),
        Err(signal_performance::PresetError::BadName { name: "a/b".into() })
    );
    files.delete_preset("eq", "Cold").unwrap();
    assert_eq!(files.presets("eq"), ["Warm"]);
}

#[test]
fn a_profile_saved_through_the_service_is_written_when_the_files_go() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles/Mine.json");
    let files = Files::under(dir.path().to_owned(), path.clone());
    let mut profile = starter();
    files.save_profile(&profile);
    profile.tempo_bpm = 97.0;
    files.save_profile(&profile);
    drop(files);
    // The saver writes the last one as it stops; wait for its file.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while load_profile(&path).ok().map(|saved| saved.tempo_bpm) != Some(97.0) {
        assert!(std::time::Instant::now() < until, "the last save never landed");
        std::thread::yield_now();
    }
}
