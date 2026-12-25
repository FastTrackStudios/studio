//! The Console's gestures as plain values.

use crate::busk::{Busk, BuskPress, Change, Crossfade, GoMode, View};
use crate::console::{
    Action, Controls, MasterFader, Steps, badge_held, beat_in_bar, dragged, fire, go_words, masters_warning, meter_of, release, ring_beats,
    ring_of, stepped, tag_of, track_length,
};
use crate::live_fx::{FxItem, Tagged};

/// A busk as it starts, then changed by `change` (its taps are its own).
fn with(change: impl FnOnce(&mut Busk)) -> Busk {
    let mut busk = Busk::default();
    change(&mut busk);
    busk
}

fn tagged(name: &str) -> Tagged {
    Tagged {
        item: FxItem::Effect(name.into()),
        tags: vec!["hit".into()],
    }
}

fn played(busk: &mut Busk, presses: Vec<BuskPress>) {
    for press in presses {
        busk.press(press);
    }
}

#[test]
fn the_badge_cycles_live_queued_blind_and_back_forgets_what_waits() {
    let mut busk = with(|busk| {
        busk.hold = None;
    });
    let presses = badge_held(busk.view);
    played(&mut busk, presses);
    assert_eq!((busk.view, busk.go), (View::Queued, GoMode::Queued));
    busk.press(BuskPress::Change {
        change: Change::Energy(0.9),
        at: 0.0,
    });
    assert_eq!(busk.pending.count(), 1, "queued: the energy waits for GO");
    let presses = badge_held(busk.view);
    played(&mut busk, presses);
    assert_eq!((busk.view, busk.go), (View::Blind, GoMode::Queued));
    assert_eq!(busk.pending.count(), 1, "blind keeps what waits");
    let presses = badge_held(busk.view);
    played(&mut busk, presses);
    assert_eq!((busk.view, busk.go), (View::Live, GoMode::Immediate));
    assert!(busk.pending.is_empty(), "back to live: what waited is forgotten");
}

#[test]
fn an_executor_fires_what_it_shows_and_letting_go_ends_it() {
    let mut busk = with(|busk| {
        busk.hold = None;
    });
    let controls = Controls::default();
    let presses = fire(Action::Hit, &busk, Some(tagged("glimmer")), &controls, None, &[], 0.0);
    played(&mut busk, presses);
    assert_eq!(busk.hit, Some(FxItem::Effect("glimmer".into())));
    let presses = release(Action::Hit, &busk, &controls, None, 10.0);
    played(&mut busk, presses);
    assert_eq!(busk.hit, None);
}

#[test]
fn a_hit_in_blind_auditions_and_its_release_does_nothing() {
    let mut busk = with(|busk| {
        busk.hold = None;
        busk.view = View::Blind;
    });
    let controls = Controls::default();
    let palette = vec![tagged("a"), tagged("b")];
    let presses = fire(Action::Hit, &busk, Some(tagged("a")), &controls, None, &palette, 0.0);
    played(&mut busk, presses);
    assert_eq!(busk.audition, Some(FxItem::Effect("a".into())));
    assert_eq!(busk.hit, None, "nothing goes to the rig");
    assert!(release(Action::Hit, &busk, &controls, None, 1.0).is_empty());
}

/// A hit held as the desk goes blind is let go when the finger is lifted.
#[test]
fn a_hit_held_into_blind_is_let_go() {
    let mut busk = with(|busk| {
        busk.hold = None;
        busk.hit = Some(FxItem::Effect("a".into()));
        busk.view = View::Blind;
    });
    let presses = release(Action::Hit, &busk, &Controls::default(), None, 1.0);
    played(&mut busk, presses);
    assert_eq!(busk.hit, None);
}

