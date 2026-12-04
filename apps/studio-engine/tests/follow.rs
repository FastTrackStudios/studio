//! Following an outside player end to end (#1158): a generated MIDI
//! stream (clock with Song Position Pointer and the song note, or MIDI
//! Time Code with its full-frame sysex) sent through one of the computer's
//! virtual MIDI ports (ALSA, CoreMIDI) into the engine, `link_tick` run as
//! the control loop runs it, and the transport, the follow state and the
//! lights read back. The MIDI ports' clock is a manual one, so every
//! message's stamp is the test's.
#![cfg(unix)]

mod follow_support;

use std::sync::Arc;

use actions::{Action, Refusal, Request};
use midi_device::{Direction, MidiDevice as _};
use midi_ports::{Clock, MidiPorts};
use midir::{MidiOutputConnection, os::unix::VirtualOutput};
use project::Project as _;
use serde_json::{Value, json};
use studio_engine::{Config, Engine, Output};
use transport::Transport as _;
use transport_link::{Arrangement, Lock, NotKnown, OutsideSong, Place, TempoPoint};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request { by: session::Author::LOCAL, action })
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}: not within two seconds");
        std::thread::yield_now();
    }
}

/// An engine with the lit song, following `source` on a virtual port of
/// its own, and the sender into it.
struct Rig {
    engine: Engine,
    ports: Arc<MidiPorts>,
    clock: Clock,
    sender: MidiOutputConnection,
}

impl Rig {
    fn new(kind: &str, what: &str) -> Rig {
        let clock = Clock::manual(0);
        let engine = studio_engine::start(Config { output: Output::Offline, block_frames: 480, ..Config::default() }).expect("offline");
        engine.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
        let ports = Arc::new(MidiPorts::new("studio follow tests", clock.clone()).unwrap());
        engine.open_midi(ports.clone());
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("studio-follow-{}-{n} {what}", std::process::id());
        let sender = midir::MidiOutput::new("studio follow sender").unwrap().create_virtual(&name).unwrap();
        until("the port is listed", || ports.state().ports.iter().any(|p| p.name == name && p.direction == Direction::Input));
        let id = ports.state().ports.into_iter().find(|p| p.name == name && p.direction == Direction::Input).unwrap().id.0;
        run(&engine, "transport_link.follow_clock", json!({"source": {"kind": kind, "port": id}})).unwrap();
        Rig { engine, ports, clock, sender }
    }

    /// `bytes` arriving at `at_us`.
    fn send(&mut self, at_us: u64, bytes: &[u8]) {
        let before = self.ports.listened();
        self.clock.set(at_us);
        self.sender.send(bytes).unwrap();
        until("heard", || self.ports.listened() > before);
    }

    fn tick(&self, now_us: u64) -> transport_link::Following {
        self.engine.link_tick(now_us);
        self.engine.following()
    }

    fn playing(&self) -> bool {
        self.engine.transport.sent().playing
    }

    /// Where the playhead is going: a locate while playing lands on the
    /// next block (declicked), and nothing renders between ticks here.
    fn at(&self) -> f64 {
        let state = self.engine.transport.sent();
        let now = self.engine.transport.now();
        match state.locating.filter(|locate| now < locate.at) {
            Some(locate) => state.rate.seconds(time::Samples(locate.to.0 - (locate.at - now) as i64)).0,
            None => state.rate.seconds(state.position_at(now)).0,
        }
    }

    /// Render `frames`, the audio rendered back.
    fn render(&self, frames: u64) -> Vec<f32> {
        let mut samples = Vec::new();
        self.engine.render_into(frames, &mut samples).unwrap();
        samples
    }
}

// ── MIDI clock, pointer and the song note ────────────────────────────────

/// 120 bpm for 100 beats, then 60. Song 1 at beats 0 to 40 of the
/// session's start; song 2 far past where a pointer reaches (4,100 to
/// 4,140), the same session from 0 (a show kept as one session, its songs
/// each from the top here for the test).
fn arrangement(notes: bool) -> Arrangement {
    Arrangement {
        tempo: vec![
            TempoPoint { beats: 0.0, seconds: 0.0, bpm: 120.0 },
            TempoPoint { beats: 100.0, seconds: 50.0, bpm: 60.0 },
        ],
        songs: vec![
            OutsideSong { entry: 1, title: "One".into(), start_beats: 0.0, end_beats: 40.0, session_start: 0.0, note: notes.then_some(60) },
            OutsideSong { entry: 2, title: "Two".into(), start_beats: 4_100.0, end_beats: 4_140.0, session_start: 0.0, note: notes.then_some(61) },
        ],
    }
}

