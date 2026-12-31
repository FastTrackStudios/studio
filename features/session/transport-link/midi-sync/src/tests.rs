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
    assert_eq!(
        (heard.lock, heard.playing, heard.wrapped),
        (Lock::Locked, true, false),
        "a start says where it is exactly"
    );
    assert!((heard.position.unwrap() - 3.0 / 24.0).abs() < 1e-9);
    let (follower, at) = clock(120.0, 24, |_| false);
    let heard = follower.heard(at);
    assert!((heard.rate.unwrap() - 120.0).abs() < 0.01, "{heard:?}");
    assert!((heard.position.unwrap() - 1.0).abs() < 1e-9, "one beat in");
}

/// Ticks delayed and bunched (a busy computer: one 60 % of a tick late,
/// the next on time) are counted once each: the place is the ticks sent.
/// (Counting a late tick's gap as ticks dropped ran a rehearsal 42 beats
/// ahead in 50.) A tick truly lost costs a 24th of a beat.
#[test]
fn late_and_bunched_ticks_are_counted_once_each() {
    let tick = tick_us(120.0);
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xfa]);
    for k in 0..=48u32 {
        let late = if k % 5 == 3 { 0.6 * tick } else { 0.0 };
        follower.message((f64::from(k) * tick + late).round() as u64, &[0xf8]);
    }
    let heard = follower.heard((48.0 * tick).round() as u64);
    assert!((heard.position.unwrap() - 2.0).abs() < 1e-9, "two beats, as sent: {heard:?}");
    assert!((heard.rate.unwrap() - 120.0).abs() < 1.0, "{heard:?}");
    let (lost_one, at) = clock(120.0, 48, |k| k == 30);
    assert!(
        (lost_one.heard(at).position.unwrap() - (2.0 - 1.0 / 24.0)).abs() < 1e-9,
        "a tick lost alone: a 24th behind"
    );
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
    assert!(
        (riding.position.unwrap() - (2.0 + 200_000.0 / tick / 24.0)).abs() < 1e-6,
        "{riding:?}"
    );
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
        follow(
            &lost,
            Some(1.0),
            Ours {
                playing: true,
                seconds: 1.2
            },
            0.01
        ),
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
    assert_eq!(
        follow(
            &heard,
            Some(10.0),
            Ours {
                playing: false,
                seconds: 10.0
            },
            0.01
        ),
        [TransportAction::Play]
    );
    assert_eq!(
        follow(
            &heard,
            Some(10.0),
            Ours {
                playing: true,
                seconds: 9.5
            },
            0.01
        ),
        [TransportAction::Seek { seconds: 10.0 }]
    );
    assert!(
        follow(
            &heard,
            Some(10.0),
            Ours {
                playing: true,
                seconds: 10.005
            },
            0.01
        )
        .is_empty(),
        "within the tolerance"
    );
    // Nowhere to be (between songs, or not known): it stops and holds.
    assert_eq!(
        follow(
            &heard,
            None,
            Ours {
                playing: true,
                seconds: 10.0
            },
            0.01
        ),
        [TransportAction::Stop]
    );
    follower.message(at + 1_000, &[0xfc]);
    let stopped = follower.heard(at + 1_000);
    assert_eq!(
        (stopped.lock, stopped.playing),
        (Lock::Locked, false),
        "a stop is heard, still locked"
    );
    assert_eq!(
        follow(
            &stopped,
            Some(10.0),
            Ours {
                playing: true,
                seconds: 10.0
            },
            0.01
        ),
        [TransportAction::Stop]
    );
    assert!(
        follow(
            &Heard {
                lock: Lock::Seeking,
                ..stopped
            },
            Some(3.0),
            Ours {
                playing: true,
                seconds: 0.0
            },
            0.01
        )
        .is_empty()
    );
}

#[test]
fn a_song_position_and_continue_play_on_from_there() {
    let mut follower = ClockFollower::new();
    follower.message(0, &[0xf2, 16, 0]); // 16 sixteenths: beat 4
    follower.message(10, &[0xfb]);
    let heard = follower.heard(10);
    assert_eq!(
        (heard.position, heard.playing, heard.lock),
        (Some(4.0), true, Lock::Locked),
        "locked at once"
    );
    assert!(heard.wrapped, "a pointer is known modulo 4,096 beats");
}

