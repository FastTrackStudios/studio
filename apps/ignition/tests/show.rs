//! The recital's show checklist, headless (docs/ignition/show-day.md):
//! Ignition opened on the recital following a Live made here, Live walked
//! through every song of the set's arrangement (`recital.arrangement.json`,
//! Ableton's order), each song followed (the engine switches to it) and
//! lit (sACN on universe 1 brighter than before the intro's show), then
//! Live stopped and played again: the stage lit again, not left dark.
//!
//! `IGNITION_RECITAL` names the library (Songs/, Setlists/;
//! `scripts/ignition/recital-library.sh` makes one from the Drive vault);
//! it is copied, nothing in it changes. Without it the test says so and
//! passes. Each song's result is printed (`--nocapture`), and every song
//! that isn't followed or lit is named before the test fails.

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

/// Live as the test moves it: where (beats), and whether it plays.
struct Live {
    beats: AtomicU64,
    playing: AtomicBool,
    stop: AtomicBool,
}

impl Live {
    fn at(&self, beats: f64) {
        self.beats.store(beats.to_bits(), Ordering::Release);
    }
}

/// Studio Link on localhost until told to stop: hellos answered, and once
/// told where, Live's transport sent every 10 ms (playing at 120 bpm moves
/// 0.02 beats a turn; stopped, it stays).
fn fake_live(socket: &UdpSocket, live: &Live) {
    use midi_sync::osc;
    socket.set_read_timeout(Some(Duration::from_millis(10))).expect("a timeout");
    let (mut told, mut packet) = (None, [0u8; 512]);
    while !live.stop.load(Ordering::Acquire) {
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
            let playing = live.playing.load(Ordering::Acquire);
            let mut at = f64::from_bits(live.beats.load(Ordering::Acquire));
            if playing {
                at += 0.02;
                live.at(at);
            }
            let transport = osc::Transport {
                stamp_ms: at * 500.0,
                beats: at,
                playing,
                bpm: 120.0,
                signature: (4, 4),
            };
            // A lost transport is sent again 10 ms later.
            let _ = socket.send_to(&osc::encode(&transport), (host.as_str(), *port));
        }
    }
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

