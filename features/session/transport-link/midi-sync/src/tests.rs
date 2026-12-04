use super::*;

/// A tick at 120 bpm: 20,833⅓ µs.
fn tick_us(bpm: f64) -> f64 {
    60_000_000.0 / (bpm * f64::from(PPQN))
}

/// A clock started at 0 µs, then the downbeat's tick and `ticks` more at
/// `bpm` (tick k at k ticks' time), leaving out those `dropped` says.
fn clock(bpm: f64, ticks: u32, dropped: impl Fn(u32) -> bool) -> (ClockFollower, u64) {
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xfa]);
    let mut at = 0;
    for k in 0..=ticks {
        at = (f64::from(k) * tick_us(bpm)).round() as u64;
        if !dropped(k) {
            follower.message(at, &[0xf8]);
        }
    }
    (follower, at)
}

#[test]
fn midi_clock_locks_at_once_on_a_start_and_has_its_tempo_within_a_beat() {
    let (follower, at) = clock(120.0, 3, |_| false);
    let heard = follower.heard(at);
    assert_eq!((heard.lock, heard.playing, heard.wrapped), (Lock::Locked, true, false), "a start says where it is exactly");
    assert!((heard.position.unwrap() - 3.0 / 24.0).abs() < 1e-9);
    let (follower, at) = clock(120.0, 24, |_| false);
    let heard = follower.heard(at);
    assert!((heard.rate.unwrap() - 120.0).abs() < 0.01, "{heard:?}");
    assert!((heard.position.unwrap() - 1.0).abs() < 1e-9, "one beat in");
}

#[test]
fn one_dropped_tick_holds_the_position_and_tempo() {
    let (follower, at) = clock(120.0, 48, |k| k == 30);
    let heard = follower.heard(at);
    assert_eq!(heard.lock, Lock::Locked);
    assert!((heard.position.unwrap() - 2.0).abs() < 1e-9, "two beats, the missing tick counted: {heard:?}");
    assert!((heard.rate.unwrap() - 120.0).abs() < 0.01, "not taken for a slower tempo: {heard:?}");
}

#[test]
fn a_tempo_ramp_is_followed_within_a_few_bpm() {
    // 100 to 140 bpm over 8 beats, each tick at the tempo of its moment.
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xfa]);
    follower.message(0, &[0xf8]);
    let mut at = 0.0;
    let ticks = 8 * PPQN;
    let tempo = |k: u32| 100.0 + 40.0 * f64::from(k) / f64::from(ticks);
    for k in 1..=ticks {
        at += tick_us(tempo(k));
        follower.message(at.round() as u64, &[0xf8]);
    }
    let heard = follower.heard(at.round() as u64);
    // The line through the last beat lags the ramp by half a beat: 2.5 bpm.
    assert!((heard.rate.unwrap() - 140.0).abs() < 3.0, "{heard:?}");
    assert!(heard.rate.unwrap() > 135.0, "it went up with the ramp");
}

#[test]
fn a_clock_dropout_is_ridden_and_a_clock_gone_quiet_stops_where_it_was() {
    let (follower, at) = clock(120.0, 48, |_| false);
    let tick = tick_us(120.0);
    // 200 ms without a tick: riding, carried on at the tempo.
    let riding = follower.heard(at + 200_000);
    assert_eq!((riding.lock, riding.playing), (Lock::Riding, true));
    assert!((riding.position.unwrap() - (2.0 + 200_000.0 / tick / 24.0)).abs() < 1e-6, "{riding:?}");
    // The ticks come back where they would have been: counted, on time.
    let mut back = follower.clone();
    let k = (200_000.0 / tick).round();
    back.message(at + (k * tick) as u64, &[0xf8]);
    let heard = back.heard(at + (k * tick) as u64);
    assert_eq!(heard.lock, Lock::Locked);
    assert!((heard.position.unwrap() - (2.0 + k / 24.0)).abs() < 1e-9, "{heard:?}");
    // Quiet past the lost time: stopped, where the last tick was.
    let lost = follower.heard(at + 251_000);
    assert_eq!((lost.lock, lost.playing, lost.position), (Lock::Lost, false, Some(2.0)));
    assert_eq!(
        follow(&lost, Some(1.0), Ours { playing: true, seconds: 1.2 }, 0.01),
        [TransportAction::Stop, TransportAction::Seek { seconds: 1.0 }],
        "stopped, at the place it stopped"
    );
    // Heard again by a tick alone: seeking until a beat of ticks has come.
    let mut again = follower.clone();
    again.message(at + 300_000, &[0xf8]);
    assert_eq!(again.heard(at + 300_000).lock, Lock::Seeking);
}

