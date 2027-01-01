use std::time::Duration;

use super::mix;
use crate::{Buffer, Moment, Packet, Place, speaker, speaker_at};

fn packets(count: u64) -> impl Iterator<Item = Packet> {
    let samples = mix(count as usize * 240);
    (0..count).map(move |n| Packet {
        clock: 7_000 + n * 240,
        places: if n == 0 {
            vec![Place {
                clock: 7_000,
                position: 48_000.0,
                rate: 1.0,
            }]
        } else {
            vec![]
        },
        samples: samples[n as usize * 480..][..480].to_vec(),
    })
}

/// Holds everything, changes nothing.
fn whole() -> Buffer {
    Buffer {
        least: 480,
        begins: 480,
        most: 1 << 20,
        catches_up: false,
    }
}

#[test]
fn what_is_fed_is_heard_and_where_the_song_is_and_allocates_nothing() {
    let (mut feed, mut speaker, hearing) = speaker(48_000, whole());
    assert_eq!(hearing.moment(), None);
    packets(200).for_each(|packet| feed.give(packet));
    let mut heard = vec![0.0; 200 * 480];
    for (block, out) in heard.chunks_mut(256).enumerate() {
        architect::rt::assert_no_alloc(|| speaker.fill(block as u64 * 128, out));
        let moment = hearing.moment().expect("heard");
        assert_eq!(moment.position, 48_000.0 + (moment.clock - 7_000) as f64);
    }
    assert!(heard == mix(200 * 240), "bit for bit");
    let last = Moment {
        here: 47_999,
        clock: 7_000 + 47_999,
        position: 48_000.0 + 47_999.0,
        rate: 1.0,
    };
    assert_eq!((hearing.moment(), hearing.now()), (Some(last), 47_999 / 128 * 128));
    assert_eq!(hearing.counts().0.played, 48_000);
}

#[test]
fn fed_from_another_thread_the_devices_still_allocates_nothing() {
    let (mut feed, mut speaker, hearing) = speaker(48_000, Buffer::mixing(48_000, Duration::ZERO));
    let feeding = std::thread::spawn(move || {
        packets(3_000).for_each(|packet| feed.give(packet));
        assert!(feed.set_buffer(whole()));
        feed
    });
    let mut out = [0.0; 256];
    let mut block = 0;
    while !feeding.is_finished() || hearing.counts().1 > 0 {
        architect::rt::assert_no_alloc(|| speaker.fill(block * 128, &mut out));
        block += 1;
    }
    drop(feeding.join().expect("fed"));
    let counts = hearing.counts().0;
    assert_eq!(counts.played + counts.skipped + counts.lost, 3_000 * 240, "{counts:?}");
}

#[test]
fn a_device_closed_by_a_call_is_with_home_again_at_once_and_allocates_nothing() {
    // Five seconds, all of which waited, and a minute, which didn't fit.
    for closed in [1_100, 12_000] {
        let (mut feed, mut speaker, hearing) = speaker(48_000, Buffer::mixing(48_000, Duration::ZERO));
        let mut out = [0.0; 480];
        for (n, packet) in packets(100 + closed + 20).enumerate() {
            feed.give(packet);
            if n < 100 || n >= 100 + closed as usize {
                architect::rt::assert_no_alloc(|| speaker.fill(n as u64 * 240, &mut out));
            }
        }
        let now = 7_000 + (100 + closed + 20) * 240;
        let heard = hearing.moment().expect("heard").clock;
        assert!(now - heard < 48_000 / 20, "{closed}: {} frames behind home", now - heard);
    }
}

/// A tone at `rate`, five seconds of it.
fn tone(hz: f64, rate: u32) -> Vec<f32> {
    let turn = std::f64::consts::TAU * hz / f64::from(rate);
    (0..rate as usize * 5)
        .flat_map(|n| {
            let at = (n as f64 * turn).sin() as f32 * 0.5;
            [at, -at]
        })
        .collect()
}

#[test]
fn a_device_at_another_rate_hears_the_same_and_knows_where_the_song_is_and_allocates_nothing() {
    for (there, here) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000)] {
        for hz in [40.0, 1_000.0, 19_000.0] {
            let (mut feed, mut speaker, hearing) = speaker_at(there, here, whole());
            for (n, samples) in tone(hz, there).chunks(480).enumerate() {
                let clock = n as u64 * 240;
                let places = (n == 0).then_some(Place {
                    clock,
                    position: 1_000.0,
                    rate: 1.0,
                });
                feed.give(Packet {
                    clock,
                    places: places.into_iter().collect(),
                    samples: samples.to_vec(),
                });
            }
            let mut heard = vec![0.0; here as usize * 8];
            for (block, out) in heard.chunks_mut(1_000).enumerate() {
                architect::rt::assert_no_alloc(|| speaker.fill(block as u64 * 500, out));
            }
            let moment = hearing.moment().expect("heard");
            assert_eq!(moment.position, 1_000.0 + moment.clock as f64);
            let ends = here as u64 * 4 - 1;
            assert_eq!(moment.here, (ends as f64 * f64::from(there) / f64::from(here)).round() as u64);
            // What's heard at its frame `n` is the tone at home's `n` less what's kept back.
            let behind = (moment.here - moment.clock) as f64;
            let ratio = f64::from(there) / f64::from(here);
            let turn = std::f64::consts::TAU * hz / f64::from(there);
            let worst = (here as usize..here as usize * 3)
                .map(|n| {
                    let place = n as f64 * ratio - behind;
                    let [near, far] = [-1.0, 1.0].map(|by| ((place + by) * turn).sin() * 0.5);
                    let (least, most) = (near.min(far), near.max(far));
                    let told = f64::from(heard[n * 2]);
                    assert_eq!(heard[n * 2 + 1], -heard[n * 2]);
                    // Its clock is told in whole frames.
                    if hz < 10_000.0 {
                        (least - told).max(told - most).max(0.0)
                    } else {
                        0.0
                    }
                })
                .fold(0.0, f64::max);
            assert!(worst < 0.01, "{there} to {here}, {hz} Hz: {worst}");
            let loud = heard[here as usize * 2..here as usize * 6]
                .iter()
                .map(|x| f64::from(x * x))
                .sum::<f64>();
            let level = (loud / f64::from(here * 4)).sqrt() / (0.5 / 2.0_f64.sqrt());
            assert!((level - 1.0).abs() < 2e-3, "{there} to {here}, {hz} Hz: {level}");
        }
    }
}

#[test]
fn what_the_other_rate_cannot_hold_is_left_out() {
    let (mut feed, mut speaker, _) = speaker_at(48_000, 44_100, whole());
    for (n, samples) in tone(22_900.0, 48_000).chunks(480).enumerate() {
        feed.give(Packet {
            clock: n as u64 * 240,
            places: vec![],
            samples: samples.to_vec(),
        });
    }
    let mut heard = vec![0.0; 44_100 * 4];
    speaker.fill(0, &mut heard);
    let most = heard[44_100..].iter().fold(0.0_f32, |most, x| most.max(x.abs()));
    assert!(most < 1e-3, "{most}");
}
