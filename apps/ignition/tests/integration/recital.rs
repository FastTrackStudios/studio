//! Ignition as it runs Saturday, headless: the recital opened, Ableton's
//! position followed (a Live made here, answering as Studio Link does),
//! each song's light show lighting the stage, the busk pressed over the
//! lights' link, and sACN out on universe 1.
//!
//! A song's show comes in one of two forms, and Ignition plays both as
//! Studio does: in a sidecar (`Ignition/<name>.ignition`, named by the
//! session's `light-show` line) or embedded in the session itself (its
//! lighting items and `venue`, as Voyager's sessions have it).
//!
//! The recital's libraries are the owner's, so they are named, not kept in
//! the repo, each a folder with Songs/ and Setlists/:
//! `IGNITION_RECITAL` (sidecar shows), `IGNITION_RECITAL_EMBEDDED`
//! (embedded). A copy is made; nothing in the folder is changed. Without
//! one, its test says so and passes.

use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use ignition_link::{DeskLink, Status};
use launcher_model::busk::{BuskPress, Hold};

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// Studio Link on localhost until `stop`: hellos answered, and once told
/// where, Live playing from `beats` (set by the test) sent every 10 ms.
fn fake_live(socket: &UdpSocket, beats: &AtomicU64, stop: &AtomicBool) {
    use midi_sync::osc;
    socket.set_read_timeout(Some(Duration::from_millis(10))).expect("a timeout");
    let (mut told, mut packet) = (None, [0u8; 512]);
    while !stop.load(Ordering::Acquire) {
        if let Ok((size, from)) = socket.recv_from(&mut packet) {
            if let Some(hello) = osc::parse_hello(&packet[..size]) {
                told = Some(hello);
            }
            let pong = osc::Pong {
                name: "voyager".into(),
                version: "Live 12.1.5".into(),
                sends_to: told.clone(),
                commands: None,
                quiet: None,
            };
            // A lost pong is asked again.
            let _ = socket.send_to(&osc::encode_pong(&pong), from);
        }
        if let Some((host, port)) = &told {
            // Playing at 120 bpm: 0.02 beats a 10 ms turn.
            let at = f64::from_bits(beats.load(Ordering::Acquire)) + 0.02;
            beats.store(at.to_bits(), Ordering::Release);
            let transport = osc::Transport {
                stamp_ms: at * 500.0,
                beats: at,
                playing: true,
                bpm: 120.0,
                signature: (4, 4),
            };
            // A lost transport is sent again 10 ms later.
            let _ = socket.send_to(&osc::encode(&transport), (host.as_str(), *port));
        }
    }
}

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

/// The library copied whole under `to` (Songs, Setlists).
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
        // It didn't stop: killed, by the same pid.
        let _ = self.0.kill();
    }
}

fn library(variable: &str) -> Option<PathBuf> {
    let Some(folder) = std::env::var_os(variable) else {
        eprintln!("{variable} isn't set: that recital isn't played");
        return None;
    };
    Some(PathBuf::from(folder))
}

#[test]
fn ignition_follows_live_through_the_recital_with_sidecar_shows_lights_it_and_busks_over_the_link() {
    if let Some(recital) = library("IGNITION_RECITAL") {
        follow_light_and_busk(&recital);
    }
}

#[test]
fn ignition_follows_live_through_the_recital_with_embedded_shows_lights_it_and_busks_over_the_link() {
    if let Some(recital) = library("IGNITION_RECITAL_EMBEDDED") {
        follow_light_and_busk(&recital);
    }
}

