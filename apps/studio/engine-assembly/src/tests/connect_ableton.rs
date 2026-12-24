//! `transport_link.connect_ableton` against a Live played on this machine:
//! Studio Link's side of the wire as `studio_link.py` does it (a hello
//! answered, the transport sent where it said), the link ticked on a
//! thread of its own as the window's devices loop does.

use super::studio_parts;
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};

use crate::{Config, Engine, Output};
use actions::{Action, Refusal, Request};
use serde_json::{Value, json};
use transport_link::{Lock, Role};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Studio Link on localhost until `stop`: a hello (or a ping) answered,
/// and once told where, Live playing sent there every 10 ms. Every
/// transport command Studio sends it (play, stop, seek) is counted.
fn fake_live(socket: &UdpSocket, stop: &AtomicBool, commands: &AtomicUsize) {
    use midi_sync::osc;
    socket.set_read_timeout(Some(Duration::from_millis(10))).expect("a timeout");
    let (mut told, mut beats, mut packet) = (None, 8.0, [0u8; 512]);
    while !stop.load(Ordering::Acquire) {
        if let Ok((size, from)) = socket.recv_from(&mut packet) {
            if osc::parse_command(&packet[..size]).is_some() {
                commands.fetch_add(1, Ordering::AcqRel);
                continue;
            }
            let hello = osc::parse_hello(&packet[..size]);
            if hello.is_some() {
                told = hello;
            }
            let pong = osc::Pong {
                name: "voyager".into(),
                version: "Live 12.1.5".into(),
                sends_to: told.clone(),
                commands: None,
                quiet: None,
            };
            let _ = socket.send_to(&osc::encode_pong(&pong), from);
        }
        if let Some((host, port)) = &told {
            beats += 0.02;
            let transport = osc::Transport {
                stamp_ms: beats * 500.0,
                beats,
                playing: true,
                bpm: 120.0,
                signature: (4, 4),
            };
            let _ = socket.send_to(&osc::encode(&transport), (host.as_str(), *port));
        }
    }
}

/// A free UDP port here, for Studio to hear Live on.
fn free_port() -> u16 {
    UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("a port")
        .local_addr()
        .expect("bound")
        .port()
}

/// `body` with an offline engine whose link is ticked every 4 ms, and Live
/// at the returned address.
fn with_live(body: impl FnOnce(&Engine, SocketAddr)) {
    with_live_counted(|engine, live, _| body(engine, live));
}

/// [`with_live`], with the count of commands Live has been sent.
fn with_live_counted(body: impl FnOnce(&Engine, SocketAddr, &AtomicUsize)) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("offline");
    let live = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = live.local_addr().expect("bound");
    let stop = AtomicBool::new(false);
    let commands = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| fake_live(&live, &stop, &commands));
        scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                engine.link_tick(engine.midi_now_us());
                std::thread::sleep(Duration::from_millis(4));
            }
        });
        // Stopped however the body ends, or a failed assertion hangs here.
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _stop = Stop(&stop);
        body(&engine, address, &commands);
    });
}

#[test]
fn connecting_by_address_answers_once_live_is_heard_and_follows_it() {
    with_live(|engine, live| {
        let listen = free_port();
        let answer = run(
            engine,
            "transport_link.connect_ableton",
            json!({"host": "127.0.0.1", "port": live.port(), "listen": listen}),
        )
        .expect("connected")
        .expect("an answer");
        assert_eq!(answer["live"], json!({"host": "127.0.0.1", "port": live.port()}));
        assert_eq!(
            answer["studio"],
            json!({"host": "127.0.0.1", "port": listen}),
            "Studio's own address on the way to Live"
        );
        assert!(answer["heard_after_ms"].as_f64().is_some_and(|ms| ms < 3_000.0), "{answer}");
        let following = engine.following();
        assert_eq!(
            (following.role, following.lock),
            (Role::Follow, Some(Lock::Locked)),
            "connecting never controls Live"
        );
        let link = run(engine, "read.get_following", json!({})).expect("read").expect("an answer");
        assert_eq!(link["role"], json!("follow"));
    });
}

