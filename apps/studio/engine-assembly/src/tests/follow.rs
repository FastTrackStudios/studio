//! Following an outside player end to end (#1158): a generated MIDI
//! stream (clock with Song Position Pointer and the song note, or MIDI
//! Time Code with its full-frame sysex) played into the engine's MIDI ports
//! by a device plugged into a computer made here (`midi_ports::fake`),
//! `link_tick` run as the control loop runs it, and the transport, the
//! follow state and the lights read back. The MIDI ports' clock is a manual
//! one, so every message's stamp is the test's.

use super::follow_support;
use super::studio_parts;

use std::sync::Arc;

use crate::{Config, Engine, Output};
use actions::{Action, Refusal, Request};
use midi_device::{Direction, MidiDevice as _};
use midi_ports::{
    Clock, MidiPorts,
    fake::{Computer, Source},
};
use project::Project as _;
use serde_json::{Value, json};
use transport::Transport as _;
use transport_link::{Arrangement, Lock, NotKnown, OutsideSong, Place, TempoPoint};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// [`until`], for up to a minute (a real-time output, or songs read from disk).
fn until_long(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}: not within a minute");
        std::thread::yield_now();
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}: not within two seconds");
        std::thread::yield_now();
    }
}

/// How many OSC packets `engine`'s listener has heard and stamped.
fn arrived(engine: &Engine) -> u64 {
    engine.link.lock().unwrap().osc_arrived.load(std::sync::atomic::Ordering::Acquire)
}

/// Whether `engine`'s listener has its port.
fn listens(engine: &Engine) -> bool {
    engine.link.lock().unwrap().osc_open.load(std::sync::atomic::Ordering::Acquire)
}

/// Where the playhead is going: a locate while playing lands on the next
/// block (declicked), and nothing renders between ticks here.
fn heading(engine: &Engine) -> f64 {
    let state = engine.transport.sent();
    let now = engine.transport.now();
    match state.locating.filter(|locate| now < locate.at) {
        Some(locate) => state.rate.seconds(time::Samples(locate.to.0 - (locate.at - now) as i64)).0,
        None => state.rate.seconds(state.position_at(now)).0,
    }
}

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("offline")
}

/// An engine with the lit song, following `source` on a MIDI port, and
/// the device that plays into it.
struct Rig {
    engine: Engine,
    ports: Arc<MidiPorts>,
    clock: Clock,
    sender: Source,
}

impl Rig {
    fn new(kind: &str, what: &str) -> Rig {
        let engine = offline();
        engine.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
        Rig::on(engine, kind, what)
    }

    /// `engine`, following `kind` on the port of a device called `what`.
    fn on(engine: Engine, kind: &str, what: &str) -> Rig {
        let clock = Clock::manual(0);
        let computer = Computer::new();
        let ports = Arc::new(computer.ports("studio follow tests", clock.clone()).unwrap());
        engine.open_midi(ports.clone());
        let sender = computer.source("studio follow sender", what);
        let id = ports
            .state()
            .ports
            .into_iter()
            .find(|p| p.name == what && p.direction == Direction::Input)
            .unwrap()
            .id
            .0;
        run(
            &engine,
            "transport_link.follow_clock",
            json!({"source": {"kind": kind, "port": id}}),
        )
        .unwrap();
        Rig {
            engine,
            ports,
            clock,
            sender,
        }
    }

    /// `bytes` arriving at `at_us`.
    fn send(&mut self, at_us: u64, bytes: &[u8]) {
        let before = self.ports.listened();
        self.clock.set(at_us);
        self.sender.send(bytes);
        assert_eq!(self.ports.listened(), before + 1, "heard as it's sent");
    }

    fn tick(&self, now_us: u64) -> transport_link::Following {
        self.engine.link_tick(now_us);
        self.engine.following()
    }

    fn playing(&self) -> bool {
        self.engine.transport.sent().playing
    }

    fn at(&self) -> f64 {
        heading(&self.engine)
    }

    /// Render `frames`, the audio rendered back.
    fn render(&self, frames: u64) -> Vec<f32> {
        let mut samples = Vec::new();
        self.engine.render_into(frames, &mut samples).unwrap();
        samples
    }
}

/// The cable of a followed clock pulled and put back, and a clock chosen
/// while its cable was out: both heard at the next look, with nothing
/// chosen again.
#[test]
fn a_followed_clock_is_heard_again_when_its_cable_is_back() {
    for out_when_chosen in [false, true] {
        let computer = Computer::new();
        let ports = Arc::new(computer.ports("studio follow tests", Clock::manual(0)).unwrap());
        let engine = offline();
        engine.open_midi(ports.clone());
        let sender = computer.source("sender", "Clock");
        let id = ports
            .state()
            .devices(Direction::Input)
            .find(|port| port.name == "Clock")
            .unwrap()
            .id
            .0
            .clone();
        let choose = || {
            run(
                &engine,
                "transport_link.follow_clock",
                json!({"source": {"kind": "midi_clock", "port": id}}),
            )
            .unwrap();
        };
        if !out_when_chosen {
            choose();
        }
        drop(sender);
        engine.keep_links();
        if out_when_chosen {
            choose();
        }
        let mut sender = computer.source("sender", "Clock");
        engine.keep_links();
        sender.send(&[0xfa]);
        assert_eq!(ports.listened(), 1, "out when it was chosen: {out_when_chosen}");
    }
}

/// Gear led by MIDI clock, its cable out and in mid-song (seen gone, or
/// back before anyone looked): told where the song is and to go on.
#[test]
fn gear_led_by_clock_goes_on_when_its_cable_is_back() {
    for seen_gone in [true, false] {
        let clock = Clock::manual(0);
        let computer = Computer::new();
        let ports = Arc::new(computer.stepped("studio follow tests", clock.clone()).unwrap());
        let engine = offline();
        engine.open_midi(ports.clone());
        let heard = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let plug = || {
            let heard = heard.clone();
            computer.destination("drums", "Drums", move |bytes| heard.lock().unwrap().push(bytes[0]))
        };
        let drums = plug();
        engine.keep_links();
        let id = ports
            .state()
            .devices(Direction::Output)
            .find(|port| port.name == "Drums")
            .unwrap()
            .id
            .0
            .clone();
        run(
            &engine,
            "transport_link.lead_clock",
            json!({"outputs": [{"kind": "midi_clock", "port": id}]}),
        )
        .unwrap();
        engine.transport.execute(transport::TransportAction::Play).unwrap();
        let mut blocks = 0;
        let mut told = || {
            // Half a beat: a sixteenth and more to come.
            engine.render_into(12_000, &mut Vec::new()).unwrap();
            blocks += 1;
            clock.set(blocks * 1_000_000);
            ports.send_due();
            std::mem::take(&mut *heard.lock().unwrap())
        };
        assert_eq!(told()[..2], [0xfa, 0xf8]);
        assert!(told().iter().all(|status| *status == 0xf8), "going on, only ticks");
        drop(drums);
        if seen_gone {
            engine.keep_links();
            told();
        }
        let _drums = plug();
        engine.keep_links();
        let back = told();
        let start = back.iter().position(|status| *status == 0xf2).expect("told where the song is");
        assert_eq!(back[start..start + 3], [0xf2, 0xfb, 0xf8], "seen gone: {seen_gone}, {back:x?}");
        engine.keep_links();
        assert!(told().iter().all(|status| *status == 0xf8), "told once");
    }
}

/// A control surface plugged in again is sent all it shows, and heard.
#[test]
fn a_surface_plugged_in_again_shows_the_project_and_is_heard() {
    let computer = Computer::new();
    let ports = Arc::new(computer.ports("studio follow tests", Clock::manual(0)).unwrap());
    let engine = offline();
    engine.open_midi(ports.clone());
    let plug = || (computer.source("Desk", "Desk"), computer.destination("Desk", "Desk", |_| ()));
    let out = plug();
    let id = |direction| {
        ports
            .state()
            .devices(direction)
            .find(|port| port.name == "Desk")
            .unwrap()
            .id
            .0
            .clone()
    };
    let desk = surface_host::mackie_control_profile("desk", Some(id(Direction::Input)), Some(id(Direction::Output)));
    run(
        &engine,
        "control_surface.add_surface",
        json!({"surface": serde_json::to_value(desk).unwrap()}),
    )
    .unwrap();
    let first = engine.surface_feedback("desk");
    assert!(!first.is_empty());
    assert!(engine.surface_feedback("desk").is_empty(), "shown already");
    drop(out);
    engine.keep_links();
    let (mut input, _output) = plug();
    engine.keep_links();
    assert_eq!(engine.surface_feedback("desk"), first, "all of it again");
    input.send(&[0x90, 94, 127]);
    assert_eq!(ports.listened(), 1);
}

// ── MIDI clock, pointer and the song note ────────────────────────────────

