//! `engine serve --midi` follows an outside clock as the window does
//! (#1158): the real binary, a virtual MIDI port the test makes (ALSA,
//! CoreMIDI), a MIDI clock's start and ticks sent through it in real time,
//! and the follow state and the transport read back over HTTP.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use midir::os::unix::VirtualOutput;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_engine");

/// A running engine, killed (by its own PID) when dropped.
struct Engine {
    child: Child,
    url: String,
}

impl Engine {
    fn start(args: &[&str]) -> Engine {
        let child = Command::new(BIN)
            .args(["serve", "--addr", "127.0.0.1:0", "--output", "offline", "--block", "480"])
            .args(args)
            .env("OTEL_SDK_DISABLED", "true")
            .env("RUST_LOG", "info")
            .stderr(Stdio::piped())
            .spawn()
            .expect("the engine binary starts");
        let mut engine = Engine { child, url: String::new() };
        let stderr = engine.child.stderr.take().expect("stderr is piped");
        let mut lines = BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .map(|line| without_colour(&line));
        let listening = lines
            .by_ref()
            .find(|line| line.contains("engine listening"))
            .expect("the engine says where it listens");
        let address = listening
            .split("address=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("an address");
        engine.url = format!("http://{address}");
        std::thread::spawn(move || lines.for_each(drop));
        engine
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let response = reqwest::blocking::Client::new()
            .post(format!("{}{path}", self.url))
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .expect("the engine answers");
        let status = response.status();
        let text = response.text().expect("a body");
        assert!(status.is_success(), "{path} {body}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    fn following(&self) -> Value {
        self.post("/action", json!({"action": "read.get_following"}))
    }

    /// Where the transport is once a few blocks are rendered (the offline
    /// output plays only as it's rendered).
    fn transport(&self) -> Value {
        let rendered = reqwest::blocking::Client::new()
            .post(format!("{}/render", self.url))
            .header("content-type", "application/json")
            .body(json!({"seconds": 0.05}).to_string())
            .send()
            .expect("renders");
        assert!(rendered.status().is_success());
        let text = reqwest::blocking::get(format!("{}/status", self.url))
            .and_then(|r| r.text())
            .expect("status");
        serde_json::from_str::<Value>(&text).expect("JSON")["transport"].clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `line` without the terminal's colour codes (`ESC [ … m`).
fn without_colour(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(|c| *c == 'm');
        } else {
            out.push(c);
        }
    }
    out
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}: not within five seconds");
        std::thread::yield_now();
    }
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn engine_serve_follows_a_midi_clock_start_and_stop() {
    let name = format!("engine-follow-{}", std::process::id());
    let sender = midir::MidiOutput::new("engine follow test").unwrap().create_virtual(&name).unwrap();
    let engine = Engine::start(&["--midi"]);
    engine.post("/action", json!({"action": "transport.set_metronome", "on": false}));
    // The port's id, from the engine's listing (`midi_device.*` answers
    // with the ports): the platform names it with its client.
    let listed = engine.post(
        "/action",
        json!({"action": "midi_device.enable_input", "port": "in:none", "enabled": false}),
    );
    let id = listed["ports"]
        .as_array()
        .expect("the ports")
        .iter()
        .find(|port| port["name"] == json!(name) && port["direction"] == json!("input"))
        .map(|port| port["id"].as_str().expect("an id").to_owned())
        .expect("the test's port is listed");
    engine.post(
        "/action",
        json!({"action": "transport_link.follow_clock", "source": {"kind": "midi_clock", "port": id}}),
    );
    until("following, nothing heard yet: seeking", || {
        engine.following()["lock"] == json!("seeking")
    });
    // A start, then ticks at 120 bpm (20.8 ms) until stopped, as a player
    // sends them, on a thread of their own.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopping = stop.clone();
    let player = std::thread::spawn(move || {
        let mut sender = sender;
        sender.send(&[0xfa]).unwrap();
        let began = Instant::now();
        let mut k = 0u64;
        while !stopping.load(std::sync::atomic::Ordering::Acquire) {
            while began.elapsed() < Duration::from_micros(k * 20_833) {
                std::hint::spin_loop();
            }
            sender.send(&[0xf8]).unwrap();
            k += 1;
        }
        sender.send(&[0xfc]).unwrap();
    });
    until("the start is followed", || engine.following()["playing"] == json!(true));
    assert_eq!(engine.following()["lock"], json!("locked"));
    until("the transport plays", || engine.transport()["playing"] == json!(true));
    stop.store(true, std::sync::atomic::Ordering::Release);
    player.join().unwrap();
    until("the stop is followed", || engine.following()["playing"] == json!(false));
    until("the transport stops", || engine.transport()["playing"] == json!(false));
}
