//! Instruments in a layer: blocks that hear MIDI and take no sound, played
//! by the layer's notes into the sound that passes them.

use note_range::Span;
use signal::{Block, Chain, Notes};

use super::notes::{PEDAL_DOWN, PEDAL_UP, Played, down, up};
use crate::tests::blocks::sounds;

/// The sound card's level in these tests: sums with it are exact.
const INPUT: f32 = 0.25;

fn chain(kinds: &[&str]) -> Chain {
    Chain::serial("patch", kinds.iter().map(|kind| Block::signal(*kind, *kind)).collect())
}

fn rig(patches: &[(&str, &[&str])]) -> Played {
    Played::of(patches.iter().map(|(id, kinds)| ((*id).to_owned(), chain(kinds))).collect())
}

#[test]
fn it_plays_its_notes_into_the_sound_that_passes_it() {
    let mut played = rig(&[("a", &["keyboard"])]);
    played.feed(INPUT);
    assert_eq!(played.hear(&[]), INPUT, "nothing played: the sound goes past");
    assert_eq!(played.hear(&[down(60)]), INPUT + sounds(60, 100));
    assert_eq!(played.hear(&[up(60)]), INPUT);
}

#[test]
fn two_in_a_layer_are_both_heard_and_what_follows_has_them_together() {
    let mut second = Block::signal("second", "keyboard");
    second.name = "Second".into();
    let mut two = chain(&["keyboard", "gain"]);
    two.lanes[0].blocks.insert(1, second);
    two.lanes[0].blocks[2].params.insert("gain".into(), 0.5);
    let mut played = Played::of(vec![("a".into(), two)]);
    assert_eq!(played.hear(&[down(60)]), sounds(60, 100), "twice, at half");
}

/// A keyboard's one layer asks for no input: the guitar's isn't in it.
#[test]
fn a_layer_without_an_input_is_its_instruments_alone() {
    let mut alone = chain(&["keyboard"]);
    alone.lanes[0].input = Vec::new();
    let mut played = Played::of(vec![("a".into(), alone)]);
    played.feed(INPUT);
    assert_eq!(played.hear(&[down(60)]), sounds(60, 100));
}

#[test]
fn it_plays_its_layers_part_of_the_keyboard() {
    let mut split = chain(&["keyboard"]);
    split.lanes[0].notes = Notes {
        keys: Span::hard(60, 127),
        transpose: -12,
        ..Notes::default()
    };
    let mut played = Played::of(vec![("a".into(), split)]);
    assert_eq!(played.hear(&[down(59), down(60)]), sounds(48, 100));
    assert_eq!(played.hear(&[up(59), up(60)]), 0.0);
}

/// A key held over a switch goes on in the patch it was struck in, and
/// isn't struck in the next; back again, it's still that key.
#[test]
fn a_switch_strikes_nothing_again_and_ends_nothing() {
    let mut played = rig(&[("a", &["keyboard"]), ("b", &["keyboard", "gain"])]);
    assert_eq!(played.hear(&[PEDAL_DOWN, down(60)]), sounds(60, 100));
    assert!(played.control.play("b"));
    assert_eq!(played.later(), sounds(60, 100), "held in `a`, not struck in `b`");
    assert_eq!(played.hear(&[down(64)]), sounds(60, 100) + sounds(64, 100), "a new key is `b`'s");
    assert!(played.control.play("a"));
    assert_eq!(played.later(), sounds(60, 100) + sounds(64, 100), "both go on");
    assert_eq!(
        played.hear(&[up(60), up(64)]),
        sounds(60, 100) + sounds(64, 100),
        "the pedal holds them"
    );
    assert_eq!(played.hear(&[PEDAL_UP]), 0.0);
}

/// Away for so long that it stopped running, it comes back with the pedal
/// where it is and with nothing hanging.
#[test]
fn one_that_was_at_rest_knows_the_pedal_and_holds_nothing() {
    let mut played = rig(&[("a", &["keyboard"]), ("b", &["mute"])]);
    played.hear(&[down(60)]);
    assert!(played.control.play("b"));
    played.hear(&[up(60)]);
    // It has been quiet for two and a half seconds: it rests.
    for _ in 0..1_100 {
        played.hear(&[]);
    }
    played.hear(&[PEDAL_DOWN, down(62)]);
    assert!(played.control.play("a"));
    assert_eq!(played.later(), 0.0, "a key struck in `b`");
    played.hear(&[down(64)]);
    assert_eq!(played.hear(&[up(64)]), sounds(64, 100), "the pedal is down");
    assert_eq!(played.hear(&[PEDAL_UP]), 0.0);
}

#[test]
fn switched_off_it_lets_go_and_the_sound_still_passes() {
    let mut played = rig(&[("a", &["keyboard"])]);
    played.feed(INPUT);
    played.hear(&[PEDAL_DOWN, down(60)]);
    assert!(played.control.bypass("a", "keyboard", true));
    assert_eq!(played.hear(&[]), INPUT);
    assert_eq!(played.hear(&[down(62)]), INPUT, "off, it isn't played");
    assert!(played.control.bypass("a", "keyboard", false));
    assert_eq!(played.later(), INPUT, "what is held isn't struck");
    played.hear(&[down(64)]);
    assert_eq!(played.hear(&[up(64)]), INPUT + sounds(64, 100), "it knows the pedal");
    assert_eq!(played.hear(&[PEDAL_UP]), INPUT);
}

#[test]
fn playing_and_switching_allocate_nothing() {
    let mut played = rig(&[("a", &["keyboard", "gain"]), ("b", &["keyboard"])]);
    for n in 0..40 {
        let (key, patch) = (60 + n % 12, if n % 2 == 0 { "b" } else { "a" });
        assert!(played.control.play(patch));
        architect::rt::assert_no_alloc(|| {
            played.hear(&[down(key)]);
            played.hear(&[up(key)])
        });
    }
}
