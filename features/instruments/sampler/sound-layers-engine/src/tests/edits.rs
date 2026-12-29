//! Edits while it plays.

use sound_layers::{Action, History, LayerChange, MicRoute, PartChange};

use super::support::{FIRST, FRAMES, HEAD, LONG, Packs, SECOND, done, drum_of, off_by, pack_named, peak, set, set_part, strike, struck};

/// The largest step from one sample to the next once the strike, which
/// starts at its loudest, has begun.
fn steepest(sound: &[f32]) -> f32 {
    sound[20..].windows(2).fold(0.0, |most, pair| most.max((pair[1] - pair[0]).abs()))
}

/// Strike, play a while, change the instrument, and play on.
fn edited(packs: &Packs, before: &sound_layers::Instrument, after: &sound_layers::Instrument, output: usize) -> Vec<f32> {
    let mut player = packs.player();
    player.play(before);
    let [mut sound, _] = player.output(output, 1_024, &[strike(10, HEAD, 100)]);
    player.play(after);
    let [later, _] = player.output(output, LONG - 1_024, &[]);
    sound.extend(later);
    sound
}

#[test]
fn a_level_glides_and_arrives_exactly() {
    let packs = Packs::new();
    let kit = drum_of(&["thud"]);
    let plain = struck(&packs, &kit, 100);
    for change in [LayerChange::LevelDb(-60.0), LayerChange::Inverted(true), LayerChange::On(false)] {
        let quiet = set(&kit, FIRST, change.clone());
        let sound = edited(&packs, &kit, &quiet, 0);
        assert!(off_by(&sound[..1_024], plain.iter().copied()) < 1e-6);
        assert!(steepest(&sound) < steepest(&plain) * 1.5, "{change:?} clicks");
        let wanted = struck(&packs, &quiet, 100);
        assert!(off_by(&sound[1_024 + 256..], wanted[1_024 + 256..].iter().copied()) < 1e-6);
    }
}

#[test]
fn a_mic_moves_to_another_output_without_a_click() {
    let packs = Packs::new();
    let kit = drum_of(&["thud"]);
    let route = |mic: &str| MicRoute {
        mic: mic.into(),
        level_db: 0.0,
        on: true,
        output: 5,
    };
    let moved = set_part(&set_part(&kit, PartChange::Mic(route("Top"))), PartChange::Mic(route("Under")));
    let plain = struck(&packs, &kit, 100);
    let (main, sixth) = (edited(&packs, &kit, &moved, 0), edited(&packs, &kit, &moved, 5));
    assert_eq!((peak(&main[1_024 + 256..]), peak(&sixth[..1_024 + 256])), (0.0, 0.0));
    assert!(off_by(&sixth[1_024 + 512..], plain[1_024 + 512..].iter().copied()) < 1e-6);
    assert!(steepest(&main).max(steepest(&sixth)) < steepest(&plain) * 1.5);
}

#[test]
fn a_cut_glides_to_where_it_is_set() {
    let packs = Packs::new();
    let kit = drum_of(&["crack"]);
    let cut = set(&kit, FIRST, LayerChange::LowCutHz(Some(1_640.0)));
    let plain = struck(&packs, &kit, 100);
    let sound = edited(&packs, &kit, &cut, 0);
    assert!(steepest(&sound) < steepest(&plain) * 1.5);
    let wanted = struck(&packs, &cut, 100);
    assert!(off_by(&sound[4_000..], wanted[4_000..].iter().copied()) < 1e-4);
    // Off again, it is the recording to the bit.
    let mut player = packs.player();
    player.play(&cut);
    player.main(4_096, &[]);
    player.play(&kit);
    player.main(4_096, &[]);
    assert_eq!(player.main(LONG, &[strike(10, HEAD, 100)]), plain);
}

/// Trying sounds in the middle of a song: one layer is swapped, the other
/// one's strike rings on untouched.
#[test]
fn a_swapped_sound_fades_and_the_other_layers_play_on() {
    let packs = Packs::new();
    let two = drum_of(&["thud", "crack"]);
    let tried = done(
        &two,
        &Action::SwapSource {
            layer: SECOND,
            source: pack_named("other"),
        },
    );
    let sound = edited(&packs, &two, &tried, 0);
    let thud = struck(&packs, &drum_of(&["thud"]), 100);
    let both = struck(&packs, &two, 100);
    assert!(off_by(&sound[..1_024], both.iter().copied()) < 1e-6);
    assert!(
        off_by(&sound[1_024 + 1_024..], thud[2_048..].iter().copied()) < 1e-6,
        "the old sound is gone"
    );
    assert!(steepest(&sound) < steepest(&both) * 1.5);
    let mut player = packs.player();
    player.play(&two);
    player.main(1_024, &[]);
    player.play(&tried);
    let played = player.main(LONG, &[strike(10, HEAD, 100)]);
    assert!(off_by(&played, struck(&packs, &tried, 100)) < 1e-6);
}

/// A strike that waits for an earlier layer when the sound is swapped is
/// played by the new one.
#[test]
fn a_strike_on_its_way_is_not_lost_in_a_swap() {
    let packs = Packs::new();
    let late = set(&drum_of(&["thud"]), FIRST, LayerChange::ShiftMs(20.0));
    let tried = done(
        &late,
        &Action::SwapSource {
            layer: FIRST,
            source: pack_named("crack"),
        },
    );
    let mut player = packs.player();
    player.play(&late);
    assert_eq!(peak(&player.main(FRAMES as usize, &[strike(10, HEAD, 100)])), 0.0);
    player.play(&tried);
    let sound = player.main(LONG - FRAMES as usize, &[]);
    let wanted = struck(&packs, &tried, 100);
    assert!(peak(&sound) > 0.05 && off_by(&sound, wanted[FRAMES as usize..].iter().copied()) < 1e-6);
}

#[test]
fn undo_brings_the_old_sound_back_as_it_was() {
    let packs = Packs::new();
    let mut history = History::new(set(&drum_of(&["thud", "crack"]), SECOND, LayerChange::LevelDb(-8.0)));
    let before = struck(&packs, history.now(), 100);
    let mut player = packs.player();
    player.play(history.now());
    player.block(&[]);
    for action in [
        Action::SwapSource {
            layer: SECOND,
            source: pack_named("other"),
        },
        Action::RemoveLayer { layer: FIRST },
    ] {
        history.apply(&action, None).expect("an action it allows");
        player.play(history.now());
        player.block(&[]);
    }
    assert!(history.undo() && history.undo());
    player.play(history.now());
    player.main(2_048, &[]);
    assert!(off_by(&player.main(LONG, &[strike(10, HEAD, 100)]), before) < 1e-6);
}

#[test]
fn a_setting_loads_nothing_and_sixteen_edits_wait_at_most() {
    let packs = Packs::new();
    let kit = drum_of(&["thud"]);
    let mut player = packs.player();
    player.play(&kit);
    player.block(&[]);
    // The pack is gone: only what has to load would notice.
    std::fs::remove_file(packs.path("thud.signalpack")).expect("the pack's file");
    for step in 0..16u8 {
        player.play(&set(&kit, FIRST, LayerChange::LevelDb(-f32::from(step))));
    }
    let louder = set(&kit, FIRST, LayerChange::LevelDb(6.0));
    assert!(player.controller.play(&louder).is_err(), "the real-time side hasn't run");
    player.block(&[]);
    player.play(&louder);
    assert_eq!(player.controller.taken(), 17);
}
