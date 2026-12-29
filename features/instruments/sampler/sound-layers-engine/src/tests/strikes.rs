//! Which hit plays what, and what a hit cuts.

use sound_layers::{Action, Cut, Hit, HitSound, LayerChange, LayerId, OnHits, PartChange, Source};

use super::support::{
    FIRST, HEAD, LONG, Packs, Player, RIM, SECOND, done, drum_of, hit, off_by, pack_named, peak, set, set_part, strike, struck,
};
use crate::{Trouble, Why};

#[test]
fn a_layer_plays_on_its_hits_only_and_a_key_nobody_has_is_silent() {
    let packs = Packs::new();
    let kit = set(
        &drum_of(&["thud", "crack"]),
        SECOND,
        LayerChange::Hits(OnHits::Only(vec!["Rim".into()])),
    );
    let thud = struck(&packs, &drum_of(&["thud"]), 100);
    assert!(off_by(&struck(&packs, &kit, 100), thud.iter().copied()) < 1e-5);
    let mut player = packs.player();
    player.play(&kit);
    let rim = player.main(LONG, &[strike(10, RIM, 100)]);
    player.play(&drum_of(&["thud"]));
    let thud_alone = player.main(LONG, &[strike(10, RIM, 100)]);
    assert!(off_by(&rim, thud_alone) > 0.1, "the crack is in the rim");
    assert_eq!(peak(&player.main(2_000, &[strike(10, 39, 100)])), 0.0);
}

/// A head of one pack under the head, its rim's recording under the rim.
#[test]
fn a_source_says_which_key_of_its_pack_each_hit_plays() {
    let packs = Packs::new();
    let source = Source {
        key: Some(RIM),
        on_hits: vec![HitSound {
            hit: "Rim".into(),
            articulation: None,
            key: Some(HEAD),
        }],
        ..pack_named("thud")
    };
    let swapped = done(&drum_of(&["thud"]), &Action::SwapSource { layer: FIRST, source });
    let play = |kit, key| {
        let mut player: Player = packs.player();
        player.play(kit);
        player.main(LONG, &[strike(10, key, 100)])
    };
    let plain = drum_of(&["thud"]);
    assert_eq!(play(&swapped, HEAD), play(&plain, RIM));
    assert_eq!(play(&swapped, RIM), play(&plain, HEAD));
}

/// A pack that names its sounds: by name a drum's sound is played from any
/// key, and a rim asked for by name is not the head.
#[test]
fn a_source_says_which_of_its_packs_sounds_each_hit_plays() {
    let packs = Packs::new();
    let source = Source {
        articulation: Some("edge".into()),
        on_hits: vec![HitSound {
            hit: "Rim".into(),
            articulation: Some("Half".into()),
            key: None,
        }],
        ..pack_named("halves")
    };
    let kit = done(&drum_of(&["thud"]), &Action::SwapSource { layer: FIRST, source });
    let play = |kit, key| {
        let mut player: Player = packs.player();
        player.play(kit);
        player.main(LONG, &[strike(10, key, 100)])
    };
    let plain = drum_of(&["thud"]);
    assert_eq!(play(&kit, HEAD), play(&plain, RIM));
    assert_eq!(play(&kit, RIM), play(&plain, HEAD));
}

/// `Hit` is under both keys of `thud`: the key says which.
#[test]
fn a_name_and_a_key_together_play_that_name_on_that_key() {
    let packs = Packs::new();
    let source = Source {
        articulation: Some("Hit".into()),
        key: Some(RIM),
        ..pack_named("thud")
    };
    let kit = done(&drum_of(&["thud"]), &Action::SwapSource { layer: FIRST, source });
    let mut player = packs.player();
    player.play(&drum_of(&["thud"]));
    let rim = player.main(LONG, &[strike(10, RIM, 100)]);
    assert_eq!(struck(&packs, &kit, 100), rim);
}

#[test]
fn a_hit_cuts_what_rings_when_it_says_so() {
    let packs = Packs::new();
    let with = |cut| {
        set_part(
            &drum_of(&["thud"]),
            PartChange::Hits(vec![hit("Head", HEAD), Hit { cut, ..hit("Rim", RIM) }]),
        )
    };
    let play = |cut| {
        let mut player = packs.player();
        player.play(&with(cut));
        player.main(LONG, &[strike(10, HEAD, 100), strike(2_010, RIM, 100)])
    };
    let head = struck(&packs, &drum_of(&["thud"]), 100);
    let rim = {
        let mut player = packs.player();
        player.play(&with(Cut::Nothing));
        player.main(LONG, &[strike(2_010, RIM, 100)])
    };
    let sum = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a + b).collect::<Vec<_>>();
    assert!(off_by(&play(Cut::Nothing), sum(&head, &rim)) < 1e-5);
    let (cut, only) = (play(Cut::Ringing), play(Cut::RingingOnly));
    assert!(off_by(&cut[..2_010], head.iter().copied()) < 1e-5);
    assert!(off_by(&cut[2_500..], rim[2_500..].iter().copied()) < 1e-5);
    assert!(peak(&only[2_100..2_300]) > 0.01 && peak(&only[2_500..]) == 0.0);
}

/// Blocks of any length play the same.
#[test]
fn where_the_blocks_begin_makes_no_difference() {
    let packs = Packs::new();
    let kit = set(&drum_of(&["thud", "crack"]), SECOND, LayerChange::ShiftMs(-3.3));
    let kit = set(&kit, FIRST, LayerChange::LowCutHz(Some(80.0)));
    let play = |max_frames| {
        let mut player = Player::new(super::support::setup(packs.path(""), max_frames));
        player.play(&kit);
        player.main(8_192, &[strike(10, HEAD, 100), strike(700, RIM, 60), strike(701, HEAD, 90)])
    };
    let whole = play(1_024);
    assert!(peak(&whole) > 0.05);
    assert!(off_by(&play(64), whole.iter().copied()) < 1e-6);
}

#[test]
fn what_cannot_be_played_is_said_and_the_rest_plays() {
    let packs = Packs::new();
    std::fs::write(packs.path("broken.signalpack"), b"no pack at all").expect("write");
    let nothing = Source {
        key: Some(99),
        ..pack_named("thud")
    };
    let kit = drum_of(&["thud", "gone", "broken", "thud"]);
    let kit = done(
        &kit,
        &Action::SwapSource {
            layer: LayerId(4),
            source: nothing,
        },
    );
    let mut player = packs.player();
    let troubles = player.controller.play(&kit).expect("room");
    let named: Vec<LayerId> = troubles.iter().map(|trouble| trouble.layer).collect();
    assert_eq!(named, [LayerId(2), LayerId(3), LayerId(4)]);
    assert_eq!(
        troubles[0],
        Trouble {
            layer: LayerId(2),
            why: Why::NoSuchPack { pack: "gone".into() }
        }
    );
    assert!(matches!(troubles[1].why, Why::Unreadable { .. }));
    assert_eq!(
        troubles[2].why,
        Why::NothingForHit {
            pack: "thud".into(),
            hit: "Head".into()
        }
    );
    let played = player.main(LONG, &[strike(10, HEAD, 100)]);
    assert!(off_by(&played, struck(&packs, &drum_of(&["thud"]), 100)) < 1e-5);
    // The pack is there now, and it is looked for when it's asked to.
    std::fs::copy(packs.path("crack.signalpack"), packs.path("gone.signalpack")).expect("copy");
    assert_eq!(player.controller.play(&kit).map(|troubles| troubles.len()), Ok(3));
    player.controller.look_again();
    assert_eq!(player.controller.play(&kit).map(|troubles| troubles.len()), Ok(2));
}
