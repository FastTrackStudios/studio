//! A phone far away on a relay's line, in made-up time: everything for it
//! goes through one queue, in turn, at the speed the phone's network has.
//! The buffer, the pace and the numbers are the real ones; the line, home
//! and the loudspeaker are played by hand, so it's the same every run.

use std::{collections::VecDeque, time::Duration};

use n0_future::time::Instant;
use sound_stream::{Buffer, Packet, Playout};

use super::proxy::Dice;
use crate::{Line, Route, beside::Share};

const RATE: u32 = 48_000;
/// 5 ms, and what it takes on the way at 24 bits.
const FRAMES: usize = 240;
const SOUND: f64 = 1_100.0;
const STEP: f64 = 0.005;
/// There and back with nothing on the way: as measured to a phone outdoors.
const ROUND_TRIP: f64 = 0.235;

enum Going {
    Sound(u64),
    File,
}

/// How the recordings go.
#[derive(Clone, Copy, PartialEq)]
enum Files {
    None,
    /// A mebibyte a second whatever the line does, as it was.
    Always,
    Beside,
}

#[derive(Debug)]
struct Heard {
    breaks: u64,
    late_ms: u64,
    /// At the end, from the engine to the ear.
    delay_ms: u64,
    /// The longest anything stood in the queue.
    waited_ms: u64,
    file_bytes: u64,
}

/// `seconds` of it, over a line of `line` bytes a second.
fn listen(seconds: f64, line: f64, files: Files, buffer: impl Fn(Duration) -> Buffer) -> Heard {
    let began = Instant::now();
    let mut dice = Dice(7);
    let mut going: VecDeque<(f64, Going)> = VecDeque::new();
    // When the line has sent all it was given, and what a gust on the way adds.
    let (mut free, mut last) = (0.0_f64, 0.0_f64);
    let mut playout = Playout::new(RATE, buffer(Duration::from_secs_f64(ROUND_TRIP)));
    let mut share: Option<Share> = None;
    let (mut owed, mut waited, mut file_bytes, mut clock) = (0.0, 0.0_f64, 0, 0);
    let mut heard_at = 0;
    for step in 0..(seconds / STEP) as u64 {
        let now = step as f64 * STEP;
        let mut put = |bytes: f64, what: Going, gust: f64| {
            free = free.max(now) + bytes / line;
            waited = waited.max(free - now);
            // Through one connection to the relay: nothing passes anything.
            last = last.max(free + ROUND_TRIP / 2.0 + gust);
            going.push_back((last, what));
        };
        // Every few seconds the relay's line stands still for a moment, as long
        // as was measured (PERF.md).
        let gust = if dice.roll().is_multiple_of(800) {
            (75 + dice.roll() % 75) as f64 / 1_000.0
        } else {
            0.0
        };
        put(SOUND, Going::Sound(step), gust);
        let queue = free - now;
        let round_trip = Line {
            route: Route::Relay,
            round_trip: Duration::from_secs_f64(ROUND_TRIP + queue),
        };
        let at = began + Duration::from_secs_f64(now);
        let share = share.get_or_insert_with(|| Share::new(Some(round_trip), at));
        share.look(Some(round_trip), playout.counts().breaks, at);
        let pace = match files {
            Files::None => 0.0,
            Files::Always => 1_048_576.0,
            Files::Beside => share.bytes() as f64,
        };
        owed += pace * STEP;
        // QUIC holds back what it hasn't heard of: a mebibyte on the way.
        if owed >= 1_024.0 && queue * line < 1_048_576.0 {
            let mut put = |bytes: f64| {
                free = free.max(now) + bytes / line;
                last = last.max(free + ROUND_TRIP / 2.0);
                going.push_back((last, Going::File));
            };
            put(owed);
            file_bytes += owed as u64;
        }
        owed = if owed >= 1_024.0 { 0.0 } else { owed };
        while going.front().is_some_and(|(at, _)| *at <= now) {
            if let Some((_, Going::Sound(n))) = going.pop_front() {
                playout.arrive(Packet {
                    clock: n * FRAMES as u64,
                    places: vec![],
                    samples: vec![0.1; FRAMES * 2],
                });
            }
        }
        if let Some(played) = playout.fill(&mut [0.0; FRAMES * 2]).clock {
            (clock, heard_at) = (played, step);
        }
        drop(playout.spent());
    }
    let counts = playout.counts();
    Heard {
        breaks: counts.breaks,
        late_ms: counts.late / 48,
        delay_ms: ((heard_at + 1) * FRAMES as u64).saturating_sub(clock) / 48,
        waited_ms: (waited * 1_000.0) as u64,
        file_bytes,
    }
}

