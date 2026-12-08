//! Finding Live's libraries and installing into them, in a folder of the
//! test's own standing in for a home.

use std::path::Path;

use super::*;

fn mac(home: &Path) -> Home {
    Home {
        system: System::Mac,
        home: home.to_path_buf(),
        app_data: None,
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    std::fs::write(path, text).expect("written");
}

#[test]
fn every_python_file_of_the_script_is_carried_and_nothing_else() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/session/transport-link/midi-sync/ableton/Studio_Link");
    let mut on_disk: Vec<String> = std::fs::read_dir(folder)
        .expect("the script")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".py") && name != "tests.py")
        .collect();
    on_disk.sort();
    let carried: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    assert_eq!(on_disk, carried);
    assert!(FILES.iter().all(|(_, bytes)| !bytes.is_empty()));
}

#[test]
fn a_library_cfg_names_the_user_library() {
    let together = r#"<Ableton><ContentLibrary><UserLibrary><LibraryProject><ProjectName Value="User Library" /><ProjectPath Value="/Volumes/Music &amp; More/User Library/" /></LibraryProject></UserLibrary></ContentLibrary></Ableton>"#;
    assert_eq!(library_in_cfg(together), Some(PathBuf::from("/Volumes/Music & More/User Library")));
    let apart =
        r#"<UserLibrary><LibraryProject><ProjectName Value="My Lib" /><ProjectPath Value="D:\Ableton\" /></LibraryProject></UserLibrary>"#;
    assert_eq!(library_in_cfg(apart), Some(Path::new("D:\\Ableton").join("My Lib")));
    assert_eq!(
        library_in_cfg(r#"<FactoryPacks><ProjectPath Value="/x" /></FactoryPacks>"#),
        None,
        "not the user library"
    );
    assert_eq!(library_in_cfg(r#"<UserLibrary><ProjectPath Value="" /></UserLibrary>"#), None);
}

#[test]
fn each_live_11_or_later_brings_its_library_once() {
    let home = tempfile::tempdir().expect("a folder");
    let prefs = home.path().join("Library/Preferences/Ableton");
    let moved = home.path().join("Elsewhere/User Library");
    let cfg = |path: &Path| format!(r#"<UserLibrary><ProjectPath Value="{}" /></UserLibrary>"#, path.display());
    write(&prefs.join("Live 12.1.5/Library.cfg"), &cfg(&moved));
    write(&prefs.join("Live 12.0.2/Library.cfg"), &cfg(&moved));
    std::fs::create_dir_all(prefs.join("Live 11.3.13")).expect("made"); // no Library.cfg: the default
    std::fs::create_dir_all(prefs.join("Live 10.1.30")).expect("made"); // too old for User Remote Scripts
    let found = libraries(&mac(home.path()));
    let default = home.path().join("Music/Ableton/User Library");
    assert_eq!(
        found,
        vec![
            Library {
                path: default,
                lives: vec!["Live 11.3.13".into()]
            },
            Library {
                path: moved,
                lives: vec!["Live 12.0.2".into(), "Live 12.1.5".into()]
            },
        ]
    );
}

#[test]
fn no_live_found_is_the_default_library() {
    let home = tempfile::tempdir().expect("a folder");
    assert_eq!(
        libraries(&mac(home.path())),
        vec![Library {
            path: home.path().join("Music/Ableton/User Library"),
            lives: vec![]
        }]
    );
    let windows = Home {
        system: System::Windows,
        home: home.path().into(),
        app_data: Some(home.path().join("AppData/Roaming")),
    };
    write(
        &home.path().join("AppData/Roaming/Ableton/Live 12.1.5/Preferences/Library.cfg"),
        r#"<UserLibrary><ProjectPath Value="E:\Lib" /></UserLibrary>"#,
    );
    assert_eq!(
        libraries(&windows),
        vec![Library {
            path: PathBuf::from("E:\\Lib"),
            lives: vec!["Live 12.1.5".into()]
        }]
    );
}

#[test]
fn installing_again_keeps_the_earlier_one_and_where_studio_is() {
    let library = tempfile::tempdir().expect("a folder");
    let first = install(library.path(), "20261207-010000").expect("installed");
    let script = library.path().join("Remote Scripts/Studio_Link");
    assert_eq!(
        first,
        Done {
            script: script.clone(),
            kept: None,
            carried_settings: false
        }
    );
    assert_eq!(
        std::fs::read(script.join("osc.py")).expect("there"),
        FILES.iter().find(|(name, _)| *name == "osc.py").expect("carried").1
    );
    std::fs::write(script.join(SETTINGS), r#"{"host": "192.168.1.128", "port": 9000}"#).expect("a hello kept");
    let second = install(library.path(), "20261207-020000").expect("installed again");
    let kept = library.path().join("Studio Link backups/before 20261207-020000/Studio_Link");
    assert_eq!(
        second,
        Done {
            script: script.clone(),
            kept: Some(kept.clone()),
            carried_settings: true
        }
    );
    assert!(kept.join("studio_link.py").is_file());
    assert_eq!(
        std::fs::read_to_string(script.join(SETTINGS)).expect("carried"),
        r#"{"host": "192.168.1.128", "port": 9000}"#
    );

    let removed = uninstall(library.path(), "20261207-030000")
        .expect("removed")
        .expect("it was there");
    assert_eq!(
        removed.kept,
        Some(library.path().join("Studio Link backups/removed 20261207-030000/Studio_Link"))
    );
    assert!(!script.exists());
    assert_eq!(uninstall(library.path(), "20261207-040000").expect("nothing to do"), None);
    install(library.path(), "20261207-050000").expect("installed");
    install(library.path(), "20261207-050000").expect("installed in the same second");
    let twice = install(library.path(), "20261207-050000").expect("and again");
    assert_eq!(
        twice.kept,
        Some(library.path().join("Studio Link backups/before 20261207-050000 (1)/Studio_Link"))
    );
}

#[test]
fn a_stamp_is_the_utc_date_and_time() {
    assert_eq!(stamp(0), "19700101-000000");
    assert_eq!(stamp(1_796_605_445), "20261207-010405");
    assert_eq!(stamp(951_782_400), "20000229-000000", "a leap day");
}

#[test]
fn a_live_folder_is_known_by_its_major_version() {
    assert_eq!(
        (major("Live 12.1.5"), major("Live 11"), major("Live 12 Beta")),
        (Some(12), Some(11), Some(12))
    );
    assert_eq!((major("Max 8"), major("Live")), (None, None));
}
