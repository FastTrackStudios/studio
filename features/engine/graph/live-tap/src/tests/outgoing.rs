//! What leaves the engine, called by hand: the frames come out bit for bit
//! with their place in the song on the frame they're heard on; a reader
//! that's late is told what it missed and the callback never waits;
//! closed, or open, a block allocates nothing.

use crate::outgoing::{EVENTS_KEPT, Mark, OutgoingReader, OutgoingTap, outgoing};
use audio::AudioBuffer;
use time::{Block, SampleRate, Samples};
use transport::TimelineEvent;

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 64;

/// A frame's bits, of which none is a round number: a NaN's payload, a
/// subnormal and a minus zero would show any arithmetic on the way.
fn bits(frame: u64, side: u32) -> f32 {
    f32::from_bits((frame as u32).wrapping_mul(0x9E37_79B9).rotate_left(side * 7))
}

fn event(offset: u32, position: i64, playing: bool) -> TimelineEvent {
    TimelineEvent {
        offset,
        position: Samples(position),
        playing,
        ..TimelineEvent::default()
    }
}

struct Feed {
    tap: OutgoingTap,
    out: AudioBuffer,
    block: Block,
}

impl Feed {
    fn new(tap: OutgoingTap) -> Feed {
        Feed {
            tap,
            out: AudioBuffer::new(2, FRAMES),
            block: Block::new(0, FRAMES, RATE),
        }
    }

    fn block(&mut self, events: &[TimelineEvent], latency: u32) {
        for side in 0..2 {
            for (k, sample) in self.out.channel_mut(side).iter_mut().enumerate() {
                *sample = bits(self.block.start + k as u64, side as u32);
            }
        }
        architect::rt::assert_no_alloc(|| self.tap.push(&self.block, &self.out, events, latency));
        self.block = self.block.next();
    }
}

/// Takes `frames`, checking every bit against what was fed.
fn exact(reader: &mut OutgoingReader, frames: usize) -> crate::Taken {
    let taken = reader.take(frames).expect("there are that many");
    assert_eq!(taken.samples.len(), frames * 2);
    for (k, pair) in taken.samples.as_chunks::<2>().0.iter().enumerate() {
        let frame = taken.clock + k as u64;
        assert_eq!(
            (pair[0].to_bits(), pair[1].to_bits()),
            (bits(frame, 0).to_bits(), bits(frame, 1).to_bits()),
            "frame {frame}"
        );
    }
    taken
}

#[test]
fn every_frame_comes_out_bit_for_bit_in_any_size_of_piece_and_allocates_nothing() {
    let (tap, outgoing) = outgoing(1_000);
    let mut feed = Feed::new(tap);
    let mut reader = outgoing.read();
    let mut next = 0;
    for n in 0..200 {
        feed.block(&[], 0);
        while let Some(taken) = Some(1 + n % 97).filter(|&size| next + size as u64 <= feed.block.start) {
            let taken = exact(&mut reader, taken);
            assert_eq!((taken.clock, taken.missed), (next, 0));
            next += taken.samples.len() as u64 / 2;
        }
    }
    assert!(next > 12_000);
}

#[test]
fn a_place_in_the_song_lands_on_the_frame_its_heard_on() {
    let (tap, outgoing) = outgoing(4_000);
    let mut feed = Feed::new(tap);
    let mut reader = outgoing.read();
    // Playing from 1,000; ten frames into the third block a jump to 50,000;
    // stopped at the start of the fifth. The graph is 100 frames behind.
    feed.block(&[event(0, 1_000, true)], 100);
    feed.block(&[event(0, 1_064, true)], 100);
    feed.block(&[event(0, 1_128, true), event(10, 50_000, true)], 100);
    feed.block(&[event(0, 50_054, true)], 100);
    feed.block(&[event(0, 50_118, false)], 100);
    for _ in 0..3 {
        feed.block(&[event(0, 50_118, false)], 100);
    }
    let taken = exact(&mut reader, 8 * FRAMES as usize);
    let mark = |clock, position, rate| Mark { clock, position, rate };
    assert_eq!(
        taken.marks,
        [mark(100, 1_000.0, 1.0), mark(238, 50_000.0, 1.0), mark(356, 50_118.0, 0.0)],
        "each change once, a latency after the transport made it"
    );
    assert_eq!(taken.marks[0].at(237).position, 1_137.0, "the frame before the jump");
    assert!(!taken.marks[2].playing());
}

#[test]
fn each_piece_says_where_it_starts_and_someone_new_hears_it_too() {
    let (tap, outgoing) = outgoing(4_000);
    let mut feed = Feed::new(tap);
    let mut first = outgoing.read();
    for n in 0..10 {
        feed.block(&[event(0, n * i64::from(FRAMES), true)], 0);
    }
    let _ = exact(&mut first, 100);
    assert_eq!(
        exact(&mut first, 50).marks,
        [Mark {
            clock: 100,
            position: 100.0,
            rate: 1.0
        }]
    );
    // Someone who comes while it plays: from the next block on.
    let mut second = outgoing.read();
    assert_eq!(second.take(1), None);
    feed.block(&[event(0, 640, true)], 0);
    let taken = exact(&mut second, 64);
    assert_eq!((taken.clock, taken.missed, taken.marks[0].position), (640, 0, 640.0));
}

