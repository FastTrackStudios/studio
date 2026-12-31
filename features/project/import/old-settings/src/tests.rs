//! Made-up settings folders, as old Studio wrote them.

use super::*;

fn old(files: &[(&str, &str)]) -> (tempfile::TempDir, Places) {
    let dir = tempfile::tempdir().unwrap();
    let places = Places::under(dir.path());
    std::fs::create_dir_all(&places.settings).unwrap();
    std::fs::create_dir_all(places.keymap.parent().unwrap()).unwrap();
    for (name, text) in files {
        let path = if *name == "keymap.styx" {
            places.keymap.clone()
        } else {
            places.settings.join(name)
        };
        std::fs::write(path, text).unwrap();
    }
    (dir, places)
}

const DEVICE: &str = r#"{"output_device":"Example Interface","sample_rate":48000,"buffer_size":128}"#;
const KEYS: &str = r#"{
  "modes": {"normal": {"display_name": "NORMAL"}},
  "keymap": {
    "normal": {"g g": "motion:doc_start", "Ctrl+Shift+k": "fts.standalone.command_palette"},
    "editor": {"z x": "FTS_EDITOR_VIEW_MEMAGIC", "Ctrl+h": "FTS_EDITOR_CURSOR_LEFT_GRID"}
  },
  "keymap_context": {"normal": [{"when": "tab:performance", "bindings": {
    "Space": "FTS_SESSION_TOGGLE_PLAYBACK", "p p": "FTS_SESSION_TOGGLE_PLAYBACK", "Shift+n": "FTS_SESSION_NEXT_SONG"
  }}]}
}"#;

fn applied(changes: &Changes, here: &DeviceSettings) -> DeviceSettings {
    changes
        .actions
        .iter()
        .fold(here.clone(), |here, action| here.apply(action, &|_| true).expect("taken"))
}

#[test]
fn the_sound_card_and_the_keys_changed_come_over_and_the_rest_is_said() {
    let (_dir, places) = old(&[
        ("audio-device.json", DEVICE),
        ("keymap.styx", KEYS),
        ("studio-themes.json", r#"{"packs":[],"chosen":{"pack":"example","theme":"night"}}"#),
    ]);
    let here = DeviceSettings::default();
    let changes = read(&places).changes(&here);
    let after = applied(&changes, &here);
    assert_eq!(
        (
            after.output.output_device.as_str(),
            after.output.sample_rate,
            after.output.buffer_size
        ),
        ("Example Interface", 48_000, 128)
    );
    let mut bound: Vec<(String, String)> = after
        .key_bindings
        .yours()
        .expect("your own keys")
        .bindings
        .iter()
        .map(|binding| (binding.keys.to_string(), binding.run.name.clone()))
        .collect();
    bound.sort();
    assert_eq!(
        bound,
        [
            ("<C-S-k>".to_owned(), "command.toggle_action_list".to_owned()),
            ("N".to_owned(), "perform.next_song".to_owned()),
            ("p p".to_owned(), "command.play_stop".to_owned()),
        ],
        "the shipped keys stay behind: only what was changed comes"
    );
    assert_eq!(changes.not_carried.len(), 2, "{:?}", changes.not_carried);
    assert!(changes.not_carried[0].contains("FTS_EDITOR_VIEW_MEMAGIC"));
    assert!(changes.not_carried[1].contains("example › night"));
}

#[test]
fn what_is_chosen_here_already_stays() {
    let (_dir, places) = old(&[("audio-device.json", DEVICE), ("keymap.styx", KEYS)]);
    let mine = DeviceSettings::default()
        .apply(
            &DeviceAction::Output(OutputAction::ChooseOutput {
                output_device: Some("Another Interface".into()),
                sample_rate: None,
                buffer_size: None,
            }),
            &|_| true,
        )
        .unwrap()
        .apply(
            &DeviceAction::KeyBindings(KeyAction::Bind {
                binding: Binding {
                    keys: Keys::parse("p p").unwrap(),
                    context: Context::Global,
                    run: Call::new("command.undo"),
                    description: None,
                    release: None,
                },
            }),
            &|_| true,
        )
        .unwrap();
    let changes = read(&places).changes(&mine);
    let after = applied(&changes, &mine);
    assert_eq!(after.output, mine.output);
    let kept = after.key_bindings.yours().unwrap();
    let undo = kept
        .bindings
        .iter()
        .find(|binding| binding.keys == Keys::parse("p p").unwrap())
        .unwrap();
    assert_eq!(undo.run.name, "command.undo");
    assert_eq!(kept.bindings.len(), 3, "the two others came");
    assert!(changes.not_carried.iter().any(|said| said.contains("Example Interface")));
    assert!(changes.not_carried.iter().any(|said| said.contains("p p")));
}

#[test]
fn the_old_files_are_only_read_and_none_or_a_broken_one_is_no_trouble() {
    let (dir, places) = old(&[]);
    assert!(read(&places).is_empty());
    assert!(read(&Places::under(&dir.path().join("nowhere"))).is_empty());
    std::fs::write(places.settings.join("audio-device.json"), "{ half").unwrap();
    std::fs::write(&places.keymap, KEYS).unwrap();
    let found = read(&places);
    assert!(found.not_carried[0].contains("audio-device.json"), "{:?}", found.not_carried);
    assert!(
        !found.changes(&DeviceSettings::default()).actions.is_empty(),
        "the keys come all the same"
    );
    assert_eq!(std::fs::read_to_string(&places.keymap).unwrap(), KEYS);
    assert_eq!(
        std::fs::read_to_string(places.settings.join("audio-device.json")).unwrap(),
        "{ half"
    );
    let listed: Vec<_> = std::fs::read_dir(&places.settings).unwrap().collect();
    assert_eq!(listed.len(), 1, "nothing written beside them");
}

#[test]
fn old_keys_read_as_the_keyboard_sends_them() {
    for (old, new) in [
        ("Space", "<space>"),
        ("Shift+Right", "<S-right>"),
        ("g g", "g g"),
        ("a Ctrl+r", "a <C-r>"),
        ("Shift+l", "L"),
        ("Ctrl++", "<C-plus>"),
    ] {
        assert_eq!(parse(old), Keys::parse(new), "{old}");
    }
    assert_eq!(parse("Hyper+x"), None);
    assert_eq!(parse(""), None);
}