/// A Song Position Pointer at `beats` (sixteenths, 14 bits: what's sent
/// past 4,096 beats isn't known, so it's sent wrapped here).
fn pointer(beats: f64) -> [u8; 3] {
    let sixteenths = ((beats * 4.0) as u32 % 16_384) as u16;
    [0xf2, (sixteenths & 0x7f) as u8, (sixteenths >> 7) as u8]
}

/// Ticks `from` (counted from the continue) to `to` at `bpm`, from `at_us`.
fn ticks(rig: &mut Rig, bpm: f64, from: u32, to: u32, at_us: u64) -> u64 {
    let tick = 60_000_000.0 / (bpm * 24.0);
    let mut last = at_us;
    for k in from..=to {
        last = at_us + (f64::from(k) * tick).round() as u64;
        rig.send(last, &[0xf8]);
    }
    last
}

/// Past where a pointer reaches, the held note says which song: a jump
/// into the middle of song 2 (its note chased, a wrapped pointer and a
/// continue) is followed at once to its place through the tempo map, and
/// the lights there are the frames of the same place played from the
/// arrangement; the audio is silent while following.
#[test]
fn clock_a_pointer_and_the_song_note_place_a_jump_past_the_pointer_s_reach() {
    let mut rig = Rig::new("midi_clock", "clock");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": arrangement(true)})).unwrap();
    // Beat 4,104 is 4 beats into song 2: at 60 bpm, 4 s into its session.
    rig.send(0, &[0x90, 61, 100]);
    rig.send(10, &pointer(4_104.0));
    rig.send(20, &[0xfb]);
    let following = rig.tick(20);
    assert_eq!(following.lock, Some(Lock::Locked), "locked at once on a pointer and continue");
    assert_eq!(following.place, Some(Place::Song { entry: 2, seconds: 4.0 }), "{following:?}");
    assert!(rig.playing(), "the continue is followed");
    assert!((rig.at() - 4.0).abs() < 1e-6, "located to 4 s: {}", rig.at());
    // A tenth of a second of clock (60 bpm: a tick every 41.7 ms).
    let last = ticks(&mut rig, 60.0, 0, 2, 20);
    rig.tick(last);
    // The downbeat and two ticks: 2/24 of a beat on, at 60 bpm.
    assert!((rig.at() - (4.0 + 2.0 / 24.0)).abs() < 1e-6, "two ticks on: {}", rig.at());

    // The same place played from the arrangement, by hand.
    let by_hand = studio_engine::start(Config { output: Output::Offline, block_frames: 480, ..Config::default() }).unwrap();
    by_hand.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
    run(&by_hand, "transport.set_metronome", json!({"on": false})).unwrap();
    run(&by_hand, "transport.seek", json!({"seconds": rig.at()})).unwrap();
    run(&by_hand, "transport.play", json!({})).unwrap();
    let mut heard = Vec::new();
    by_hand.render_into(9_600, &mut heard).unwrap();
    let followed = rig.render(9_600);
    assert!(followed.iter().all(|s| *s == 0.0), "following, the audio is silent (the metronome too)");
    let lights = |engine: &Engine| engine.lights().expect("lit").universe(1).expect("universe 1").to_vec();
    assert_eq!(lights(&rig.engine), lights(&by_hand), "the frames followed are the frames played from the arrangement");
    assert!(lights(&rig.engine).iter().any(|level| *level > 0), "something is lit at 4 s");

    // A stop is followed at once (the next tick), and held there.
    rig.send(last + 1_000, &[0xfc]);
    rig.tick(last + 1_000);
    assert!(!rig.playing(), "stopped within a tick of the stop");
    let held = rig.at();
    assert!(held > 4.08, "stopped where the clock stopped, not back where play started (the device's stop behaviour): {held}");
}

/// Played along with the clock for a second (rendered as it goes, so the
/// playhead agrees with the clock and nothing is located), a stop stops
/// where the clock stopped: the device's stop behaviour (back to where
/// play started, by default) is a person's, not the outside player's.
#[test]
fn a_followed_stop_stops_in_place() {
    let mut rig = Rig::new("midi_clock", "clock");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": arrangement(true)})).unwrap();
    rig.send(0, &[0x90, 61, 100]);
    rig.send(10, &pointer(4_104.0));
    rig.send(20, &[0xfb]);
    rig.tick(20);
    assert!(rig.playing());
    // 60 bpm: a tick every 41,667 µs, 2,000 frames at 48 kHz.
    let mut at = 20;
    for k in 0..=24u64 {
        at = 20 + k * 1_000_000 / 24;
        rig.send(at, &[0xf8]);
        rig.tick(at);
        if k < 24 {
            rig.render(2_000);
        }
    }
    let before = rig.at();
    assert!((before - 5.0).abs() < 1e-6, "a beat on, played along to the tick: {before}");
    rig.send(at + 1_000, &[0xfc]);
    rig.tick(at + 1_000);
    assert!(!rig.playing());
    assert!((rig.at() - before).abs() < 1e-6, "stopped in place, not back at 4 s: {}", rig.at());
}