#[test]
fn a_stop_is_followed_at_once_and_following_never_sets_the_tempo() {
    let (mut follower, at) = clock(126.0, 48, |_| false);
    let heard = follower.heard(at);
    assert_eq!(follow(&heard, Some(10.0), Ours { playing: false, seconds: 10.0 }, 0.01), [TransportAction::Play]);
    assert_eq!(
        follow(&heard, Some(10.0), Ours { playing: true, seconds: 9.5 }, 0.01),
        [TransportAction::Seek { seconds: 10.0 }]
    );
    assert!(follow(&heard, Some(10.0), Ours { playing: true, seconds: 10.005 }, 0.01).is_empty(), "within the tolerance");
    // Nowhere to be (between songs, or not known): it stops and holds.
    assert_eq!(follow(&heard, None, Ours { playing: true, seconds: 10.0 }, 0.01), [TransportAction::Stop]);
    follower.message(at + 1_000, &[0xfc]);
    let stopped = follower.heard(at + 1_000);
    assert_eq!((stopped.lock, stopped.playing), (Lock::Locked, false), "a stop is heard, still locked");
    assert_eq!(follow(&stopped, Some(10.0), Ours { playing: true, seconds: 10.0 }, 0.01), [TransportAction::Stop]);
    assert!(follow(&Heard { lock: Lock::Seeking, ..stopped }, Some(3.0), Ours { playing: true, seconds: 0.0 }, 0.01).is_empty());
}

#[test]
fn a_song_position_and_continue_play_on_from_there() {
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xf2, 16, 0]); // 16 sixteenths: beat 4
    follower.message(10, &[0xfb]);
    let heard = follower.heard(10);
    assert_eq!((heard.position, heard.playing, heard.lock), (Some(4.0), true, Lock::Locked), "locked at once");
    assert!(heard.wrapped, "a pointer is known modulo 4,096 beats");
}

#[test]
fn the_song_note_is_held_until_its_end_or_the_next() {
    let mut notes = SongNote::default();
    notes.message(&[0x9f, 40, 100]);
    assert_eq!(notes.held(), Some(40));
    notes.message(&[0x80, 41, 0]);
    assert_eq!(notes.held(), Some(40), "another note's end isn't this song's");
    notes.message(&[0x90, 41, 1]);
    assert_eq!(notes.held(), Some(41), "the next song");
    notes.message(&[0x90, 41, 0]);
    assert_eq!(notes.held(), None, "a note-on of velocity 0 is its end");
    notes.message(&[0x90, 7, 9]);
    notes.message(&[0xb3, 123, 0]);
    assert_eq!(notes.held(), None, "all notes off");
    let mut follower = ClockFollower::new();
    follower.message(0, &[0x90, 12, 100]);
    assert_eq!(follower.heard(0).note, Some(12), "the clock's port carries the note");
}

/// The leader's messages over `blocks` blocks of 512 at 48 kHz at `bpm`
/// from `beats`, with their frame on the device's clock.
fn led(bpm: f64, beats: f64, blocks: u32) -> Vec<(u64, [u8; 3])> {
    let mut leader = ClockLeader::new();
    let mut out = Vec::new();
    for n in 0..blocks {
        let start = u64::from(n) * 512;
        let run = Run {
            playing: true,
            beats: beats + start as f64 / 48_000.0 * bpm / 60.0,
            seconds: 0.0,
            bpm,
            frames: 512,
            rate: 48_000,
        };
        leader.block(&run, |offset, bytes| out.push((start + u64::from(offset), bytes)));
    }
    out
}

