//! An effect is called the same in the list it is added from, over its strip
//! and in its window.

use face_library::{Library, Origin, factory};
use mixer_view_model::inserts::{NOTE_EFFECTS, OFFERED};

#[test]
fn an_effects_window_has_the_name_it_is_added_by() {
    let library = Library::open(vec![(factory::SOURCE.into(), Origin::Factory)], effect_schemas::all());
    let mut compared = 0;
    for (processor, name) in OFFERED.into_iter().chain(NOTE_EFFECTS) {
        let effect = processor.trim_start_matches("fts:");
        // (Some have no look of their own yet.)
        let Some(look) = effect_panel::view::shown(&library, effect, None) else {
            continue;
        };
        assert_eq!(look.face.manifest().name, name, "{processor}");
        compared += 1;
    }
    assert!(compared >= 28, "{compared} of them");
}
