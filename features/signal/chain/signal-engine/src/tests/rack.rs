//! Several rigs on one device: which sound, how one hands over to another,
//! and how one leaves.

use crate::rack::{Full, Play, RackPlayer, SEATS, rack};

const RATE: u32 = 48_000;
const BLOCK: usize = 128;
/// The fade, frames: 8 ms at 48 kHz.
const FADE: usize = 384;
/// Blocks a rig that's silent is run for before it's left alone, and some.
const RESTS: usize = 3 * RATE as usize / BLOCK;

/// A rig that plays its input `gain` times louder.
fn through(gain: f32) -> Play {
    Box::new(move |input, left, right| {
        for ((from, left), right) in input.iter().zip(left).zip(right) {
            (*left, *right) = (from * gain, from * gain);
        }
    })
}

/// A rig whose last sound goes on for ever, a thousandth quieter a frame.
fn ringing() -> Play {
    let mut held = 0.0_f32;
    Box::new(move |input, left, right| {
        for ((from, left), right) in input.iter().zip(left).zip(right) {
            held = (held * 0.999).max(*from);
            (*left, *right) = (held, held);
        }
    })
}

/// A rig that never goes quiet.
fn droning() -> Play {
    Box::new(|_, left, right| {
        left.fill(0.5);
        right.fill(0.5);
    })
}

/// The left side of `blocks` blocks of a steady 1.0 played through it.
fn play(player: &mut RackPlayer, blocks: usize) -> Vec<f32> {
    let mut heard = Vec::new();
    for _ in 0..blocks {
        let (mut left, mut right) = ([9.0; BLOCK], [9.0; BLOCK]);
        player.process(&[1.0; BLOCK], &mut left, &mut right);
        assert_eq!(left, right);
        heard.extend(left);
    }
    heard
}

#[test]
fn an_empty_rack_is_silent() {
    let (_rack, mut player) = rack(RATE, BLOCK as u32);
    assert!(play(&mut player, 2).iter().all(|&sample| sample == 0.0));
}

#[test]
fn only_a_rig_asked_to_sound_is_heard() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let _silent = rack.join(through(100.0)).expect("a seat");
    let seat = rack.join(through(2.0)).expect("a seat");
    assert!(!seat.sounds());
    assert!(play(&mut player, 1).iter().all(|&sample| sample == 0.0));
    seat.sound(true);
    assert!(seat.sounds());
    assert_eq!(play(&mut player, 5).last(), Some(&2.0));
}

#[test]
fn a_switch_has_no_gap_and_no_click() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let (one, two) = (rack.join(through(1.0)).expect("a seat"), rack.join(through(1.0)).expect("a seat"));
    one.sound(true);
    play(&mut player, 5);
    one.sound(false);
    two.sound(true);
    let heard = play(&mut player, 5);
    let mut before = 1.0;
    for &sample in &heard {
        // Equal power: the same signal through both peaks at the square root of two.
        assert!((0.99..1.42).contains(&sample), "a gap or a bump: {sample}");
        assert!((sample - before).abs() < 0.01, "a click: {before} to {sample}");
        before = sample;
    }
    assert!((heard[FADE] - 1.0).abs() < 1e-6, "the switch is over in the fade's length");
}

#[test]
fn a_switch_turned_back_goes_on_from_where_it_is() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let seat = rack.join(through(1.0)).expect("a seat");
    seat.sound(true);
    let up = play(&mut player, 1);
    seat.sound(false);
    let down = play(&mut player, 1);
    assert!((up[BLOCK - 1] - down[0]).abs() < 0.01);
    assert!(down[BLOCK - 1] < 0.01);
}

#[test]
fn pinned_rigs_sound_together() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let (one, two) = (rack.join(through(1.0)).expect("a seat"), rack.join(through(2.0)).expect("a seat"));
    one.sound(true);
    two.sound(true);
    assert_eq!(play(&mut player, 5).last(), Some(&3.0));
}

#[test]
fn a_rig_let_go_of_rings_on_then_rests() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let seat = rack.join(ringing()).expect("a seat");
    seat.sound(true);
    play(&mut player, 5);
    seat.sound(false);
    let heard = play(&mut player, RESTS);
    assert!(heard[1_000] > 0.3, "still ringing");
    assert_eq!(heard.last(), Some(&0.0), "and done");
}

#[test]
fn a_delays_next_repeat_is_heard_after_a_quiet_second() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let mut frame = 0_usize;
    let every = RATE as usize;
    let seat = rack
        .join(Box::new(move |_, left, right| {
            for (left, right) in left.iter_mut().zip(right) {
                let repeat = if frame.is_multiple_of(every) { 0.5 } else { 0.0 };
                (*left, *right) = (repeat, repeat);
                frame += 1;
            }
        }))
        .expect("a seat");
    seat.sound(true);
    play(&mut player, 5);
    seat.sound(false);
    let heard = play(&mut player, 3 * every / BLOCK + 1);
    assert_eq!(heard.iter().filter(|&&sample| sample == 0.5).count(), 3);
}

#[test]
fn a_rig_that_never_goes_quiet_is_let_go_after_the_longest_tail() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let seat = rack.join(droning()).expect("a seat");
    seat.sound(true);
    play(&mut player, 5);
    seat.sound(false);
    let tail = (f64::from(RATE) * signal::TAIL_SECONDS) as usize;
    let heard = play(&mut player, (tail + FADE) / BLOCK + 2);
    assert_eq!(heard[tail - RATE as usize - BLOCK], 0.5, "most of it as it is");
    assert_eq!(heard.last(), Some(&0.0));
    let step = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.001, "faded out, not cut: a step of {step}");
}

#[test]
fn a_dropped_seat_fades_out_and_is_given_back() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let seat = rack.join(through(1.0)).expect("a seat");
    seat.sound(true);
    play(&mut player, 5);
    drop(seat);
    let heard = play(&mut player, 5);
    assert!(heard[0] > 0.99, "no click");
    assert_eq!(heard.last(), Some(&0.0));
    play(&mut player, RESTS);
    rack.collect();
    assert_eq!(rack.taken(), 0);
}

#[test]
fn a_full_rack_says_so_until_a_rig_leaves() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let mut seats: Vec<_> = (0..SEATS).map(|_| rack.join(through(1.0)).expect("a seat")).collect();
    assert_eq!(rack.join(through(1.0)).err(), Some(Full));
    seats.pop();
    play(&mut player, 1);
    assert!(rack.join(through(1.0)).is_ok());
}

#[test]
fn a_block_longer_than_the_rack_was_made_for_is_split() {
    let (rack, mut player) = rack(RATE, 50);
    let seat = rack.join(through(1.0)).expect("a seat");
    seat.sound(true);
    assert_eq!(play(&mut player, 5).last(), Some(&1.0));
}

#[test]
fn rigs_come_go_and_switch_without_an_allocation() {
    let (rack, mut player) = rack(RATE, BLOCK as u32);
    let one = rack.join(ringing()).expect("a seat");
    let two = rack.join(through(1.0)).expect("a seat");
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    one.sound(true);
    let mut two = Some(two);
    for block in 0..40 + RESTS {
        match block {
            20 => {
                one.sound(false);
                two.iter().for_each(|seat| seat.sound(true));
            }
            40 => {
                one.sound(true);
                two = None;
            }
            _ => {}
        }
        architect::rt::assert_no_alloc(|| player.process(&[1.0; BLOCK], &mut left, &mut right));
    }
    rack.collect();
    assert_eq!(rack.taken(), 1);
}
