use std::time::Duration;

use crate::{Buffer, Packet, Place, Playout, playout::AGAIN};

const RATE: u32 = 48_000;
/// Frames of a packet here: 5 ms.
const PACKET: usize = 240;
/// Frames of the listener's device's block.
const BLOCK: usize = 128;

/// Home's packet `n`: every sample is its own frame's number, so what's
/// heard says which frame it was. Frame 0 is never silent (it's 1).
fn packet(n: u64) -> Packet {
    let clock = n * PACKET as u64;
    let places = if n == 0 {
        vec![Place {
            clock,
            position: 1_000.0,
            rate: 1.0,
        }]
    } else {
        vec![]
    };
    let samples = (clock..clock + PACKET as u64).flat_map(|frame| [(frame + 1) as f32; 2]).collect();
    Packet { clock, places, samples }
}

fn silent(n: u64) -> Packet {
    Packet {
        samples: vec![0.0; PACKET * 2],
        places: vec![],
        clock: n * PACKET as u64,
    }
}

/// `blocks` device blocks, home's packets arriving `late(n)` frames after
/// they're whole. All that was heard.
fn listen(playout: &mut Playout, blocks: usize, make: impl Fn(u64) -> Packet, late: impl Fn(u64) -> usize) -> Vec<f32> {
    let (mut heard, mut sent, mut free) = (Vec::new(), 0, 0);
    for block in 0..blocks {
        let now = block * BLOCK;
        // In order: one that's late holds up those behind it.
        loop {
            let due = ((sent as usize + 1) * PACKET + late(sent)).max(free);
            if due > now {
                break;
            }
            free = due;
            playout.arrive(make(sent));
            sent += 1;
        }
        let mut out = vec![9.0; BLOCK * 2];
        let played = playout.fill(&mut out);
        if let (Some(clock), Some(place)) = (played.clock, played.place) {
            assert_eq!(place.position, 1_000.0 + clock as f64, "the place is that of the last frame heard");
        }
        heard.extend(out.iter().step_by(2));
    }
    heard
}

/// The numbers heard, silence left out: each frame once, in order.
fn assert_whole(heard: &[f32]) -> usize {
    let sound: Vec<f32> = heard.iter().copied().filter(|sample| *sample != 0.0).collect();
    assert!(
        sound.iter().enumerate().all(|(n, sample)| *sample == (n + 1) as f32),
        "each frame once, in order"
    );
    sound.len()
}

/// As short as mixing's, and it never jumps.
fn small() -> Buffer {
    Buffer {
        catches_up: false,
        ..Buffer::mixing(RATE, Duration::ZERO)
    }
}

#[test]
fn an_even_line_is_played_whole_after_the_least_there_is() {
    let mut playout = Playout::new(RATE, small());
    let heard = listen(&mut playout, 4_000, packet, |_| 300);
    let first = heard.iter().position(|sample| *sample != 0.0).expect("sound");
    // On the line, 480 to begin with, and a packet's and a block's grain.
    assert!(first <= 300 + 480 + PACKET + BLOCK, "{first}");
    assert_whole(&heard);
    assert_eq!((playout.counts().breaks, playout.counts().late), (0, 0));
}

#[test]
fn a_late_line_costs_silence_once_and_never_a_sample() {
    let mut playout = Playout::new(RATE, small());
    // Every tenth packet 60 ms late, those behind it held up with it.
    let heard = listen(&mut playout, 8_000, packet, |n| if n % 10 == 9 { 2_880 } else { 300 });
    assert_whole(&heard);
    let counts = playout.counts();
    assert!((1..=8).contains(&counts.breaks), "it learns: {counts:?}");
    let settled = heard.len() / 8;
    assert!(
        heard[settled..].iter().all(|sample| *sample != 0.0),
        "then nothing is late any more"
    );
}

#[test]
fn silence_takes_the_delay_back_and_nothing_else_does() {
    let late = |n: u64| if n == 20 { 14_400 } else { 300 };
    // Sound all along: the delay stays.
    let mut playout = Playout::new(RATE, small());
    listen(&mut playout, 6_000, packet, late);
    assert!(playout.held() > 10_000, "{}", playout.held());
    assert_eq!(playout.counts().trimmed, 0);
    // Silence from 10 s on: it's back to about what it was.
    let stopped = |n: u64| if n > 2_000 { silent(n) } else { packet(n) };
    let mut playout = Playout::new(RATE, small());
    let heard = listen(&mut playout, 8_000, stopped, late);
    assert_eq!(assert_whole(&heard), 2_001 * PACKET, "every frame of sound was heard");
    assert!(playout.held() < 2_000, "{}", playout.held());
    assert!(playout.counts().trimmed > 10_000);
}

