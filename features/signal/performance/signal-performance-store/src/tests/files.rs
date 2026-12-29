//! Profiles, setups, captures and presets on disk.

use crate::{Files, home, load_profile, load_setup, play_from, profile_path, save_profile, save_setup, setup_path};
use signal_performance::{PerformAction, RigFiles, presets::BlockPreset, setup::owners_default};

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

#[test]
fn an_input_switched_by_hand_is_kept_beside_the_rest_of_the_setup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("setup.json");
    let mut setup = owners_default();
    setup.rig_index = 1;
    save_setup(&path, &setup).unwrap();
    play_from(&path, "X-Touch INT", true).unwrap();
    play_from(&path, "Stage 88", false).unwrap();
    play_from(&path, "X-Touch INT", false).unwrap();
    setup.ports = [("X-Touch INT".into(), false), ("Stage 88".into(), false)].into();
    assert_eq!(load_setup(&path).unwrap(), setup);

    let is = |name: &str, part: &str| name.contains(part);
    crate::play_through(&path, "Stage Box 8", is).unwrap();
    let kept = load_setup(&path).unwrap();
    assert_eq!(kept.rigs[kept.rig_index].device, "Stage Box 8");
    assert_eq!((&kept.rigs[..kept.rig_index], &kept.ports), (&setup.rigs[..], &setup.ports));

    std::fs::write(&path, "not a setup").unwrap();
    assert!(play_from(&path, "Stage 88", true).is_err());
    assert!(crate::play_through(&path, "Stage Box 8", is).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not a setup", "left alone");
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
        crate::starter()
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

/// A profile synced from another machine names its captures in that
/// machine's home: read here, they are this home's; saved, they are kept
/// relative to it.
#[test]
fn a_profile_from_another_machine_finds_its_captures_here_and_is_saved_portable() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Library/Application Support/Signal/Studio");
    let path = home.join("profiles/Worship Bass.json");
    let mac = "/Users/someone/Library/Application Support/Signal/Studio/captures";
    let mut text = serde_json::to_string(&signal_performance::worship_bass(mac)).unwrap();
    let mut cab = signal::Block::signal("ir", "cab");
    cab.asset = Some(signal::AssetRef::path(format!("{mac}/Rooms/room.wav")));
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["stacks"][0]["patches"][0]["chain"]["lanes"][0]["blocks"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::to_value(&cab).unwrap());
    text = value.to_string();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();

    let profile = load_profile(&path).unwrap();
    let here = home.join("captures").display().to_string();
    let files: Vec<String> = profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .flat_map(|p| &p.chain.lanes)
        .flat_map(|l| &l.blocks)
        .filter_map(|b| {
            b.asset
                .as_ref()
                .map(|a| a.path.clone())
                .or_else(|| b.state.clone().filter(|_| b.kind == signal::BlockKind::Signal("nam".into())))
        })
        .collect();
    assert!(files.len() > 1, "the bass's captures and the IR");
    assert!(files.iter().all(|f| f.starts_with(&here)), "{files:?}");

    save_profile(&path, &profile).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        !saved.contains("/Users/someone") && !saved.contains(&here),
        "kept relative: {saved}"
    );
    assert!(saved.contains("\"captures/Rooms/room.wav\""));
    assert_eq!(load_profile(&path).unwrap(), profile, "read back the same");
}

#[test]
fn a_new_profile_is_kept_under_its_name_and_a_taken_name_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let files = crate::Files::under(folder.path().to_owned(), folder.path().join("profiles/Playing.json"));
    let mut made = starter();
    made.name = "Sunday".into();
    files.create_profile(&made).expect("made");
    assert!(folder.path().join("profiles/Sunday.json").is_file(), "beside the one playing");
    assert!(matches!(
        files.create_profile(&made),
        Err(signal_performance::PresetError::Taken { .. })
    ));
    made.name = "a/b".into();
    assert!(files.create_profile(&made).is_err(), "not a file's name");
}