/// The same jump with no note track: the pointer could be beat 8 (song 1)
/// or beat 4,104 (song 2), so the place isn't known and the transport
/// holds, stopped, rather than landing 4,096 beats early. The note and the
/// pointer disagreeing is not known either.
#[test]
fn clock_past_the_pointer_without_a_note_or_against_it_holds() {
    let mut rig = Rig::new("midi_clock", "clock");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": arrangement(false)})).unwrap();
    rig.send(10, &pointer(4_104.0));
    rig.send(20, &[0xfb]);
    let following = rig.tick(20);
    assert_eq!(following.place, Some(Place::Unknown { why: NotKnown::PastThePointer }));
    assert!(!rig.playing(), "held");

    let mut rig = Rig::new("midi_clock", "clock");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": arrangement(true)})).unwrap();
    rig.send(0, &[0x90, 60, 100]);
    rig.send(10, &pointer(4_120.0));
    rig.send(20, &[0xfb]);
    // 4,120 wraps to 24: beat 24 (song 1's) or 4,120 (song 2's). Song 1's
    // note: its beat 24, 12 s.
    assert_eq!(rig.tick(20).place, Some(Place::Song { entry: 1, seconds: 12.0 }));
    rig.send(30, &[0x90, 61, 100]);
    assert_eq!(rig.tick(30).place, Some(Place::Song { entry: 2, seconds: 20.0 }), "song 2's note: its beat 4,120, 20 s in");
    rig.send(40, &[0xfc]);
    rig.send(50, &pointer(4_150.0));
    rig.send(60, &[0xfb]);
    assert_eq!(
        rig.tick(60).place,
        Some(Place::Unknown { why: NotKnown::NoteAndPositionDisagree { note: 61 } }),
        "song 2's note at beat 54 or 4,150: song 2 is neither"
    );
    assert!(!rig.playing(), "held");
}

/// From a start, the beats are exact; a 200 ms dropout of ticks is ridden
/// (still playing), and quiet past the lost time stops where the last tick
/// was. Between songs (no note held, outside every song) it holds.
#[test]
fn clock_rides_a_dropout_and_stops_when_lost() {
    let mut rig = Rig::new("midi_clock", "clock");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": arrangement(true)})).unwrap();
    rig.send(0, &[0x90, 60, 100]);
    rig.send(0, &[0xfa]);
    let last = ticks(&mut rig, 120.0, 0, 24, 0);
    assert_eq!(rig.tick(last).place, Some(Place::Song { entry: 1, seconds: 0.5 }), "a beat in");
    assert!(rig.playing());
    let riding = rig.tick(last + 200_000);
    assert_eq!(riding.lock, Some(Lock::Riding));
    assert!(rig.playing(), "a 200 ms dropout is ridden");
    let lost = rig.tick(last + 260_000);
    assert_eq!((lost.lock, lost.playing), (Some(Lock::Lost), false));
    assert!(!rig.playing(), "lost: stopped");
    assert!((rig.at() - 0.5).abs() < 1e-6, "where the last tick was: {}", rig.at());
    // Song 1's note ends (its last bar): between songs.
    rig.send(last + 300_000, &[0x80, 60, 0]);
    rig.send(last + 300_000, &pointer(50.0));
    rig.send(last + 300_010, &[0xfb]);
    assert_eq!(rig.tick(last + 300_010).place, Some(Place::Between));
    assert!(!rig.playing(), "between songs: held");
}

// ── MIDI Time Code ───────────────────────────────────────────────────────

/// The eight quarter frames that spell frame `count` (sent over it and the
/// next), each with the quarter it goes on.
fn quarter_frames(count: u64, rate: transport_link::FrameRate) -> Vec<(u64, [u8; 2])> {
    // The middle of the frame, so it's that frame whatever the rounding.
    let tc = midi_sync::timecode_at((count as f64 + 0.5) / rate.fps(), rate);
    let hh = tc.hours | (rate.code() << 5);
    let bytes = [tc.frames, tc.seconds, tc.minutes, hh];
    (0..8u8)
        .map(|piece| {
            let byte = bytes[usize::from(piece / 2)];
            let nibble = if piece % 2 == 0 { byte & 0x0f } else { byte >> 4 };
            (count * 4 + u64::from(piece), [0xf1, (piece << 4) | nibble])
        })
        .collect()
}

