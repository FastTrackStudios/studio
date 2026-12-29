//! Keys struck by hand, and the sounds there are to choose from.

use std::sync::{Arc, mpsc};

use note_range::Span;
use sound_layers::{Articulation, LayerChange, Sound};

use super::follower::{Gate, text, told};
use super::support::*;
use crate::{Follower, Why, articulations, shelf::sounds_in};

#[test]
fn a_key_struck_by_hand_sounds_as_the_same_note_would() {
    let packs = Packs::new();
    let from = |low, high| {
        LayerChange::Strengths(Span {
            low,
            full_low: low,
            full_high: high,
            high,
        })
    };
    // Soft it is one sound, hard another.
    let drum = set(&drum_of(&["thud", "crack"]), FIRST, from(0, 60));
    let drum = set(&drum, SECOND, from(61, 127));
    let [soft, hard] = [40, 100].map(|velocity| {
        let mut player = packs.player();
        player.play(&drum);
        player.controller.strike(HEAD, velocity);
        let mut by_note = packs.player();
        by_note.play(&drum);
        let heard = player.main(LONG, &[]);
        assert!(peak(&heard) > 0.1);
        assert_eq!(heard, by_note.main(LONG, &[strike(0, HEAD, velocity)]));
        heard
    });
    assert_ne!(soft, hard);
}

#[test]
fn it_is_let_go_of_after_a_second() {
    let packs = Packs::new();
    let mut player = packs.player();
    player.play(&drum_of(&["tone"]));
    player.controller.strike(HEAD, 100);
    let heard = player.main(RATE as usize * 3 / 2, &[]);
    let second = RATE as usize;
    assert!(peak(&heard[second - 4_800..second]) > 0.01, "held until then");
    assert_eq!(peak(&heard[second + 9_600..]), 0.0, "and then it ends");
}

#[test]
fn a_strike_while_a_sound_is_loaded_waits_for_it() {
    let packs = Packs::new();
    let gate = Arc::new(Gate::default());
    let (reached, reaches) = mpsc::channel();
    let (tell, hear) = told();
    let gated = gate.setup(&packs, reached);
    let (follower, mut processor) = Follower::new(gated, Some(&text(&drum_of(&["thud"]))), false, tell).unwrap();
    processor.set_offline(true);
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    reaches.recv().expect("it starts to load");
    assert!(follower.take(Some(&text(&drum_of(&["crack"])))));
    let (sent, is_sent) = mpsc::channel();
    follower.strike(HEAD, 100, Box::new(move || sent.send(()).expect("the test waits for it")));
    assert_eq!(peak(&player.main(1_024, &[])), 0.0);
    assert!(is_sent.try_recv().is_err(), "not before its sound is there");
    gate.open();
    hear.recv().expect("the first is in");
    hear.recv().expect("the newest is in");
    assert_eq!(is_sent.try_recv(), Ok(()));
    let mut by_note = packs.player();
    by_note.play(&drum_of(&["crack"]));
    assert_eq!(player.main(LONG, &[]), by_note.main(LONG, &[strike(0, HEAD, 100)]));
}

#[test]
fn the_packs_of_a_folder_are_listed_by_library_and_kind() {
    let home = tempfile::tempdir().expect("a temp dir");
    for file in [
        "Kits/Big/Packs/Kick/Felt_22.signalpack",
        "Kits/Big/Packs/Kick/Felt_22.signalpack.sha256",
        "Kits/Big/Packs/Snare/Brass.signalpack",
        "Kits/Big/Presets/Rock.signalpreset",
        "Kits/Anvil/Packs/Kick/Oak.signalpack",
    ] {
        let file = home.path().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let sound = |pack: &str, name: &str, library: &str, kind: &str| Sound {
        pack: pack.into(),
        name: name.into(),
        library: library.into(),
        kind: kind.into(),
    };
    assert_eq!(
        sounds_in(&home.path().join("Kits"), home.path()),
        [
            sound("Kits/Anvil/Packs/Kick/Oak.signalpack", "Oak", "Anvil", "Kick"),
            sound("Kits/Big/Packs/Kick/Felt_22.signalpack", "Felt 22", "Big", "Kick"),
            sound("Kits/Big/Packs/Snare/Brass.signalpack", "Brass", "Big", "Snare"),
        ]
    );
    assert_eq!(sounds_in(&home.path().join("Nothing"), home.path()), []);
}

#[test]
fn a_pack_says_what_it_can_play() {
    let packs = Packs::new();
    let articulation = |name: &str, key: u8| Articulation {
        name: name.into(),
        low_key: key,
        high_key: key,
    };
    let path = packs.path("halves.signalpack").display().to_string();
    assert_eq!(
        articulations(&path),
        Ok(vec![articulation("Half", HEAD), articulation("Edge", RIM)])
    );
    // Two on one key are two, whatever they share.
    let path = packs.path("both.signalpack").display().to_string();
    assert_eq!(
        articulations(&path),
        Ok(vec![articulation("Open", HEAD), articulation("Shut", HEAD)])
    );
    assert_eq!(articulations("/no/such"), Err(Why::NoSuchPack { pack: "/no/such".into() }));
}

/// What a person's own packs say of themselves: `cargo test -p
/// sound-layers-engine --lib -- --ignored --nocapture my_sounds`.
#[test]
#[ignore = "reads the packs of this computer"]
fn my_sounds() {
    let started = std::time::Instant::now();
    let sounds = crate::drum_sounds();
    eprintln!("{} sounds in {:?}", sounds.len(), started.elapsed());
    for sound in sounds {
        let started = std::time::Instant::now();
        let plays = articulations(&sound.pack);
        eprintln!(
            "{} / {} / {}: {plays:?} in {:?}",
            sound.library,
            sound.kind,
            sound.name,
            started.elapsed()
        );
    }
}