/// 120 bpm for 100 beats, then 60. Song 1 at beats 0 to 40 of the
/// session's start; song 2 far past where a pointer reaches (4,100 to
/// 4,140), the same session from 0 (a show kept as one session, its songs
/// each from the top here for the test).
fn arrangement(notes: bool) -> Arrangement {
    Arrangement {
        tempo: vec![
            TempoPoint {
                beats: 0.0,
                seconds: 0.0,
                bpm: 120.0,
            },
            TempoPoint {
                beats: 100.0,
                seconds: 50.0,
                bpm: 60.0,
            },
        ],
        songs: vec![
            OutsideSong {
                entry: 1,
                title: "One".into(),
                start_beats: 0.0,
                end_beats: 40.0,
                session_start: 0.0,
                note: notes.then_some(60),
            },
            OutsideSong {
                entry: 2,
                title: "Two".into(),
                start_beats: 4_100.0,
                end_beats: 4_140.0,
                session_start: 0.0,
                note: notes.then_some(61),
            },
        ],
        ..Arrangement::default()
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
    run(
        &rig.engine,
        "transport_link.set_arrangement",
        json!({"arrangement": arrangement(true)}),
    )
    .unwrap();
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
    let by_hand = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .unwrap();
    by_hand.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
    run(&by_hand, "transport.set_metronome", json!({"on": false})).unwrap();
    run(&by_hand, "transport.seek", json!({"seconds": rig.at()})).unwrap();
    run(&by_hand, "transport.play", json!({})).unwrap();
    let mut heard = Vec::new();
    by_hand.render_into(9_600, &mut heard).unwrap();
    let followed = rig.render(9_600);
    assert!(
        followed.iter().all(|s| *s == 0.0),
        "following, the audio is silent (the metronome too)"
    );
    let lights = |engine: &Engine| engine.lights().expect("lit").universe(1).expect("universe 1").to_vec();
    assert_eq!(
        lights(&rig.engine),
        lights(&by_hand),
        "the frames followed are the frames played from the arrangement"
    );
    assert!(lights(&rig.engine).iter().any(|level| *level > 0), "something is lit at 4 s");

    // A stop is followed at once (the next tick), and held there.
    rig.send(last + 1_000, &[0xfc]);
    rig.tick(last + 1_000);
    assert!(!rig.playing(), "stopped within a tick of the stop");
    let held = rig.at();
    assert!(
        held > 4.08,
        "stopped where the clock stopped, not back where play started (the device's stop behaviour): {held}"
    );
}

/// Played along with the clock for a second (rendered as it goes, so the
/// playhead agrees with the clock and nothing is located), a stop stops
/// where the clock stopped: the device's stop behaviour (back to where
/// play started, by default) is a person's, not the outside player's.
#[test]
fn a_followed_stop_stops_in_place() {
    let mut rig = Rig::new("midi_clock", "clock");
    run(
        &rig.engine,
        "transport_link.set_arrangement",
        json!({"arrangement": arrangement(true)}),
    )
    .unwrap();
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
    run(
        &rig.engine,
        "transport_link.set_arrangement",
        json!({"arrangement": arrangement(false)}),
    )
    .unwrap();
    rig.send(10, &pointer(4_104.0));
    rig.send(20, &[0xfb]);
    let following = rig.tick(20);
    assert_eq!(
        following.place,
        Some(Place::Unknown {
            why: NotKnown::PastThePointer
        })
    );
    assert!(!rig.playing(), "held");

    let mut rig = Rig::new("midi_clock", "clock");
    run(
        &rig.engine,
        "transport_link.set_arrangement",
        json!({"arrangement": arrangement(true)}),
    )
    .unwrap();
    rig.send(0, &[0x90, 60, 100]);
    rig.send(10, &pointer(4_120.0));
    rig.send(20, &[0xfb]);
    // 4,120 wraps to 24: beat 24 (song 1's) or 4,120 (song 2's). Song 1's
    // note: its beat 24, 12 s.
    assert_eq!(rig.tick(20).place, Some(Place::Song { entry: 1, seconds: 12.0 }));
    rig.send(30, &[0x90, 61, 100]);
    assert_eq!(
        rig.tick(30).place,
        Some(Place::Song { entry: 2, seconds: 20.0 }),
        "song 2's note: its beat 4,120, 20 s in"
    );
    rig.send(40, &[0xfc]);
    rig.send(50, &pointer(4_150.0));
    rig.send(60, &[0xfb]);
    assert_eq!(
        rig.tick(60).place,
        Some(Place::Unknown {
            why: NotKnown::NoteAndPositionDisagree { note: 61 }
        }),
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
    run(
        &rig.engine,
        "transport_link.set_arrangement",
        json!({"arrangement": arrangement(true)}),
    )
    .unwrap();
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

// ── A rehearsal: what the player sends, generated from the table ─────────

/// Two songs either side of beat 4,096 (as the recital's Not Too Much
/// Longer and Fire are, its tempo stepping from 116 to 95 between them),
/// each a part of one session (from its own seconds, as the recital's are).
fn recital_like(notes: bool) -> Arrangement {
    let at_4276 = 4_276.0 * 60.0 / 116.0;
    let tempo = vec![
        TempoPoint {
            beats: 0.0,
            seconds: 0.0,
            bpm: 116.0,
        },
        TempoPoint {
            beats: 4_276.0,
            seconds: at_4276,
            bpm: 95.0,
        },
    ];
    let table = Arrangement {
        tempo,
        ..Arrangement::default()
    };
    let song = |entry, start_beats: f64, end_beats, note| OutsideSong {
        entry,
        title: format!("{entry}"),
        start_beats,
        end_beats,
        session_start: table.seconds_at(start_beats),
        note: notes.then_some(note),
    };
    Arrangement {
        songs: vec![song(18, 3_762.0, 4_270.0, 70), song(17, 4_282.0, 4_694.0, 71)],
        ..table
    }
}

/// Send `stream` through the rig's port as it would arrive, rendering the
/// engine as the time passes and ticking it as the window does; at every
/// 24th message, the follow state checked against where the stream is.
fn rehearse(rig: &mut Rig, table: &Arrangement, stream: &[(u64, Vec<u8>)], start_seconds: f64) -> std::collections::BTreeSet<Option<u64>> {
    let mut seen = std::collections::BTreeSet::new();
    let mut rendered_us = 0u64;
    for (n, (at, bytes)) in stream.iter().enumerate() {
        rig.send(*at, bytes);
        if n % 24 != 0 && bytes[0] == 0xf8 || bytes[0] == 0xf1 && n % 96 != 0 {
            continue;
        }
        let frames = (at - rendered_us) * 48 / 1_000;
        if frames > 0 {
            rig.render(frames);
            rendered_us += frames * 1_000 / 48;
        }
        let following = rig.tick(*at);
        let seconds = start_seconds + *at as f64 / 1e6;
        let beats = table.beats_at(seconds);
        match following.place {
            Some(Place::Song { entry, seconds: place }) => {
                let song = table.songs.iter().find(|s| s.entry == entry).unwrap();
                assert!(
                    beats > song.start_beats - 0.05 && beats < song.end_beats + 0.05,
                    "beat {beats}: song {entry}"
                );
                // The session's seconds are the arrangement's here.
                assert!(
                    (place - seconds).abs() < 0.05,
                    "beat {beats}: placed at {place}, the stream is at {seconds}"
                );
                if following.playing {
                    assert!(rig.playing());
                    assert!((rig.at() - place).abs() < 0.05, "the playhead at {} for {place}", rig.at());
                }
                seen.insert(Some(entry));
            }
            Some(Place::Between) => {
                assert!(
                    beats > 4_270.0 - 0.05 && beats < 4_282.0 + 0.05,
                    "between only in the gap: beat {beats}"
                );
                assert_eq!(
                    rig.playing(),
                    following.playing,
                    "between songs: playing on as the outside player does"
                );
                seen.insert(None);
            }
            // Nothing placed before a position is heard (the chased note first).
            None if following.position.is_none() => {}
            other => panic!("beat {beats}: {other:?}"),
        }
    }
    seen
}

/// Route A rehearsed: the clock, pointer and song notes Live would send
/// from inside the song before beat 4,096, across it, through the gap and
/// into the next song, followed song by song, place by place.
#[test]
fn a_rehearsed_clock_and_song_notes_are_followed_across_beat_4096() {
    let mut rig = Rig::new("midi_clock", "rehearsal clock");
    let table = recital_like(true);
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    let from = 4_080.0;
    let stream = midi_sync::rehearsal::clock(&table, from, 4_290.0);
    let seen = rehearse(&mut rig, &table, &stream, table.seconds_at(from));
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [None, Some(17), Some(18)],
        "both songs and the gap"
    );
    assert!(!rig.playing(), "the stop at the end");
}

/// Route B rehearsed: MIDI Time Code an hour on (01:00:00:00 at the
/// arrangement's start, the offset −3,600 s), no song notes: the same
/// songs and places, and the full frame at the end stops it.
#[test]
fn a_rehearsed_timecode_is_followed_across_beat_4096_without_notes() {
    let mut rig = Rig::new("mtc", "rehearsal timecode");
    let table = recital_like(false);
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(&rig.engine, "transport_link.set_frame_rate", json!({"rate": "ebu25"})).unwrap();
    run(&rig.engine, "transport_link.set_clock_offset", json!({"seconds": -3_600.0})).unwrap();
    let (from, until) = (table.seconds_at(4_080.0), table.seconds_at(4_290.0));
    let stream = midi_sync::rehearsal::timecode(from, until, transport_link::FrameRate::Ebu25, 3_600.0);
    // The stream starts on the first even frame at or after `from`.
    let first = stream.first().map(|_| (((from + 3_600.0) * 25.0).ceil() as u64 + 1) & !1).unwrap();
    let seen = rehearse(&mut rig, &table, &stream[..stream.len() - 1], first as f64 / 25.0 - 3_600.0);
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [None, Some(17), Some(18)]);
    let (end, full) = stream.last().unwrap();
    rig.send(*end, full);
    rig.tick(*end);
    assert!(!rig.playing(), "the full frame at the end stops it");
}

// ── A session a song: the setlist follows from song to song ──────────────

/// Two lit songs, each a session of its own (`Songs/Song <n>`, its lights
/// from `start` seconds, so the two differ), in setlist `show`; the
/// engine on it, song 1 loaded. The outside arrangement: song 1 at beats 0
/// to 40, song 2 at beats 4,100 to 4,140 (past where a pointer reaches),
/// 120 bpm, each with its note, each from its own session's start.
fn two_sessions() -> (tempfile::TempDir, Engine, Arrangement) {
    use setlist::{Details, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = offline();
    for (n, start) in [(1, 1.0), (2, 0.25)] {
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).unwrap();
        let description = folder.join("song.json");
        std::fs::write(&description, serde_json::to_string(&follow_support::lit_song_from(start)).unwrap()).unwrap();
        engine.open(&description).unwrap();
        engine.save().unwrap();
        std::fs::remove_file(description).unwrap();
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        let piece = Piece::song(song::SongId(format!("song-{n}")), "");
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece,
                at: None,
            })
            .unwrap();
    }
    engine
        .performer()
        .unwrap()
        .perform(PerformAction::OpenSetlist { setlist: id, from: None })
        .unwrap();
    let song = |entry, start_beats, end_beats, note| OutsideSong {
        entry,
        title: format!("Song {entry}"),
        start_beats,
        end_beats,
        session_start: 0.0,
        note: Some(note),
    };
    let table = Arrangement {
        tempo: vec![TempoPoint {
            beats: 0.0,
            seconds: 0.0,
            bpm: 120.0,
        }],
        songs: vec![song(1, 0.0, 40.0, 60), song(2, 4_100.0, 4_140.0, 61)],
        ..Arrangement::default()
    };
    (root, engine, table)
}

fn current(engine: &Engine) -> u64 {
    use setlist::SetPerformer as _;
    engine.performer().unwrap().performance().unwrap().current.0
}

