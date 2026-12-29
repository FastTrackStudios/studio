use crate::{Span, Strength};

#[test]
fn two_layers_with_the_same_fade_share_every_strike() {
    let below = Span {
        low: 0,
        full_low: 0,
        full_high: 46,
        high: 78,
    };
    let above = Span {
        low: 46,
        full_low: 78,
        full_high: 127,
        high: 127,
    };
    for strength in 1..=127u8 {
        let at = f32::from(strength);
        assert!((below.share(at) + above.share(at) - 1.0).abs() < 1e-6, "at {strength}");
    }
    assert_eq!((below.share(46.0), below.share(62.0), below.share(78.0)), (1.0, 0.5, 0.0));
}

#[test]
fn hard_edges_are_inside_and_nothing_beyond_them_sounds() {
    let span = Span::hard(40, 60);
    assert_eq!([39.0, 40.0, 60.0, 61.0].map(|at| span.share(at)), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!([0.0, 127.0].map(|at| Span::ALL.share(at)), [1.0, 1.0]);
}

#[test]
fn a_part_left_alone_plays_every_strike_as_struck() {
    for velocity in 1..=127 {
        assert_eq!(Strength::default().played(velocity), f32::from(velocity));
    }
}

#[test]
fn a_bend_lifts_or_lowers_the_middle_and_keeps_the_ends() {
    let bent = |bend| Strength {
        bend,
        softest: 20,
        hardest: 110,
    };
    for bend in [-0.9, -0.5, 0.0, 0.5, 0.9] {
        let strength = bent(bend);
        assert_eq!((strength.played(1), strength.played(127)), (20.0, 110.0));
        let all: alloc::vec::Vec<f32> = (1..=127).map(|velocity| strength.played(velocity)).collect();
        assert!(all.windows(2).all(|pair| pair[0] < pair[1]), "harder is always louder, bend {bend}");
    }
    let middle = |bend| bent(bend).played(64);
    assert!(middle(-0.5) < middle(0.0) && middle(0.0) < middle(0.5));
    assert_eq!(middle(0.0), 65.0);
}