#[test]
fn a_module_preset_is_saved_renamed_and_deleted_aside() {
    use signal_performance::presets::ModulePreset;
    let folder = tempfile::tempdir().expect("a folder");
    let files = crate::Files::under(folder.path().to_owned(), folder.path().join("profiles/p.json"));
    let blocks = signal_performance::worship_guitar("/c")
        .blocks()
        .into_iter()
        .filter(|b| b.id == "delay")
        .collect();
    files.save_module_preset("Time", "Dotted", &ModulePreset { blocks }).expect("saved");
    assert_eq!(files.module_presets("Time"), ["Dotted"]);
    assert_eq!(files.load_module_preset("Time", "Dotted").expect("read").blocks.len(), 1);
    files.rename_module_preset("Time", "Dotted", "Dotted Eighth").expect("renamed");
    assert_eq!(files.module_presets("Time"), ["Dotted Eighth"]);
    files.delete_module_preset("Time", "Dotted Eighth").expect("deleted");
    assert!(files.module_presets("Time").is_empty());
    let aside = std::fs::read_dir(folder.path().join("presets/modules/Time"))
        .expect("the folder")
        .count();
    assert_eq!(aside, 1, "kept aside, never removed");
}

/// A rig whose playing patch links a module preset, saved with that module
/// edited: the edit is what's read back, not the preset laid over it. One
/// left alone still follows its preset.
#[test]
fn a_knob_turned_in_a_linked_module_is_kept_and_an_untouched_link_stays() {
    use signal_performance::presets::{ModuleLink, ModulePreset};
    let home = tempfile::tempdir().expect("a folder");
    let files = Files::under(home.path().to_owned(), home.path().join("profiles/Linked.json"));
    let mut rig = signal_performance::worship_guitar("/made/up");
    rig.name = "Linked".into();
    let held = |rig: &signal_performance::Profile, ids: &[&str]| ModulePreset {
        blocks: rig.blocks().into_iter().filter(|block| ids.contains(&block.id.as_str())).collect(),
    };
    files
        .save_module_preset("Delay", "Mine", &held(&rig, &["delay", "delay2"]))
        .expect("kept");
    files
        .save_module_preset("Reverb", "Mine", &held(&rig, &["verb", "verb2"]))
        .expect("kept");
    let link = |module: &str| ModuleLink {
        module: module.into(),
        preset: "Mine".into(),
    };
    rig.playing_patch_mut().expect("a patch").modules = vec![link("Delay"), link("Reverb")];
    let path = crate::profile_path_in(home.path(), "Linked");
    crate::save_profile(&path, &rig).expect("saved");
    let mut read = crate::load_profile(&path).expect("read");
    assert_eq!(read.playing_patch().modules, [link("Delay"), link("Reverb")], "both still followed");

    read.block_mut("delay").expect("a delay").params.insert("mix".into(), 0.123);
    crate::save_profile(&path, &read).expect("saved");
    let again = crate::load_profile(&path).expect("read");
    assert_eq!(again.playing_patch().chain, read.playing_patch().chain, "as it was left");
    assert_eq!(again.playing_patch().modules, [link("Reverb")]);
}

#[test]
fn a_file_is_said_to_be_missing_only_when_its_known_to_be() {
    let home = tempfile::tempdir().expect("a folder");
    let files = Files::under(home.path().to_owned(), home.path().join("profiles/Mine.json"));
    let here = home.path().join("amp.nam");
    std::fs::write(&here, b"x").expect("written");
    let has = |path: &std::path::Path| files.has(&path.display().to_string());
    assert!(has(&here) && !has(&home.path().join("gone.nam")));
    // By its place in the Signal home, as a panel's list names it.
    assert!(!files.has("rig-library/guitar/models/No such amp.nam"));
    // A host's own name for it says nothing of this machine.
    assert!(files.has("rig-library:guitar/amp.nam"));
}
