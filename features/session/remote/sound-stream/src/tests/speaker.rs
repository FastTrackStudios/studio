use std::time::Duration;

use super::mix;
use crate::{Buffer, Moment, Packet, Place, speaker};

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
        most: 1 << 20,
        catches_up: false,
    }
}

#[test]
fn what_is_fed_is_heard_and_where_the_song_is() {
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