#[test]
fn the_song_note_is_held_until_its_end_or_the_next() {
    let mut notes = SongNote::default();
    notes.message(&[0x9f, 40, 100], true);
    assert_eq!(notes.held(), Some(40));
    notes.message(&[0x80, 41, 0], true);
    assert_eq!(notes.held(), Some(40), "another note's end isn't this song's");
    notes.message(&[0x90, 41, 1], true);
    assert_eq!(notes.held(), Some(41), "the next song");
    notes.message(&[0x90, 41, 0], true);
    assert_eq!(notes.held(), None, "a note-on of velocity 0 is its end");
    notes.message(&[0x90, 7, 9], true);
    notes.message(&[0xb3, 123, 0], true);
    assert_eq!(notes.held(), None, "all notes off");
    notes.message(&[0x90, 8, 9], true);
    notes.message(&[0x80, 8, 0], false);
    notes.message(&[0xb0, 123, 0], false);
    assert_eq!(
        notes.held(),
        Some(8),
        "stopped, a note-off is the stop silencing it: the song stays"
    );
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
            pace: 1.0,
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
    assert!(
        ticks.iter().enumerate().all(|(k, frame)| *frame == k as u64 * 1_000),
        "{:?}",
        &ticks[..5]
    );
}

#[test]
fn playing_from_elsewhere_sends_a_pointer_and_continue_and_a_locate_stops_first() {
    let out = led(120.0, 4.0, 1);
    assert_eq!(&out[..2], [(0, [0xf2, 16, 0]), (0, [0xfb, 0, 0])]);
    let mut leader = ClockLeader::new();
    let run = |beats: f64| Run {
        playing: true,
        beats,
        seconds: 0.0,
        bpm: 120.0,
        pace: 1.0,
        frames: 512,
        rate: 48_000,
    };
    leader.block(&run(0.0), |_, _| {});
    let mut sent = Vec::new();
    leader.block(&run(8.0), |offset, bytes| sent.push((offset, bytes)));
    assert_eq!(
        &sent[..3],
        [(0, [0xfc, 0, 0]), (0, [0xf2, 32, 0]), (0, [0xfb, 0, 0])],
        "a locate while playing"
    );
    let mut stopped = Vec::new();
    leader.block(
        &Run {
            playing: false,
            ..run(8.1)
        },
        |offset, bytes| stopped.push((offset, bytes)),
    );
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
    assert!(
        (heard.position.unwrap() - led_beats).abs() <= LOCATE_BEYOND_BEATS,
        "within a tick: {heard:?} vs {led_beats}"
    );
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
            pace: 1.0,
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
    assert!(
        (heard.position.unwrap() - (3_600.0 + now as f64 / 1e6)).abs() <= 1.0 / 25.0,
        "{heard:?}"
    );
    assert!((heard.rate.unwrap() - 1.0).abs() < 1e-3);
}

/// Quarter frames of 25 fps timecode from frame `from` for `frames`
/// frames, as (µs, bytes), starting at `at_us`.
fn quarters(from: u64, frames: u64, at_us: u64) -> Vec<(u64, [u8; 3])> {
    mtc(from as f64 / 25.0, (frames * 4) as u32, 1.0)
        .into_iter()
        .map(|(at, bytes)| (at_us + at, bytes))
        .collect::<Vec<_>>()
}

/// Lost for ten seconds while the sender played on: its ticks heard again
/// are ten seconds further, not where they stopped.
#[test]
fn a_clock_heard_again_after_it_was_lost_is_where_the_sender_got_to() {
    let (mut follower, at) = clock(120.0, 48, |_| false);
    let tick = tick_us(120.0);
    let gone = (10_000_000.0 / tick).round() as u64;
    // Something else of the cable's first: no clock, and no tick counted.
    follower.message(at + 9_990_000, &[0xfe]);
    for k in gone..gone + 48 {
        follower.message(at + (k as f64 * tick) as u64, &[0xf8]);
    }
    let now = at + ((gone + 47) as f64 * tick) as u64;
    let heard = follower.heard(now);
    assert_eq!((heard.lock, heard.playing), (Lock::Locked, true));
    let sent = 2.0 + (gone + 47) as f64 / 24.0;
    assert!((heard.position.unwrap() - sent).abs() < 1.5 / 24.0, "{heard:?}, sent {sent}");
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
    assert!(
        (riding.position.unwrap() - heard.position.unwrap() - 0.19).abs() < 0.002,
        "{riding:?}"
    );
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
    assert_eq!(
        drop(1_800.0 / FrameRate::DropFrame2997.fps()),
        (1, 0, 2),
        "frame 1,800 is 00:01:00;02"
    );
}

