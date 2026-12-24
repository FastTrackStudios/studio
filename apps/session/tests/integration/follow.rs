//! Session coordinating Ignition, headless, as two programs: Session opens
//! the recital and hosts the show link; Ignition, started with
//! `--follow-session`, keeps its own engine on Session's song and place,
//! and its light show lights the stage where Session is.
//!
//! The recital's library is the owner's: `IGNITION_RECITAL` names it (a
//! folder with Songs/ and Setlists/), copied, nothing in it changed;
//! without it the test says so and passes. Ignition is the program built
//! beside Session's (`cargo build -p ignition` first).

use std::{
    net::{Ipv4Addr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn free_tcp() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("a port")
        .local_addr()
        .expect("bound")
        .port()
}

/// The newest universe-1 sACN frame heard within `wait`: its 512 levels.
fn universe_one(sacn: &UdpSocket, wait: Duration) -> Option<Vec<u8>> {
    let end = Instant::now() + wait;
    let mut latest = None;
    let mut packet = [0u8; 1144];
    while Instant::now() < end {
        if let Ok(size) = sacn.recv(&mut packet)
            && size > 126
            && u16::from_be_bytes([packet[113], packet[114]]) == 1
        {
            latest = Some(packet[126..size].to_vec());
        }
    }
    latest
}

fn lit(levels: &[u8]) -> usize {
    levels.iter().filter(|level| **level > 0).count()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copied");
        }
    }
}

/// A program, stopped by its pid however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: a signal to our own child's pid.
        unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill(); // It didn't stop: killed, by the same pid.
    }
}

/// One of the two programs: its own runtime folder (control socket), the
/// shared library and data (the show link's pass).
struct App {
    program: PathBuf,
    runtime: PathBuf,
    log: PathBuf,
    home: PathBuf,
}

