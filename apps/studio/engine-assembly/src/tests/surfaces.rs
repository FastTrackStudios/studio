//! Control surfaces in the engine: a fader of the surface's moves its
//! groups and writes its automation as the mixer's own does, its motors
//! follow what plays, one on the network is heard and answered, a control
//! is learned from whatever controller it's on, and they're all there when
//! the engine is opened again.

use std::sync::Arc;

use automation::{AutomationAction, Mode, ModeOwner};
use control_surface::{Surface, SurfaceAction, SurfaceError, Target, Wire};
use mackie_control::{mcu, taper};
use midi_ports::{Clock, fake::Computer};
use mixer::MixerAction;
use parameters::{Address, Holder, strip};
use project::Project as _;
use surface_host::osc::{self, Argument, Message};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

use super::studio_parts;
use crate::{Config, Engine, Output};

/// Four tracks, and no surface.
fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    let add = |n| TrackAction::AddTrack {
        track: Track::new(TrackId(n), format!("Track {n}")),
    };
    engine.project.execute_all((1..=4).map(|n| add(n).into()).collect()).unwrap();
    engine
}

fn run(engine: &Engine, action: impl Into<actions::Action>) -> Result<(), actions::Refusal> {
    let by = session::Author::LOCAL;
    engine.run(actions::Request { by, action: action.into() }).map(drop)
}

/// A surface as a person adds one: its controls are its wire's.
fn add(engine: &Engine, wire: Wire, (input, output): (Option<&str>, Option<&str>)) -> Result<(), actions::Refusal> {
    let surface = Surface {
        controls: Vec::new(),
        mappings: Vec::new(),
        ..surface_host::profile(wire, "desk", input.map(str::to_owned), output.map(str::to_owned))
    };
    run(engine, SurfaceAction::AddSurface { surface })
}

fn hand(engine: &Engine, bytes: &[u8]) {
    let refused = engine.surface_bytes("desk", bytes);
    assert!(refused.is_empty(), "{bytes:x?}: {refused:?}");
}

fn gain(engine: &Engine, track: u64) -> f64 {
    engine.project.state().mixer.strip(TrackId(track)).gain
}

fn lane(engine: &Engine, name: &'static str) -> Option<automation::Envelope> {
    let on = Address::new(Holder::Track(1), name);
    engine.project.state().automation.on(&on).cloned()
}

