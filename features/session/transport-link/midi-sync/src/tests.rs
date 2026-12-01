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
fn midi_clock_locks_within_one_beat_at_its_tempo() {
    let (follower, at) = clock(120.0, 22, |_| false);
    assert_eq!(follower.heard(at).lock, Lock::Seeking, "23 ticks: not yet a beat");
    let (follower, at) = clock(120.0, 24, |_| false);
    let heard = follower.heard(at);
    assert_eq!(heard.lock, Lock::Locked, "a beat of ticks");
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
fn a_clock_gone_quiet_is_lost_and_the_transport_holds() {
    let (follower, at) = clock(120.0, 48, |_| false);
    let lost = follower.heard(at + 251_000);
    assert_eq!(lost.lock, Lock::Lost);
    let ours = Ours { playing: true, position: 3.0, bpm: 120.0 };
    assert!(correction(&lost, ours, LOCATE_BEYOND_BEATS, |beats| beats / 2.0, true).is_empty(), "lost: nothing moves");
    // Heard again: seeking until a beat of ticks has come again.
    let mut again = follower.clone();
    again.message(at + 300_000, &[0xf8]);
    assert_eq!(again.heard(at + 300_000).lock, Lock::Seeking);
}

#[test]
fn following_starts_stops_locates_and_sets_the_tempo() {
    let (mut follower, at) = clock(126.0, 48, |_| false);
    let heard = follower.heard(at);
    let stopped_here = Ours { playing: false, position: 2.0, bpm: 120.0 };
    assert_eq!(
        correction(&heard, stopped_here, LOCATE_BEYOND_BEATS, |beats| beats * 60.0 / 126.0, true),
        [TransportAction::SetTempo { bpm: heard.rate.unwrap() }, TransportAction::Play]
    );
    let behind = Ours { playing: true, position: 1.5, bpm: heard.rate.unwrap() };
    assert_eq!(correction(&heard, behind, LOCATE_BEYOND_BEATS, |beats| beats, true), [TransportAction::Seek { seconds: 2.0 }]);
    follower.message(at + 1_000, &[0xfc]);
    let stopped = follower.heard(at + 1_000);
    assert_eq!((stopped.lock, stopped.playing), (Lock::Locked, false), "a stop is heard, still locked");
    let playing_here = Ours { playing: true, position: 2.0, bpm: heard.rate.unwrap() };
    assert_eq!(correction(&stopped, playing_here, LOCATE_BEYOND_BEATS, |b| b, true), [TransportAction::Stop]);
}

#[test]
fn a_song_position_and_continue_play_on_from_there() {
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xf2, 16, 0]); // 16 sixteenths: beat 4
    follower.message(10, &[0xfb]);
    let heard = follower.heard(10);
    assert_eq!((heard.position, heard.playing), (Some(4.0), true));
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
}
