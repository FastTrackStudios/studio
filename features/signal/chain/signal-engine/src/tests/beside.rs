//! The song beside the rack, its callback called by hand.

use crate::beside::beside;

const BLOCK: usize = 128;

/// One block of a rig playing `rig`, with the song added.
fn block(played: &mut crate::beside::Beside, rig: f32) -> [f32; BLOCK] {
    let (mut left, mut right) = ([rig; BLOCK], [rig; BLOCK]);
    played.add(&mut left, &mut right);
    assert_eq!(left, right);
    left
}

#[test]
fn a_song_is_added_to_the_rig_and_a_late_one_leaves_the_rig_as_it_is() {
    let (mut song, mut played) = beside(48_000, 1_024);
    assert_eq!(block(&mut played, 0.25), [0.25; BLOCK], "no song: the rig to the bit");
    song.put(&[0.5; 2 * 512]);
    let heard: Vec<f32> = (0..4).flat_map(|_| block(&mut played, 0.25)).collect();
    assert!(heard[0] < 0.26 && (heard[511] - 0.75).abs() < 1e-5, "it comes in, then is whole");
    assert!(heard.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.01), "without a step");
    assert_eq!(block(&mut played, 0.25), [0.25; BLOCK], "late: the rig to the bit");
    assert_eq!(song.played().frames(), 512, "silence isn't counted as the song");
}

#[test]
fn a_song_cut_goes_at_once_and_what_comes_after_is_heard() {
    let (mut song, mut played) = beside(48_000, 4_096);
    song.put(&[0.5; 2 * 2_048]);
    for _ in 0..4 {
        block(&mut played, 0.0);
    }
    song.cut();
    song.put(&[-0.5; 2 * 1_024]);
    let heard: Vec<f32> = (0..6).flat_map(|_| block(&mut played, 0.0)).collect();
    let turned = heard.iter().position(|sample| *sample < 0.0).expect("what comes after is heard");
    assert!(turned <= 256, "the rest of what was cut is passed over, not played: {turned}");
    assert!(heard.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.01), "no click");
}

#[test]
fn a_card_closed_is_seen() {
    let (song, played) = beside(48_000, 64);
    assert!(!song.is_closed());
    drop(played);
    assert!(song.is_closed());
}

#[test]
fn the_callback_allocates_nothing() {
    let (mut song, mut played) = beside(48_000, 1_024);
    song.put(&[0.5; 2 * 600]);
    architect::rt::assert_no_alloc(|| {
        for _ in 0..3 {
            block(&mut played, 0.1);
        }
        song.cut();
        for _ in 0..6 {
            block(&mut played, 0.1);
        }
    });
}