#[test]
fn a_late_reader_is_told_what_it_missed_and_the_next_ones_nothing_of_it() {
    let (tap, outgoing) = outgoing(256);
    let mut feed = Feed::new(tap);
    let mut late = outgoing.read();
    let mut prompt = outgoing.read();
    for _ in 0..10 {
        feed.block(&[], 0);
        assert_eq!(exact(&mut prompt, 64).missed, 0);
    }
    let taken = exact(&mut late, 64);
    assert_eq!(
        (taken.clock, taken.missed),
        (640 - 256, 0),
        "what went before its first isn't missed"
    );
    for _ in 0..10 {
        feed.block(&[], 0);
    }
    let taken = exact(&mut late, 64);
    assert_eq!((taken.clock, taken.missed), (1_280 - 256, 1_280 - 256 - 448));
}

#[test]
fn it_is_closed_with_no_reader_and_never_plays_what_an_earlier_one_left() {
    let (tap, outgoing) = outgoing(1_000);
    let mut feed = Feed::new(tap);
    let mut reader = outgoing.read();
    feed.block(&[event(0, 0, true)], 0);
    feed.block(&[event(0, 64, true)], 0);
    let _ = exact(&mut reader, 10);
    drop(reader);
    assert_eq!(outgoing.readers(), 0);
    for _ in 0..5 {
        feed.block(&[], 0);
    }
    let mut again = outgoing.read();
    assert_eq!(again.take(1), None, "what's left of the last time");
    feed.block(&[event(0, 9_000, true)], 0);
    let taken = exact(&mut again, 64);
    assert_eq!((taken.clock, taken.missed), (7 * 64, 0));
    assert_eq!(taken.marks[0].position, 9_000.0);
}

#[test]
fn a_reader_away_through_more_changes_than_are_kept_ends_where_the_song_is() {
    let (tap, outgoing) = outgoing(256);
    let mut feed = Feed::new(tap);
    let mut reader = outgoing.read();
    for n in 0..(EVENTS_KEPT as i64 + 100) {
        feed.block(&[event(0, n * 1_000, true)], 0);
    }
    let taken = exact(&mut reader, 256);
    assert_eq!(taken.marks.last().unwrap().position, (EVENTS_KEPT as f64 + 99.0) * 1_000.0);
}

/// A callback as fast as it can go against a reader that can't keep up: a
/// frame is right or it's missed, never half one and half another.
#[test]
fn a_frame_is_never_torn_by_the_callback_writing_over_it() {
    let (tap, outgoing) = outgoing(512);
    let mut reader = outgoing.read();
    let writer = std::thread::spawn(move || {
        let mut feed = Feed::new(tap);
        for _ in 0..100_000 {
            feed.block(&[], 0);
        }
        feed.block.start
    });
    let (mut taken_frames, mut missed, mut next) = (0, 0, None);
    loop {
        let over = writer.is_finished();
        match reader.take(100) {
            Some(taken) => {
                for (k, pair) in taken.samples.as_chunks::<2>().0.iter().enumerate() {
                    let frame = taken.clock + k as u64;
                    assert_eq!(pair[0].to_bits(), bits(frame, 0).to_bits(), "frame {frame}");
                    assert_eq!(pair[1].to_bits(), bits(frame, 1).to_bits(), "frame {frame}");
                }
                if let Some(next) = next {
                    assert_eq!(taken.clock, next + taken.missed, "what's missed is said, to the frame");
                }
                next = Some(taken.clock + 100);
                taken_frames += 100;
                missed += taken.missed;
            }
            None if over => break,
            None => std::hint::spin_loop(),
        }
    }
    let written = writer.join().expect("the callback ran to its end");
    assert!(taken_frames > 0 && taken_frames + missed <= written);
}

#[test]
fn one_may_begin_a_moment_ago_and_where_it_left_off() {
    let (tap, outgoing) = outgoing(1_024);
    let mut feed = Feed::new(tap);
    let from = |back, since| outgoing.read_from(back, since);
    let _keeper = from(500, 0);
    feed.block(&[event(0, 5_000, true)], 0);
    for _ in 0..9 {
        feed.block(&[], 0);
    }
    let taken = exact(&mut from(200, 0), 100);
    assert_eq!((taken.clock, taken.missed), (440, 0));
    assert_eq!(taken.marks[0].position, 5_440.0, "and what was said before it holds");
    assert_eq!(exact(&mut from(200, 500), 64).clock, 500, "no more than it lacks");
    assert_eq!(exact(&mut from(200, 1 << 40), 64).clock, 440, "a clock that began again");
    assert_eq!(exact(&mut from(u64::MAX, 0), 64).clock, 0);
    for _ in 0..90 {
        feed.block(&[], 0);
    }
    assert_eq!(exact(&mut from(u64::MAX, 0), 64).clock, 6_400 - 896);
}