/// A jump from song 1 into the middle of song 2 (another session): the
/// setlist goes to song 2, its session loaded, located to the place the
/// pointer and the note say, playing; the lights from there are song 2's
/// frames at that place, as if played from its arrangement by hand.
#[test]
fn a_jump_between_songs_loads_the_song_s_session_at_its_place() {
    let (root, engine, table) = two_sessions();
    let mut rig = Rig::on(engine, "midi_clock", "sessions");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    rig.send(0, &[0x90, 60, 100]);
    rig.send(10, &pointer(8.0));
    rig.send(20, &[0xfb]);
    assert_eq!(rig.tick(20).place, Some(Place::Song { entry: 1, seconds: 4.0 }));
    assert_eq!(current(&rig.engine), 1);
    rig.render(4_800);
    // The jump, as Live sends one: a stop, the new song's note chased, its
    // place and a continue.
    rig.send(100_000, &[0xfc]);
    rig.send(100_010, &[0x80, 60, 0]);
    rig.send(100_020, &[0x90, 61, 100]);
    rig.send(100_030, &pointer(4_103.0));
    rig.send(100_040, &[0xfb]);
    let began = std::time::Instant::now();
    let following = rig.tick(100_040);
    let switch = began.elapsed();
    eprintln!("the switch to song 2's session took {switch:?} (this test's tiny session)");
    assert_eq!(
        following.place,
        Some(Place::Song { entry: 2, seconds: 1.5 }),
        "beat 4,103: 3 beats into song 2"
    );
    assert_eq!(current(&rig.engine), 2, "the setlist went to song 2");
    assert!(rig.engine.session_folder().unwrap().ends_with("Song 2"), "its session is loaded");
    assert!(rig.playing());
    assert!((rig.at() - 1.5).abs() < 1e-6, "at its place: {}", rig.at());
    rig.render(4_800);

    let by_hand = offline();
    by_hand.open(&root.path().join("Songs/Song 2")).unwrap();
    run(&by_hand, "transport.seek", json!({"seconds": 1.5})).unwrap();
    run(&by_hand, "transport.play", json!({})).unwrap();
    let mut heard = Vec::new();
    by_hand.render_into(4_800, &mut heard).unwrap();
    let lights = |engine: &Engine| engine.lights().expect("lit").universe(1).expect("universe 1").to_vec();
    assert_eq!(lights(&rig.engine), lights(&by_hand), "song 2's frames at its place");
    let first = offline();
    first.open(&root.path().join("Songs/Song 1")).unwrap();
    run(&first, "transport.seek", json!({"seconds": 1.5})).unwrap();
    run(&first, "transport.play", json!({})).unwrap();
    first.render_into(4_800, &mut heard).unwrap();
    assert_ne!(
        lights(&first),
        lights(&by_hand),
        "the two songs' frames there differ (so the check means something)"
    );
}

/// Between two songs (song 1's note ended, a place in no song) with the
/// outside player playing on: Studio plays on through the gap as it does,
/// never stopped there, and the setlist stays on the song it was on.
#[test]
fn a_place_between_two_songs_plays_on_with_the_outside_player() {
    let (_root, engine, table) = two_sessions();
    let mut rig = Rig::on(engine, "midi_clock", "gap");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    rig.send(0, &[0x90, 60, 100]);
    rig.send(10, &pointer(8.0));
    rig.send(20, &[0xfb]);
    rig.tick(20);
    rig.render(4_800);
    // Song 1 ends, playing on into the gap: its note off, the clock on.
    rig.send(30_000, &[0x80, 60, 0]);
    rig.send(30_010, &[0xfc]);
    rig.send(30_020, &pointer(60.0));
    rig.send(30_030, &[0xfb]);
    let following = rig.tick(30_030);
    assert_eq!(following.place, Some(Place::Between), "beat 60: no song's");
    assert!(rig.playing(), "the outside player plays on through the gap: so does Studio");
    assert_eq!(current(&rig.engine), 1, "the setlist stays on song 1");
}

/// The recital itself, on a copy of its data (never the owner's folder:
/// opening a session writes its history): `RECITAL_COPY=<a copy of
/// studio-data/recital> cargo test -p studio-engine --lib follow:: --
/// --ignored --nocapture recital`. Following Sad But True, then a jump
/// into the middle of Out Of The Black (past beat 4,096, by its note; the
/// one song with a light show): how long the switch to its session takes, and what the lights are during and
/// after it.
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_a_jump_from_song_to_song() {
    use setlist::{PerformAction, SetPerformer as _, SetlistId};
    let root = std::path::PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let mut table: Arrangement =
        serde_json::from_str(&std::fs::read_to_string(root.join("Setlists/recital.arrangement.json")).unwrap()).unwrap();
    // The note track he'd add: a note a song.
    for (n, song) in table.songs.iter_mut().enumerate() {
        song.note = Some(40 + n as u8);
    }
    let note = |entry: u64| table.songs.iter().find(|s| s.entry == entry).and_then(|s| s.note).unwrap();
    let start = |entry: u64| table.songs.iter().find(|s| s.entry == entry).map(|s| s.start_beats).unwrap();
    let engine = offline();
    engine.open_setlists(setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    });
    let began = std::time::Instant::now();
    engine
        .performer()
        .unwrap()
        .perform(PerformAction::OpenSetlist {
            setlist: SetlistId("recital".into()),
            from: Some(setlist::EntryId(12)),
        })
        .unwrap();
    eprintln!("Sad But True opened in {:?}", began.elapsed());
    let mut rig = Rig::on(engine, "midi_clock", "recital");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    // 64 beats into Sad But True.
    rig.send(0, &[0x90, note(12), 100]);
    rig.send(10, &pointer(start(12) + 64.0));
    rig.send(20, &[0xfb]);
    let following = rig.tick(20);
    eprintln!("following: {following:?}");
    assert!(matches!(following.place, Some(Place::Song { entry: 12, .. })));
    rig.render(48_000);
    let before = rig.engine.lights().map(|l| l.universe(1).map(|u| u.to_vec()));
    // The jump: 100 beats into Out Of The Black (the lit song).
    rig.send(2_000_000, &[0xfc]);
    rig.send(2_000_010, &[0x80, note(12), 0]);
    rig.send(2_000_020, &[0x90, note(13), 100]);
    rig.send(2_000_030, &pointer(start(13) + 100.0));
    rig.send(2_000_040, &[0xfb]);
    let began = std::time::Instant::now();
    let following = rig.tick(2_000_040);
    let switch = began.elapsed();
    let during = rig.engine.lights().map(|l| l.universe(1).map(|u| u.to_vec()));
    eprintln!(
        "the switch to Out Of The Black took {switch:?}; following: {following:?}; at {} s, playing {}",
        rig.at(),
        rig.playing()
    );
    eprintln!(
        "the lights after the switch, before a block: the same as before it: {}",
        during == before
    );
    assert_eq!(current(&rig.engine), 13);
    assert!(matches!(following.place, Some(Place::Song { entry: 13, .. })));
    rig.render(4_800);
    let after = rig.engine.lights().map(|l| l.universe(1).map(|u| u.to_vec()));
    let lit = |l: &Option<Option<Vec<u8>>>| l.as_ref().map(|u| u.as_ref().map_or(0, |u| u.iter().filter(|v| **v > 0).count()));
    eprintln!(
        "lit channels: before {:?}, during {:?}, a block on {:?}",
        lit(&before),
        lit(&during),
        lit(&after)
    );
    for _ in 0..10 {
        rig.render(4_800);
    }
    let later = rig.engine.lights().map(|l| l.universe(1).map(|u| u.to_vec()));
    eprintln!("a second on: lit channels {:?}", lit(&later));
}

/// This process's resident memory, MiB (Linux).
fn rss_mib() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        })
        .map_or(0.0, |kib| kib / 1024.0)
}

/// What opening each recital song costs on the output the show plays
/// through (the null output streams long media as a sound card does; the
/// offline output decodes everything): each song opened in turn, its time
/// and the memory after it, then song 1 again (warm). On a copy of the data.
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_what_opening_each_song_costs() {
    let root = std::path::PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: 480,
        ..Config::default()
    })
    .expect("null output");
    let mut folders: Vec<_> = std::fs::read_dir(root.join("Songs")).unwrap().map(|e| e.unwrap().path()).collect();
    folders.sort();
    let base = rss_mib();
    eprintln!("engine started: {base:.0} MiB");
    let mut total = std::time::Duration::ZERO;
    for folder in &folders {
        let began = std::time::Instant::now();
        engine.open(folder).unwrap();
        let took = began.elapsed();
        total += took;
        eprintln!(
            "{:<28} {:>8.0?}  {:>6.0} MiB",
            folder.file_name().unwrap().to_string_lossy(),
            took,
            rss_mib()
        );
    }
    let began = std::time::Instant::now();
    engine.open(&folders[0]).unwrap();
    eprintln!(
        "all 18: {total:.1?}; the first again: {:?}; memory {:.0} MiB",
        began.elapsed(),
        rss_mib()
    );
    // Warm opens, for a profile: `WARM_OPENS=n`.
    let n: usize = std::env::var("WARM_OPENS").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    for k in 0..n {
        engine.open(&folders[k % folders.len()]).unwrap();
    }
    if n > 0 {
        eprintln!("{n} warm opens: {:?} each", began.elapsed() / n as u32);
    }
}

