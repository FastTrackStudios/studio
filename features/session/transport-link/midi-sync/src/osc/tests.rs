use transport_link::Lock;

use super::*;

fn at(stamp_ms: f64, beats: f64, playing: bool) -> Transport {
    Transport {
        stamp_ms,
        beats,
        playing,
        bpm: 120.0,
        signature: (4, 4),
    }
}

#[test]
fn a_message_reads_back_as_sent() {
    let sent = Transport {
        stamp_ms: 1_234.5,
        beats: 8_777.25,
        playing: true,
        bpm: 96.5,
        signature: (6, 8),
    };
    assert_eq!(parse(&encode(&sent)), [sent]);
}

#[test]
fn other_addresses_and_short_messages_are_ignored_and_bundles_opened() {
    let one = encode(&at(10.0, 1.0, true));
    let two = encode(&at(20.0, 2.0, false));
    let mut other = encode(&at(30.0, 3.0, true));
    other[1] = b'x';
    let mut bundle = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
    for element in [&one, &other, &two] {
        bundle.extend_from_slice(&(element.len() as u32).to_be_bytes());
        bundle.extend_from_slice(element);
    }
    assert_eq!(parse(&bundle), [at(10.0, 1.0, true), at(20.0, 2.0, false)]);
    assert_eq!(parse(&one[..one.len() - 4]), [], "an argument cut off");
    assert_eq!(parse(b"/studio/follow\0\0,ff\0\0\0\0\0\0\0\0\0"), [], "too few arguments");
}

#[test]
fn doubles_ints_and_no_signature_are_read() {
    let mut bytes = b"/studio/follow\0\0,dhif\0\0\0".to_vec();
    bytes.extend_from_slice(&5.5f64.to_be_bytes());
    bytes.extend_from_slice(&10_000i64.to_be_bytes());
    bytes.extend_from_slice(&1i32.to_be_bytes());
    bytes.extend_from_slice(&140f32.to_be_bytes());
    let read = parse(&bytes);
    assert_eq!(
        read,
        [Transport {
            stamp_ms: 5.5,
            beats: 10_000.0,
            playing: true,
            bpm: 140.0,
            signature: (4, 4)
        }]
    );
}

/// 100 Hz at 120 bpm, the sender's clock 7 s behind ours, each packet
/// delayed 0.3 ms plus up to 20 ms more: where it says is within 0.1 ms of
/// where it is, whatever the packet's own delay, but for the 0.3 ms every
/// packet takes (a one-way delay no clock mapping can see).
#[test]
fn network_jitter_drops_out_by_the_least_delay() {
    let mut follower = OscFollower::new();
    let mut worst: f64 = 0.0;
    for n in 0..400u64 {
        let stamp_ms = n as f64 * 10.0;
        let jitter = ((n * 7_919) % 23) as f64 * 870.0;
        let arrives = 7_000_000 + n * 10_000 + 300 + jitter as u64;
        follower.message(arrives, at(stamp_ms, stamp_ms / 500.0, true));
        let late = follower.heard(arrives).late_us.unwrap();
        assert!((0.0..=20_100.0).contains(&late), "late by its own jitter: {late}");
        let now = arrives + 2_000;
        let truth = (now as f64 - 7_000_000.0) / 1e6 * 2.0;
        if n > 100 {
            worst = worst.max((follower.heard(now).position.unwrap() - truth).abs() * 500.0);
        }
    }
    assert!((worst - 0.3).abs() < 0.1, "off by {worst} ms");
    assert!(follower.heard(7_004_000_000).lock == Lock::Lost);
}

#[test]
fn the_stamp_wraps_and_a_sender_started_again_is_heard_afresh() {
    let mut follower = OscFollower::new();
    let wrap = STAMP_WRAP_MS;
    follower.message(1_000_000, at(wrap - 10.0, 100.0, true));
    follower.message(1_010_000, at(0.0, 100.02, true));
    assert_eq!(
        follower.offset_us(),
        Some(1_000_000.0 - (wrap - 10.0) * 1_000.0),
        "one wrap, the same offset"
    );
    let position = follower.heard(1_020_000).position.unwrap();
    assert!((position - 100.04).abs() < 1e-6, "{position}");
    // Started again: its clock from 0 at a time nothing like the last.
    follower.message(1_030_000, at(30_000.0, 4.0, true));
    assert_eq!(follower.offset_us(), Some(1_030_000.0 - 30_000_000.0));
    assert_eq!(follower.heard(1_030_000).position, Some(4.0));
}

#[test]
fn it_seeks_then_locks_rides_a_dropout_and_holds_when_stopped_or_lost() {
    let mut follower = OscFollower::new();
    assert_eq!(follower.heard(0).lock, Lock::Seeking);
    follower.message(0, at(0.0, 4_100.0, true));
    let heard = follower.heard(0);
    assert_eq!(
        (heard.lock, heard.playing, heard.position, heard.wrapped),
        (Lock::Locked, true, Some(4_100.0), false)
    );
    assert_eq!((heard.quiet_us, heard.late_us), (Some(0), Some(0.0)));
    let riding = follower.heard(100_000);
    assert_eq!(riding.quiet_us, Some(100_000), "since the last message");
    assert_eq!((riding.lock, riding.playing), (Lock::Riding, true));
    assert!((riding.position.unwrap() - 4_100.2).abs() < 1e-9, "carried on at the tempo");
    let lost = follower.heard(300_000);
    assert_eq!((lost.lock, lost.playing, lost.position), (Lock::Lost, false, Some(4_100.0)));
    follower.message(310_000, at(310.0, 4_100.5, false));
    let stopped = follower.heard(320_000);
    assert_eq!(
        (stopped.lock, stopped.playing, stopped.position),
        (Lock::Locked, false, Some(4_100.5)),
        "stopped holds"
    );
}