#[test]
fn not_heard_is_refused_with_why_and_the_link_is_as_it_was() {
    with_live(|engine, _live| {
        let nobody = free_port();
        let refused = run(
            engine,
            "transport_link.connect_ableton",
            json!({"host": "127.0.0.1", "port": nobody, "listen": free_port(), "seconds": 0.5}),
        );
        let Err(Refusal::TransportLink(why @ transport_link::LinkError::NotHeard { .. })) = refused else {
            panic!("{refused:?}")
        };
        assert!(why.to_string().contains("says nothing takes UDP"), "{why}");
        // What following reads is the link's next tick's (every 4 ms here).
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while engine.following().role != Role::Local {
            assert!(std::time::Instant::now() < deadline, "the link as it was: {:?}", engine.following());
            std::thread::sleep(Duration::from_millis(4));
        }
        let unknown = run(engine, "transport_link.connect_ableton", json!({"host": "no-such-live.invalid"}));
        assert!(
            matches!(unknown, Err(Refusal::TransportLink(transport_link::LinkError::NoAddress { .. }))),
            "{unknown:?}"
        );
    });
}

/// Following or detached, Studio never sends Live a transport command:
/// not at a connect (startup's `--follow-ableton`, a reconnect), not on
/// play, stop or seek, a song change, detaching or attaching again (the
/// resync). Only role remote, unlocked by the password, sends them.
#[test]
fn following_or_detached_sends_live_no_command_ever() {
    with_live_counted(|engine, live, commands| {
        let listen = free_port();
        let connect = json!({"host": "127.0.0.1", "port": live.port(), "listen": listen});
        let settle = || std::thread::sleep(Duration::from_millis(150));
        let moves = |engine: &Engine| {
            for (name, body) in [
                ("transport.play", json!({})),
                ("transport.seek", json!({"seconds": 12.0})),
                ("transport.seek_now", json!({"seconds": 4.0})),
                ("transport.stop", json!({})),
                ("perform.next_song", json!({})),
                ("perform.previous_song", json!({})),
                ("perform.play_setlist", json!({})),
                ("perform.stop_setlist", json!({})),
            ] {
                let _ = run(engine, name, body);
            }
        };
        run(engine, "transport_link.connect_ableton", connect.clone()).expect("connected");
        assert_eq!(engine.following().role, Role::Follow);
        moves(engine);
        // A reconnect (as `--follow-ableton` retries), then moves again.
        run(engine, "transport_link.connect_ableton", connect.clone()).expect("connected again");
        moves(engine);
        // Detached, then attached again (the resync).
        run(engine, "transport_link.set_link_mode", json!({"mode": "detached"})).expect("detached");
        moves(engine);
        run(engine, "transport_link.attach", json!({})).expect("attached");
        moves(engine);
        run(engine, "transport_link.set_link_mode", json!({"mode": "follow"})).expect("follow");
        moves(engine);
        // Remote without the password, or with a wrong one: refused, still following.
        for refused in [json!({"role": "remote"}), json!({"role": "remote", "password": "ableton"})] {
            let why = run(engine, "transport_link.set_link_role", refused);
            assert!(
                matches!(why, Err(Refusal::TransportLink(transport_link::LinkError::RemoteLocked))),
                "{why:?}"
            );
        }
        let why = run(engine, "transport_link.set_link_mode", json!({"mode": "remote"}));
        assert!(
            matches!(why, Err(Refusal::TransportLink(transport_link::LinkError::RemoteLocked))),
            "{why:?}"
        );
        moves(engine);
        settle();
        assert_eq!(engine.following().role, Role::Follow);
        assert_eq!(
            commands.load(Ordering::Acquire),
            0,
            "following or detached, Live was sent a command"
        );

        // The password unlocks it: then, and only then, Live is sent commands.
        run(
            engine,
            "transport_link.set_link_role",
            json!({"role": "remote", "password": transport_link::REMOTE_PASSWORD}),
        )
        .expect("unlocked");
        run(engine, "transport.stop", json!({})).expect("stop sent");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while commands.load(Ordering::Acquire) == 0 {
            assert!(std::time::Instant::now() < deadline, "role remote sent Live nothing");
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}
