//! How a pack chosen for a part plays there.

use super::*;
use crate::Articulation;

fn head_and_rim() -> Part {
    kit().parts[0].clone()
}

fn plays(name: &str, low_key: u8, high_key: u8) -> Articulation {
    Articulation {
        name: name.into(),
        low_key,
        high_key,
    }
}

fn chosen(part: &Part, articulations: &[Articulation]) -> (Option<u8>, Option<String>) {
    let source = Source::in_part(part, "pack", articulations);
    assert_eq!(source.pack, "pack");
    (source.key, source.articulation)
}

fn on(key: u8) -> Part {
    Part {
        hits: vec![hit("Head", key)],
        ..Part::default()
    }
}

#[test]
fn a_pack_laid_out_across_the_parts_keys_plays_by_them() {
    let tone = [plays("Sus", 0, 127)];
    assert_eq!(Source::in_part(&head_and_rim(), "tone", &tone), pack("tone"));
    let bare = [plays("", 38, 38), plays("", 40, 40)];
    assert_eq!(Source::in_part(&head_and_rim(), "bare", &bare), pack("bare"));
    // Not under every one of them: then one sound on all.
    assert_eq!(chosen(&head_and_rim(), &bare[..1]), (Some(38), None));
}

#[test]
fn the_plain_stroke_is_chosen_whatever_comes_first_in_the_pack() {
    let named = |found: (Option<u8>, Option<String>)| found.1.expect("one by name");
    let crash = [plays("Choke", 54, 54), plays("Crash", 49, 49)];
    assert_eq!(chosen(&on(49), &crash), (Some(49), Some("Crash".into())));
    // Also in a part on another key, and where the choke is on the part's.
    assert_eq!(named(chosen(&on(57), &crash)), "Crash");
    assert_eq!(named(chosen(&on(54), &crash)), "Crash");
    let snare = [
        plays("Buzz Roll", 38, 38),
        plays("Cross Stick", 37, 37),
        plays("Hit", 38, 38),
        plays("HitWiresOff", 38, 38),
    ];
    assert_eq!(named(chosen(&on(38), &snare)), "Hit");
    let hats = [
        plays("Bell", 46, 46),
        plays("Closed Edge", 42, 42),
        plays("Closed Tip", 42, 42),
        plays("Open 1", 46, 46),
        plays("Tight Tip", 43, 43),
    ];
    assert_eq!(named(chosen(&on(42), &hats)), "Closed Tip");
    let ride = [plays("Bell", 53, 53), plays("Crash", 49, 49), plays("Tip", 42, 42)];
    assert_eq!(named(chosen(&on(51), &ride)), "Tip");
    // On a crash's key a ride is crashed.
    assert_eq!(named(chosen(&on(49), &ride)), "Crash");
}

#[test]
fn of_sounds_with_names_of_their_own_the_one_under_the_key_is_chosen() {
    let shots = [plays("Dense", 36, 36), plays("Middle", 38, 38)];
    assert_eq!(chosen(&on(38), &shots), (Some(38), Some("Middle".into())));
    assert_eq!(chosen(&on(60), &shots), (Some(36), Some("Dense".into())));
    // Nothing but a choke is still something.
    assert_eq!(chosen(&on(60), &[plays("Choke", 54, 54)]).0, Some(54));
}

#[test]
fn a_rim_has_its_own_sound_where_the_pack_has_one_under_its_key() {
    let drum = [plays("Head", 38, 38), plays("Rim", 40, 41)];
    let source = Source::in_part(&head_and_rim(), "drum", &drum);
    assert_eq!((source.key, source.articulation.as_deref()), (Some(38), Some("Head")));
    let [rim] = &source.on_hits[..] else { panic!("one hit of its own") };
    assert_eq!(
        (rim.hit.as_str(), rim.key, rim.articulation.as_deref()),
        ("Rim", Some(40), Some("Rim"))
    );
    // Without one it sounds as the head does.
    assert_eq!(Source::in_part(&head_and_rim(), "drum", &drum[..1]).on_hits, []);
    // The kit takes it.
    let put = Action::SwapSource {
        layer: kit().parts[0].layers[0].id,
        source,
    };
    done(&kit(), &put);
}

#[test]
fn a_sound_without_a_name_is_chosen_by_its_key_alone() {
    let source = Source::playing("bare", &plays("", 60, 60));
    assert_eq!((source.key, source.articulation), (Some(60), None));
}

#[test]
fn a_pack_that_says_nothing_of_its_keys_is_taken_at_its_word() {
    assert_eq!(Source::in_part(&head_and_rim(), "mute", &[]), pack("mute"));
}
