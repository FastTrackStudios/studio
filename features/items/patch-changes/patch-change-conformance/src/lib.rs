//! The patch change mapping's promises, as tests every [`SoundTarget`] runs:
//!
//! ```ignore
//! patch_change_conformance::suite!(<make one>); // Fn() -> impl SoundTarget, with at least one sound
//! ```

use patch_change::SoundTarget;

/// Every sound it lists resolves to what it listed, and names its value
/// as an envelope holds one (0 to 1).
pub fn every_sound_it_lists_resolves_to_itself<T: SoundTarget>(new: impl Fn() -> T) {
    let target = new();
    let sounds = target.sounds();
    assert!(!sounds.is_empty(), "the suite needs a target with sounds");
    for (name, resolved) in &sounds {
        assert_eq!(target.resolve(name).as_ref(), Some(resolved), "{name}");
        assert!((0.0..=1.0).contains(&resolved.value), "{name}: {}", resolved.value);
        assert!(!resolved.name.is_empty(), "{name}: shown by a name");
    }
}

/// What it opens on is one of its sounds.
pub fn it_opens_on_one_of_its_sounds<T: SoundTarget>(new: impl Fn() -> T) {
    let target = new();
    if let Some(opening) = target.opening() {
        assert!(target.sounds().iter().any(|(_, resolved)| *resolved == opening), "{opening:?}");
    }
}

/// A sound it hasn't resolves to nothing (it plays nothing).
pub fn a_sound_it_hasnt_resolves_to_nothing<T: SoundTarget>(new: impl Fn() -> T) {
    assert_eq!(new().resolve("No Such Sound In Any Rig"), None);
}

/// Every promise as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl SoundTarget`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The patch change mapping's promises (`patch-change-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_sound_it_lists_resolves_to_itself() {
                $crate::every_sound_it_lists_resolves_to_itself($new);
            }
            #[test]
            fn it_opens_on_one_of_its_sounds() {
                $crate::it_opens_on_one_of_its_sounds($new);
            }
            #[test]
            fn a_sound_it_hasnt_resolves_to_nothing() {
                $crate::a_sound_it_hasnt_resolves_to_nothing($new);
            }
        }
    };
}