#[test]
fn a_long_break_is_caught_up_with() {
    let buffer = Buffer {
        least: 480,
        begins: 480,
        most: 24_000,
        catches_up: false,
    };
    let mut playout = Playout::new(RATE, buffer);
    // Two seconds of nothing, then all of it at once.
    listen(&mut playout, 6_000, packet, |n| if n == 400 { 96_000 } else { 300 });
    assert!(playout.held() <= 24_000);
    assert!(playout.counts().skipped > 60_000, "{:?}", playout.counts());
}

#[test]
fn clocks_that_dont_run_alike_meet_in_the_silence() {
    // Home's packets come 0.1 % too slowly or too fast; every other two
    // seconds is silence.
    for (slower, faster) in [(true, false), (false, true)] {
        let mut playout = Playout::new(
            RATE,
            Buffer {
                least: 2_400,
                begins: 2_400,
                most: 48_000,
                catches_up: false,
            },
        );
        let song = |n: u64| if n / 400 % 2 == 1 { silent(n) } else { packet(n) };
        // `late` is from when it's whole at home's nominal pace; "faster" is
        // a delay that shrinks from a long one.
        let late = |n: u64| {
            let off = n as usize * PACKET / 1_000;
            if slower { 300 + off } else { 20_000 - off.min(19_700) }
        };
        let heard = listen(&mut playout, 40_000, song, late);
        let counts = playout.counts();
        assert!(counts.skipped == 0 && counts.lost == 0, "{counts:?}");
        let sound = heard.iter().filter(|sample| **sample != 0.0);
        assert!(sound.clone().zip(sound.skip(1)).all(|(a, b)| b > a), "in order, none twice");
        assert!(counts.breaks <= 1, "slower {slower}: {counts:?}");
        // They drift 5,100 frames apart; what the buffer had to spare takes some.
        assert!(
            if faster { counts.trimmed > 4_000 } else { counts.padded > 2_000 },
            "slower {slower}: {counts:?}"
        );
    }
}

#[test]
fn what_home_lost_is_counted() {
    let mut playout = Playout::new(RATE, small());
    playout.arrive(packet(0));
    playout.arrive(packet(3));
    playout.arrive(Packet::default());
    assert_eq!(playout.counts().lost, 2 * PACKET as u64);
}

#[test]
fn mixing_jumps_ahead_once_the_line_has_been_steady() {
    // One break of 0.3 s, a second in; 240 s in all.
    let late = |n: u64| if n == 200 { 14_400 } else { 300 };
    let mut playout = Playout::new(RATE, Buffer::mixing(RATE, Duration::ZERO));
    let heard = listen(&mut playout, 90_000, packet, late);
    let counts = playout.counts();
    assert_eq!(counts.breaks, 1);
    assert!((13_000..14_400).contains(&counts.skipped), "{counts:?}");
    assert!(playout.held() < 1_500, "{}", playout.held());
    // It's faded: no step in the sound is a jump's.
    let sound: Vec<f32> = heard.into_iter().skip_while(|sample| *sample == 0.0).collect();
    let steady = &sound[30 * RATE as usize - 48_000..];
    let step = steady.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    assert!(step < 2.0 * 14_400.0 / crate::playout::FADE as f32, "{step}");
}

#[test]
fn a_line_that_dips_every_forty_seconds_keeps_its_reserve() {
    // 0.1 s late every 40 s, for 20 minutes.
    let late = |n: u64| if n % 8_000 == 7_999 { 4_800 } else { 300 };
    let mut playout = Playout::new(RATE, Buffer::mixing(RATE, Duration::ZERO));
    listen(&mut playout, 450_000, packet, late);
    let breaks = playout.counts().breaks;
    assert_eq!(breaks, 1, "{breaks} breaks of 30 late packets");
}

