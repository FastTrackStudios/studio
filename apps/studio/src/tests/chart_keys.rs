//! The chart's keys are the keymap's: every key the chart view reads on
//! its own (a view with no keymap, `notation_view::keys::action_for`) is
//! bound in the factory keymap's `chart` context to the same
//! `chart_view` action, so the two can't drift apart.

use actions::Action;
use key_bindings::{Chord, Context, Keys, Modifiers};
use notation_view::keys::{Held, action_for};

/// Every key the chart reads, as the window names it.
const KEYS: &[&str] = &[
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "n",
    "N",
    "t",
    "T",
    "j",
    "J",
    "y",
    "Y",
    "w",
    "W",
    "q",
    "Q",
    "k",
    "K",
    "l",
    "L",
    "h",
    "H",
    "m",
    "M",
    "r",
    "R",
    "i",
    "I",
    "x",
    "v",
    "s",
    "S",
    "V",
    "O",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    ".",
    "-",
    "+",
    "=",
    "'",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Home",
    "End",
    "Delete",
    "Backspace",
    "Insert",
    "Escape",
    "Enter",
];

/// What the factory's keymap runs for `chord` in the chart, as an action.
fn bound(profile: &key_bindings::Profile, chord: Chord) -> Option<chart::ChartViewAction> {
    let keys = Keys(vec![chord]);
    let chart = Context::Custom(crate::screen::CHART.to_owned());
    let binding = profile
        .bindings
        .iter()
        .find(|binding| binding.keys == keys && binding.context == chart)?;
    match Action::from_call(binding.run.clone()) {
        Ok(Action::ChartView(action)) => Some(action),
        other => panic!("{} runs {other:?}, not a chart_view action", binding.keys),
    }
}

#[test]
fn every_key_the_chart_reads_is_bound_in_its_context_to_the_same_action() {
    let profile = factory_settings::keymaps::factory().profile(factory_settings::keymaps::NAME);
    let mut differ = Vec::new();
    for key in KEYS {
        for (ctrl, alt, meta) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, false),
            (false, false, true),
        ] {
            let shift = key.chars().count() == 1 && key.chars().next().is_some_and(char::is_uppercase) || matches!(*key, "+");
            for shift in [
                shift,
                shift || key.starts_with("Arrow") || (alt && !ctrl && key.chars().all(|c| c.is_ascii_digit())),
            ] {
                let Some(chord) = Chord::from_key(key, Modifiers { ctrl, alt, shift, meta }) else {
                    continue;
                };
                // ⌘ is Ctrl to the chart, but ⌘1 to 9 are window sets, and
                // Ctrl+Alt with an arrow or Home is no chart key.
                let reads = action_for(
                    key,
                    Held {
                        shift,
                        ctrl: ctrl || meta,
                        alt,
                    },
                );
                // `r` is record in Session, on a chart's selection too:
                // Shift+R repeats a note there.
                let record = *key == "r" && !ctrl && !alt && !meta;
                let window_set = meta && key.chars().all(|c| c.is_ascii_digit());
                // The Mac's own: ⌘⇧Q logs out, ⌘⇧W closes the window.
                let the_macs = meta && shift && matches!(*key, "W" | "Q");
                let keymap = bound(&profile, chord.clone());
                if window_set || the_macs || record || (reads.is_some() && keymap.is_none() && ctrl && alt) {
                    continue;
                }
                if reads != keymap {
                    differ.push(format!("{chord:?}: the view reads {reads:?}, the keymap runs {keymap:?}"));
                }
            }
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}