/// The recital in `recital` opened, Live followed from beat 40 (before
/// DTLA Cinematic Intro's show comes in) to 200 (lit), and Black out
/// pressed over the lights' link.
fn follow_light_and_busk(recital: &Path) {
    let base = tempfile::tempdir().expect("a folder");
    let copy = base.path().join("library");
    copy_tree(recital, &copy);
    let (data, config, runtime) = (base.path().join("data"), base.path().join("config"), base.path().join("run"));
    for folder in [&data, &config, &runtime] {
        std::fs::create_dir_all(folder).expect("made");
    }

    let sacn = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    sacn.set_read_timeout(Some(Duration::from_millis(50))).expect("a timeout");
    let sacn_port = sacn.local_addr().expect("bound").port();
    let live = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let live_port = live.local_addr().expect("bound").port();
    let lights_port = free_tcp();
    // Before the intro's show comes in (beat 112).
    let beats = Arc::new(AtomicU64::new(40.0f64.to_bits()));
    let stop = Arc::new(AtomicBool::new(false));
    let playing = {
        let (beats, stop) = (beats.clone(), stop.clone());
        std::thread::spawn(move || fake_live(&live, &beats, &stop))
    };

    let log = std::fs::File::create(base.path().join("ignition.log")).expect("a log");
    let app = Command::new(env!("CARGO_BIN_EXE_ignition"))
        .args(["--headless", "--keep", "--null", "--setlist", "recital"])
        .args(["--follow-ableton", &format!("127.0.0.1:{live_port}")])
        .args(["--dmx-to", &format!("127.0.0.1:{sacn_port}")])
        .env("STUDIO_SONGS", copy.join("Songs"))
        .env("STUDIO_SETLISTS", copy.join("Setlists"))
        .env("STUDIO_LIGHTS_PORT", lights_port.to_string())
        .env("XDG_DATA_HOME", &data)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("HOME", base.path())
        .env("RUST_LOG", std::env::var("IGNITION_LOG").unwrap_or_else(|_| "warn".into()))
        .stdin(Stdio::null())
        .stdout(log.try_clone().expect("the log"))
        .stderr(log)
        .spawn()
        .expect("ignition starts");
    let app = Running(app);
    // What it says, and what its engine says it has (through its control socket).
    let said = || {
        let ask = |call: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_ignition"))
                .arg("do")
                .args(call)
                .env("XDG_RUNTIME_DIR", &runtime)
                .env("HOME", base.path())
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).chars().take(1500).collect::<String>())
                .unwrap_or_default()
        };
        format!(
            "{}\nfollowing: {}\nlights: {}",
            std::fs::read_to_string(base.path().join("ignition.log")).unwrap_or_default(),
            ask(&["read.get_following"]),
            ask(&["lights_read.frame", "universe=1"])
        )
    };
    let started = Instant::now();

    // Following Live, the show still dark at beat 40, sACN going out.
    let end = Instant::now() + Duration::from_secs(120);
    while !said().contains("following Ableton Live") {
        assert!(Instant::now() < end, "never followed Live:\n{}", said());
        std::thread::sleep(Duration::from_millis(200));
    }
    let followed = started.elapsed();
    let dark = universe_one(&sacn, Duration::from_secs(10)).unwrap_or_else(|| panic!("no sACN on universe 1:\n{}", said()));
    eprintln!("followed after {followed:?}; at beat ~40: {} of 512 channels up", lit(&dark));

    // Live moves to beat 200: the intro's show is lit.
    beats.store(200.0f64.to_bits(), Ordering::Release);
    let end = Instant::now() + Duration::from_secs(20);
    let shown = loop {
        let levels = universe_one(&sacn, Duration::from_millis(500)).unwrap_or_default();
        if lit(&levels) > lit(&dark) {
            break levels;
        }
        assert!(
            Instant::now() < end,
            "the stage never lit at beat 200 ({} up):\n{}",
            lit(&levels),
            said()
        );
    };
    eprintln!("at beat ~200: {} of 512 channels up; first 24: {:?}", lit(&shown), &shown[..24]);

    // A controller joins the lights' link with this machine's pass, and
    // presses Black out: the stage goes dark.
    let pass_file = super::lights_link_pass(base.path(), &data);
    let end = Instant::now() + Duration::from_secs(20);
    while !pass_file.exists() {
        assert!(Instant::now() < end, "the lights' link never opened:\n{}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
    let pass = lan_carrier::Pass::load_or_mint(&pass_file).expect("the pass");
    let carrier =
        lan_carrier::join(SocketAddr::from(([127, 0, 0, 1], lights_port)), carrier::PeerId(42), &pass).expect("the controller joins");
    let mut link = DeskLink::new(Arc::new(carrier));
    let end = Instant::now() + Duration::from_secs(20);
    while !(link.busk().is_some() && matches!(link.status(now_ms()), Status::Up { .. })) {
        assert!(Instant::now() < end, "the link never came up:\n{}", said());
        link.poll(now_ms());
        std::thread::sleep(Duration::from_millis(10));
    }
    // It stays up: the busk heard every heartbeat.
    let steady = Instant::now() + Duration::from_secs(3);
    while Instant::now() < steady {
        link.poll(now_ms());
        assert!(
            matches!(link.status(now_ms()), Status::Up { .. }),
            "the link dropped ({:?}):\n{}",
            link.status(now_ms()),
            said()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // A press rebuilds the song's lighting once (a hold is a press a desk
    // column; each built the whole show, 13.6 s on the intro, before the
    // busk held the builds across its batch): 0.8 s here, bounded at 2.
    link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    let pressed = Instant::now();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        link.poll(now_ms());
        let held = link.busk().is_some_and(|busk| busk.hold == Some(Hold::BlackOut));
        // Polled as a controller does, every 50 ms (the sACN socket's wait).
        let levels = universe_one(&sacn, Duration::from_millis(50)).unwrap_or_default();
        if held && !levels.is_empty() && lit(&levels) < lit(&shown) {
            eprintln!(
                "black out pressed over the link: {} of 512 channels up after {:?}",
                lit(&levels),
                pressed.elapsed()
            );
            assert!(
                pressed.elapsed() < Duration::from_secs(2),
                "a press took {:?} to land",
                pressed.elapsed()
            );
            break;
        }
        assert!(
            Instant::now() < end,
            "black out never darkened the stage (held: {held}, {} up, busk {:?}, status {:?}):\n{}",
            lit(&levels),
            link.busk(),
            link.status(now_ms()),
            said()
        );
    }

    drop(link);
    drop(app);
    stop.store(true, Ordering::Release);
    playing.join().expect("Live stopped");
}
