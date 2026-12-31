//! The device hosts, served: every `midi_device.*`, `control_surface.*`
//! and `transport_link.*` name runs (with no MIDI ports open, settings are
//! kept for when they are); a Mackie Control surface through the engine's
//! byte interface moves the banked track's fader and is moved by it; and,
//! on the computer's own virtual ports (CoreMIDI, ALSA), a MIDI clock is
//! followed and one is led.

use super::studio_parts;
use crate::{Config, Engine, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use mackie_control::{mcu, taper};
use project::Project as _;
use serde_json::{Value, json};
use track::{Track, TrackId};

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

fn desk() -> Value {
    serde_json::to_value(surface_host::mackie_control_profile("desk", None, None)).unwrap()
}

fn sample(name: &str) -> Option<Value> {
    Some(match name {
        "midi_device.enable_input" => json!({"port": "in:Keys", "enabled": true}),
        "midi_device.set_input_channels" => json!({"port": "in:Keys", "channels": 1}),
        "midi_device.map_input_channel" => json!({"port": "in:Keys", "to": 10}),
        "midi_device.set_input_sync" => json!({"port": "in:Keys", "clock": true, "transport": true}),
        "midi_device.enable_output" => json!({"port": "out:Synth", "enabled": true}),
        "midi_device.set_output_sync" => json!({"port": "out:Synth", "clock": true, "transport": false}),
        "midi_device.set_patch_lead" => json!({"port": "out:Synth", "ms": 120}),
        "midi_device.virtual_note" => json!({"note": 60, "velocity": 100, "channel": 1, "on": true}),
        "midi_device.virtual_control" => json!({"controller": 64, "value": 127, "channel": 1}),
        "midi_device.virtual_bend" => json!({"value": 4096, "channel": 1}),
        "control_surface.add_surface" => json!({"surface": {"id": "other", "name": "Other", "controls": [], "bank_size": 8}}),
        "control_surface.remove_surface" => json!({"id": "desk"}),
        "control_surface.map_control" => {
            json!({"surface": "desk", "mapping": {"control": "select1", "modifiers": ["shift"], "target": {"does": "run", "call": {"action": "transport.play"}}}})
        }
        "control_surface.set_guard" => json!({"call": {"action": "transport.stop"}, "guard": {"press": "hold", "ms": 600}}),
        "control_surface.unmap_control" => json!({"surface": "desk", "control": "fader1"}),
        "control_surface.bank_surface" => json!({"surface": "desk", "by": 8}),
        "control_surface.go_to_zone" => json!({"surface": "desk", "zone": "home"}),
        "control_surface.set_flip" => json!({"surface": "desk", "on": true}),
        "control_surface.learn_control" => {
            json!({"target": {"does": "move", "call": {"action": "mixer.set_volume", "id": 1}, "argument": "gain"}})
        }
        "control_surface.cancel_learn" => json!({}),
        "control_surface.hear_control" => json!({"surface": "desk", "control": {"id": "cc1.7", "kind": "knob"}}),
        "transport_link.follow_clock" => json!({"source": {"kind": "midi_clock", "port": "in:Clock"}}),
        "transport_link.lead_clock" => json!({"outputs": [{"kind": "midi_clock", "port": "out:Synth"}]}),
        "transport_link.free_clock" => json!({}),
        "transport_link.set_clock_offset" => json!({"seconds": -3600.0}),
        "transport_link.set_follow_offset" => json!({"ms": 11.6}),
        "transport_link.set_frame_rate" => json!({"rate": "ebu25"}),
        "transport_link.set_arrangement" => json!({"arrangement": {"tempo": [{"beats": 0.0, "seconds": 0.0, "bpm": 120.0}], "songs": []}}),
        "transport_link.control_remote" => json!({}),
        "transport_link.set_link_role" => json!({"role": "local"}),
        "transport_link.set_link_mode" => json!({"mode": "detached"}),
        "transport_link.detach" | "transport_link.attach" => json!({}),
        // Both wait on the network: a wait of none is refused by the
        // contract's own rule before anything is sent (connect_ableton.rs
        // has them against a Live on this machine).
        "transport_link.connect_ableton" => json!({"host": "127.0.0.1", "seconds": 0.0}),
        "transport_link.find_ableton" => json!({"seconds": 0.0}),
        _ => return None,
    })
}

#[test]
fn every_device_host_name_is_served() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| matches!(e.name.contract, "midi_device" | "control_surface" | "transport_link"))
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 35, "{names:?}");
    let mut problems = Vec::new();
    for name in &names {
        let engine = offline();
        run(&engine, "control_surface.add_surface", json!({"surface": desk()})).unwrap();
        // Detaching and attaching need something followed.
        run(
            &engine,
            "transport_link.follow_clock",
            sample("transport_link.follow_clock").unwrap(),
        )
        .unwrap();
        let Some(value) = sample(name) else {
            problems.push(format!("{name}: no sample: serve it and give it one"));
            continue;
        };
        // A control is heard only while something waits for one.
        if name == "control_surface.hear_control" {
            run(
                &engine,
                "control_surface.learn_control",
                sample("control_surface.learn_control").unwrap(),
            )
            .unwrap();
        }
        match run(&engine, name, value) {
            Ok(Some(_)) => {}
            // Refused by its own rule: it reached the link, so it's served.
            Err(Refusal::TransportLink(transport_link::LinkError::NotAWait { .. })) if name.ends_with("_ableton") => {}
            // No ports open here, nothing to play into: the keyboard's own
            // refusal (virtual_keyboard.rs plays it with the ports open).
            Err(Refusal::MidiDevice(midi_device::MidiDeviceError::Driver { .. })) if name.starts_with("midi_device.virtual_") => {}
            Err(Refusal::Action(ActionError::NotServed { .. })) => problems.push(format!("{name}: not served")),
            other => problems.push(format!("{name}: {other:?}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_port_s_settings_asked_before_the_ports_open_are_kept() {
    let engine = offline();
    let state = run(&engine, "midi_device.map_input_channel", json!({"port": "in:Keys", "to": 10}))
        .unwrap()
        .unwrap();
    assert_eq!(state["inputs"]["in:Keys"]["map_to"], json!(10));
    let refused = run(&engine, "midi_device.map_input_channel", json!({"port": "in:Keys", "to": 17}));
    assert!(
        matches!(
            refused,
            Err(Refusal::MidiDevice(midi_device::MidiDeviceError::BadChannel { channel: 17 }))
        ),
        "{refused:?}"
    );
}

/// Three tracks and the desk.
fn three_tracks() -> Engine {
    let engine = offline();
    for n in 1..=3 {
        run(
            &engine,
            "track.add_track",
            json!({"track": Track::new(TrackId(n), format!("Track {n}"))}),
        )
        .unwrap();
    }
    run(&engine, "control_surface.add_surface", json!({"surface": desk()})).unwrap();
    engine
}

#[test]
fn a_mackie_fader_moves_the_banked_track_and_a_change_elsewhere_moves_the_motor() {
    let engine = three_tracks();
    assert!(
        engine.surface_bytes("desk", &mcu::encode_fader(1, 12_000)).is_empty(),
        "run without a refusal"
    );
    let gain = engine.project.state().mixer.strip(TrackId(2)).gain;
    assert!((gain - taper::fader_to_volume(12_000)).abs() < 1e-12, "fader 2 is track 2: {gain}");
    assert!(!engine.surface_feedback("desk").is_empty(), "everything, the first time");
    run(&engine, "mixer.set_volume", json!({"id": 1, "gain": 0.5})).unwrap();
    assert_eq!(
        engine.surface_feedback("desk"),
        [mcu::encode_fader(0, taper::volume_to_fader(0.5)).to_vec()]
    );
    // Channel right: through the dispatch, the desk banked by one.
    assert!(engine.surface_bytes("desk", &[0x90, 0x31, 0x7f]).is_empty());
    assert!(
        engine.surface_feedback("desk").contains(&mcu::encode_lcd(0, 0, "Track 2")),
        "strip 1 shows track 2"
    );
    assert!(engine.surface_bytes("desk", &[0x90, 0x10, 0x7f]).is_empty(), "mute 1: track 2");
    assert!(engine.project.state().mixer.strip(TrackId(2)).muted);
}

mod on_ports {
    use std::sync::{Arc, Mutex};

    use midi_device::{Direction, MidiDevice as _};
    use midi_ports::{Clock, MidiPorts, fake::Computer};
    use transport::Transport as _;

    use super::*;

    fn port(ports: &MidiPorts, name: &str, direction: Direction) -> String {
        ports
            .state()
            .ports
            .into_iter()
            .find(|p| p.name == name && p.direction == direction)
            .unwrap()
            .id
            .0
    }

    #[test]
    fn a_midi_clock_on_a_port_is_followed_to_its_start_and_place() {
        let clock = Clock::manual(0);
        let engine = offline();
        let computer = Computer::new();
        let ports = Arc::new(computer.ports("studio hosts tests", clock.clone()).unwrap());
        engine.open_midi(ports.clone());
        // Practised slower before.
        run(&engine, "transport.set_play_rate", json!({"rate": 0.8})).unwrap();
        let mut sender = computer.source("studio test clock", "Clock");
        let id = port(&ports, "Clock", Direction::Input);
        run(
            &engine,
            "transport_link.follow_clock",
            json!({"source": {"kind": "midi_clock", "port": id}}),
        )
        .unwrap();
        // Start, then two beats of ticks at 100 bpm (25 ms a tick).
        let mut send = |at: u64, bytes: &[u8]| {
            let before = ports.listened();
            clock.set(at);
            sender.send(bytes);
            assert_eq!(ports.listened(), before + 1, "heard as it's sent");
        };
        send(0, &[0xfa]);
        for k in 0..=48u64 {
            send(k * 25_000, &[0xf8]);
        }
        engine.link_tick(48 * 25_000);
        let state = engine.transport.sent();
        assert!(state.playing, "the start is followed");
        assert_eq!(state.bpm, 120.0, "the song's tempo is the song's: following never sets it");
        // Two beats through the song's own tempo map (120 bpm): 1 s.
        let now = engine.transport.now();
        let at = match state.locating.filter(|locate| now < locate.at) {
            Some(locate) => state.rate.seconds(time::Samples(locate.to.0 - (locate.at - now) as i64)).0,
            None => state.rate.seconds(state.position_at(now)).0,
        };
        assert!((at - 1.0).abs() < 1e-6, "located to two beats: {at}");
        // Gone quiet: lost, stopped where the last tick was.
        engine.link_tick(48 * 25_000 + 300_000);
        assert!(!engine.transport.sent().playing);
        assert_eq!(engine.transport.sent().play_rate, 1.0);
        // Let go of, Studio plays by itself, and is heard.
        assert!(engine.mix.lock().unwrap().following && engine.is_led());
        run(&engine, "transport_link.detach", json!({})).unwrap();
        assert!(!engine.mix.lock().unwrap().following && !engine.is_led());
    }

    #[test]
    fn the_engine_leads_a_midi_clock_from_its_transport() {
        let clock = Clock::manual(0);
        let engine = offline();
        let computer = Computer::new();
        let ports = Arc::new(computer.stepped("studio hosts tests", clock.clone()).unwrap());
        engine.open_midi(ports.clone());
        let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let keep = heard.clone();
        let _follower = computer.destination("studio test follower", "Follower", move |bytes| {
            keep.lock().unwrap().push(bytes.to_vec())
        });
        let id = port(&ports, "Follower", Direction::Output);
        run(
            &engine,
            "transport_link.lead_clock",
            json!({"outputs": [{"kind": "midi_clock", "port": id}]}),
        )
        .unwrap();
        run(&engine, "transport.set_metronome", json!({"on": false})).unwrap();
        run(&engine, "transport.play", json!({})).unwrap();
        // 120 bpm at 48 kHz: a tick every 1,000 frames. 48 blocks of 512
        // is 24,576 frames: the start, and ticks 0 to 24.
        let mut samples = Vec::new();
        for block in 0..48u64 {
            clock.set(block * 512 * 1_000_000 / 48_000);
            engine.render_into(512, &mut samples).unwrap();
        }
        clock.set(10_000_000);
        ports.send_due().expect("stepped by the test");
        // Not led any more, it's told to stop before another block.
        run(&engine, "transport_link.free_clock", json!({})).unwrap();
        ports.send_due().expect("stepped by the test");
        let heard = heard.lock().unwrap();
        assert_eq!(heard.last(), Some(&vec![0xfc]));
        assert_eq!(heard[0], [0xfa], "a start from the top first");
        assert_eq!(heard.iter().filter(|m| m[0] == 0xf8).count(), 25);
    }
}

#[test]
fn monitor_dim_can_be_mapped_to_a_desk_button() {
    let engine = three_tracks();
    run(
        &engine,
        "control_surface.unmap_control",
        json!({"surface":"desk","control":"mute1"}),
    )
    .unwrap();
    run(&engine,"control_surface.map_control",json!({"surface":"desk","mapping":{"control":"mute1","target":{"does":"run","call":{"action":"audio_output.toggle_monitor","control":"dim"}}}})).unwrap();
    assert!(engine.surface_bytes("desk", &[0x90, 0x10, 0x7f]).is_empty());
    assert!(engine.device_settings().output.monitor.dim);
    assert!(!engine.project.state().mixer.strip(TrackId(1)).muted);
}

#[test]
fn surface_touch_and_release_write_the_original_banked_track() {
    use automation::{AutomationAction, Mode, ModeOwner};
    let engine = three_tracks();
    engine
        .project
        .execute(project::ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: ModeOwner::Track(TrackId(1)),
            mode: Mode::Touch,
        }))
        .unwrap();
    run(&engine, "transport.play", json!({})).unwrap();
    engine.render_wav(4800).unwrap();
    let send = |bytes: &[u8]| assert_eq!(engine.surface_bytes("desk", bytes).len(), 0);
    send(&[0x90, 0x68, 127]);
    send(&mcu::encode_fader(0, 9000));
    engine.render_wav(4800).unwrap();
    send(&[0x90, 0x31, 127]);
    send(&mcu::encode_fader(0, 10000));
    engine.render_wav(4800).unwrap();
    send(&[0x90, 0x68, 0]);
    let state = engine.project.state();
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let lane = state.automation.on(&volume).expect("released fader left a pass");
    for pos in [9000, 10000] {
        assert!(lane.points.iter().any(|p| (p.value - taper::fader_to_volume(pos)).abs() < 1e-6));
    }
    assert_eq!(state.mixer.strip(TrackId(2)).gain, 1.);
}