/// The recital's setlist opened and made ready, on the null output (it
/// streams as the show's sound card does), on a copy of its data: how long
/// the first song takes, how long until every song is ready, the memory
/// then; then a tab click (go to a song) and a jump by the outside player,
/// each timed.
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_the_setlist_made_ready() {
    use setlist::{EntryId, PerformAction, SetPerformer as _, SetlistId};
    let root = std::path::PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: 480,
        ..Config::default()
    })
    .expect("null output");
    engine.open_setlists(setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    });
    let base = rss_mib();
    let began = std::time::Instant::now();
    let performer = engine.performer().unwrap();
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: SetlistId("recital".into()),
            from: None,
        })
        .unwrap();
    eprintln!("the first song open in {:?} ({:.0} MiB)", began.elapsed(), rss_mib());
    while !engine.setlist_ready().unwrap().done {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let ready = engine.setlist_ready().unwrap();
    eprintln!(
        "every song ready in {:?}: {ready:?}; memory {:.0} MiB (the engine alone {base:.0})",
        began.elapsed(),
        rss_mib()
    );
    // The audio thread's load playing the song open, every song made ready.
    let _ = engine.audio_health();
    run(&engine, "transport.play", json!({})).unwrap();
    let at = |engine: &Engine| {
        let state = engine.transport.state();
        state.rate.seconds(state.position_at(engine.transport.now())).0
    };
    let from = at(&engine);
    until_long("four seconds played", || at(&engine) > from + 4.0);
    if let Some(health) = engine.audio_health() {
        eprintln!(
            "the audio thread playing, every song ready: a block's budget {:.2} ms, mean {:.3} ms, worst {:.3} ms, over budget {}",
            health.budget_ms, health.mean_ms, health.peak_ms, health.over_budget
        );
    }
    run(&engine, "transport.stop", json!({})).unwrap();
    let began = std::time::Instant::now();
    let songs: Vec<_> = std::fs::read_dir(root.join("Songs"))
        .unwrap()
        .filter_map(|e| engine.prepared_song(&e.unwrap().path()))
        .collect();
    eprintln!("prepared_song for every song: {} of them in {:?}", songs.len(), began.elapsed());
    for entry in [13, 17, 2, 13] {
        let began = std::time::Instant::now();
        performer.perform(PerformAction::GoToSong { entry: EntryId(entry) }).unwrap();
        eprintln!("a tab click to entry {entry}: {:?}", began.elapsed());
    }
    // Tab clicks back and forth, for a profile: `SWITCHES=n`.
    let n: usize = std::env::var("SWITCHES").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    if n > 0 {
        let other = std::env::var("SWITCH_TO").ok().and_then(|n| n.parse().ok()).unwrap_or(13);
        let mut took: Vec<std::time::Duration> = Vec::with_capacity(n);
        for k in 0..n {
            let began = std::time::Instant::now();
            performer
                .perform(PerformAction::GoToSong {
                    entry: EntryId(if k % 2 == 0 { 2 } else { other }),
                })
                .unwrap();
            took.push(began.elapsed());
        }
        took.sort();
        eprintln!(
            "{n} switches between entries 2 and {other}: least {:?}, median {:?}, most {:?}",
            took[0],
            took[n / 2],
            took[n - 1]
        );
    }
    let mut table: Arrangement =
        serde_json::from_str(&std::fs::read_to_string(root.join("Setlists/recital.arrangement.json")).unwrap()).unwrap();
    for (n, song) in table.songs.iter_mut().enumerate() {
        song.note = Some(40 + n as u8);
    }
    let note = |entry: u64| table.songs.iter().find(|s| s.entry == entry).and_then(|s| s.note).unwrap();
    let start = |entry: u64| table.songs.iter().find(|s| s.entry == entry).map(|s| s.start_beats).unwrap();
    let mut rig = Rig::on(engine, "midi_clock", "recital ready");
    run(&rig.engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    rig.send(0, &[0x90, note(12), 100]);
    rig.send(10, &pointer(start(12) + 64.0));
    rig.send(20, &[0xfb]);
    let began = std::time::Instant::now();
    rig.tick(20);
    eprintln!("a jump into Sad But True: {:?}", began.elapsed());
    rig.send(2_000_000, &[0x80, note(12), 0]);
    rig.send(2_000_010, &[0x90, note(13), 100]);
    rig.send(2_000_020, &pointer(start(13) + 100.0));
    rig.send(2_000_030, &[0xfb]);
    let began = std::time::Instant::now();
    let following = rig.tick(2_000_030);
    eprintln!("a jump into Out Of The Black: {:?}; {following:?}", began.elapsed());
    assert_eq!(current(&rig.engine), 13);
}

/// The lights of a song of a session a song against the same song in the
/// one-session import, at the same places (`RECITAL_COPY`: a copy of the
/// recital's data; `RECITAL_ONE_SESSION`: the show imported with
/// `--one-session`). Audio items are left out of both (they play no part
/// in the lights, and the offline output would decode every file): Out Of
/// The Black at each place, and the show at 3,846.609 s on from there.
#[test]
#[ignore = "needs RECITAL_COPY and RECITAL_ONE_SESSION"]
fn recital_lights_per_song_against_one_session() {
    let unlit_audio = |file: std::path::PathBuf| -> project::ProjectState {
        let state = session_text::from_text(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let mut value = serde_json::to_value(&state).unwrap();
        if let Some(items) = value.pointer_mut("/items/items").and_then(Value::as_array_mut).or(None) {
            items.retain(|item| item["kind"] != json!("audio"));
        } else if let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) {
            items.retain(|item| item["kind"] != json!("audio"));
        }
        serde_json::from_value(value).unwrap()
    };
    let song = unlit_audio(
        std::path::PathBuf::from(std::env::var("RECITAL_COPY").unwrap()).join("Songs/Out Of The Black/Out Of The Black.session"),
    );
    let show = unlit_audio(
        std::path::PathBuf::from(std::env::var("RECITAL_ONE_SESSION").unwrap())
            .join("Songs/Sr. Recital Showcase/Sr. Recital Showcase.session"),
    );
    let lights_at = |project: &project::ProjectState, seconds: f64| -> Vec<u8> {
        let engine = offline();
        engine.project.execute_all(project.building_actions()).unwrap();
        run(&engine, "transport.seek", json!({"seconds": seconds})).unwrap();
        run(&engine, "transport.play", json!({})).unwrap();
        let mut samples = Vec::new();
        engine.render_into(4_800, &mut samples).unwrap();
        engine
            .lights()
            .map(|l| {
                l.numbers
                    .iter()
                    .filter(|n| **n > 0)
                    .flat_map(|n| l.universe(*n).map_or_else(Vec::new, |u| u.to_vec()))
                    .collect()
            })
            .unwrap_or_default()
    };
    for at in [5.0, 12.0, 20.0, 45.0, 60.0, 120.0, 200.0, 250.0, 269.0, 320.0] {
        let (a, b) = (lights_at(&song, at), lights_at(&show, 3_846.60921077994 + at));
        let differ = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        let most = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        eprintln!(
            "{at:>6} s: {} lit / {} lit, {differ} channels differ, by up to {most}",
            a.iter().filter(|v| **v > 0).count(),
            b.iter().filter(|v| **v > 0).count()
        );
    }
}

/// The ids of this process's threads named `name` (Linux's `/proc`: no
/// other system names a process's threads there).
#[cfg(target_os = "linux")]
fn threads_named(name: &str) -> std::collections::BTreeSet<String> {
    std::fs::read_dir("/proc/self/task")
        .map(|tasks| {
            tasks
                .filter_map(|task| {
                    let path = task.ok()?.path();
                    let comm = std::fs::read_to_string(path.join("comm")).ok()?;
                    (comm.trim() == name)
                        .then(|| path.file_name().map(|id| id.to_string_lossy().into_owned()))
                        .flatten()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A lit song and one with no lighting, each a session, in a setlist, on
/// the null output (the lighting players tick on threads of their own, as
/// on the show's sound card): going back and forth starts no lighting
/// thread (the lit song's lighting players are kept parked while the other
/// plays, not made again), and the lit song's lights come back.
// Linux only: threads are counted by their names in `/proc`.
#[cfg(target_os = "linux")]
#[test]
fn going_back_and_forth_starts_no_lighting_thread() {
    use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: 480,
        ..Config::default()
    })
    .expect("null output");
    let unlit = project::ProjectState::from(project::Parts {
        tracks: vec![track::Track::new(track::TrackId(1), "Lights").into()],
        ..project::Parts::default()
    });
    for (n, project) in [(1, follow_support::lit_song()), (2, unlit)] {
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).unwrap();
        let description = folder.join("song.json");
        std::fs::write(&description, serde_json::to_string(&project).unwrap()).unwrap();
        engine.open(&description).unwrap();
        engine.save().unwrap();
        std::fs::remove_file(description).unwrap();
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    until_long("made ready", || engine.setlist_ready().unwrap().done);
    let ticking = threads_named("lighting tick");
    assert!(!ticking.is_empty(), "the lit song's lighting ticks");
    for _ in 0..3 {
        performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
        performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    }
    let started: Vec<String> = threads_named("lighting tick").difference(&ticking).cloned().collect();
    assert!(started.is_empty(), "no lighting thread started by a switch: {started:?}");
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
}

// ── A switch, block by block, on a real-time output ──────────────────────

/// A mono 32-bit float WAV of `seconds` at 48 kHz whose frame `k` is
/// `base + k × 1e-7`: every sample says which song it is and where.
fn ramp_wav(path: &std::path::Path, base: f32, seconds: u32) {
    let frames = 48_000 * seconds;
    let data = frames * 4;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&192_000u32.to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.extend((0..frames).flat_map(|k| (base + k as f32 * 1e-7).to_le_bytes()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Which song a sample is (1 or 2) and its frame in it, if either.
fn which(sample: f32) -> Option<(u32, f64)> {
    match sample {
        s if (0.099..0.2).contains(&s) => Some((1, f64::from(s - 0.1) / 1e-7)),
        s if (0.599..0.7).contains(&s) => Some((2, f64::from(s - 0.6) / 1e-7)),
        _ => None,
    }
}

/// Going from song 1 to song 2 of a setlist while it plays, on the null
/// output (the audio thread running on its own, as on the show's card),
/// each song a ramp that says where it is: what plays after song 1's fader
/// is song 1, frame by frame, then song 2 from its start, frame by frame,
/// with nothing between: no block of song 2 at song 1's place, none before
/// song 2's items, no silence.
#[test]
fn a_switch_lands_whole_on_one_block() {
    let root = tempfile::tempdir().unwrap();
    let engine = null_output();
    make_ramp_songs(&engine, root.path());
    a_switch_lands_whole(&engine, root.path());
}

/// The same with an engine that never opened the songs, as an app starts on
/// a set: their files (short, so loaded whole) aren't in memory before the
/// setlist makes them ready. Song 2 used to come in silent.
#[test]
fn a_switch_to_a_song_never_opened_before_is_heard() {
    let root = tempfile::tempdir().unwrap();
    make_ramp_songs(&offline(), root.path());
    a_switch_lands_whole(&null_output(), root.path());
}

/// The same with the library reached through a link.
#[cfg(unix)]
#[test]
fn a_switch_in_a_library_behind_a_link_is_heard() {
    let root = tempfile::tempdir().unwrap();
    let (real, link) = (root.path().join("real"), root.path().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let engine = null_output();
    make_ramp_songs(&engine, &link);
    a_switch_lands_whole(&engine, &link);
}

fn null_output() -> Engine {
    studio_parts::start(Config {
        output: Output::Null,
        block_frames: 480,
        ..Config::default()
    })
    .expect("null output")
}

fn library(root: &std::path::Path) -> setlist_files::Folders {
    setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    }
}

/// Songs 1 and 2 of the library at `root`, a ramp each ([`ramp_wav`]),
/// saved through `engine`.
fn make_ramp_songs(engine: &Engine, root: &std::path::Path) {
    let folders = library(root);
    for (n, base) in [(1, 0.1_f32), (2, 0.6)] {
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).unwrap();
        ramp_wav(&folder.join("Media/ramp.wav"), base, 10);
        let description = folder.join("song.json");
        std::fs::write(
            &description,
            r#"{"tracks": [{"id": 1, "name": "Ramp"}], "items": [{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 10, "data": {"source": "Media/ramp.wav"}}]}"#,
        )
        .unwrap();
        engine.open(&description).unwrap();
        engine.save().unwrap();
        std::fs::remove_file(description).unwrap();
    }
}

/// [`a_switch_lands_whole_on_one_block`] on `engine`, with the songs at `root`.
fn a_switch_lands_whole(engine: &Engine, root: &std::path::Path) {
    use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    engine.open_setlists(library(root));
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    until_long("made ready", || engine.setlist_ready().unwrap().done);
    run(engine, "transport.set_metronome", json!({"on": false})).unwrap();
    let point = render::Point::post_fader(track::TrackId(1));
    engine.live_taps.open(&point, 4.0).unwrap();
    run(engine, "transport.play", json!({})).unwrap();
    let at = |engine: &Engine| {
        let state = engine.transport.state();
        state.rate.seconds(state.position_at(engine.transport.now())).0
    };
    until_long("a second of song 1", || at(engine) > 1.0);
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    until_long("song 2 landed", || at(engine) < 0.9);
    until_long("half a second of song 2", || at(engine) > 0.5);
    let heard = engine.live_taps.heard(&point, 1.5).expect("the tap");
    let left: Vec<f32> = heard.samples.iter().step_by(2).copied().collect();
    let read: Vec<Option<(u32, f64)>> = left.iter().map(|s| which(*s)).collect();
    let first_two = read.iter().position(|r| matches!(r, Some((2, _)))).expect("song 2 heard");
    let first_one = read.iter().position(|r| matches!(r, Some((1, _)))).expect("song 1 heard before");
    for (k, r) in read.iter().enumerate().skip(first_one) {
        match (k < first_two, r) {
            (true, Some((1, _))) | (false, Some((2, _))) => {}
            other => panic!(
                "frame {k} of what the tap kept ({} before song 2): {other:?}, sample {}",
                first_two, left[k]
            ),
        }
        if k > first_one && k != first_two {
            let (Some((_, before)), Some((_, now))) = (read[k - 1], *r) else {
                unreachable!()
            };
            assert!(
                (now - before - 1.0).abs() < 2.0,
                "frame {k}: from frame {before} to {now} of its song"
            );
        }
    }
    let (_, landed) = read[first_two].unwrap();
    assert!(landed < 2.0, "song 2 comes in at its start, not song 1's place: its frame {landed}");
}

/// A set that rolls on, played on the null output: sent past a loop near
/// its end, song 1 still ends and song 2 comes in; Next pressed while song
/// 1's last moment plays is song 2, not the one after it. Song 1 is at its
/// own level to its end, song 2's fader (at half) with song 2.
#[test]
fn next_pressed_as_a_song_rolls_over_skips_nothing() {
    use setlist::{Details, PerformAction, Piece, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let engine = null_output();
    make_ramp_songs(&engine, root.path());
    engine
        .project
        .execute_all(vec![
            project::ProjectAction::Mixer(mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(track::TrackId(1)),
                gain: 0.5,
            }),
            tempo_map::TempoAction::SetSongTempo { bpm: 90.0 }.into(),
        ])
        .unwrap();
    engine.save().unwrap();
    engine.open_setlists(library(root.path()));
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in [1, 2, 1] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    engine.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    engine.perform(PerformAction::SetLive { on: true }).unwrap();
    until_long("made ready", || engine.setlist_ready().unwrap().done);
    let first = current(&engine);
    run(&engine, "transport.set_metronome", json!({"on": false})).unwrap();
    let point = render::Point::post_fader(track::TrackId(1));
    engine.live_taps.open(&point, 4.0).unwrap();
    run(&engine, "transport.play", json!({})).unwrap();
    run(&engine, "transport.set_loop_range", json!({"start": 1.0, "end": 2.0})).unwrap();
    run(&engine, "transport.set_looping", json!({"on": true})).unwrap();
    // Pressed in the last moment of song 1, which the clock may beat a busy
    // machine to: then from song 1's end again.
    let (second, landing) = (0..10)
        .find_map(|_| {
            engine
                .perform(PerformAction::GoToSong {
                    entry: setlist::EntryId(first),
                })
                .unwrap();
            // Its end is near before the jump out of the loop has landed.
            run(&engine, "transport.seek", json!({"seconds": 9.1})).unwrap();
            until_long("rolling on", || {
                engine.link_tick(engine.midi_now_us());
                current(&engine) != first
            });
            let second = current(&engine);
            let landing = engine.transport.sent().locating?;
            let bpm = engine.transport.sent().bpm;
            let heard = engine.heard_now();
            if heard.plays_out {
                assert_eq!(heard.performance.unwrap().current.0, first, "the song still heard, with its place");
                assert!(heard.seconds > 9.0, "{}", heard.seconds);
                assert_eq!(bpm, 120.0, "song 1's tempo to its end");
            }
            assert_eq!(engine.rolled().map(|rolled| (rolled.from.0, rolled.to.0)), Some((first, second)));
            run(&engine, "perform.next_song", json!({})).unwrap();
            let after = current(&engine);
            // The song coming in edited (as its key is, from the setlist).
            run(&engine, "audio_item.set_item_gain", json!({"id": 1, "gain": 1.5})).unwrap();
            (engine.transport.now() < landing.at).then(|| {
                assert_eq!(after, second, "the song coming in, not the one after it");
                (second, landing)
            })
        })
        .expect("pressed in time once in ten");
    until_long("song 2 in", || {
        engine.link_tick(engine.midi_now_us());
        engine.transport.now() > landing.at + 4_800
    });
    let heard = engine.live_taps.heard(&point, 0.8).expect("the tap");
    let between = |low: f32, high: f32| heard.samples.iter().step_by(2).filter(|s| (low..high).contains(*s)).count();
    assert!(between(0.44, 0.5) > 2_000, "song 2 at half, its item as edited before it landed");
    assert!(between(0.12, 0.2) > 10_000, "song 1's end at its own level");
    // The faders move as song 1 ends, a hundredth of a second and a block.
    assert!(between(0.04, 0.1) < 2_400, "song 1 at song 2's level: {}", between(0.04, 0.1));
    assert_eq!(current(&engine), second);
    let heard = engine.heard_now();
    assert_eq!((heard.performance.unwrap().current.0, heard.plays_out), (second, false));
    assert_eq!(engine.transport.sent().bpm, 90.0, "song 2's tempo with it");
    assert!(heard.seconds < 9.0, "in song 2: {}", heard.seconds);
    run(&engine, "perform.next_song", json!({})).unwrap();
    assert_ne!(current(&engine), second, "pressed in song 2, it goes on");
    // A jump pressed in song 2's last moment is made in the song coming in,
    // which comes in with it, there.
    (0..10)
        .find(|_| {
            engine
                .perform(PerformAction::GoToSong {
                    entry: setlist::EntryId(second),
                })
                .unwrap();
            run(&engine, "transport.seek", json!({"seconds": 9.1})).unwrap();
            until_long("rolling on", || {
                engine.link_tick(engine.midi_now_us());
                current(&engine) != second
            });
            let Some(landing) = engine.transport.sent().locating else {
                return false;
            };
            run(&engine, "transport.seek", json!({"seconds": 5.0})).unwrap();
            engine.transport.now() < landing.at
        })
        .expect("pressed in time once in ten");
    let place = |engine: &Engine| {
        let state = engine.transport.state();
        state.rate.seconds(state.position_at(engine.transport.now())).0
    };
    until_long("half a second on from the jump", || {
        engine.link_tick(engine.midi_now_us());
        (5.5..7.0).contains(&place(&engine))
    });
    assert_ne!(current(&engine), second);
    let heard = engine.live_taps.heard(&point, 0.3).expect("the tap");
    let left: Vec<f32> = heard.samples.iter().step_by(2).copied().collect();
    assert!(left.iter().all(|s| *s < 0.29), "only the song come to is heard");
    assert!(left.iter().any(|s| *s > 0.01), "and it is heard");
    // Another song chosen as a jump's pre-roll waits: it plays.
    run(&engine, "transport.seek", json!({"seconds": 2.0})).unwrap();
    engine
        .perform(PerformAction::GoToSong {
            entry: setlist::EntryId(first),
        })
        .unwrap();
    assert!(engine.transport.sent().playing, "the song gone to plays");
}

/// What an edit costs on Out Of The Black (its 275 lighting items), on the
/// null output: a lighting item moved a hair and back, and a change to
/// nothing lit (a strip's volume), each timed. On a copy of its session
/// (`RECITAL_COPY`).
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_what_an_edit_costs_on_a_lit_song() {
    use project::Project as _;
    let root = std::path::PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: 480,
        ..Config::default()
    })
    .expect("null output");
    engine.open(&root.join("Songs/Out Of The Black")).unwrap();
    let state = engine.project.state();
    let mut lit: Vec<item::Item> = state
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .cloned()
        .collect();
    lit.sort_by(|a, b| a.position.total_cmp(&b.position));
    assert!(!lit.is_empty(), "a lighting item");
    let track = state.tracks.all()[0].id;
    // Each one a change: the item a millisecond further each time, the
    // volume another each time.
    let time = |what: &str, action: &dyn Fn(usize) -> project::ProjectAction| {
        let mut took: Vec<std::time::Duration> = Vec::new();
        for k in 1..=8 {
            let began = std::time::Instant::now();
            engine.project.execute(action(k)).unwrap();
            took.push(began.elapsed());
        }
        took.sort();
        eprintln!("{what}: least {:?}, median {:?}, most {:?}", took[0], took[4], took[7]);
    };
    // The first lighting item (every take after it played again), the
    // middle one and the last (the takes before it kept).
    let count = lit.len();
    for (which, lit) in [("first", &lit[0]), ("middle", &lit[count / 2]), ("last", &lit[count - 1])] {
        eprintln!("the {which} of {count} lighting items, at {:.1} s", lit.position);
        time(&format!("the {which} lighting item moved"), &|k| {
            project::ProjectAction::Item(item::ItemAction::MoveItem {
                id: lit.id,
                track: lit.track,
                position: lit.position + k as f64 * 0.001,
            })
        });
    }
    time("a strip's volume", &|k| {
        project::ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(track),
            gain: 0.5 + k as f64 * 0.01,
        })
    });
}

// ── OSC: Ableton Live's own transport (Studio Follow) ────────────────────

/// One recorded message: when it arrived (µs, the recorder's clock) and what
/// it said.
struct Recorded {
    at_us: u64,
    sent: midi_sync::osc::Transport,
}

/// The stream Studio Follow sent from Ableton Live 12.4.16 playing a copy
/// of the recital's Dec 7 set (`fixtures/ableton/stream.txt`, its head says
/// what was played).
fn recorded() -> Vec<Recorded> {
    include_str!("../../tests/fixtures/ableton/stream.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let number = |n: usize| f64::from(words[n].parse::<f32>().expect("a number"));
            Recorded {
                at_us: words[0].parse().expect("µs"),
                sent: midi_sync::osc::Transport {
                    stamp_ms: number(1),
                    beats: number(2),
                    playing: words[3] == "1",
                    bpm: number(4),
                    signature: (words[5].parse().unwrap(), words[6].parse().unwrap()),
                },
            }
        })
        .collect()
}

/// Where Live was at `at_us` (the recorder's clock), in beats, while it
/// played: its clock mapped onto the recorder's by the least delay of the
/// second each side (the whole recording, so independent of what Studio
/// works out as it goes), then the line at the message's tempo through the
/// messages a quarter of a second each side that are on it (the beats are
/// 32-bit floats, 0.48 ms a step this far into the set: their mean
/// distance from the line is where Live was, to a few µs).
fn live_at(stream: &[Recorded], stamps_us: &[f64], at_us: u64) -> Option<f64> {
    let near = stream.iter().zip(stamps_us).filter(|(r, _)| r.at_us.abs_diff(at_us) <= 1_000_000);
    let offset = near.map(|(r, stamp)| r.at_us as f64 - stamp).reduce(f64::min)?;
    let logical = at_us as f64 - offset;
    let n = stamps_us.partition_point(|stamp| *stamp <= logical).checked_sub(1)?;
    let sent = stream[n].sent;
    if !sent.playing {
        return None;
    }
    let along = |k: usize| sent.beats + (stamps_us[k] - stamps_us[n]) / 1e6 * sent.bpm / 60.0;
    let on = |k: &usize| {
        let r = stream[*k].sent;
        r.playing
            && r.bpm == sent.bpm
            && (stamps_us[*k] - logical).abs() <= 250_000.0
            && ((r.beats - along(*k)) * 60.0 / sent.bpm).abs() <= 0.002
    };
    let before = (0..n).rev().take_while(|k| on(k));
    let after = (n..stream.len()).take_while(|k| on(k));
    let offs: Vec<f64> = before.chain(after).map(|k| stream[k].sent.beats - along(k)).collect();
    let mean = offs.iter().sum::<f64>() / offs.len() as f64;
    Some(sent.beats + mean + (logical - stamps_us[n]) / 1e6 * sent.bpm / 60.0)
}

/// Studio following Ableton Live over OSC, measured on a recorded stream:
/// the real packets of Studio Follow, from inside Out Of The Black (beat
/// 8,760, far past where MIDI's song position reaches), through the gap
/// and Sleeptalker's tempo changes, a stop, and a jump back. Each burst is
/// sent over UDP into the engine as it arrived (the MIDI ports' clock a
/// manual one), the engine rendered up to then and its link ticked; where
/// its playhead is is compared with where Live was, through the recital's
/// own follow table. The follow error after settling (200 ms after a
/// start, a jump or a song change) is printed, held to 23 ms (the goal: a
/// DMX frame) and to the playhead's 3 ms tolerance (measured: 0.5 ms at
/// worst, 0.04 ms median).
#[test]
fn ableton_over_osc_is_followed_within_23_ms() {
    let table: Arrangement = serde_json::from_str(include_str!("../../tests/fixtures/ableton/dec7.arrangement.json")).expect("the table");
    let stream = recorded();
    let mut wraps = 0.0;
    let stamps_us: Vec<f64> = stream
        .iter()
        .enumerate()
        .map(|(n, r)| {
            if n > 0 && r.sent.stamp_ms < stream[n - 1].sent.stamp_ms - midi_sync::osc::STAMP_WRAP_MS / 2.0 {
                wraps += 1.0;
            }
            (r.sent.stamp_ms + wraps * midi_sync::osc::STAMP_WRAP_MS) * 1_000.0
        })
        .collect();

    let engine = offline();
    engine.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("studio follow osc", clock.clone()).unwrap()));
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    run(&engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(
        &engine,
        "transport_link.follow_clock",
        json!({"source": {"kind": "osc", "port": port}}),
    )
    .unwrap();
    // The listener binds its port on a thread of its own: the first burst
    // sent before that would be lost.
    until("the OSC port bound", || listens(&engine));
    let sender = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();

    // What the engine's follower must read once it has heard a burst.
    let mut expected = midi_sync::osc::OscFollower::new();
    let (mut rendered, mut errors_ms, mut settled_from) = (0u64, Vec::new(), 0u64);
    let mut last: Option<(Option<u64>, f64, u64)> = None;
    let mut measured = std::collections::BTreeSet::new();
    let (mut playhead, mut relocations): (Option<(f64, u64)>, u32) = (None, 0);
    let mut n = 0;
    while n < stream.len() {
        // A burst: the messages of one audio buffer, a few µs apart.
        let mut end = n + 1;
        while end < stream.len() && stream[end].at_us - stream[end - 1].at_us < 1_000 {
            end += 1;
        }
        let at = stream[end - 1].at_us;
        clock.set(at);
        for r in &stream[n..end] {
            sender.send_to(&midi_sync::osc::encode(&r.sent), ("127.0.0.1", port)).unwrap();
            expected.message(at, r.sent);
        }
        let want = expected.heard(at);
        // All of it in before the clock moves on: a packet still on its way
        // then would be stamped as the next burst's.
        until("the burst arrived", || arrived(&engine) == end as u64);
        until("the burst heard", || {
            engine.link_tick(at);
            let following = engine.following();
            following.position == want.position && following.playing == want.playing
        });
        // Rendered up to the burst, counted in frames from the start (so
        // no rounding builds up).
        let frames = at * 48 / 1_000 - rendered;
        if frames > 0 {
            let mut samples = Vec::new();
            engine.render_into(frames, &mut samples).unwrap();
            rendered += frames;
        }
        engine.link_tick(at);
        // A relocation: the playhead moved other than with the time.
        let now = (heading(&engine), engine.transport.now());
        if let Some((was, then)) = playhead
            && engine.transport.sent().playing
            && (now.0 - was - (now.1 - then) as f64 / 48_000.0).abs() > 0.000_5
        {
            relocations += 1;
        }
        playhead = Some(now);

        let live = live_at(&stream, &stamps_us, at).map(|beats| table.place_beats(beats, None, false));
        let (entry, seconds) = match live {
            Some(Place::Song { entry, seconds }) => (Some(entry), seconds),
            _ => (None, f64::NAN),
        };
        // A start, stop, jump, song change or dropout starts settling again.
        let jumped = last.is_none_or(|(was, then, at_then)| {
            was != entry || entry.is_some() && (seconds - then - (at - at_then) as f64 / 1e6).abs() > 0.05 || at - at_then > 250_000
        });
        if jumped {
            settled_from = at + 200_000;
        }
        last = Some((entry, seconds, at));
        n = end;
        if entry.is_none() || at < settled_from {
            continue;
        }
        assert!(
            engine.transport.sent().playing,
            "playing with Live at {seconds} s of song {entry:?}"
        );
        // Both at the engine's own time (it renders a block at a time, so
        // it may be up to a block on from the last burst): its playhead,
        // and where Live was then.
        let engine_us = engine.transport.now() * 1_000 / 48;
        if let Some(Place::Song {
            entry: there,
            seconds: live,
        }) = live_at(&stream, &stamps_us, engine_us).map(|beats| table.place_beats(beats, None, false))
            && Some(there) == entry
        {
            errors_ms.push((heading(&engine) - live) * 1_000.0);
            measured.insert(there);
        }
    }

    let mut sorted: Vec<f64> = errors_ms.iter().map(|e| e.abs()).collect();
    sorted.sort_by(f64::total_cmp);
    let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
    let mean = errors_ms.iter().sum::<f64>() / errors_ms.len() as f64;
    eprintln!(
        "Studio minus Live over {} settled bursts: mean {mean:+.2} ms; |error| median {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} ms; {relocations} relocations",
        sorted.len(),
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    );
    assert!(sorted.len() > 2_000, "most of the recording was measured: {}", sorted.len());
    assert!(at(1.0) <= 23.0, "the follow error stays within 23 ms: {:.2} ms", at(1.0));
    assert!(at(1.0) <= 3.0, "within the playhead's tolerance once settled: {:.2} ms", at(1.0));
    // Heard together, nearly to the sample: a quarter of a ms (12 samples
    // at 48 kHz) 99 times in 100, and a ms at worst (the clock map still
    // finding the least delay just after a dropout).
    assert!(
        at(0.5) <= 0.1 && at(0.99) <= 0.25,
        "within 0.25 ms settled: median {:.3}, p95 {:.3}, p99 {:.3} ms",
        at(0.5),
        at(0.95),
        at(0.99)
    );
    assert!(at(1.0) <= 1.0, "within a ms at worst: {:.2} ms", at(1.0));
    // Starts, the song change, the jump back and the dropout, a few
    // corrections: not a seek a burst.
    assert!(relocations < 40, "{relocations} relocations");
    let sleeptalker = table
        .songs
        .iter()
        .find(|s| s.title == "Sleeptalker")
        .expect("Sleeptalker in the table");
    assert!(
        measured.contains(&sleeptalker.entry) && sleeptalker.start_beats > transport_link::POINTER_BEATS,
        "measured past MIDI's reach: {measured:?}"
    );
}