#[test]
fn leading_starts_and_ticks_on_every_24th_of_a_beat_on_its_frame() {
    // 120 bpm at 48 kHz: a beat is 24,000 frames, a tick 1,000.
    let out = led(120.0, 0.0, 100);
    assert_eq!(out[0], (0, [0xfa, 0, 0]), "a start from the top");
    let ticks: Vec<u64> = out.iter().filter(|(_, bytes)| bytes[0] == 0xf8).map(|(frame, _)| *frame).collect();
    assert_eq!(ticks.len(), 52, "51,200 frames: ticks 0 to 51");
    assert!(ticks.iter().enumerate().all(|(k, frame)| *frame == k as u64 * 1_000), "{:?}", &ticks[..5]);
}

#[test]
fn playing_from_elsewhere_sends_a_pointer_and_continue_and_a_locate_stops_first() {
    let out = led(120.0, 4.0, 1);
    assert_eq!(&out[..2], [(0, [0xf2, 16, 0]), (0, [0xfb, 0, 0])]);
    let mut leader = ClockLeader::new();
    let run = |beats: f64| Run { playing: true, beats, seconds: 0.0, bpm: 120.0, frames: 512, rate: 48_000 };
    leader.block(&run(0.0), |_, _| {});
    let mut sent = Vec::new();
    leader.block(&run(8.0), |offset, bytes| sent.push((offset, bytes)));
    assert_eq!(&sent[..3], [(0, [0xfc, 0, 0]), (0, [0xf2, 32, 0]), (0, [0xfb, 0, 0])], "a locate while playing");
    let mut stopped = Vec::new();
    leader.block(&Run { playing: false, ..run(8.1) }, |offset, bytes| stopped.push((offset, bytes)));
    assert_eq!(stopped, [(0, [0xfc, 0, 0])]);
}

#[test]
fn what_one_studio_leads_another_follows_at_its_tempo_and_place() {
    let out = led(97.0, 0.0, 200);
    let mut follower = ClockFollower::new();
    let us = |frame: u64| (frame as f64 / 48_000.0 * 1e6).round() as u64;
    for (frame, bytes) in &out {
        follower.message(us(*frame), &bytes[..1]);
    }
    let end = us(200 * 512);
    let heard = follower.heard(end);
    assert_eq!(heard.lock, Lock::Locked);
    assert!((heard.rate.unwrap() - 97.0).abs() < 0.05, "{heard:?}");
    let led_beats = 200.0 * 512.0 / 48_000.0 * 97.0 / 60.0;
    assert!((heard.position.unwrap() - led_beats).abs() <= LOCATE_BEYOND_BEATS, "within a tick: {heard:?} vs {led_beats}");
}

/// The MTC leader's quarter frames from `seconds`, as (µs, bytes), for
/// `blocks` blocks of 480 at 48 kHz, the receiving clock running `speed`
/// times ours.
fn mtc(seconds: f64, blocks: u32, speed: f64) -> Vec<(u64, [u8; 3])> {
    let mut leader = MtcLeader::new();
    let mut out = Vec::new();
    for n in 0..blocks {
        let start = u64::from(n) * 480;
        let run = Run {
            playing: true,
            beats: 0.0,
            seconds: seconds + start as f64 / 48_000.0,
            bpm: 120.0,
            frames: 480,
            rate: 48_000,
        };
        leader.block(&run, FrameRate::Ebu25, 0.0, |offset, bytes| {
            let frame = start + u64::from(offset);
            out.push(((frame as f64 / 48_000.0 * 1e6 / speed).round() as u64, bytes));
        });
    }
    out
}

#[test]
fn mtc_led_is_followed_to_its_frame_and_locked() {
    let mut follower = MtcFollower::new();
    let sent = mtc(3_600.0, 100, 1.0);
    // 25 fps: 100 quarter frames a second; 100 blocks of 10 ms is a second.
    assert_eq!(sent.len(), 100);
    for (at, bytes) in &sent {
        follower.message(*at, &bytes[..2]);
    }
    let now = sent.last().unwrap().0;
    let heard = follower.heard(now);
    assert_eq!(heard.lock, Lock::Locked);
    // The position carries on from the last whole frame decoded: within
    // a frame of where the leader is.
    assert!((heard.position.unwrap() - (3_600.0 + now as f64 / 1e6)).abs() <= 1.0 / 25.0, "{heard:?}");
    assert!((heard.rate.unwrap() - 1.0).abs() < 1e-3);
}

