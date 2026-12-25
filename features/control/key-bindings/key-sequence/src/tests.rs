use action_call::Call;
use key_bindings::{Binding, Profile};

use super::*;

fn chord(notation: &str) -> Chord {
    Keys::parse(notation).expect("a key").0.remove(0)
}

/// `z t`, `z v`, `g g` and `<space>` global; Escape clears the selection;
/// the MIDI editor's own `x`.
fn bindings() -> KeyBindings {
    let bind = |notation: &str, context: Context, action: &str| Binding {
        keys: Keys::parse(notation).expect("keys"),
        context,
        run: Call::new(action),
        description: None,
        release: None,
    };
    let profile = Profile {
        name: "Mine".into(),
        bindings: vec![
            bind("z t", Context::Global, "toggle_tracks"),
            bind("z v", Context::Global, "fit_tracks"),
            bind("g g", Context::Global, "top"),
            bind("<space>", Context::Global, "play"),
            bind("<right>", Context::Global, "move_cursor"),
            bind("<escape>", Context::Global, "clear_selection"),
            bind("x", Context::Midi, "delete_notes"),
        ],
        labels: Vec::new(),
    };
    KeyBindings::from_profiles(vec![profile], Some("Mine".into()))
}

/// What each press does, as the action run or the outcome's name.
fn outcome(pressed: Pressed<'_>) -> String {
    match pressed {
        Pressed::Run(binding) => binding.run.name.clone(),
        other => format!("{other:?}"),
    }
}

/// Keys tapped (down then up) one after another in the arrangement.
fn tap(sequence: &mut Sequence, keys: &KeyBindings, notation: &str) -> String {
    let chord = chord(notation);
    let key = chord.key.clone();
    let pressed = outcome(sequence.press(chord, false, keys, &Context::Main));
    sequence.release(&key);
    pressed
}

fn down(sequence: &mut Sequence, keys: &KeyBindings, notation: &str, repeat: bool) -> String {
    outcome(sequence.press(chord(notation), repeat, keys, &Context::Main))
}

#[test]
fn a_prefix_waits_for_its_next_key_and_a_whole_sequence_runs() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    assert_eq!(tap(&mut sequence, &keys, "z"), "Pending");
    assert_eq!(sequence.pending().to_string(), "z", "which-key shows what follows z");
    assert_eq!(tap(&mut sequence, &keys, "t"), "toggle_tracks");
    assert!(sequence.pending().0.is_empty(), "tapped: nothing pending after it runs");
    assert_eq!(tap(&mut sequence, &keys, "<space>"), "play", "a single key runs at once");
}

#[test]
fn a_key_that_goes_nowhere_drops_the_sequence_and_is_the_windows() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    tap(&mut sequence, &keys, "z");
    assert_eq!(tap(&mut sequence, &keys, "q"), "Unhandled");
    assert!(sequence.pending().0.is_empty());
    assert_eq!(tap(&mut sequence, &keys, "q"), "Unhandled", "unbound alone too");
}

#[test]
fn a_tapped_double_key_runs_once() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    assert_eq!(tap(&mut sequence, &keys, "g"), "Pending");
    assert_eq!(tap(&mut sequence, &keys, "g"), "top", "g went up in between: g g, not a repeat");
    assert!(sequence.pending().0.is_empty(), "and nothing is left pending");
}

#[test]
fn a_held_first_key_keeps_the_sequence_open_until_it_goes_up() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    assert_eq!(down(&mut sequence, &keys, "z", false), "Pending");
    assert_eq!(tap(&mut sequence, &keys, "t"), "toggle_tracks");
    assert_eq!(sequence.pending().to_string(), "z", "z is still down: back to it");
    assert_eq!(tap(&mut sequence, &keys, "v"), "fit_tracks", "its sibling runs too");
    assert!(sequence.release("z"), "z up after running something: which-key goes");
    assert!(sequence.pending().0.is_empty());
    assert_eq!(tap(&mut sequence, &keys, "t"), "Unhandled", "t alone is nothing");
}

#[test]
fn a_held_first_key_let_go_with_nothing_run_keeps_guiding() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    down(&mut sequence, &keys, "z", false);
    assert!(!sequence.release("z"), "only looking: which-key stays");
    assert_eq!(sequence.pending().to_string(), "z");
    assert_eq!(
        tap(&mut sequence, &keys, "t"),
        "toggle_tracks",
        "and the sequence finishes as typed"
    );
    assert!(sequence.pending().0.is_empty(), "z was let go before t: no going back to it");
}

#[test]
fn auto_repeat_is_ignored_inside_a_sequence_and_runs_outside_one() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    down(&mut sequence, &keys, "z", false);
    assert_eq!(down(&mut sequence, &keys, "z", true), "Ignored", "a held z repeating");
    assert_eq!(
        down(&mut sequence, &keys, "z", false),
        "Ignored",
        "a second press with no key-up between is a repeat too"
    );
    assert_eq!(sequence.pending().to_string(), "z");
    sequence.release("z");
    sequence.cancel();
    assert_eq!(down(&mut sequence, &keys, "<space>", false), "play");
    assert_eq!(
        down(&mut sequence, &keys, "<space>", true),
        "Ignored",
        "Space held too long plays once, not play and stop over and over"
    );
    sequence.release("space");
    assert_eq!(down(&mut sequence, &keys, "<space>", false), "play", "pressed again");
    sequence.release("space");
    assert_eq!(down(&mut sequence, &keys, "<right>", false), "move_cursor");
    assert_eq!(
        down(&mut sequence, &keys, "<right>", true),
        "move_cursor",
        "outside a sequence a held key repeats"
    );
}

#[test]
fn escape_cancels_a_sequence_and_is_a_key_like_any_other_otherwise() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    down(&mut sequence, &keys, "z", false);
    assert_eq!(tap(&mut sequence, &keys, "<escape>"), "Cancelled");
    assert!(sequence.pending().0.is_empty());
    assert!(!sequence.release("z"), "z up after a cancel: nothing to hide");
    assert_eq!(
        tap(&mut sequence, &keys, "<escape>"),
        "clear_selection",
        "nothing pending: the profile's escape"
    );
}

#[test]
fn the_context_decides_and_losing_focus_forgets_held_keys() {
    let keys = bindings();
    let mut sequence = Sequence::new();
    assert_eq!(outcome(sequence.press(chord("x"), false, &keys, &Context::Midi)), "delete_notes");
    assert_eq!(outcome(sequence.press(chord("z"), false, &keys, &Context::Main)), "Pending");
    sequence.lost_focus();
    assert!(sequence.pending().0.is_empty());
    assert_eq!(
        down(&mut sequence, &keys, "x", false),
        "Unhandled",
        "no key-up came for x, and it isn't held any more"
    );
    assert_eq!(down(&mut sequence, &keys, "z", false), "Pending", "nor z");
}
