//! What every implementation of [`EffectLibrary`] does, run by each.
//!
//! Given an empty user folder over a library that ships `chase` (an
//! effect) and `wings 2` (a preset): [`suite!`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};

use effect_library::{Answer, EffectLibrary, EffectLibraryAction as A, EffectLibraryError as E, EntryKind, Origin};

const GOOD: &str = "return { family = 'intensity', about = 'a test pulse — tests', phaser = { speed = { beats = 1 }, steps = { { Dimmer = 1 }, { Dimmer = 0 } } } }";
const PRESET: &str = "return { about = 'pairs', matricks = { block = 2 } }";

fn name(s: &str) -> String {
    s.to_string()
}

/// Every promise as a test, each on a fresh library made by `$new`:
/// `effect_library_conformance::suite!(make())` in a test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The effect library's promises (`effect-library-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_lists_and_reads() {
                $crate::lists_and_reads(&$new);
            }
            #[test]
            fn it_creates_and_updates() {
                $crate::creates_and_updates(&$new);
            }
            #[test]
            fn it_refuses_what_breaks_the_rules() {
                $crate::refuses(&$new);
            }
            #[test]
            fn it_keeps_matricks_presets() {
                $crate::presets(&$new);
            }
        }
    };
}

pub fn lists_and_reads(library: &impl EffectLibrary) {
    let Ok(Answer::List(all)) = library.execute(&A::ListEffectFiles) else {
        panic!("list_effect_files lists")
    };
    assert!(
        all.iter()
            .any(|e| e.name == "chase" && e.kind == EntryKind::Recipe && e.origin == Origin::Shipped)
    );
    assert!(all.iter().all(|e| e.kind != EntryKind::Matricks), "presets aren't effects");
    let Ok(Answer::File(file)) = library.execute(&A::ReadEffectFile { name: name("chase") }) else {
        panic!("chase reads")
    };
    assert!(file.source.contains("return"));
}

pub fn creates_and_updates(library: &impl EffectLibrary) {
    let made = library.execute(&A::CreateEffectFile {
        name: name("test pulse"),
        source: GOOD.into(),
    });
    assert!(
        matches!(made, Ok(Answer::File(ref f)) if f.origin == Origin::User && f.kind == EntryKind::Phaser),
        "{made:?}"
    );
    assert_eq!(
        library.execute(&A::CreateEffectFile {
            name: name("test pulse"),
            source: GOOD.into()
        }),
        Err(E::Taken { name: name("test pulse") })
    );
    let newer = GOOD.replace("beats = 1", "beats = 2");
    assert!(
        library
            .execute(&A::UpdateEffectFile {
                name: name("test pulse"),
                source: newer.clone()
            })
            .is_ok()
    );
    let Ok(Answer::File(file)) = library.execute(&A::ReadEffectFile { name: name("test pulse") }) else {
        panic!("it reads")
    };
    assert_eq!(file.source, newer);
    // A shipped effect can be updated: the user's version plays over it.
    let mine = "local fx = use('prelude') return { family = 'intensity', about = 'mine — tests', recipe = fx.recipe('Wash', fx.table('Dimmer', { 0, -1 }), fx.beat(2, 0)) }";
    assert!(
        library
            .execute(&A::UpdateEffectFile {
                name: name("chase"),
                source: mine.into()
            })
            .is_ok()
    );
    let Ok(Answer::File(file)) = library.execute(&A::ReadEffectFile { name: name("chase") }) else {
        panic!("chase reads")
    };
    assert_eq!((file.origin, file.source.as_str()), (Origin::User, mine));
}

pub fn refuses(library: &impl EffectLibrary) {
    assert!(matches!(
        library.execute(&A::ReadEffectFile { name: name("Chase!") }),
        Err(E::BadName { .. })
    ));
    assert!(matches!(
        library.execute(&A::ReadEffectFile {
            name: name("nothing here")
        }),
        Err(E::NotFound { .. })
    ));
    assert!(matches!(
        library.execute(&A::UpdateEffectFile {
            name: name("nothing here"),
            source: GOOD.into()
        }),
        Err(E::NotFound { .. })
    ));
    assert_eq!(
        library.execute(&A::CreateEffectFile {
            name: name("blank"),
            source: " ".into()
        }),
        Err(E::EmptySource)
    );
    // A broken edit is refused with its line, and the version playing stays.
    let before = library.execute(&A::ReadEffectFile { name: name("chase") });
    let broken = library.execute(&A::UpdateEffectFile {
        name: name("chase"),
        source: "return {\n  frame = function(\n}".into(),
    });
    assert!(matches!(broken, Err(E::DoesNotLoad { line: Some(_), .. })), "{broken:?}");
    assert_eq!(library.execute(&A::ReadEffectFile { name: name("chase") }), before);
    // An effect file can't be a preset, or a preset an effect.
    assert!(matches!(
        library.execute(&A::CreateEffectFile {
            name: name("only matricks"),
            source: PRESET.into()
        }),
        Err(E::WrongKind { .. })
    ));
    assert!(matches!(
        library.execute(&A::CreateMatricksPreset {
            name: name("an effect"),
            source: GOOD.into()
        }),
        Err(E::WrongKind { .. })
    ));
}

pub fn presets(library: &impl EffectLibrary) {
    let Ok(Answer::List(all)) = library.execute(&A::ListMatricksPresets) else {
        panic!("presets list")
    };
    assert!(all.iter().any(|p| p.name == "wings 2" && p.kind == EntryKind::Matricks));
    assert!(
        library
            .execute(&A::CreateMatricksPreset {
                name: name("pairs"),
                source: PRESET.into()
            })
            .is_ok()
    );
    let Ok(Answer::File(file)) = library.execute(&A::ReadMatricksPreset { name: name("pairs") }) else {
        panic!("pairs reads")
    };
    assert_eq!(file.kind, EntryKind::Matricks);
    let wider = PRESET.replace("block = 2", "block = 4");
    assert!(
        library
            .execute(&A::UpdateMatricksPreset {
                name: name("pairs"),
                source: wider
            })
            .is_ok()
    );
    assert!(matches!(
        library.execute(&A::ReadMatricksPreset { name: name("chase") }),
        Err(E::WrongKind { .. })
    ));
}
