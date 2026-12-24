use std::collections::BTreeMap;

use super::*;

fn platform() -> Platform {
    Platform {
        config_dir: Some("/home/me/.config".into()),
        data_dir: Some("/home/me/.local/share".into()),
        home_dir: Some("/home/me".into()),
    }
}

fn run(env: &[(&str, &str)], files: &[(&str, &str)], platform: &Platform) -> Result<Config, ConfigError> {
    let env: BTreeMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let files: BTreeMap<PathBuf, String> = files.iter().map(|(k, v)| (PathBuf::from(k), v.to_string())).collect();
    load(&|name| env.get(name).cloned(), platform, &|path| Ok(files.get(path).cloned()))
}

#[test]
fn with_nothing_set_the_folders_are_under_the_data_folder() {
    let config = run(&[], &[], &platform()).unwrap();
    assert_eq!(config.songs, PathBuf::from("/home/me/.local/share/studio/Songs"));
    assert_eq!(config.setlists, PathBuf::from("/home/me/.local/share/studio/Setlists"));
    assert_eq!(config.person, None);
    assert_eq!(config.file, None);
}

#[test]
fn the_config_file_moves_them_anywhere() {
    let file = "version 1\nsongs \"~/Drive/Studio/Songs\"\nsetlists Setlists\nperson \"Cody Wright\"\n";
    let config = run(&[], &[("/home/me/.config/studio/studio.styx", file)], &platform()).unwrap();
    assert_eq!(config.songs, PathBuf::from("/home/me/Drive/Studio/Songs"));
    assert_eq!(
        config.setlists,
        PathBuf::from("/home/me/.config/studio/Setlists"),
        "relative to the file"
    );
    assert_eq!(config.person.as_deref(), Some("Cody Wright"));
    assert_eq!(config.file, Some(PathBuf::from("/home/me/.config/studio/studio.styx")));
}

#[test]
fn the_environment_wins_and_can_name_another_file() {
    let file = "version 1\nsongs /media/usb/Songs\n";
    let config = run(
        &[
            (ENV_CONFIG, "/media/usb/studio.styx"),
            (ENV_SETLISTS, "/srv/Setlists"),
            (ENV_PERSON, "Carter"),
        ],
        &[("/media/usb/studio.styx", file)],
        &platform(),
    )
    .unwrap();
    assert_eq!(config.songs, PathBuf::from("/media/usb/Songs"));
    assert_eq!(config.setlists, PathBuf::from("/srv/Setlists"));
    assert_eq!(config.person.as_deref(), Some("Carter"));
}

#[test]
fn a_named_file_that_isnt_there_is_refused() {
    assert!(matches!(
        run(&[(ENV_CONFIG, "/nope.styx")], &[], &platform()),
        Err(ConfigError::Read { .. })
    ));
}

#[test]
fn a_file_that_doesnt_read_says_where() {
    let refused = run(&[], &[("/home/me/.config/studio/studio.styx", "version 1\nsongz x\n")], &platform()).unwrap_err();
    assert!(matches!(refused, ConfigError::File { line: 2, column: 1, .. }), "{refused}");
    let refused = run(&[], &[("/home/me/.config/studio/studio.styx", "songs x\n")], &platform()).unwrap_err();
    assert!(refused.to_string().contains("`version` is missing"), "{refused}");
    let refused = run(&[], &[("/home/me/.config/studio/studio.styx", "version 2\n")], &platform()).unwrap_err();
    assert!(matches!(refused, ConfigError::File { line: 1, column: 9, .. }), "{refused}");
}

#[test]
fn with_no_data_folder_the_folders_must_be_set() {
    let bare = Platform::default();
    assert_eq!(run(&[], &[], &bare), Err(ConfigError::NoDataFolder));
    let config = run(&[(ENV_SONGS, "/a"), (ENV_SETLISTS, "/b")], &[], &bare).unwrap();
    assert_eq!((config.songs, config.setlists), (PathBuf::from("/a"), PathBuf::from("/b")));
}