/// Track 1 in `mode`, playing.
fn playing(engine: &Engine, mode: Mode) {
    let owner = ModeOwner::Track(TrackId(1));
    run(engine, AutomationAction::SetTrackMode { owner, mode }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_wav(4_800).unwrap();
}

/// Touch fader 1 (`on`), or let go of it.
fn touch(on: bool) -> [u8; 3] {
    [0x90, 0x68, if on { 127 } else { 0 }]
}

/// A group's faders keep their distance, moved from the surface as from the
/// mixer, in one step back; suspended, the surface's moves its own alone.
#[test]
fn a_surfaces_fader_moves_its_group() {
    let engine = engine();
    add(&engine, Wire::Mackie, (None, None)).unwrap();
    let id = group::GroupId(1);
    let member = |n| group::GroupAction::AddMember {
        id,
        track: TrackId(n),
        role: group::Role::Both,
    };
    let create = group::GroupAction::CreateGroup {
        id,
        name: "Drums".into(),
        linked: None,
    };
    let quieter = MixerAction::SetVolume {
        id: TrackId(2).into(),
        gain: 0.5,
    };
    engine
        .project
        .execute_all(vec![quieter.into(), create.into(), member(1).into(), member(2).into()])
        .unwrap();
    hand(&engine, &mcu::encode_fader(0, 10_000));
    let led = taper::fader_to_volume(10_000);
    assert!((gain(&engine, 1) - led).abs() < 1e-9);
    assert!((gain(&engine, 2) - led / 2.0).abs() < 1e-3, "its group: {}", gain(&engine, 2));
    assert_eq!(gain(&engine, 3), 1.0);
    run(&engine, group::GroupAction::SetGanging { on: false }).unwrap();
    let was = gain(&engine, 2);
    hand(&engine, &mcu::encode_fader(0, 4_000));
    assert_eq!(gain(&engine, 2), was, "alone");
}

/// Flipped, a hand on a fader rides the pan it's on, and not the volume.
#[test]
fn a_flipped_fader_writes_the_pan() {
    let engine = engine();
    add(&engine, Wire::Mackie, (None, None)).unwrap();
    playing(&engine, Mode::Touch);
    hand(&engine, &[0x90, 0x32, 127]);
    hand(&engine, &touch(true));
    hand(&engine, &mcu::encode_fader(0, 16_383));
    engine.render_wav(4_800).unwrap();
    hand(&engine, &touch(false));
    let pan = lane(&engine, strip::PAN).expect("a pass of the pan's");
    assert!(pan.points.iter().any(|point| (point.value - 1.0).abs() < 1e-3), "{:?}", pan.points);
    assert_eq!(lane(&engine, strip::VOLUME), None);
}

/// The five buttons say how every hand writes, and shift with one of them
/// nothing else.
#[test]
fn the_mode_buttons_are_the_writers() {
    let engine = engine();
    add(&engine, Wire::Mackie, (None, None)).unwrap();
    use mcu::Button as B;
    for (button, mode) in [
        (B::AutoRead, Some(Mode::Read)),
        (B::AutoTouch, Some(Mode::Touch)),
        (B::AutoLatch, Some(Mode::Latch)),
        (B::AutoWrite, Some(Mode::Write)),
        (B::AutoTrim, None),
    ] {
        let [status, note, _] = mcu::encode_button_led(button, true);
        hand(&engine, &[status, note, 127]);
        hand(&engine, &[status, note, 0]);
        assert_eq!(engine.writing.writer.overriding(), mode, "{note:x}");
    }
}

/// A knob with no touch sense and no motor: it writes nothing till it comes
/// to where the fader is heard, then one pass with no jump in it, that ends
/// by itself once it's still. On another bank it's to come to it again.
#[test]
fn a_knob_picks_up_before_it_writes() {
    let engine = engine();
    add(&engine, Wire::Midi, (None, None)).unwrap();
    run(&engine, learn(1)).unwrap();
    let knob = |value| [0xb0, 7, value];
    hand(&engine, &knob(3));
    playing(&engine, Mode::Touch);
    let unity = (taper::volume_to_fader(1.0) >> 7) as u8;
    for value in [5, 40, 60] {
        hand(&engine, &knob(value));
    }
    engine.writing_tick();
    assert_eq!(lane(&engine, strip::VOLUME), None, "not come to it yet");
    assert_eq!(gain(&engine, 1), 1.0);

    // By steps: no more than one of them is ever jumped.
    let mut last = 1.0_f64;
    for value in [unity, unity - 6, unity - 12] {
        hand(&engine, &knob(value));
        engine.render_wav(2_400).unwrap();
    }
    // Still for less than half a second, it's held; then let go of.
    use automation_writing::Writer as _;
    let at = engine.hear_transport();
    let still_for = |seconds| {
        engine.writing.writer.expire(at, engine.writing.clock() + seconds);
        engine.writing_tick();
        lane(&engine, strip::VOLUME)
    };
    assert_eq!(still_for(0.3), None, "still in hand");
    let written = still_for(0.6).expect("a pass, ended by itself");
    let least = written.points.iter().map(|point| point.value).fold(f64::MAX, f64::min);
    let there = taper::fader_to_volume(u16::from(unity - 12) << 7 | u16::from(unity - 12));
    assert!((least - there).abs() < 0.02, "{least} for {there}");
    for point in &written.points {
        assert!((point.value - last).abs() < 0.5, "a jump: {:?}", written.points);
        last = point.value;
    }
}

fn learn(track: u64) -> SurfaceAction {
    SurfaceAction::LearnControl {
        surface: None,
        target: Target::Move {
            call: action_call::Call::new("mixer.set_volume").with("id", action_call::Value::Uint(track)),
            argument: "gain".into(),
            shows: Some(control_surface::Shows::Volume),
        },
        guard: control_surface::Guard::Once,
    }
}

/// The motors are where the song plays the faders, and a fader moved under
/// an envelope that's only read sets the level that sounds there.
#[test]
fn motors_follow_an_envelope() {
    let engine = engine();
    add(&engine, Wire::Mackie, (None, None)).unwrap();
    let half = MixerAction::SetVolume {
        id: TrackId(1).into(),
        gain: 0.5,
    };
    let envelope = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.5)],
        ..automation::Envelope::new(automation::EnvelopeId(1), Address::new(Holder::Track(1), strip::VOLUME))
    };
    let read = AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TrackId(1)),
        mode: Mode::Read,
    };
    engine
        .project
        .execute_all(vec![half.into(), AutomationAction::AddEnvelope { envelope }.into(), read.into()])
        .unwrap();
    let motor = mcu::encode_fader(0, taper::volume_to_fader(0.25)).to_vec();
    assert!(engine.surface_feedback("desk").contains(&motor), "both together, as it sounds");
    let pos = taper::volume_to_fader(0.125);
    hand(&engine, &mcu::encode_fader(0, pos));
    assert!((gain(&engine, 1) - 0.25).abs() < 1e-3, "{}", gain(&engine, 1));
}

