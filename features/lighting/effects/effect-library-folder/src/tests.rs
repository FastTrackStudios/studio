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

/// A new file that an action saw first still reaches the
/// lights. The engine makes the stage again only from what `poll` answers,
/// and an action's own look at the folder used to swallow the change, so
/// at the recital a new effect listed fine and never played until it was
/// written again through `update_effect_file`.
#[test]
fn a_file_an_action_saw_first_is_still_handed_to_the_next_poll() {
    let folder = scratch("seen-first");
    let library = FolderLibrary::new(&folder);
    assert!(library.poll().is_empty());
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        folder.join("new-glow.luau"),
        "return { family = 'intensity', about = 'new — tests', frame = function() return { Dimmer = 1 } end }",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let Ok(Answer::List(all)) = library.execute(&A::ListEffectFiles) else {
        panic!("lists")
    };
    assert!(all.iter().any(|e| e.name == "new glow" && e.plays));
    assert_eq!(
        library.poll(),
        vec![Change::Loaded("new glow".into())],
        "the poll still hears of it"
    );
    assert!(library.poll().is_empty(), "once");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A file that never loaded is listed with its error and `plays: false`,
/// so a refusal can say why instead of "there's no effect of that name".
#[test]
fn a_file_that_never_loaded_is_listed_with_its_error() {
    let folder = scratch("broken");
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(folder.join("half-done.luau"), "return { family = 'intensity', frame = function( }").unwrap_or_else(|e| panic!("{e}"));
    let library = FolderLibrary::new(&folder);
    let Ok(Answer::List(all)) = library.execute(&A::ListEffectFiles) else {
        panic!("lists")
    };
    let broken = all
        .iter()
        .find(|e| e.name == "half done")
        .unwrap_or_else(|| panic!("listed: {all:?}"));
    assert!(!broken.plays && broken.origin == Origin::User);
    assert!(broken.error.as_deref().is_some_and(|e| e.starts_with("half done")), "{broken:?}");
    assert!(all.iter().filter(|e| e.name != "half done").all(|e| e.plays));
    let _ = std::fs::remove_dir_all(&folder);
}

mod conformance;
mod frame_allocations;
mod show;

/// A write that fails (here, as a full disk's does, before the file is
/// whole) leaves the effect as it was.
#[test]
fn an_effect_that_cant_be_written_stays_as_it_was() {
    let folder = scratch("full-disk");
    let library = FolderLibrary::new(&folder);
    let source = |dim: &str| {
        format!(
            "return {{ family = 'intensity', about = 'a pulse — tests', phaser = {{ speed = {{ beats = 1 }}, steps = {{ {{ Dimmer = {dim} }}, {{ Dimmer = 0 }} }} }} }}"
        )
    };
    let write = |source: String| A::UpdateEffectFile {
        name: "own pulse".into(),
        source,
    };
    library
        .execute(&A::CreateEffectFile {
            name: "own pulse".into(),
            source: source("1"),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir(folder.join("own-pulse.part")).unwrap_or_else(|e| panic!("{e}"));
    assert!(library.execute(&write(source("0.5"))).is_err());
    assert_eq!(std::fs::read_to_string(folder.join("own-pulse.luau")).ok(), Some(source("1")));
    let _ = std::fs::remove_dir_all(&folder);
}

/// One written by hand with a slip in it doesn't load, so its name looks
/// free: what is made by that name doesn't take its text away.
#[test]
fn an_effect_that_doesnt_load_is_kept_when_its_name_is_used() {
    let folder = scratch("kept-aside");
    let library = FolderLibrary::new(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let slip = "return { family = 'beam', my long evening's work";
    std::fs::write(folder.join("own-beam.luau"), slip).unwrap_or_else(|e| panic!("{e}"));
    library
        .execute(&A::CreateEffectFile {
            name: "own-beam".into(),
            source: "return { family = 'beam', about = 'new — tests', frame = function() return { Zoom = 1 } end }".into(),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        std::fs::read_to_string(folder.join("own-beam.luau.unread-1")).ok().as_deref(),
        Some(slip)
    );
    let _ = std::fs::remove_dir_all(&folder);
}