impl App {
    fn start(&self, args: &[&str], env: &[(&str, String)], library: &Path, data: &Path) -> Running {
        std::fs::create_dir_all(&self.runtime).expect("made");
        let log = std::fs::File::create(&self.log).expect("a log");
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .env("STUDIO_SONGS", library.join("Songs"))
            .env("STUDIO_SETLISTS", library.join("Setlists"))
            .env("XDG_DATA_HOME", data)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("HOME", &self.home)
            .env("RUST_LOG", std::env::var("SESSION_LOG").unwrap_or_else(|_| "warn".into()))
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("the log"))
            .stderr(log);
        for (name, value) in env {
            command.env(name, value);
        }
        Running(
            command
                .spawn()
                .unwrap_or_else(|why| panic!("{} starts: {why}", self.program.display())),
        )
    }

    /// `<program> do <call…>`, its answer.
    fn ask(&self, call: &[&str]) -> String {
        Command::new(&self.program)
            .arg("do")
            .args(call)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("HOME", &self.home)
            .output()
            .map(|out| format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
            .unwrap_or_default()
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The engine's transport: where it is and whether it plays.
    fn transport(&self) -> serde_json::Value {
        let answer = self.ask(&["read.get_transport"]);
        let start = answer.find('{').unwrap_or(0);
        serde_json::from_str(&answer[start..]).unwrap_or(serde_json::Value::Null)
    }

    /// The setlist entry open.
    fn entry(&self) -> Option<u64> {
        let answer = self.ask(&["read.get_set_performance"]);
        let start = answer.find('{')?;
        serde_json::from_str::<serde_json::Value>(&answer[start..])
            .ok()?
            .pointer("/current")?
            .as_u64()
    }
}

fn wait_for(what: &str, within: Duration, mut done: impl FnMut() -> bool, said: impl Fn() -> String) {
    let end = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < end, "{what} never happened:\n{}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Where a stopped transport is, seconds (a playing one's moves on from
/// there by its engine's clock, which isn't read from outside).
fn seconds(transport: &serde_json::Value) -> f64 {
    let at = |name: &str| transport.pointer(name).and_then(serde_json::Value::as_f64);
    match (at("/anchor"), at("/rate")) {
        (Some(anchor), Some(rate)) if rate > 0.0 => anchor / rate + at("/anchor_fraction").unwrap_or(0.0) / rate,
        _ => f64::NAN,
    }
}

fn playing(transport: &serde_json::Value) -> bool {
    transport.pointer("/playing").and_then(serde_json::Value::as_bool).unwrap_or(false)
}

#[test]
fn ignition_follows_sessions_song_and_place_and_lights_where_session_is() {
    let Some(recital) = std::env::var_os("IGNITION_RECITAL").map(PathBuf::from) else {
        eprintln!("IGNITION_RECITAL isn't set: the recital isn't played");
        return;
    };
    let session_program = PathBuf::from(env!("CARGO_BIN_EXE_session"));
    let ignition_program = session_program.with_file_name("ignition");
    assert!(
        ignition_program.exists(),
        "build Ignition beside Session first (cargo build -p ignition): {}",
        ignition_program.display()
    );

    let base = tempfile::tempdir().expect("a folder");
    // Each app its own copy, as on two machines: a song open in one holds
    // its history's lock.
    let library = base.path().join("library-session");
    copy_tree(&recital, &library);
    let ignition_library = base.path().join("library-ignition");
    copy_tree(&recital, &ignition_library);
    let data = base.path().join("data");
    std::fs::create_dir_all(&data).expect("made");
    let app = |name: &str, program: PathBuf| App {
        program,
        runtime: base.path().join(format!("run-{name}")),
        log: base.path().join(format!("{name}.log")),
        home: base.path().join(format!("home-{name}")),
    };
    let session = app("session", session_program);
    let ignition = app("ignition", ignition_program);
    let both = || format!("── session ──\n{}\n── ignition ──\n{}", session.said(), ignition.said());

    let sacn = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    sacn.set_read_timeout(Some(Duration::from_millis(50))).expect("a timeout");
    let sacn_port = sacn.local_addr().expect("bound").port();
    let show_port = free_tcp();

    // Session: the recital open, no sound card, the show link hosted.
    let _session = session.start(
        &["--headless", "--keep", "--null", "--setlist", "recital"],
        &[("STUDIO_SHOW_PORT", show_port.to_string())],
        &library,
        &data,
    );
    wait_for(
        "Session's show link",
        Duration::from_secs(120),
        || session.said().contains("followers reach the show"),
        both,
    );
    wait_for(
        "Session's control socket",
        Duration::from_secs(120),
        || session.transport().is_object(),
        both,
    );

    // Ignition: the recital open, following Session (the pass is this
    // machine's: the same data folder), sACN out.
    let started = Instant::now();
    let _ignition = ignition.start(
        &[
            "--headless",
            "--keep",
            "--null",
            "--setlist",
            "recital",
            "--follow-session",
            &format!("127.0.0.1:{show_port}"),
            "--dmx-to",
            &format!("127.0.0.1:{sacn_port}"),
        ],
        &[("STUDIO_LIGHTS_PORT", free_tcp().to_string())],
        &ignition_library,
        &data,
    );
    wait_for(
        "Ignition's link to Session",
        Duration::from_secs(120),
        || ignition.said().contains("the session link: Up"),
        both,
    );
    eprintln!("ignition linked to session after {:?}", started.elapsed());

    // Session parked early in the intro (beat 40 at 160 bpm): Ignition
    // goes there, stopped, and its stage is as dark as the show is then.
    let _ = session.ask(&["transport.seek", "seconds=15"]);
    wait_for(
        "Ignition parked at 15 s",
        Duration::from_secs(30),
        || (seconds(&ignition.transport()) - 15.0).abs() < 0.05,
        both,
    );
    let dark = universe_one(&sacn, Duration::from_secs(5)).unwrap_or_else(|| panic!("no sACN on universe 1:\n{}", both()));
    eprintln!("at 15 s: {} of 512 channels up", lit(&dark));

    // Session plays from 75 s (beat 200, the intro's show lit): Ignition
    // plays there too, within a few blocks of Session, and lights it.
    let _ = session.ask(&["transport.seek", "seconds=75"]);
    let _ = session.ask(&["transport.play"]);
    let asked = Instant::now();
    wait_for("Ignition playing", Duration::from_secs(30), || playing(&ignition.transport()), both);
    eprintln!("ignition playing from 75 s after {:?}", asked.elapsed());
    let shown = loop {
        let levels = universe_one(&sacn, Duration::from_millis(500)).unwrap_or_default();
        if lit(&levels) > lit(&dark) {
            break levels;
        }
        assert!(
            asked.elapsed() < Duration::from_secs(20),
            "the stage never lit at 75 s ({} up):\n{}",
            lit(&levels),
            both()
        );
    };
    eprintln!("at ~75 s: {} of 512 channels up", lit(&shown));
    // Playing on for a few seconds, then stopped: Ignition stops where
    // Session did, so it kept Session's time all the while (a follower
    // out by more than 40 ms seeks; stopped, it's put within 5 ms).
    std::thread::sleep(Duration::from_secs(3));
    let _ = session.ask(&["transport.stop"]);
    wait_for(
        "Ignition stopped",
        Duration::from_secs(10),
        || !playing(&ignition.transport()),
        both,
    );
    let parked = Instant::now() + Duration::from_secs(5);
    let gap = loop {
        let gap = (seconds(&session.transport()) - seconds(&ignition.transport())).abs();
        if gap < 0.01 || Instant::now() > parked {
            break gap;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    eprintln!(
        "stopped at {:.3} s; ignition {:.1} ms from it",
        seconds(&session.transport()),
        gap * 1000.0
    );
    assert!(gap < 0.01, "stopped apart by {gap} s\n{}", both());

    // Session goes to the next song: Ignition opens it and follows.
    let before = session.entry();
    let _ = session.ask(&["perform.next_song"]);
    wait_for(
        "Session on the next song",
        Duration::from_secs(60),
        || session.entry().is_some() && session.entry() != before,
        both,
    );
    let next = session.entry();
    let asked = Instant::now();
    wait_for(
        "Ignition on Session's next song",
        Duration::from_secs(60),
        || ignition.entry() == next,
        both,
    );
    eprintln!("ignition opened song {next:?} after {:?}", asked.elapsed());

    // On it, Session plays from 30 s: so does Ignition.
    let _ = session.ask(&["transport.seek", "seconds=30"]);
    let _ = session.ask(&["transport.play"]);
    wait_for(
        "Ignition playing the next song",
        Duration::from_secs(30),
        || playing(&ignition.transport()) && ignition.entry() == next,
        both,
    );

    // Ignition's own presses while it follows go to Session (its
    // transport and bar drive the leader): stop, a seek, the song before.
    let _ = ignition.ask(&["transport.stop"]);
    wait_for(
        "Session stopped by Ignition's press",
        Duration::from_secs(10),
        || !playing(&session.transport()),
        both,
    );
    let _ = ignition.ask(&["transport.seek", "seconds=50"]);
    wait_for(
        "Session at 50 s by Ignition's seek",
        Duration::from_secs(10),
        || (seconds(&session.transport()) - 50.0).abs() < 0.05,
        both,
    );
    wait_for(
        "Ignition parked there after it",
        Duration::from_secs(10),
        || (seconds(&ignition.transport()) - 50.0).abs() < 0.05,
        both,
    );
    let _ = ignition.ask(&["perform.previous_song"]);
    wait_for(
        "Session back on the first song by Ignition's press",
        Duration::from_secs(60),
        || session.entry() == before,
        both,
    );
    wait_for(
        "Ignition on it after it",
        Duration::from_secs(60),
        || ignition.entry() == before,
        both,
    );
    eprintln!("ignition's stop, seek and song before went to session");
}
