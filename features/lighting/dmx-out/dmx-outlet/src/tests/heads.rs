//! Moving heads as the wire jumps from one frame to another.

use crate::heads::{Axis, Head};
use crate::{BLIND_RETURN_SECONDS, Lights, Source, Target};

const FRAME: f64 = 1.0 / 40.0;

/// Pan at 0 and 1 (16 bits), a dimmer at 2, kept out of a zone at 180 degrees
/// a second.
fn head() -> Head {
    Head {
        universe: 1,
        axes: [
            Some(Axis {
                coarse: 0,
                fine: Some(1),
                turns_deg: 540.0,
            }),
            None,
        ],
        light: vec![2],
        kept_out: Some(180.0),
    }
}

/// The head panned to `pan` degrees, at full.
fn aimed(pan: f32) -> Lights {
    let [coarse, fine] = ((pan / 540.0 * 65_535.0).round() as u16).to_be_bytes();
    let mut lights = Lights::default();
    lights.hold(&[(1, 0, coarse), (1, 1, fine), (1, 2, 255)]);
    lights
}

/// What went out for `live`, as (the pan's bytes, the dimmer).
fn sent(target: &Target, source: &Source, live: Lights, at: f64) -> ([u8; 2], u8) {
    let wire = target.kept(source, Some(live), at).unwrap();
    let levels = wire.universe(1).unwrap();
    ([levels[0], levels[1]], levels[2])
}

fn bytes(pan: f32) -> [u8; 2] {
    let lights = aimed(pan);
    let levels = lights.universe(1).unwrap();
    [levels[0], levels[1]]
}

#[test]
fn back_from_blind_a_head_is_sent_the_live_aim_and_is_dark_till_its_there() {
    let (source, target) = (Source::default(), Target::default());
    source.set_heads(vec![head()]);
    assert_eq!(sent(&target, &source, aimed(0.0), 0.0), (bytes(0.0), 255));
    target.blind(Some(aimed(0.0)));
    assert_eq!(sent(&target, &source, aimed(180.0), FRAME), (bytes(0.0), 255), "parked");
    target.blind(None);
    let mut dark = 0;
    for k in 2..80 {
        let (pan, level) = sent(&target, &source, aimed(180.0), f64::from(k) * FRAME);
        assert_eq!(pan, bytes(180.0), "never an aim between the two (frame {k})");
        if level == 0 {
            dark += 1;
            assert_eq!(dark, k - 1, "dark from the first frame, in one stretch");
        }
    }
    // 180 degrees at 180 a second: longer than the crossfade.
    assert!((38..=41).contains(&dark), "{dark} frames");
    assert!(f64::from(dark) * FRAME > BLIND_RETURN_SECONDS);
}

#[test]
fn a_test_let_go_darkens_the_head_it_turned_and_a_shows_own_move_does_not() {
    let (source, target) = (Source::default(), Target::default());
    source.set_heads(vec![head()]);
    let mut at = 0.0;
    let mut next = |live: Lights| {
        at += FRAME;
        sent(&target, &source, live, at)
    };
    next(aimed(0.0));
    // The show's own move, at its speed, now and then two frames at once.
    for k in (1..40).step_by(2) {
        assert_eq!(next(aimed(4.5 * k as f32)).1, 255);
        assert_eq!(next(aimed(4.5 * k as f32)).1, 255);
    }
    let there = aimed(4.5 * 39.0);
    for _ in 0..10 {
        next(there);
    }
    // Under test it goes where it's sent, lit.
    let [coarse, fine] = bytes(500.0);
    source.hold(vec![(1, 0, coarse), (1, 1, fine)], Vec::new());
    for _ in 0..200 {
        assert_eq!(next(aimed(500.0)).1, 255);
    }
    source.hold(Vec::new(), Vec::new());
    assert_eq!(next(there).1, 0, "let go: dark on its way back");
    let dark = (0..200).take_while(|_| next(there).1 == 0).count();
    assert!((68..=73).contains(&dark), "324 degrees at 180 a second: {dark}");
}

#[test]
fn a_head_with_no_zone_is_never_kept_dark_and_nothing_mixes_its_aim() {
    let (source, target) = (Source::default(), Target::default());
    source.set_heads(vec![Head { kept_out: None, ..head() }]);
    target.blind(Some(aimed(0.0)));
    target.blind(None);
    for k in 0..30 {
        assert_eq!(sent(&target, &source, aimed(200.0), f64::from(k) * FRAME), (bytes(200.0), 255));
    }
}