/// Channels up, and their sum: how lit a frame is.
fn light(levels: &[u8]) -> (usize, u32) {
    (
        levels.iter().filter(|level| **level > 0).count(),
        levels.iter().map(|level| u32::from(*level)).sum(),
    )
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            // The references aren't heard following Live (`--null`): not copied.
            if entry.file_name() != "Media" {
                copy_tree(&entry.path(), &target);
            }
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

/// A song of Live's arrangement: its setlist entry, title and beats.
struct Arranged {
    entry: u64,
    title: String,
    start: f64,
    end: f64,
}

fn arrangement(library: &Path) -> Vec<Arranged> {
    let text = std::fs::read_to_string(library.join("Setlists/recital.arrangement.json")).expect("the recital's arrangement");
    let json: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    json["songs"]
        .as_array()
        .expect("songs")
        .iter()
        .map(|song| Arranged {
            entry: song["entry"].as_u64().expect("an entry"),
            title: song["title"].as_str().expect("a title").to_owned(),
            start: song["start_beats"].as_f64().expect("a start"),
            end: song["end_beats"].as_f64().expect("an end"),
        })
        .collect()
}

#[test]
fn every_song_of_the_recital_follows_live_and_lights_and_stop_then_play_lights_again() {
    let Some(recital) = std::env::var_os("IGNITION_RECITAL").map(PathBuf::from) else {
        eprintln!("IGNITION_RECITAL isn't set: the recital isn't played");
        return;
    };
    let base = tempfile::tempdir().expect("a folder");
    let copy = base.path().join("library");
    copy_tree(&recital, &copy);
    let songs = arrangement(&copy);
    let (data, config, runtime) = (base.path().join("data"), base.path().join("config"), base.path().join("run"));
    for folder in [&data, &config, &runtime] {
        std::fs::create_dir_all(folder).expect("made");
    }

    let sacn = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    sacn.set_read_timeout(Some(Duration::from_millis(50))).expect("a timeout");
    let sacn_port = sacn.local_addr().expect("bound").port();
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let live_port = socket.local_addr().expect("bound").port();
    let lights_port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("a port")
        .local_addr()
        .expect("bound")
        .port();
    // Before the intro's show comes in (beat 112).
    let live = Arc::new(Live {
        beats: AtomicU64::new(40.0f64.to_bits()),
        playing: AtomicBool::new(true),
        stop: AtomicBool::new(false),
    });
    let playing = {
        let live = live.clone();
        std::thread::spawn(move || fake_live(&socket, &live))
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
    let _app = Running(app);
    let ask = |call: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ignition"))
            .arg("do")
            .args(call)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("HOME", base.path())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    };
    let log_tail = || {
        let log = std::fs::read_to_string(base.path().join("ignition.log")).unwrap_or_default();
        log.chars()
            .rev()
            .take(3000)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>()
    };

    let end = Instant::now() + Duration::from_secs(120);
    while !log_tail().contains("following Ableton Live") {
        assert!(Instant::now() < end, "never followed Live:\n{}", log_tail());
        std::thread::sleep(Duration::from_millis(200));
    }
    let dark = universe_one(&sacn, Duration::from_secs(10)).unwrap_or_else(|| panic!("no sACN on universe 1:\n{}", log_tail()));
    let (dark_up, dark_sum) = light(&dark);
    eprintln!("before the intro's show (beat 40): {dark_up} of 512 up, sum {dark_sum}");

    // Each song: Live there (a quarter in, then halfway, then three
    // quarters: one of them is lit), the engine on it, the stage lit.
    let mut failed = Vec::new();
    let mut lit_at = None;
    for song in &songs {
        let started = Instant::now();
        let mut followed = false;
        let mut best = (0, 0);
        for fraction in [0.25, 0.5, 0.75] {
            live.at(song.start + (song.end - song.start) * fraction);
            let end = Instant::now() + Duration::from_secs(45);
            while !followed {
                let now = ask(&["read.get_followed_song"]);
                followed = now.contains(&format!("\"entry\":{}", song.entry)) || now.contains(&format!("\"entry\": {}", song.entry));
                if Instant::now() > end {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            // The lights settle on the place (a second of frames).
            let levels = universe_one(&sacn, Duration::from_millis(1500)).unwrap_or_default();
            let (up, sum) = light(&levels);
            if sum > best.1 {
                best = (up, sum);
            }
            if followed && sum > dark_sum {
                lit_at.get_or_insert(song.start + (song.end - song.start) * fraction);
                break;
            }
        }
        let lit = best.1 > dark_sum;
        eprintln!(
            "{:28} entry {:2}: {} {}, {} of 512 up (sum {}), {:.1?}",
            song.title,
            song.entry,
            if followed { "followed" } else { "NOT FOLLOWED" },
            if lit { "lit" } else { "DARK" },
            best.0,
            best.1,
            started.elapsed()
        );
        if !(followed && lit) {
            failed.push(format!(
                "{} (followed {followed}, lit {lit}): {}",
                song.title,
                ask(&["read.get_following"]).chars().take(400).collect::<String>()
            ));
        }
    }

    // STOP, then Play, in a lit place: lit again once Live plays.
    let at = lit_at.expect("some song lit");
    live.at(at);
    std::thread::sleep(Duration::from_secs(2));
    live.playing.store(false, Ordering::Release);
    std::thread::sleep(Duration::from_secs(2));
    let stopped = light(&universe_one(&sacn, Duration::from_millis(1000)).unwrap_or_default());
    live.playing.store(true, Ordering::Release);
    let end = Instant::now() + Duration::from_secs(10);
    let replayed = loop {
        let now = light(&universe_one(&sacn, Duration::from_millis(500)).unwrap_or_default());
        if now.1 > dark_sum || Instant::now() > end {
            break now;
        }
    };
    eprintln!(
        "stopped at beat {at:.1}: {} up (sum {}); played again: {} up (sum {})",
        stopped.0, stopped.1, replayed.0, replayed.1
    );
    if replayed.1 <= dark_sum {
        failed.push(format!(
            "STOP then Play left the stage dark ({} up, sum {})",
            replayed.0, replayed.1
        ));
    }

    live.stop.store(true, Ordering::Release);
    playing.join().expect("Live stopped");
    assert!(
        failed.is_empty(),
        "{} of {} failed:\n{}\n\nlog:\n{}",
        failed.len(),
        songs.len(),
        failed.join("\n"),
        log_tail()
    );
}