// ── Remote: Studio controls Ableton, and follows it ──────────────────────

/// Ableton Live as Studio Follow makes it look: its transport sent every
/// 10 ms, commands taken on a socket of its own. Its clock is the test's.
struct Live {
    commands: std::net::UdpSocket,
    to: std::net::UdpSocket,
    port: u16,
    beats: f64,
    playing: bool,
}

impl Live {
    fn new(port: u16) -> Live {
        let commands = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        commands.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        Live {
            commands,
            to: std::net::UdpSocket::bind("127.0.0.1:0").unwrap(),
            port,
            beats: 0.0,
            playing: false,
        }
    }

    fn command_port(&self) -> u16 {
        self.commands.local_addr().unwrap().port()
    }

    /// The command Studio sent (waiting for it), done.
    fn take(&mut self) -> midi_sync::osc::Command {
        use midi_sync::osc::Command;
        let mut buffer = [0u8; 256];
        let size = self.commands.recv(&mut buffer).expect("a command");
        let command = midi_sync::osc::parse_command(&buffer[..size]).expect("a command");
        match command {
            Command::Play => self.playing = true,
            Command::Stop => self.playing = false,
            Command::Seek { beats } => self.beats = beats,
            Command::PlayAt { beats } => (self.beats, self.playing) = (beats, true),
        }
        command
    }