fn now(round_trip: Duration) -> Buffer {
    Buffer::mixing(RATE, round_trip)
}

/// What it was: 10 ms and a quarter of the round trip.
fn before(round_trip: Duration) -> Buffer {
    let least = (0.010 + round_trip.as_secs_f64() / 4.0) * f64::from(RATE);
    Buffer {
        least: least as usize,
        begins: least as usize,
        ..Buffer::mixing(RATE, Duration::ZERO)
    }
}

/// 4 Mbit/s: more than twice what the sound takes.
const PHONE: f64 = 500_000.0;

#[test]
fn recordings_that_fill_the_line_break_the_sound_and_those_beside_it_do_not() {
    let old = listen(120.0, PHONE, Files::Always, before);
    let new = listen(120.0, PHONE, Files::Beside, now);
    println!("before {old:?}\nnow    {new:?}");
    assert!(
        old.breaks >= 4 && old.waited_ms > 1_000 && old.delay_ms > 1_000,
        "the line as it was: {old:?}"
    );
    assert!(new.breaks <= 1, "{new:?}");
    assert!(new.late_ms < 300 && new.waited_ms < 250 && new.delay_ms < 600, "{new:?}");
    assert!(new.file_bytes > 120 * 100_000, "the recordings still come: {new:?}");
}

#[test]
fn a_slow_line_begins_with_enough_and_a_quick_one_with_no_more_than_before() {
    let (old, new) = (listen(60.0, PHONE, Files::None, before), listen(60.0, PHONE, Files::None, now));
    println!("before {old:?}\nnow    {new:?}");
    assert!(old.breaks > new.breaks && new.breaks == 0, "{old:?} {new:?}");
    for round_trip in [0, 20, 80, 150].map(Duration::from_millis) {
        assert_eq!(now(round_trip).least, before(round_trip).least);
    }
}

#[test]
fn a_file_goes_as_fast_as_a_quick_line_takes_it() {
    // 80 Mbit/s: nothing ever waits.
    let quick = listen(60.0, 10_000_000.0, Files::Beside, now);
    assert_eq!(quick.breaks, 0, "{quick:?}");
    assert!(quick.file_bytes > 40 * 1_048_576, "{quick:?}");
}

#[test]
fn a_share_begins_full_on_a_direct_line_gives_way_and_comes_back() {
    let at = Instant::now();
    let line = |route, ms| {
        Some(Line {
            route,
            round_trip: Duration::from_millis(ms),
        })
    };
    let later = |n: u32| at + Duration::from_millis(500) * n;
    let mut share = Share::new(line(Route::Direct, 4), at);
    assert_eq!(share.bytes(), 1 << 20);
    share.look(line(Route::Direct, 100), 0, later(1));
    assert_eq!(share.bytes(), 1 << 19, "something waits");
    share.look(line(Route::Direct, 5), 1, later(2));
    assert_eq!(share.bytes(), 1 << 18, "the sound broke");
    share.look(line(Route::Direct, 5), 1, later(2));
    assert_eq!(share.bytes(), 1 << 18, "only so often");
    (3..20).for_each(|n| share.look(line(Route::Direct, 5), 1, later(n)));
    assert_eq!(share.bytes(), 1 << 20);
    share.look(line(Route::Relay, 200), 1, later(20));
    assert_eq!(share.bytes(), 32_768, "another line: from the start");
    // A line that is longer from now on isn't held to what it was for ever.
    (21..1_000).for_each(|n| share.look(line(Route::Relay, 320), 1, later(n)));
    assert_eq!(share.bytes(), 1 << 20);
}