/// A surface on the network moves the strips and hears what changes, on a
/// port of this computer's own; another device's packets do nothing.
#[test]
fn a_surface_on_the_network_is_heard_and_answered() {
    let engine = engine();
    let device = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    device.set_nonblocking(true).unwrap();
    let own = device.local_addr().unwrap().to_string();
    // A port that's free: asked for, and let go of.
    let heard = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    for bad in ["nowhere", own.as_str()] {
        let refused = add(&engine, Wire::Osc, (Some(bad), None));
        let no_address = actions::Refusal::ControlSurface(SurfaceError::NoAddress { address: bad.to_owned() });
        assert_eq!(refused.unwrap_err().to_string(), no_address.to_string());
        assert!(engine.control_surfaces().all().is_empty(), "not added");
    }
    add(&engine, Wire::Osc, (Some(&heard), Some(&own))).unwrap();
    let say = |address: &str, value| {
        let message = Message {
            address: address.into(),
            arguments: vec![Argument::Number(value)],
        };
        device.send_to(&osc::encode(&message), &heard).unwrap();
    };
    say("/strip/2/volume", 0.5);
    device.send_to(b"not a message", &heard).unwrap();
    say("/strip/3/mute", 1.0);
    engine.surface_tick();
    let state = engine.project.state();
    assert!(state.mixer.strip(TrackId(2)).gain < 1.0);
    assert!(state.mixer.strip(TrackId(3)).muted);
    let mut packet = [0; 2_048];
    let told: Vec<Message> = std::iter::from_fn(|| device.recv(&mut packet).ok().map(|size| osc::decode(&packet[..size])))
        .flatten()
        .collect();
    let is = |address: &str, value| {
        let said = Message {
            address: address.into(),
            arguments: vec![value],
        };
        assert!(told.contains(&said), "{address}: {told:?}");
    };
    is("/strip/2/name", Argument::Text("Track 2".into()));
    is("/strip/3/mute", Argument::Number(1.0));
    run(&engine, SurfaceAction::RemoveSurface { id: "desk".into() }).unwrap();
    std::net::UdpSocket::bind(&heard).expect("its port is free again");
}