    /// Nothing was sent.
    fn nothing_sent(&self) -> bool {
        self.commands.set_nonblocking(true).unwrap();
        let none = self.commands.recv(&mut [0u8; 256]).is_err();
        self.commands.set_nonblocking(false).unwrap();
        none
    }

    /// What it sends at `at_us`, as the wire carries it (32-bit floats).
    fn message(&self, at_us: u64) -> midi_sync::osc::Transport {
        let wire = |x: f64| f64::from(x as f32);
        midi_sync::osc::Transport {
            stamp_ms: wire((at_us as f64 / 1_000.0) % midi_sync::osc::STAMP_WRAP_MS),
            beats: wire(self.beats),
            playing: self.playing,
            bpm: 120.0,
            signature: (4, 4),
        }
    }
}

/// The engine following Live over OSC and controlling it, on a manual
/// clock; what its follower must read.
struct Remote {
    engine: Arc<Engine>,
    clock: Clock,
    live: Live,
    expected: midi_sync::osc::OscFollower,
    at: u64,
}

impl Remote {
    /// `ms` of Live, 10 ms at a time: each message sent and heard, the
    /// engine rendered and its link ticked. The first tick the engine's
    /// playhead is within 3 ms of where Live is in song 2 (from beat
    /// 4,100 at 120 bpm).
    fn run(&mut self, ms: u64) -> Option<u64> {
        let mut reached = None;
        if self.at == 0 {
            // The listener binds its port on a thread of its own: what's
            // sent before that is lost.
            until("the OSC port bound", || listens(&self.engine));
        }
        for _ in 0..ms / 10 {
            let before = self.at;
            self.at += 10_000;
            if self.live.playing {
                self.live.beats += 0.01 * 2.0;
            }
            self.clock.set(self.at);
            let sent = self.live.message(self.at);
            let heard = arrived(&self.engine);
            self.live
                .to
                .send_to(&midi_sync::osc::encode(&sent), ("127.0.0.1", self.live.port))
                .unwrap();
            self.expected.message(self.at, sent);
            let want = self.expected.heard(self.at);
            let at = self.at;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            // In before the clock moves on, and sent once: a second one could
            // arrive after, and be stamped as the next message's.
            until("Live's message arrived", || arrived(&self.engine) == heard + 1);
            loop {
                self.engine.link_tick(at);
                let following = self.engine.following();
                if following.position == want.position && following.playing == want.playing {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "Live heard at {at} us: {following:?}, want {want:?}"
                );
                std::thread::yield_now();
            }
            let frames = self.at * 48 / 1_000 - before * 48 / 1_000;
            self.engine.render_into(frames, &mut Vec::new()).unwrap();
            self.engine.link_tick(self.at);
            if reached.is_none() && (heading(&self.engine) - (self.live.beats - 4_100.0) / 2.0).abs() < 0.003 {
                reached = Some(self.at);
            }
        }
        reached
    }
}