#[test]
fn a_fill_let_go_lands_the_energy_set_for_after() {
    let mut busk = with(|busk| {
        busk.hold = None;
        busk.energy = 0.3;
    });
    let controls = Controls {
        fill_after: 0.85,
        ..Controls::default()
    };
    let presses = fire(Action::Fill, &busk, Some(tagged("chase")), &controls, None, &[], 0.0);
    played(&mut busk, presses);
    assert!(busk.fill.is_some());
    let presses = release(Action::Fill, &busk, &controls, None, 1.0);
    played(&mut busk, presses);
    assert!(busk.fill.is_none());
    assert!((busk.energy - 0.85).abs() < 1e-6);
}

#[test]
fn a_build_by_hand_starts_at_its_strength_and_with_a_length_runs_on_its_own() {
    let controls = Controls {
        build: 0.8,
        ..Controls::default()
    };
    let mut busk = with(|busk| {
        busk.hold = None;
    });
    let presses = fire(Action::Build, &busk, Some(tagged("rise")), &controls, None, &[], 0.0);
    played(&mut busk, presses);
    assert!((busk.build.as_ref().map_or(0.0, |b| b.strength) - 0.8).abs() < 1e-6);
    let mut timed = with(|busk| {
        busk.hold = None;
        busk.build_length = Some(4.0);
    });
    let presses = fire(Action::Build, &timed, Some(tagged("rise")), &controls, None, &[], 0.0);
    played(&mut timed, presses);
    assert!(timed.build.as_ref().is_some_and(|b| b.running()));
}

#[test]
fn the_ending_crashes_only_when_crash_is_on() {
    let crash = Some(tagged("blast"));
    let off = Controls {
        crash: false,
        ..Controls::default()
    };
    let busk = with(|busk| {
        busk.hold = None;
    });
    let presses = release(Action::Ending, &busk, &off, crash.clone(), 0.0);
    assert_eq!(presses, vec![BuskPress::EndingUp { final_hit: None, at: 0.0 }]);
    let on = Controls::default();
    assert_eq!(
        release(Action::Ending, &busk, &on, crash.clone(), 0.0),
        vec![BuskPress::EndingUp { final_hit: crash, at: 0.0 }]
    );
}

#[test]
fn the_picker_steps_round_the_palette_and_the_tag_says_whose() {
    let palette = vec![tagged("a"), tagged("b"), tagged("c")];
    assert_eq!(
        stepped(&palette, Some(&FxItem::Effect("c".into())), 1),
        Some(FxItem::Effect("a".into()))
    );
    assert_eq!(
        stepped(&palette, Some(&FxItem::Effect("a".into())), -1),
        Some(FxItem::Effect("c".into()))
    );
    assert_eq!(stepped(&[], None, 1), None);
    assert_eq!(tag_of(true, true).1, "RUNNING");
    assert_eq!(tag_of(false, true).1, "CHOSEN");
    assert_eq!(tag_of(false, false).1, "RANDOM");
}

#[test]
fn the_energy_fader_reads_its_steps_and_the_fade_below_them() {
    let steps = Steps(vec![
        ("Glow".into(), 0.2),
        ("Bloom".into(), 0.45),
        ("Bright".into(), 0.75),
        ("Slam".into(), 1.0),
    ]);
    assert_eq!(steps.label(0.5), "Bloom");
    assert_eq!(steps.label(0.1), "Glow 50%");
    assert_eq!(steps.current(0.1), None);
    assert_eq!(steps.current(0.8), Some(2));
    // Relative: a drag of half the track from 0.5 up is 1, never a jump.
    assert!((dragged(0.5, 100.0, 0.0, 200.0) - 1.0).abs() < 1e-6);
    assert!((dragged(0.5, 100.0, 120.0, 200.0) - 0.4).abs() < 1e-6);
}

#[test]
fn the_ring_and_meter_round_trip() {
    assert!((ring_beats(0.5) - 2.0).abs() < 1e-9);
    assert!((ring_of(ring_beats(0.8)) - 0.8).abs() < 1e-5);
    assert_eq!(meter_of(4.0), 0);
    assert_eq!(meter_of(7.0), 3);
    let busk = with(|busk| {
        busk.beat = Some(0.0);
        busk.bpm = 120.0;
        busk.beats_a_bar = 3.0;
    });
    assert_eq!(beat_in_bar(&busk, 500.0 * 4.0 + 10.0), 1);
}