/// Timecode from frame `from` for `frames` frames (even both), sent from
/// `at_us`, each quarter frame on its time; when the last was sent.
fn timecode(rig: &mut Rig, rate: transport_link::FrameRate, from: u64, frames: u64, at_us: u64) -> u64 {
    let quarter_us = 1e6 / (rate.fps() * 4.0);
    let mut last = at_us;
    for count in (from..from + frames).step_by(2) {
        for (quarter, bytes) in quarter_frames(count, rate) {
            last = at_us + ((quarter - from * 4) as f64 * quarter_us).round() as u64;
            rig.send(last, &bytes);
        }
    }
    last
}

/// Inbound sysex reaches `link_tick`: a full-frame message alone parks the
/// follower at its frame, and the transport is located there, stopped.
#[test]
fn a_full_frame_sysex_through_a_port_locates_the_transport() {
    let mut rig = Rig::new("mtc", "mtc");
    run(&rig.engine, "transport_link.set_clock_offset", json!({"seconds": -3_600.0})).unwrap();
    // 01:00:02:10 at 25 fps.
    rig.send(0, &[0xf0, 0x7f, 0x7f, 0x01, 0x01, (1 << 5) | 1, 0, 2, 10, 0xf7]);
    let following = rig.tick(0);
    assert_eq!((following.lock, following.playing), (Some(Lock::Locked), false), "{following:?}");
    assert!((following.position.unwrap() - 3_602.4).abs() < 1e-9, "the frame: {following:?}");
    assert!((rig.at() - 2.4).abs() < 1e-6, "located to 2.4 s of the song: {}", rig.at());
    assert!(!rig.playing());
}

/// Quarter frames lock within a second and play from their frame; a jump
/// (a new run of frames elsewhere) relocates; a 200 ms dropout is ridden;
/// a full frame after them is a stop at once; and with none, the stop is
/// riding within 100 ms and stopped at the lost time where the frames
/// ended. 29.97 drop-frame, ten minutes in, counted right.
#[test]
fn mtc_locks_locates_rides_and_stops() {
    use transport_link::FrameRate;
    let mut rig = Rig::new("mtc", "mtc");
    let rate = FrameRate::DropFrame2997;
    run(&rig.engine, "transport_link.set_frame_rate", json!({"rate": "drop_frame2997"})).unwrap();
    // Ten minutes and a second in: frame 17,982 + 30.
    let from = 17_982 + 30;
    let last = timecode(&mut rig, rate, from, 20, 0);
    let following = rig.tick(last);
    assert!(last < 1_000_000, "within a second");
    assert_eq!((following.lock, following.playing), (Some(Lock::Locked), true), "{following:?}");
    let want = (from + 2) as f64 / rate.fps() + (last as f64 / 1e6 - 2.0 / rate.fps());
    assert!(rig.playing());
    assert!((rig.at() - want).abs() < 2.0 / rate.fps(), "{} vs {want}", rig.at());
    assert!((rig.at() - 601.0).abs() < 1.0, "ten minutes in, drop-frame counted: {}", rig.at());

    // A jump to 00:20:00;00 (frame 35,964): relocated.
    let jump = 35_964;
    let at = last + 40_000;
    let last = timecode(&mut rig, rate, jump, 8, at);
    rig.tick(last);
    assert!((rig.at() - 1_200.0).abs() < 0.3, "relocated: {}", rig.at());

    // 200 ms with nothing: ridden.
    let riding = rig.tick(last + 200_000);
    assert_eq!(riding.lock, Some(Lock::Riding));
    assert!(rig.playing(), "a 200 ms dropout is ridden");
    let seen = rig.tick(last + 90_000);
    assert_eq!(seen.lock, Some(Lock::Riding), "a stop with no full frame is seen within 100 ms");
    let lost = rig.tick(last + 260_000);
    assert_eq!((lost.lock, lost.playing), (Some(Lock::Lost), false));
    assert!(!rig.playing(), "stopped at the lost time");

    // Playing again, then a full frame: stopped at once, there.
    let again = last + 400_000;
    let last = timecode(&mut rig, rate, jump + 40, 8, again);
    rig.tick(last);
    assert!(rig.playing());
    rig.send(last + 5_000, &[0xf0, 0x7f, 0x7f, 0x01, 0x01, 2 << 5, 0, 20, 5, 0xf7]);
    rig.tick(last + 5_000);
    assert!(!rig.playing(), "a full frame is a stop, at once");
}
