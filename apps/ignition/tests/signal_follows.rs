//! Ignition following Live hosts the show link for Signal: a Live made
//! here plays the recital, Ignition follows it, and the follower every app
//! shares (`follower`, as Signal dials it) hears the song, the place moving
//! and the section playing, on the port and pass Ignition keeps.
//!
//! The recital is the owner's, named by `IGNITION_RECITAL_EMBEDDED` (or
//! `IGNITION_RECITAL`): a copy is made, nothing in it changes. Without one
//! the test says so and passes. Binds UDP 9000 (Studio Link's transport
//! port, fixed): run it alone on a machine with Studio or Ignition running.

use std::{
    net::{Ipv4Addr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use carrier::CarrierRef;
use follower::{Follower, SyncStatus};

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

/// The app, stopped by its pid however the test ends.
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
        let _ = self.0.kill();
    }
}

/// Studio Link on localhost until `stop`, as `recital.rs`'s: hellos
/// answered, and once told where, Live playing from `beats`.
fn fake_live(socket: &UdpSocket, beats: &AtomicU64, stop: &AtomicBool) {
    use midi_sync::osc;
    socket.set_read_timeout(Some(Duration::from_millis(10))).expect("a timeout");
    let (mut told, mut packet) = (None, [0u8; 512]);
    while !stop.load(Ordering::Acquire) {
        if let Ok((size, from)) = socket.recv_from(&mut packet) {
            if let Some(hello) = osc::parse_hello(&packet[..size]) {
                told = Some(hello);
            }
            let pong = osc::Pong { name: "live".into(), version: "Live 12.1.5".into(), sends_to: told.clone(), commands: None, quiet: None };
            let _ = socket.send_to(&osc::encode_pong(&pong), from);
        }
        if let Some((host, port)) = &told {
            let at = f64::from_bits(beats.load(Ordering::Acquire)) + 0.02;
            beats.store(at.to_bits(), Ordering::Release);
            let transport = osc::Transport { stamp_ms: at * 500.0, beats: at, playing: true, bpm: 120.0, signature: (4, 4) };
            let _ = socket.send_to(&osc::encode(&transport), (host.as_str(), *port));
        }
    }
}

fn free_tcp() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port").local_addr().expect("bound").port()
}

fn recital() -> Option<PathBuf> {
    let found = std::env::var_os("IGNITION_RECITAL_EMBEDDED").or_else(|| std::env::var_os("IGNITION_RECITAL"));
    if found.is_none() {
        eprintln!("IGNITION_RECITAL_EMBEDDED isn't set: the recital isn't played");
    }
    found.map(PathBuf::from)
}

#[test]
fn signals_follower_hears_the_song_the_place_and_the_section_ignition_follows_from_live() {
    let Some(recital) = recital() else { return };
    let base = tempfile::tempdir().expect("a folder");
    let copy = base.path().join("library");
    copy_tree(&recital, &copy);
    let (data, config, runtime) = (base.path().join("data"), base.path().join("config"), base.path().join("run"));
    for folder in [&data, &config, &runtime] {
        std::fs::create_dir_all(folder).expect("made");
    }
    let live = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let live_port = live.local_addr().expect("bound").port();
    let (lights_port, show_port) = (free_tcp(), free_tcp());
    // Bar 50 of the first song: well into it, past its first section.
    let beats = Arc::new(AtomicU64::new(200.0f64.to_bits()));
    let stop = Arc::new(AtomicBool::new(false));
    let playing = {
        let (beats, stop) = (beats.clone(), stop.clone());
        std::thread::spawn(move || fake_live(&live, &beats, &stop))
    };
    let log_path = base.path().join("ignition.log");
    let log = std::fs::File::create(&log_path).expect("a log");
    let app = Command::new(env!("CARGO_BIN_EXE_ignition"))
        .args(["--headless", "--keep", "--setlist", "recital"])
        .args(["--follow-ableton", &format!("127.0.0.1:{live_port}")])
        .env("STUDIO_SONGS", copy.join("Songs"))
        .env("STUDIO_SETLISTS", copy.join("Setlists"))
        .env("STUDIO_LIGHTS_PORT", lights_port.to_string())
        .env("STUDIO_SHOW_PORT", show_port.to_string())
        .env("XDG_DATA_HOME", &data)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("HOME", base.path())
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null())
        .stdout(log.try_clone().expect("the log"))
        .stderr(log)
        .spawn()
        .expect("ignition starts");
    let _app = Running(app);
    let said = || std::fs::read_to_string(&log_path).unwrap_or_default();

    // The pass Ignition minted for its show link.
    let pass_file = data.join("studio").join("show-link.pass");
    let end = Instant::now() + Duration::from_secs(60);
    while !pass_file.exists() {
        assert!(Instant::now() < end, "no show-link pass made; Ignition said:\n{}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
    let pass = lan_carrier::Pass::parse(std::fs::read_to_string(&pass_file).expect("the pass").trim()).expect("a pass");
    let address = format!("127.0.0.1:{show_port}");
    let link = lan_carrier::Link::open(&address, carrier::PeerId(4_242), pass).expect("dialled");
    let carrier: CarrierRef = Arc::new(link.clone());
    let mut follower = Follower::studio(address, carrier);

    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64() * 1000.0;
    let mut heard = None;
    let end = Instant::now() + Duration::from_secs(90);
    while Instant::now() < end {
        follower.poll(now());
        if let (SyncStatus::Up { .. }, Some(followed)) = (follower.sync(now(), None), follower.followed(now()))
            && followed.entry.is_some()
            && followed.playing
            && followed.section.is_some()
        {
            heard = Some(followed);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let first = heard.unwrap_or_else(|| panic!("never heard a song, playing, in a section: {:?}; Ignition said:\n{}", follower.followed(now()), said()));
    eprintln!("heard: {first:?}");
    // The place moves on with Live.
    let later = Instant::now() + Duration::from_secs(2);
    while Instant::now() < later {
        follower.poll(now());
        std::thread::sleep(Duration::from_millis(20));
    }
    let on = follower.followed(now()).expect("still heard");
    assert_eq!(on.entry, first.entry, "the same song");
    assert!(on.seconds > first.seconds + 1.0, "the place moved on: {first:?} → {on:?}");
    stop.store(true, Ordering::Release);
    let _ = playing.join();
}