/// Two songs either side of beat 4,096 (as the recital's Not Too Much
/// Longer and Fire are), 116 bpm then 95, each with its note.
fn across_the_pointer() -> transport_link::Arrangement {
    use transport_link::{Arrangement, OutsideSong, TempoPoint};
    let song = |entry, start_beats, end_beats, note| OutsideSong {
        entry,
        title: format!("{entry}"),
        start_beats,
        end_beats,
        session_start: start_beats * 0.5,
        note: Some(note),
    };
    let at_4200 = 4_200.0 * 60.0 / 116.0;
    Arrangement {
        tempo: vec![
            TempoPoint {
                beats: 0.0,
                seconds: 0.0,
                bpm: 116.0,
            },
            TempoPoint {
                beats: 4_200.0,
                seconds: at_4200,
                bpm: 95.0,
            },
        ],
        songs: vec![song(18, 3_762.0, 4_270.0, 70), song(17, 4_282.0, 4_694.0, 71)],
        ..Arrangement::default()
    }
}

/// The rehearsal's clock, followed: from inside a song before beat 4,096,
/// across it (the pointer's reach), through the gap (between) and into the
/// next song (its note), the place is always the song and the place the
/// table says, within a tick.
#[test]
fn a_rehearsal_clock_is_followed_across_the_pointer_s_reach() {
    let table = across_the_pointer();
    let stream = rehearsal::clock(&table, 4_000.0, 4_300.0);
    let mut follower = ClockFollower::new();
    let (mut songs, mut between) = (std::collections::BTreeSet::new(), 0);
    let start = table.seconds_at(4_000.0);
    for (at, bytes) in &stream {
        follower.message(*at, bytes);
        let heard = follower.heard(*at);
        if !heard.playing || bytes[0] != 0xf8 {
            continue;
        }
        let beats = table.beats_at(start + *at as f64 / 1e6);
        let place = table.place_beats(heard.position.unwrap(), heard.note, heard.wrapped);
        match place {
            transport_link::Place::Song { entry, seconds } => {
                let song = table.songs.iter().find(|s| s.entry == entry).unwrap();
                assert!(
                    beats >= song.start_beats - 1e-5 && beats < song.end_beats + 1e-5,
                    "beat {beats}: song {entry}"
                );
                let want = song.session_start + table.seconds_at(beats) - table.seconds_at(song.start_beats);
                assert!((seconds - want).abs() < 0.03, "beat {beats}: {seconds} vs {want}");
                songs.insert(entry);
            }
            transport_link::Place::Between => {
                assert!((4_270.0 - 1e-5..4_282.0).contains(&beats), "between only in the gap: beat {beats}");
                between += 1;
            }
            transport_link::Place::Unknown { why } => panic!("beat {beats}: {why:?}"),
        }
    }
    assert_eq!(songs.into_iter().collect::<Vec<_>>(), [17, 18]);
    assert!(between > 0, "the gap is between songs");
    let last = stream.last().unwrap().0;
    assert!(!follower.heard(last).playing, "the stop");
}

/// The rehearsal's timecode: an hour on, at 25 fps; what it says is the
/// arrangement's seconds again, and the full frame at the end stops it.
#[test]
fn a_rehearsal_timecode_is_followed_and_stops() {
    let stream = rehearsal::timecode(2_000.0, 2_002.0, FrameRate::Ebu25, 3_600.0);
    let mut follower = MtcFollower::new();
    for (at, bytes) in &stream[..stream.len() - 1] {
        follower.message(*at, bytes);
    }
    let (at, _) = stream[stream.len() - 2];
    let heard = follower.heard(at);
    assert!(heard.playing);
    assert!(
        (heard.position.unwrap() - 3_600.0 - (2_000.0 + at as f64 / 1e6)).abs() < 0.1,
        "{heard:?}"
    );
    let (end, full) = stream.last().unwrap();
    follower.message(*end, full);
    assert!(!follower.heard(*end).playing);
}