#[test]
fn presets_and_the_device_s_settings_have_folders_of_their_own() {
    let config = run(&[], &[], &platform()).unwrap();
    assert_eq!(config.presets, PathBuf::from("/home/me/.local/share/studio/Presets"));
    assert_eq!(
        config.factory_presets,
        Some(PathBuf::from("/home/me/.local/share/studio/Factory Presets"))
    );
    assert_eq!(config.device_settings, Some(PathBuf::from("/home/me/.config/studio/device.styx")));
    let file = "version 1\npresets \"~/Drive/Presets\"\nfactory_presets /opt/studio/Presets\ndevice_settings here.styx\n";
    let config = run(
        &[(ENV_PRESETS, "/srv/Presets")],
        &[("/home/me/.config/studio/studio.styx", file)],
        &platform(),
    )
    .unwrap();
    assert_eq!(config.presets, PathBuf::from("/srv/Presets"), "the environment wins");
    assert_eq!(config.factory_presets, Some(PathBuf::from("/opt/studio/Presets")));
    assert_eq!(config.device_settings, Some(PathBuf::from("/home/me/.config/studio/here.styx")));
}

#[test]
fn plugins_are_looked_for_where_configured_then_clap_path_then_the_platforms_folders() {
    let file = "version 1\nplugin_folders \"Plugins:~/More\"\n";
    let config = run(
        &[
            (ENV_PLUGIN_FOLDERS, "/opt/studio/clap"),
            ("CLAP_PATH", "/opt/clap:/opt/studio/clap"),
        ],
        &[("/home/me/.config/studio/studio.styx", file)],
        &platform(),
    )
    .unwrap();
    let first: Vec<PathBuf> = config.plugin_folders.iter().take(4).cloned().collect();
    assert_eq!(
        first,
        [
            PathBuf::from("/home/me/.config/studio/Plugins"),
            PathBuf::from("/home/me/More"),
            PathBuf::from("/opt/studio/clap"),
            PathBuf::from("/opt/clap"),
        ],
        "configured (relative to the file), the variable, CLAP_PATH; each once"
    );
    let standard = &config.plugin_folders[4..];
    assert!(
        !standard.is_empty()
            && standard
                .iter()
                .all(|folder| folder.to_string_lossy().to_lowercase().contains("clap")),
        "{standard:?}"
    );
    if cfg!(target_os = "macos") {
        assert_eq!(
            standard[0],
            PathBuf::from("/home/me/Library/Audio/Plug-Ins/CLAP"),
            "~ is the home folder"
        );
    }
}

#[test]
fn the_rooms_are_kept_under_the_data_folder_or_where_the_file_or_environment_says() {
    let platform = Platform {
        config_dir: Some("/home/sam/.config".into()),
        data_dir: Some("/home/sam/.local/share".into()),
        home_dir: Some("/home/sam".into()),
    };
    let none = |_: &std::path::Path| Ok(None);
    let config = load(&|_| None, &platform, &none).expect("the defaults");
    assert_eq!(config.rooms, std::path::PathBuf::from("/home/sam/.local/share/studio/Rooms"));
    let file = |_: &std::path::Path| Ok(Some("version 1\nrooms \"~/Band/Rooms\"\n".to_owned()));
    assert_eq!(
        load(&|_| None, &platform, &file).expect("the file").rooms,
        std::path::PathBuf::from("/home/sam/Band/Rooms")
    );
    let env = |name: &str| (name == ENV_ROOMS).then(|| "/mnt/usb/Rooms".to_owned());
    assert_eq!(
        load(&env, &platform, &file).expect("the environment").rooms,
        std::path::PathBuf::from("/mnt/usb/Rooms")
    );
}

#[test]
fn theme_packs_a_person_adds_are_kept_under_the_data_folder_or_where_the_file_or_environment_says() {
    let platform = Platform {
        config_dir: Some("/home/sam/.config".into()),
        data_dir: Some("/home/sam/.local/share".into()),
        home_dir: Some("/home/sam".into()),
    };
    let none = |_: &std::path::Path| Ok(None);
    let config = load(&|_| None, &platform, &none).expect("the defaults");
    assert_eq!(config.themes, std::path::PathBuf::from("/home/sam/.local/share/studio/Themes"));
    let file = |_: &std::path::Path| Ok(Some("version 1\nthemes \"~/Looks\"\n".to_owned()));
    assert_eq!(
        load(&|_| None, &platform, &file).expect("the file").themes,
        std::path::PathBuf::from("/home/sam/Looks")
    );
    let env = |name: &str| (name == ENV_THEMES).then(|| "/mnt/usb/Themes".to_owned());
    assert_eq!(
        load(&env, &platform, &file).expect("the environment").themes,
        std::path::PathBuf::from("/mnt/usb/Themes")
    );
}
