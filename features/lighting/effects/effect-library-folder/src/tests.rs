use effect_library::{Answer, EffectLibrary, EffectLibraryAction as A};

use super::*;

fn scratch(tag: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("effect-library-folder-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}


#[test]
fn a_write_lands_in_the_folder_and_plays() {
    let folder = scratch("writes");
    let library = FolderLibrary::new(&folder);
    let source = "return { family = 'intensity', about = 'a pulse — tests', phaser = { speed = { beats = 1 }, steps = { { Dimmer = 1 }, { Dimmer = 0 } } } }";
    library
        .execute(&A::CreateEffectFile {
            name: "my pulse".into(),
            source: source.into(),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(std::fs::read_to_string(folder.join("my-pulse.luau")).ok().as_deref(), Some(source));
    assert!(library.with(|l| l.effect("my pulse").is_some_and(|e| e.phaser.is_some())));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_file_edited_by_hand_is_seen_at_the_next_action() {
    let folder = scratch("by-hand");
    let library = FolderLibrary::new(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        folder.join("by-hand.luau"),
        "return { family = 'beam', about = 'by hand — tests', frame = function() return { Zoom = 1 } end }",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let Ok(Answer::List(all)) = library.execute(&A::ListEffectFiles) else {
        panic!("lists")
    };
    assert!(
        all.iter()
            .any(|e| e.name == "by hand" && e.kind == EntryKind::Frame && e.origin == Origin::User)
    );
    let _ = std::fs::remove_dir_all(&folder);
}