/// Following OSC by rate (old Studio's daw-sync, retuned): a small gap is
/// pulled in by a play rate within the steady ±0.1 %, never a seek; a gap
/// past 0.15 ms briefly faster (at most ±3 %); a gap past 50 ms
/// is a seek; a jump of the source is followed at once.
#[test]
fn a_small_gap_is_pulled_in_by_rate_and_only_a_large_one_seeks() {
    let heard = crate::Heard {
        lock: Lock::Locked,
        playing: true,
        position: Some(0.0),
        rate: Some(120.0),
        wrapped: false,
        note: None,
        quiet_us: Some(0),
        late_us: None,
    };
    let mut by_rate = crate::ByRate::default();
    let mut rates = vec![];
    // Studio 0.1 ms ahead, ticked every 4 ms for 2 s.
    for tick in 0..500u64 {
        let ours = crate::Ours {
            playing: true,
            seconds: 10.000_1,
        };
        for action in by_rate.follow(&heard, Some(10.0), ours, (tick * 4_000) as f64) {
            match action {
                TransportAction::SetPlayRate { rate } => rates.push(rate),
                other => panic!("only a rate, not {other:?}"),
            }
        }
    }
    let slowest = rates.iter().copied().fold(1.0, f64::min);
    assert!((0.999..1.0).contains(&slowest), "slowed, within 0.1 %: {slowest}");
    assert!(rates.len() <= 41, "sent at most every 50 ms: {}", rates.len());
    assert_eq!(by_rate.seeks(), 0);
    // 5 ms behind: pulled in faster than held, never past ±3 %, the gap
    // closing as the rate runs (ticked every 4 ms for 300 ms).
    let mut pulled = crate::ByRate::default();
    let (mut gap, mut fastest, mut rate) = (-0.005, 1.0f64, 1.0);
    for tick in 0..75u64 {
        for action in pulled.follow(
            &heard,
            Some(10.0),
            crate::Ours {
                playing: true,
                seconds: 10.0 + gap,
            },
            (tick * 4_000) as f64,
        ) {
            match action {
                TransportAction::SetPlayRate { rate: to } => rate = to,
                other => panic!("only a rate, not {other:?}"),
            }
        }
        fastest = fastest.max(rate);
        gap += 0.004 * (rate - 1.0);
    }
    assert!(fastest > 1.001 && fastest <= 1.03, "pulled in faster, within 3 %: {fastest}");
    assert!(gap.abs() < 0.000_25, "inside 0.25 ms within 300 ms: {:.3} ms", gap * 1e3);
    assert_eq!(pulled.seeks(), 0);
    // A jump of the source (a second away): at once.
    let jumped = by_rate.follow(
        &heard,
        Some(11.0),
        crate::Ours {
            playing: true,
            seconds: 10.0,
        },
        2_000_000.0,
    );
    assert_eq!(jumped, [TransportAction::Seek { seconds: 11.0 }]);
    // 80 ms off: a seek, at the first tick that reads it.
    let actions = by_rate.follow(
        &heard,
        Some(20.0),
        crate::Ours {
            playing: true,
            seconds: 20.08,
        },
        2_004_000.0,
    );
    assert_eq!(actions, [TransportAction::Seek { seconds: 20.0 }]);
    assert_eq!(by_rate.seeks(), 2);
}

/// From between two sixteenths (REAPER's cursor, a section off the grid):
/// the pointer names the next, and the clock goes on as the song reaches it.
#[test]
fn a_clock_led_from_between_sixteenths_is_on_the_beat() {
    let from = 31.9;
    let out = led(123.0, from, 40);
    assert_eq!(out[0], (0, [0xf2, 0, 1]), "sixteenth 128: beat 32");
    let beat_32 = ((32.0 - from) * 60.0 / 123.0 * 48_000.0).round() as u64;
    assert_eq!(out[1..3], [(beat_32, [0xfb, 0, 0]), (beat_32, [0xf8, 0, 0])]);
    assert!(
        led(120.0, 4.0 - 0.4 * 120.0 / 60.0 / 48_000.0, 1)[1] == (0, [0xfb, 0, 0]),
        "a sample off is on it"
    );
}

#[test]
fn a_tempo_change_and_a_slower_play_speed_keep_the_clock_going() {
    // Half speed, a tempo that steps: each block starts on the beat the last
    // ended on, and nothing but ticks goes out.
    let mut leader = ClockLeader::new();
    let mut beats = 0.0;
    let mut sent = Vec::new();
    for n in 0..400 {
        let run = Run {
            playing: true,
            beats,
            seconds: 0.0,
            bpm: if n < 200 { 120.0 } else { 90.0 },
            pace: 0.5,
            frames: 480,
            rate: 48_000,
        };
        leader.block(&run, |_, bytes| sent.push(bytes[0]));
        beats += 480.0 / 48_000.0 * run.pace * run.bpm / 60.0;
    }
    assert_eq!(sent.remove(0), 0xfa);
    assert!(sent.iter().all(|status| *status == 0xf8), "{sent:x?}");
    // Two seconds at 60 a minute, two at 45: 3.5 beats.
    assert_eq!(sent.len(), 84);
}