/// Something waits for a control, and the first one moved on any input is
/// it: that controller is a surface from then on, and is there again with
/// what it learned when the engine next opens.
#[test]
fn a_control_is_learned_from_any_controller_and_kept() {
    let folder = tempfile::tempdir().unwrap();
    let kept = folder.path().join("settings").join("control-surfaces.json");
    let computer = Computer::new();
    let mut knobs = computer.source("studio test knobs", "Knobs");
    let _keys = computer.source("studio test keyboard", "Keys");
    let open = || {
        let engine = engine();
        engine.open_surfaces(kept.clone());
        engine.open_midi(Arc::new(computer.stepped("studio engine tests", Clock::manual(0)).unwrap()));
        engine.surface_tick();
        engine
    };
    let engine = open();
    assert!(engine.control_surfaces().all().is_empty());
    knobs.send(&[0xb0, 21, 10]);
    engine.surface_tick();
    assert!(engine.control_surfaces().all().is_empty(), "nothing waits for it");

    run(&engine, learn(3)).unwrap();
    engine.surface_tick();
    knobs.send(&[0xf8]);
    knobs.send(&[0xb0, 21, 12]);
    engine.surface_tick();
    let surfaces = engine.control_surfaces();
    assert_eq!(surfaces.learning(), None);
    let [surface] = surfaces.all() else {
        panic!("one: {surfaces:?}");
    };
    assert_eq!((surface.name.as_str(), surface.mappings.len()), ("Knobs", 1));
    drop(engine);

    let engine = open();
    assert_eq!(engine.control_surfaces().all(), surfaces.all());
    knobs.send(&[0xb0, 21, 127]);
    knobs.send(&[0xb0, 21, 60]);
    engine.surface_tick();
    assert!(gain(&engine, 3) != 1.0, "it's the knob's, past unity");
    // Taken away, it's gone for good.
    let id = surfaces.all()[0].id.clone();
    run(&engine, SurfaceAction::RemoveSurface { id }).unwrap();
    drop(engine);
    assert!(open().control_surfaces().all().is_empty());
}

/// A Mackie desk's transport asks the window for what only it can do (its
/// recording checks, its markers), once, and the desk's lights follow what
/// plays.
#[test]
fn a_desks_buttons_reach_the_window_and_are_lit_by_what_plays() {
    use mcu::Button;
    let engine = engine();
    add(&engine, Wire::Mackie, (None, None)).unwrap();
    engine.surface_tick();
    let lit = |on| mcu::encode_button_led(Button::Play, on).to_vec();
    assert!(engine.surface_feedback("desk").contains(&lit(false)));
    let press = |button| hand(&engine, &[0x90, mcu::note_for_button(button), 0x7f]);
    press(Button::Record);
    press(Button::Marker);
    let asked: Vec<String> = engine
        .asked_of_the_window()
        .iter()
        .map(|action| action.name().to_string())
        .collect();
    assert_eq!(asked, ["command.toggle_recording", "command.insert_marker"]);
    assert!(engine.asked_of_the_window().is_empty(), "once");
    press(Button::Play);
    assert!(engine.transport.sent().playing);
    engine.surface_tick();
    assert!(engine.surface_feedback("desk").contains(&lit(true)));
}

/// Whatever a set is played by can be put on a button.
#[test]
fn every_perform_action_is_bindable() {
    let perform: Vec<String> = actions::CATALOG
        .iter()
        .map(|entry| entry.name.to_string())
        .filter(|name| name.starts_with("perform."))
        .collect();
    assert!(perform.len() > 20, "{perform:?}");
    let engine = engine();
    add(&engine, Wire::Midi, (None, None)).unwrap();
    for (n, name) in (0..).zip(perform) {
        let learn = SurfaceAction::LearnControl {
            surface: None,
            target: Target::Run {
                call: action_call::Call::new(name.as_str()),
            },
            guard: control_surface::Guard::HOLD,
        };
        run(&engine, learn).unwrap_or_else(|why| panic!("{name}: {why}"));
        hand(&engine, &[0x90, n, 0x7f]);
        assert_eq!(
            engine.control_surfaces().learned(&action_call::Call::new(name.as_str())).count(),
            1,
            "{name}"
        );
    }
}
