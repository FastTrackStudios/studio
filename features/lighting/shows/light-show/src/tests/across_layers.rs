//! Tests that span two layers of the domain, and so live in the upper one.
//!
//! Each of these was a unit test inside `ignition-show` (or
//! `ignition-rig`) that reached *up* the layering for something it
//! asserted about — the shipped effect library, the desk macros, the
//! recipe type. Once those layers became separate crates the reach up
//! stopped being possible: a `#[cfg(test)]` module compiles its own copy
//! of its crate, so the types it saw through a dev-dependency were a
//! second, incompatible `light_show`.
//!
//! An integration test links the real library instead, which is why
//! these belong here. The layering did not change; where the test is
//! allowed to sit did.

use light_patch::Trick;

/// A recipe carries its tricks in the same object as its selection
/// and its values.
///
/// Tricks are not a stage a value passes through on its way
/// somewhere. In grandMA3 they are columns on the recipe line, and
/// that is why one recipe there covers what would otherwise need a
/// dozen — so they have to travel with the recipe, including
/// through a file.
///
/// r[verify tricks.on-the-recipe]
#[test]
fn a_recipe_carries_its_tricks_and_they_survive_a_file() {
    use crate::recipe::{Recipe, RecipeApply};
    use light_patch::selection::Selection;

    let mut recipe = Recipe::new(Selection::Group("Pars".into()), RecipeApply::Dimmer(1.0));
    recipe.tricks = vec![Trick::Block(2), Trick::Wings(2)];

    let json = serde_json::to_string(&recipe).expect("a recipe serialises");
    let back: Recipe = serde_json::from_str(&json).expect("and parses back");
    assert_eq!(back.tricks, recipe.tricks, "the tricks did not travel with the recipe");
}

/// A gobo, a colour wheel and a shutter change once in a fade, half way: the
/// slots and strobe ranges between the two aren't gone through.
#[test]
fn a_fade_changes_a_wheel_once() {
    use crate::{Cue, CuePlayer, CueValue, Show};
    use fixture::Attribute;

    let wheel = Attribute::GoboWheel { slot: 0 };
    let cue = |gobo: f32, dimmer: f32| Cue {
        fade_secs: 4.0,
        values: [(wheel.clone(), gobo), (Attribute::Strobe, 1.0 - gobo), (Attribute::Dimmer, dimmer)]
            .map(|(attr, value)| CueValue { chan: 1, attr, value })
            .to_vec(),
        ..Cue::default()
    };
    let show = Show::new(&[], &light_patch::selection::EMPTY_RIG);
    let mut player = CuePlayer::new(vec![cue(0.0, 1.0), cue(0.5, 0.5)]);
    player.go(&show);
    player.tick(5.0);
    player.pin();
    player.go(&show);
    for (tenths, gobo) in [(5_u8, 0.0), (15, 0.0), (25, 0.5), (35, 0.5), (45, 0.5)] {
        player.set_elapsed(f32::from(tenths) / 10.0);
        let out = player.output(&show);
        assert_eq!(out[&(1, wheel.clone())], gobo, "{tenths} tenths in");
        assert_eq!(out[&(1, Attribute::Strobe)], 1.0 - gobo, "{tenths} tenths in");
        let dimmer = 1.0 - 0.5 * (f32::from(tenths) / 40.0).min(1.0);
        assert!((out[&(1, Attribute::Dimmer)] - dimmer).abs() < 0.01, "the dimmer fades");
    }
}