#[test]
fn a_moment_is_played_twice_rather_than_none() {
    // The listener's sound card is 0.1 % fast for two minutes of music.
    let tone = |frame: u64| (frame as f64 * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() as f32;
    let song = |n: u64| {
        let from = n * PACKET as u64;
        Packet {
            clock: from,
            places: vec![],
            samples: (from..from + PACKET as u64).flat_map(|frame| [tone(frame); 2]).collect(),
        }
    };
    let mut playout = Playout::new(RATE, Buffer::mixing(RATE, Duration::ZERO));
    let heard = listen(&mut playout, 45_000, song, |n| 300 + n as usize * PACKET / 1_000);
    let counts = playout.counts();
    assert_eq!((counts.breaks, counts.late), (0, 0), "{counts:?}");
    // 5,760 frames apart by then, a moment at a time.
    assert!((10..=16).contains(&(counts.repeated / AGAIN as u64)), "{counts:?}");
    let first = heard.iter().position(|sample| *sample != 0.0).expect("sound");
    let steepest = heard[first..].windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    assert!(steepest < 0.09, "no click: {steepest}, and the tone's own is 0.058");
}

#[test]
fn a_long_line_is_given_more_to_start_with() {
    let least = |ms| Buffer::mixing(RATE, Duration::from_millis(ms)).least;
    assert_eq!((least(0), least(1), least(140)), (480, 492, 2_160));
    // 10 ms, a quarter of it, and all that's past 150 ms.
    assert_eq!((least(240), least(300)), (7_680, 11_280));
    assert_eq!(least(60_000), 14_400, "never more than three tenths of a second");
}

/// The next player on the same line begins with what the last one needed, and
/// goes back to what the route itself asks for once the line has been steady.
#[test]
fn what_was_learned_of_a_line_is_begun_with_and_given_back() {
    let route = Buffer::mixing(RATE, Duration::from_millis(100));
    assert_eq!(route.beginning_with(0), route);
    assert_eq!(route.beginning_with(usize::MAX).begins, 14_400);
    let mut play = Playout::new(RATE, route.beginning_with(9_600));
    let mut out = [0.0; PACKET * 2];
    for n in 0..39 {
        play.arrive(packet(n));
        assert_eq!(play.fill(&mut out).clock, None, "{n}: it waits for as much as was needed");
        drop(play.spent());
    }
    for n in 39..80_000 {
        play.arrive(packet(n));
        assert!(play.fill(&mut out).clock.is_some());
        drop(play.spent());
    }
    assert_eq!((play.counts().buffer, play.counts().breaks), (route.least as u64, 0));
}

/// Twice what a slow line begins with, when that's more than 300 ms.
#[test]
fn a_very_slow_line_may_grow_further() {
    let slow = Buffer::mixing(RATE, Duration::from_millis(300));
    assert_eq!(slow.beginning_with(usize::MAX).begins, 22_560);
}

#[test]
fn mixing_over_ten_minutes_of_relay_gaps() {
    let buffer = Buffer::mixing(RATE, Duration::from_millis(137));
    let mut play = Playout::new(RATE, buffer);
    let mut sent = 0;
    let mut delays = Vec::new();
    let mut out = [0.; PACKET * 2];
    // The relay holds all packets during each gap, then delivers the whole burst.
    for tick in 0..120_000 {
        let phase = tick % 12_000;
        if !(2000..2015).contains(&phase) && !(6000..6022).contains(&phase) && !(11970..12000).contains(&phase) {
            while sent <= tick {
                play.arrive(packet(sent));
                sent += 1;
            }
        }
        if let Some(clock) = play.fill(&mut out).clock {
            delays.push(68.5 + ((tick + 1) * PACKET as u64 - clock - 1) as f64 / 48.);
        }
        drop(play.spent());
    }
    delays.sort_by(f64::total_cmp);
    println!(
        "counts {:?}, median {} ms, max {} ms",
        play.counts(),
        delays[delays.len() / 2],
        delays.last().unwrap()
    );
    assert_eq!(play.counts().breaks, 1);
    assert!(delays.last().unwrap() < &250.);
}

#[test]
fn only_mixing_grows_and_it_stops_at_three_tenths() {
    for buffer in [Buffer::mixing(RATE, Duration::ZERO), Buffer::listening(RATE)] {
        let mut play = Playout::new(RATE, buffer);
        let mut sent = 0;
        for _ in 0..5 {
            for _ in 0..(play.counts().buffer.div_ceil(PACKET as u64)) {
                play.arrive(packet(sent));
                sent += 1;
            }
            for _ in 0..(play.held() / PACKET + 4) {
                play.fill(&mut [0.; PACKET * 2]);
            }
            drop(play.spent());
        }
        let expected = if buffer.catches_up { 14_400 } else { 72_000 };
        assert_eq!(play.counts().buffer, expected);
    }
}