#[test]
fn commands_read_back_as_sent_and_nothing_else_is_one() {
    for command in [
        Command::Play,
        Command::Stop,
        Command::Seek { beats: 8_777.0 },
        Command::PlayAt { beats: 4_108.25 },
    ] {
        assert_eq!(parse_command(&encode_command(command)), Some(command), "{command:?}");
    }
    assert_eq!(&encode_command(Command::Stop)[..], b"/studio/command\0,s\0\0stop\0\0\0\0");
    assert_eq!(
        parse_command(&encode(&at(1.0, 2.0, true))),
        None,
        "a transport message isn't a command"
    );
    let mut wrong = encode_command(Command::Seek { beats: 1.0 });
    wrong[17] = b's';
    wrong[18] = 0;
    assert_eq!(parse_command(&wrong), None, "a seek without its beats");
}

/// The beats come as 32-bit floats (0.48 ms a step past beat 8,192 at 122
/// bpm): the place is the line at the tempo through the last half second
/// of them, to a few µs, and a jump starts the line again at once.
#[test]
fn the_place_is_the_line_through_the_rounded_beats() {
    let mut follower = OscFollower::new();
    let bpm = 122.0;
    let exact = |ms: f64| 8_800.0 + ms / 60_000.0 * bpm;
    let sent = |ms: f64, beats: f64| Transport {
        stamp_ms: ms,
        beats: f64::from(beats as f32),
        playing: true,
        bpm,
        signature: (4, 4),
    };
    let mut worst: f64 = 0.0;
    for n in 0..200u64 {
        let ms = 1_000.0 + n as f64 * 5.0;
        follower.message((ms * 1_000.0) as u64 + 300, sent(ms, exact(ms)));
        if n >= 100 {
            let heard = follower.heard((ms * 1_000.0) as u64 + 300).position.unwrap();
            worst = worst.max((heard - exact(ms)).abs() * 60.0 / bpm);
        }
    }
    assert!(worst < 0.000_05, "within 50 µs of where it was: {:.1} µs", worst * 1e6);
    // Sought 16 beats on: there at the next message.
    follower.message(2_000_300, sent(2_000.0, exact(2_000.0) + 16.0));
    let heard = follower.heard(2_000_300).position.unwrap();
    assert!((heard - exact(2_000.0) - 16.0).abs() * 60.0 / bpm < 0.000_5, "{heard}");
}

#[test]
fn a_hello_reads_back_as_sent() {
    let hello = encode_hello("192.168.1.128", 9000);
    // As Studio Link's osc.py reads it: the address, ",si", the host, a 32-bit int.
    assert_eq!(&hello[..20], b"/studio/hello\0\0\0,si\0");
    assert_eq!(parse_hello(&hello), Some(("192.168.1.128".to_string(), 9000)));
    assert_eq!(
        parse_hello(&encode_hello("battleship.local", 65_535)),
        Some(("battleship.local".to_string(), 65_535))
    );
    assert_eq!(parse_hello(&encode_hello(" ", 9000)), None, "no host");
    assert_eq!(parse_hello(&encode_hello("battleship", 0)), None, "no port");
    assert_eq!(parse_hello(&encode_ping()), None);
    assert_eq!(parse_hello(&hello[..hello.len() - 2]), None, "cut off");
}

#[test]
fn a_ping_and_its_answer() {
    assert!(is_ping(&encode_ping()));
    assert!(!is_ping(&encode_hello("battleship", 9000)));
    let pong = Pong {
        name: "voyager".into(),
        version: "Live 12.1.5".into(),
        sends_to: Some(("192.168.1.128".into(), 9000)),
        commands: Some(47201),
        quiet: None,
    };
    assert_eq!(parse_pong(&encode_pong(&pong)), Some(pong.clone()));
    let quiet = Pong {
        quiet: Some("Studio Follow is on Main".into()),
        ..pong.clone()
    };
    assert_eq!(parse_pong(&encode_pong(&quiet)), Some(quiet), "quiet, and why");
    // Studio Link's own bytes (osc.pong("voyager", "Live 12", None, 47201, "Studio Follow is on Main")).
    let mut python = b"/studio/pong\0\0\0\0,sssiis\0voyager\0Live 12\0\0\0\0\0\0\0\0\0".to_vec();
    python.extend_from_slice(&47201_i32.to_be_bytes());
    python.extend_from_slice(b"Studio Follow is on Main\0\0\0\0");
    assert_eq!(parse_pong(&python).and_then(|p| p.quiet), Some("Studio Follow is on Main".into()));
    let fresh = Pong { sends_to: None, ..pong };
    assert_eq!(parse_pong(&encode_pong(&fresh)), Some(fresh), "nowhere yet");
    // Studio Link's own bytes (osc.pong("voyager", "Live 12", None)).
    let python = b"/studio/pong\0\0\0\0,sssi\0\0\0voyager\0Live 12\0\0\0\0\0\0\0\0\0";
    assert_eq!(
        parse_pong(python),
        Some(Pong {
            name: "voyager".into(),
            version: "Live 12".into(),
            sends_to: None,
            commands: None,
            quiet: None
        })
    );
    assert_eq!(parse_pong(&encode_ping()), None);
}