/// Parked ten seconds, then played: the pause was no part of it running.
#[test]
fn timecode_started_after_a_pause_plays_from_there_not_the_pause_on() {
    let mut follower = MtcFollower::new();
    follower.message(0, &[0xf0, 0x7f, 0x7f, 0x01, 0x01, 1 << 5, 0, 5, 0, 0xf7]);
    let parked = follower.heard(1_000).position.unwrap();
    for (at, bytes) in quarters((parked * 25.0).round() as u64, 8, 10_000_000) {
        follower.message(at, &bytes[..2]);
        let heard = follower.heard(at);
        if heard.playing {
            let sent = parked + (at - 10_000_000) as f64 / 1e6;
            assert!((heard.position.unwrap() - sent).abs() < 0.1, "{heard:?}, sent {sent}");
        }
    }
    assert!(follower.heard(10_320_000).playing);
}

/// Timecode rolling five seconds ahead of the song: it waits at its start.
#[test]
fn timecode_ahead_of_the_song_s_start_is_waited_for_there() {
    let rolling = Heard {
        lock: Lock::Locked,
        playing: true,
        position: Some(-5.0),
        rate: Some(1.0),
        wrapped: false,
        note: None,
        quiet_us: Some(0),
        late_us: None,
    };
    let ours = |playing, seconds| Ours { playing, seconds };
    let follow = |to, ours| follow(&rolling, Some(to), ours, 0.04);
    assert_eq!(follow(-5.0, ours(false, 0.0)), vec![]);
    assert_eq!(
        follow(-5.0, ours(true, 30.0)),
        vec![TransportAction::Stop, TransportAction::Seek { seconds: 0.0 }]
    );
    assert_eq!(follow(0.01, ours(false, 0.0)), vec![TransportAction::Play]);
    // Playing already, a hair ahead of it: no stop.
    assert_eq!(follow(-0.01, ours(true, 0.0)), vec![]);
}

/// A set as the graph plays it: a song handing over to a faster one and to a
/// slower on its last frame, a jump back and one on, each from a bar line in
/// the middle of a block. The gear hears one even clock: each tick as long
/// after the last as a tick of what's playing is, none twice and none late,
/// and one word to go on at each landing.
#[test]
fn the_clock_stays_even_over_a_sets_landings() {
    // Each stretch: its tempo, where it starts and ends, in beats.
    let set = [
        (92.0, 0.0, 16.0),
        (171.0, 0.0, 24.0),
        (171.0, 8.0, 32.0),
        (171.0, 64.0, 72.0),
        (63.5, 0.0, 8.0),
        (120.0, 0.0, 4.0),
    ];
    let mut leader = ClockLeader::new();
    let mut sent: Vec<(u64, [u8; 3])> = Vec::new();
    let mut landings = vec![0_u64];
    let mut now = 0_u64;
    for (bpm, from, to) in set {
        let lasts = ((to - from) * 60.0 / bpm * 48_000.0_f64).round() as u64;
        let start = now;
        while now < start + lasts {
            // To the end of the block, or of the stretch.
            let frames = (512 - now % 512).min(start + lasts - now);
            let run = Run {
                playing: true,
                beats: from + (now - start) as f64 / 48_000.0 * bpm / 60.0,
                seconds: 0.0,
                bpm,
                pace: 1.0,
                frames: frames as u32,
                rate: 48_000,
            };
            leader.block(&run, |offset, bytes| sent.push((now + u64::from(offset), bytes)));
            now += frames;
        }
        landings.push(now);
    }
    let tick = |bpm: f64| 60.0 / bpm / 24.0 * 48_000.0;
    let ticks: Vec<u64> = sent.iter().filter(|(_, bytes)| bytes[0] == 0xf8).map(|(at, _)| *at).collect();
    let beats: f64 = set.iter().map(|(_, from, to)| to - from).sum();
    assert_eq!(ticks.len() as f64, beats * 24.0, "every tick, once");
    for pair in ticks.windows(2) {
        let playing = landings.iter().filter(|landing| **landing <= pair[0]).count() - 1;
        let gap = (pair[1] - pair[0]) as f64;
        assert!((gap - tick(set[playing].0)).abs() <= 2.0, "{gap} frames at {}", pair[0]);
    }
    let goes: Vec<u64> = sent
        .iter()
        .filter(|(_, bytes)| matches!(bytes[0], 0xfa | 0xfb))
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(goes, landings[..set.len()], "told to go on where each lands");
}