/// Quarter frames of 25 fps timecode from frame `from` for `frames`
/// frames, as (µs, bytes), starting at `at_us`.
fn quarters(from: u64, frames: u64, at_us: u64) -> Vec<(u64, [u8; 3])> {
    mtc(from as f64 / 25.0, (frames * 4) as u32, 1.0).into_iter().map(|(at, bytes)| (at_us + at, bytes)).collect::<Vec<_>>()
}

#[test]
fn an_mtc_dropout_is_ridden_a_stop_with_a_full_frame_is_at_once_and_one_without_at_the_lost_time() {
    let mut follower = MtcFollower::new();
    // 40 ms blocks of quarter frames: a second of 01:00:00:00 on.
    let sent = mtc(3_600.0, 100, 1.0);
    for (at, bytes) in &sent {
        follower.message(*at, &bytes[..2]);
    }
    let last = sent.last().unwrap().0;
    let heard = follower.heard(last + 10_000);
    assert_eq!((heard.lock, heard.playing), (Lock::Locked, true));
    // 200 ms with nothing: riding, carried on.
    let riding = follower.heard(last + 200_000);
    assert_eq!((riding.lock, riding.playing), (Lock::Riding, true));
    assert!((riding.position.unwrap() - heard.position.unwrap() - 0.19).abs() < 0.002, "{riding:?}");
    assert_eq!(follower.heard(last + 49_000).lock, Lock::Locked, "a frame late is nothing");
    assert_eq!(follower.heard(last + 60_000).lock, Lock::Riding, "seen within 100 ms");
    // No full frame: stopped at the lost time, at the last frame heard.
    let lost = follower.heard(last + 260_000);
    assert_eq!((lost.lock, lost.playing), (Lock::Lost, false));
    assert!(lost.position.unwrap() <= heard.position.unwrap());
    // A full frame (a locate while stopped) is a stop at once, there.
    let mut parked = follower.clone();
    parked.message(last + 20_000, &[0xf0, 0x7f, 0x7f, 0x01, 0x01, (1 << 5) | 1, 2, 3, 4, 0xf7]);
    let stopped = parked.heard(last + 20_000);
    assert_eq!((stopped.lock, stopped.playing), (Lock::Locked, false));
    assert!((stopped.position.unwrap() - (3_723.0 + 4.0 / 25.0)).abs() < 1e-9, "01:02:03:04");
    // Quarter frames again: playing from there.
    for (at, bytes) in quarters(3_723 * 25 + 4, 4, last + 100_000) {
        parked.message(at, &bytes[..2]);
    }
    let again = parked.heard(last + 100_000 + 150_000);
    assert!(again.playing, "{again:?}");
}

#[test]
fn mtc_running_fast_against_ours_is_drift() {
    let mut follower = MtcFollower::new();
    for (at, bytes) in mtc(10.0, 400, 1.001) {
        follower.message(at, &bytes[..2]);
    }
    let rate = follower.heard(4_000_000).rate.unwrap();
    assert!((rate - 1.001).abs() < 2e-4, "it runs 0.1% fast: {rate}");
    let quiet = follower.heard(10_000_000);
    assert_eq!(quiet.lock, Lock::Lost, "gone quiet");
}

#[test]
fn timecode_is_spelled_from_seconds() {
    let tc = timecode_at(3_661.52, FrameRate::Ebu25);
    assert_eq!((tc.hours, tc.minutes, tc.seconds, tc.frames), (1, 1, 1, 13));
    let drop = |seconds| {
        let tc = timecode_at(seconds, FrameRate::DropFrame2997);
        (tc.minutes, tc.seconds, tc.frames)
    };
    assert_eq!(drop(60.0), (0, 59, 28), "a real minute is frame 1,798");
    assert_eq!(drop(1_800.0 / FrameRate::DropFrame2997.fps()), (1, 0, 2), "frame 1,800 is 00:01:00;02");
}