/// Studio as Live's remote, with a Live that answers: a bar of song 2
/// clicked (the song gone to, then the place) is sent as the set's exact
/// beat, and Studio's own playhead moves only once Live is heard there;
/// play goes as `play_at` Studio's place; Live moving on its own is
/// followed and nothing is sent back; detached, Studio is its own and
/// sends nothing; attached again, it goes where Live is. How long from a
/// command to the playhead there is printed (Live answering on its next
/// message, as Studio Follow does).
#[test]
fn studio_controls_ableton_and_follows_it_with_no_echo() {
    use midi_sync::osc::Command;
    use setlist::{EntryId, PerformAction};
    let (_root, engine, mut table) = two_sessions();
    for song in &mut table.songs {
        song.note = None;
    }
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("studio remote", clock.clone()).unwrap()));
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let live = Live::new(port);
    run(&engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(
        &engine,
        "transport_link.follow_clock",
        json!({"source": {"kind": "osc", "port": port}}),
    )
    .unwrap();
    run(
        &engine,
        "transport_link.control_remote",
        json!({"remote": {"host": "127.0.0.1", "port": live.command_port()}, "password": transport_link::REMOTE_PASSWORD}),
    )
    .unwrap();
    let mut rig = Remote {
        engine: Arc::new(engine),
        clock,
        live,
        expected: midi_sync::osc::OscFollower::new(),
        at: 0,
    };
    rig.live.beats = 10.0;
    rig.run(200);
    assert_eq!(rig.engine.following().place, Some(Place::Song { entry: 1, seconds: 5.0 }));
    assert_eq!(rig.engine.following().role, transport_link::Role::Remote);

    // Song 2, then bar 3 of it (beat 8 at 120 bpm: 4 s), as a window does.
    rig.engine
        .run(Request {
            by: session::Author::LOCAL,
            action: Action::Perform(PerformAction::GoToSong { entry: EntryId(2) }),
        })
        .unwrap();
    assert_eq!(current(&rig.engine), 1, "Studio stays until Live is heard there");
    assert_eq!(rig.live.take(), Command::Seek { beats: 4_100.0 });
    rig.run(50);
    assert_eq!(current(&rig.engine), 2, "Live heard at song 2: Studio follows it there");
    rig.engine
        .played()
        .execute(transport::TransportAction::Seek { seconds: 4.0 })
        .unwrap();
    assert!(
        (heading(&rig.engine) - 0.0).abs() < 1e-6,
        "not moved before Live is heard: {}",
        heading(&rig.engine)
    );
    let asked_at = rig.at;
    assert_eq!(
        rig.live.take(),
        Command::Seek { beats: 4_108.0 },
        "bar 3 of song 2 is the set's beat 4,108"
    );
    let seeked = rig.run(50).expect("followed to bar 3");
    assert!(!rig.engine.following().asked, "Live heard there: confirmed");
    assert!(!rig.engine.transport.sent().playing);

    rig.engine.played().execute(transport::TransportAction::Play).unwrap();
    assert!(!rig.engine.transport.sent().playing, "not played here until Live plays");
    assert_eq!(rig.live.take(), Command::PlayAt { beats: 4_108.0 });
    rig.run(500);
    assert!(rig.engine.transport.sent().playing);
    let error_ms = (heading(&rig.engine) - (rig.live.beats - 4_100.0) / 2.0) * 1_000.0;
    assert!(error_ms.abs() < 0.25, "playing with Live: {error_ms:.3} ms");
    assert!(rig.live.nothing_sent(), "following Live sent nothing back");

    // A second with nothing from Live (the Wi-Fi gone): Studio plays on, at
    // its own rate, and a press is done here, not sent to nobody.
    let before = heading(&rig.engine);
    for _ in 0..100 {
        rig.at += 10_000;
        rig.live.beats += 0.01 * 2.0;
        rig.clock.set(rig.at);
        rig.engine.render_into(480, &mut Vec::new()).unwrap();
        rig.engine.link_tick(rig.at);
    }
    assert_eq!(rig.engine.following().lock, Some(Lock::Lost));
    assert!(rig.engine.transport.sent().playing, "the song goes on");
    assert!(
        (heading(&rig.engine) - before - 1.0).abs() < 0.01,
        "{before} to {}",
        heading(&rig.engine)
    );
    assert_eq!(rig.engine.transport.sent().play_rate, 1.0);
    rig.engine.played().execute(transport::TransportAction::Stop).unwrap();
    assert!(!rig.engine.transport.sent().playing, "stopped by hand, here");
    assert!(rig.live.nothing_sent());
    rig.run(500);
    assert!(rig.engine.transport.sent().playing, "Live heard again: with it again");
    let error_ms = (heading(&rig.engine) - (rig.live.beats - 4_100.0) / 2.0) * 1_000.0;
    assert!(error_ms.abs() < 0.25, "playing with Live again: {error_ms:.3} ms");

    // Live moves on its own: followed, nothing sent back.
    rig.live.beats = 4_120.0;
    let jumped = rig.at;
    let followed = rig.run(100).expect("followed Live's own jump");
    assert!(rig.live.nothing_sent(), "no echo of Live's own move");
    eprintln!(
        "command to Studio there: seek {:.0} ms, Live's own jump {:.0} ms (Live answering on its next message, 10 ms)",
        (seeked - asked_at) as f64 / 1e3,
        (followed - jumped) as f64 / 1e3
    );

    // Detached: Studio's own; nothing sent, Live not followed.
    run(&rig.engine, "transport_link.detach", json!({})).unwrap();
    assert!(
        rig.engine.following().detached || {
            rig.run(10);
            rig.engine.following().detached
        }
    );
    rig.engine.played().execute(transport::TransportAction::Stop).unwrap();
    rig.engine
        .played()
        .execute(transport::TransportAction::Seek { seconds: 1.0 })
        .unwrap();
    rig.run(200);
    assert!(rig.live.nothing_sent(), "detached, nothing goes to Live");
    assert!(rig.live.playing, "Live plays on");
    assert!(
        !rig.engine.transport.sent().playing && (heading(&rig.engine) - 1.0).abs() < 1e-6,
        "Studio where it was put: {}",
        heading(&rig.engine)
    );
    assert_eq!(rig.engine.following().health(), transport_link::Health::Off);
    assert_eq!(rig.engine.transport.sent().play_rate, 1.0, "at its own rate, not the pull's");

    // Attached again: where Live is, nothing pushed.
    run(&rig.engine, "transport_link.attach", json!({})).unwrap();
    let live_seconds = |live: &Live| (live.beats - 4_100.0) / 2.0;
    rig.run(50);
    assert!(rig.live.nothing_sent(), "attaching pushes nothing");
    assert!(rig.engine.transport.sent().playing);
    assert!(
        (heading(&rig.engine) - live_seconds(&rig.live)).abs() < 0.003,
        "with Live again: {} for {}",
        heading(&rig.engine),
        live_seconds(&rig.live)
    );
    assert_eq!(rig.engine.following().health(), transport_link::Health::Good);
}