#[test]
fn a_downbeat_moves_beat_one_and_the_meter_sets_the_bar() {
    let mut busk = with(|busk| {
        busk.hold = None;
        busk.go = GoMode::NextBeat;
    });
    busk.press(BuskPress::Downbeat(1000.0));
    busk.press(BuskPress::Meter(3.0));
    assert_eq!(busk.next_downbeat(1100.0), Some(1000.0 + 3.0 * 500.0));
}

#[test]
fn what_a_person_presses_under_auto_is_theirs_until_follow_plan() {
    let mut busk = with(|busk| {
        busk.hold = None;
        busk.auto = true;
        busk.plan_mode = true;
    });
    busk.press(BuskPress::Change {
        change: Change::Energy(0.7),
        at: 0.0,
    });
    assert!(busk.taken.energy && !busk.taken.look);
    busk.press(BuskPress::FollowPlan);
    assert!(!busk.taken.any());
    let mut by_hand = with(|busk| {
        busk.hold = None;
        busk.auto = false;
    });
    by_hand.press(BuskPress::Change {
        change: Change::Energy(0.7),
        at: 0.0,
    });
    assert!(!by_hand.taken.any(), "without AUTO nothing is taken");
}

#[test]
fn the_masters_say_what_is_off_and_stop_where_the_engine_does() {
    let mut busk = Busk::default();
    assert_eq!(masters_warning(&busk, "all"), "");
    let (press, whole) = MasterFader::Intensity.press(0.2);
    assert!(!whole, "above 100% isn't the engine's");
    busk.press(press);
    assert!((busk.masters.intensity - 1.0).abs() < 1e-6);
    busk.press(MasterFader::Intensity.press(-0.25).0);
    busk.press(MasterFader::Fade.press(3.0).0);
    assert_eq!(busk.crossfade, Crossfade::Seconds(2.0));
    assert_eq!(masters_warning(&busk, "hits"), "INT -25 FADE 2s +1");
    assert_eq!(MasterFader::Fade.reads(MasterFader::Fade.value(&busk)), "2s");
}

#[test]
fn go_says_what_waits_else_autos_next_else_nothing() {
    let busk = with(|busk| {
        busk.hold = None;
        busk.auto = false;
    });
    assert_eq!(
        go_words(&busk, |_| String::new()),
        (false, String::new(), "Nothing queued".to_owned())
    );
    let mut queued = with(|busk| {
        busk.hold = None;
        busk.auto = false;
        busk.go = GoMode::Queued;
    });
    queued.press(BuskPress::Change {
        change: Change::Energy(0.8),
        at: 0.0,
    });
    queued.press(BuskPress::Change {
        change: Change::Focus(1.0),
        at: 0.0,
    });
    assert_eq!(
        go_words(&queued, |_| "Bright".to_owned()),
        (true, "2 changes waiting".to_owned(), "Bright · All".to_owned())
    );
}

/// A finger dragging Energy's track (271 px) slowly up from Chill passes
/// through the levels between, even when the track was measured at mount,
/// before layout (0 px): that measure isn't believed.
#[test]
fn a_slow_drag_passes_through_the_levels_between_even_measured_before_layout() {
    for measured in [None, Some(0.0), Some(271.0)] {
        let height = track_length(measured, 271.0);
        let levels: Vec<i32> = [0.0, -27.1, -81.3, -135.5, -189.7]
            .iter()
            .map(|dy| (dragged(0.33, 500.0, 500.0 + dy, height) * 100.0).round() as i32)
            .collect();
        assert_eq!(levels, vec![33, 43, 63, 83, 100], "measured {measured:?}");
    }
    assert_eq!(track_length(Some(3.0), 300.0), 300.0, "a sliver is a measure before layout");
}