/// The mode selector's one move, round the three: set up as Live's remote
/// in one `set_link_mode`, then detached (Studio's own, Live left alone),
/// follow (with Live again, nothing sent), remote (Studio's play goes to
/// Live), detached and back to remote: each the mode alone, the port and
/// the remote kept.
#[test]
fn follow_remote_and_detached_are_one_move_each_and_keep_their_settings() {
    use midi_sync::osc::Command;
    let (_root, engine, mut table) = two_sessions();
    for song in &mut table.songs {
        song.note = None;
    }
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("studio modes", clock.clone()).unwrap()));
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let live = Live::new(port);
    run(&engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(&engine, "transport_link.set_link_mode", json!({"mode": "remote", "port": port, "host": "127.0.0.1", "remote_port": live.command_port(), "password": transport_link::REMOTE_PASSWORD})).unwrap();
    let mut rig = Remote {
        engine: Arc::new(engine),
        clock,
        live,
        expected: midi_sync::osc::OscFollower::new(),
        at: 0,
    };
    rig.live.beats = 10.0;
    rig.live.playing = true;
    rig.run(200);
    let mode = |rig: &Remote| rig.engine.following().link_mode();
    let live_seconds = |live: &Live| (live.beats - 0.0) / 2.0;
    assert_eq!(mode(&rig), transport_link::LinkMode::Remote);
    assert!(rig.engine.transport.sent().playing, "with Live, playing");

    // Detached: Studio's own transport; Live left alone.
    run(&rig.engine, "transport_link.set_link_mode", json!({"mode": "detached"})).unwrap();
    rig.run(10);
    assert_eq!(mode(&rig), transport_link::LinkMode::Detached);
    rig.engine.played().execute(transport::TransportAction::Stop).unwrap();
    rig.engine
        .played()
        .execute(transport::TransportAction::Seek { seconds: 1.0 })
        .unwrap();
    rig.run(200);
    assert!(rig.live.nothing_sent() && rig.live.playing, "Live untouched, playing on");
    assert!(
        !rig.engine.transport.sent().playing && (heading(&rig.engine) - 1.0).abs() < 1e-6,
        "Studio its own: {}",
        heading(&rig.engine)
    );

    // Follow: where Live is again; Studio's own play isn't sent.
    run(&rig.engine, "transport_link.set_link_mode", json!({"mode": "follow"})).unwrap();
    rig.run(50);
    assert_eq!(mode(&rig), transport_link::LinkMode::Follow);
    assert!(
        rig.engine.transport.sent().playing && (heading(&rig.engine) - live_seconds(&rig.live)).abs() < 0.003,
        "rejoined Live: {} for {}",
        heading(&rig.engine),
        live_seconds(&rig.live)
    );
    assert!(rig.live.nothing_sent(), "following sends nothing");

    // Remote: the remote kept, Studio's stop goes to Live.
    run(
        &rig.engine,
        "transport_link.set_link_mode",
        json!({"mode": "remote", "password": transport_link::REMOTE_PASSWORD}),
    )
    .unwrap();
    rig.run(10);
    assert_eq!(mode(&rig), transport_link::LinkMode::Remote);
    rig.engine.played().execute(transport::TransportAction::Stop).unwrap();
    assert_eq!(rig.live.take(), Command::Stop, "a command goes to Live");

    // Detached and back to remote: as it was, where Live is.
    run(&rig.engine, "transport_link.set_link_mode", json!({"mode": "detached"})).unwrap();
    rig.run(50);
    run(
        &rig.engine,
        "transport_link.set_link_mode",
        json!({"mode": "remote", "password": transport_link::REMOTE_PASSWORD}),
    )
    .unwrap();
    rig.run(50);
    assert_eq!(mode(&rig), transport_link::LinkMode::Remote);
    assert!(rig.live.nothing_sent(), "switching pushes nothing to Live");
    assert!(
        (heading(&rig.engine) - live_seconds(&rig.live)).abs() < 0.003,
        "with Live: {} for {}",
        heading(&rig.engine),
        live_seconds(&rig.live)
    );
}

/// Studio a remote, Live playing on its own from one song straight into
/// the next (the recital's intro into Drive To LA: one timeline, no gap,
/// the next song starting on the beat the one before ends): Studio goes to
/// the next song and plays on at Live's place, and sends Live nothing.
#[test]
fn live_playing_from_one_song_into_the_next_is_followed_and_nothing_is_sent() {
    let (_root, engine, mut table) = two_sessions();
    // Song 1 at beats 0 to 16, song 2 straight after, 16 to 32 (8 s each at 120 bpm).
    table.songs[0].end_beats = 16.0;
    (table.songs[1].start_beats, table.songs[1].end_beats) = (16.0, 32.0);
    for song in &mut table.songs {
        song.note = None;
    }
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("studio remote across", clock.clone()).unwrap()));
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let live = Live::new(port);
    run(&engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(
        &engine,
        "transport_link.follow_clock",
        json!({"source": {"kind": "osc", "port": port}}),
    )
    .unwrap();
    run(
        &engine,
        "transport_link.control_remote",
        json!({"remote": {"host": "127.0.0.1", "port": live.command_port()}, "password": transport_link::REMOTE_PASSWORD}),
    )
    .unwrap();
    let mut rig = Remote {
        engine: Arc::new(engine),
        clock,
        live,
        expected: midi_sync::osc::OscFollower::new(),
        at: 0,
    };
    // Live playing in song 1, two seconds before its end.
    (rig.live.beats, rig.live.playing) = (12.0, true);
    rig.run(500);
    assert_eq!(current(&rig.engine), 1);
    assert!(rig.engine.transport.sent().playing, "playing with Live in song 1");
    // On past beat 16 into song 2, a step at a time, never stopping.
    let mut stopped_at = None;
    for _ in 0..300 {
        rig.run(10);
        if stopped_at.is_none() && !rig.engine.transport.sent().playing {
            stopped_at = Some(rig.live.beats);
        }
    }
    assert_eq!(stopped_at, None, "Studio stopped on its own at Live's beat {stopped_at:?}");
    assert!(rig.live.nothing_sent(), "following Live from song to song sent Live nothing");
    assert!(rig.live.playing, "Live plays on");
    assert_eq!(current(&rig.engine), 2, "Studio went to song 2 with Live");
    assert!(rig.engine.session_folder().unwrap().ends_with("Song 2"));
    let live_seconds = (rig.live.beats - 16.0) / 2.0;
    let error_ms = (heading(&rig.engine) - live_seconds) * 1_000.0;
    assert!(
        error_ms.abs() < 1_000.0 * transport_link_tolerance(),
        "at Live's place in song 2: {error_ms:.2} ms"
    );
}

/// Following OSC, the playhead is put right past this (the engine's 30 ms).
fn transport_link_tolerance() -> f64 {
    0.030
}

/// What's heard from Studio lines up with what's heard from Live: with
/// Live's output latency set (`set_follow_offset`, 6 ms) and Studio's
/// offline output none, Studio's playhead runs 6 ms behind the place Live
/// sends, settled within the playhead's tolerance and pulled in by rate
/// (no seek after the start). The offset is saved in the setlist's
/// follow table when one was read.
#[test]
fn the_follow_lines_up_what_is_heard_from_both() {
    let (root, engine, mut table) = two_sessions();
    for song in &mut table.songs {
        song.note = None;
    }
    let file = root.path().join("dec7.arrangement.json");
    std::fs::write(&file, serde_json::to_string(&table).unwrap()).unwrap();
    engine.keep_follow_table(file.clone());
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("studio follow offset", clock.clone()).unwrap()));
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let live = Live::new(port);
    run(&engine, "transport_link.set_arrangement", json!({"arrangement": table})).unwrap();
    run(
        &engine,
        "transport_link.follow_clock",
        json!({"source": {"kind": "osc", "port": port}}),
    )
    .unwrap();
    run(&engine, "transport_link.set_follow_offset", json!({"ms": 6.0})).unwrap();
    let saved: Arrangement = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved.follow_offset_ms, 6.0, "saved with the follow table");
    let mut rig = Remote {
        engine: Arc::new(engine),
        clock,
        live,
        expected: midi_sync::osc::OscFollower::new(),
        at: 0,
    };
    (rig.live.beats, rig.live.playing) = (4.0, true);
    rig.run(1_000);
    assert!(rig.engine.transport.sent().playing);
    let error_ms = (heading(&rig.engine) - rig.live.beats / 2.0) * 1_000.0;
    assert!((error_ms + 6.0).abs() < 0.25, "6 ms behind the place sent: {error_ms:.3} ms");
    assert_eq!(rig.engine.following().seeks, 1, "only the start was a seek");
}

/// The programmed show slaved to a fake Live (its MIDI clock and Song
/// Position Pointer, nothing else), in reference mode as the show's
/// launcher starts: dark until Live plays, then each cue on its beat as
/// the clock carries Studio's playhead (rendered along with the ticks, so
/// nothing is located), and held where Live stops.
#[test]
fn the_programmed_show_follows_live_s_clock_in_reference_mode() {
    let engine = offline();
    engine.project.execute_all(follow_support::lit_song().building_actions()).unwrap();
    run(&engine, "transport.set_metronome", json!({"on": false})).unwrap();
    engine.hear(setlist::Hearing::Reference).unwrap();
    let mut rig = Rig::on(engine, "midi_clock", "show");
    let lights = |engine: &Engine| engine.lights().and_then(|l| l.universe(1).copied()).unwrap_or([0; 512]);
    // Live at its start, stopped.
    rig.send(0, &pointer(0.0));
    rig.tick(0);
    assert!(!rig.playing());
    assert!(lights(&rig.engine).iter().all(|level| *level == 0), "dark while Live is stopped");
    rig.send(10, &[0xfb]);
    let following = rig.tick(10);
    assert_eq!(following.lock, Some(Lock::Locked));
    assert!(rig.playing(), "Live's continue starts Studio's transport");
    // 120 bpm: a tick every 20,833 µs, 1,000 frames at 48 kHz. Each
    // reading: (seconds, Left's dimmer and red, Right's dimmer and blue).
    let mut readings = Vec::new();
    for k in 1..=24 * 8u64 {
        let at = 10 + k * 1_000_000 / 48;
        rig.send(at, &[0xf8]);
        rig.tick(at);
        rig.render(1_000);
        if k % 12 == 0 {
            let u = lights(&rig.engine);
            readings.push((rig.at(), [u[0], u[1], u[8], u[11]]));
        }
    }
    let at = |seconds: f64| {
        readings
            .iter()
            .find(|(at, _)| (*at - seconds).abs() < 0.13)
            .map(|(_, levels)| *levels)
            .unwrap_or_else(|| panic!("no reading at {seconds} s: {readings:?}"))
    };
    assert!((rig.at() - 4.0).abs() < 0.01, "carried to beat 8 by the clock: {:.3}", rig.at());
    assert_eq!(at(0.5), [0, 0, 0, 0], "dark before the item (1 s): {readings:?}");
    let red = at(2.5);
    assert!(
        red[0] > 250 && red[1] > 250 && red[2] == 0,
        "Left full red, Right not yet: {readings:?}"
    );
    let blue = at(3.5);
    assert!(
        (110..145).contains(&blue[2]) && blue[3] > 250,
        "Right blue at half from beat 6: {readings:?}"
    );
    // Live stops: Studio stops where it is, the stage held as it was.
    let held = lights(&rig.engine);
    rig.send(10 + 24 * 8 * 1_000_000 / 48 + 1_000, &[0xfc]);
    rig.tick(10 + 24 * 8 * 1_000_000 / 48 + 1_000);
    assert!(!rig.playing(), "Live's stop is followed");
    rig.render(4_800);
    assert_eq!(lights(&rig.engine)[8], held[8], "held where it stopped");
}

#[test]
fn leaving_a_clock_restores_the_songs_own_tempo() {
    let rig = Rig::new("midi_clock", "clock");
    let engine = &rig.engine;
    engine
        .project
        .execute(tempo_map::TempoAction::SetSongTempo { bpm: 91.0 }.into())
        .unwrap();
    engine
        .transport
        .execute(transport::TransportAction::SetTempo { bpm: 125.0 })
        .unwrap();
    assert_eq!(engine.transport.sent().bpm, 125.0);
    run(engine, "transport_link.set_link_mode", json!({"mode": "detached"})).unwrap();
    assert_eq!(engine.transport.sent().bpm, 91.0);
}
