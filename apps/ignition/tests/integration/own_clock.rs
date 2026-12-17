//! Ignition on its own clock (`--own-clock`: the phone's way, and the
//! desktop's when Live isn't there), headless on the recital: every song of
//! the setlist opened in turn, its reference's files there, played from
//! partway in, playing and the stage lit on sACN.
//!
//! No sound card here (`--null`): the reference is what the engine plays,
//! not what this test hears. `IGNITION_RECITAL` names the library (Songs/,
//! Setlists/; `scripts/ignition/recital-library.sh`), copied with each
//! song's Media linked, not copied. Without it the test says so and passes.

use std::{
    net::{Ipv4Addr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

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

fn light(levels: &[u8]) -> (usize, u32) {
    (
        levels.iter().filter(|level| **level > 0).count(),
        levels.iter().map(|level| u32::from(*level)).sum(),
    )
}

/// The library copied under `to`, each song's Media a link to the original
/// (gigabytes, only read).
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            if entry.file_name() == "Media" {
                std::os::unix::fs::symlink(entry.path(), &target).expect("linked");
            } else {
                copy_tree(&entry.path(), &target);
            }
        } else {
            std::fs::copy(entry.path(), &target).expect("copied");
        }
    }
}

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

/// A song of the setlist: its entry and title, and its folder's session.
struct Entry {
    entry: u64,
    title: String,
}

fn setlist(library: &Path) -> Vec<Entry> {
    let file = std::fs::read_dir(library.join("Setlists"))
        .expect("the setlists")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "setlist"))
        .expect("the recital's setlist");
    let text = std::fs::read_to_string(file).expect("read");
    text.lines()
        .filter(|line| line.contains(", song "))
        .map(|line| {
            let entry = line
                .trim()
                .trim_start_matches("{id ")
                .split(',')
                .next()
                .expect("an id")
                .trim()
                .parse()
                .expect("a number");
            let title = line
                .split("title \"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .expect("a title")
                .to_owned();
            Entry { entry, title }
        })
        .collect()
}

/// The files the song's Reference folder plays (its child tracks' audio
/// items), and those of them that aren't there.
fn reference_files(song: &Path) -> (usize, Vec<String>) {
    let name = song.file_name().expect("a name").to_string_lossy().into_owned();
    let text = std::fs::read_to_string(song.join(format!("{name}.session"))).expect("the session");
    let id_of = |line: &str| {
        line.trim()
            .trim_start_matches("{id ")
            .split(',')
            .next()
            .map(|id| id.trim().to_owned())
    };
    let reference = text
        .lines()
        .find(|line| line.contains(", name Reference,"))
        .and_then(id_of)
        .expect("a Reference track");
    let children: Vec<String> = text
        .lines()
        .filter(|line| line.contains(&format!(", parent {reference}")))
        .filter_map(id_of)
        .collect();
    let files: Vec<String> = text
        .lines()
        .filter(|line| line.contains("kind audio") && children.iter().any(|child| line.contains(&format!(", track {child},"))))
        .filter_map(|line| {
            line.split("source \"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .map(str::to_owned)
        })
        .collect();
    let missing = files
        .iter()
        .filter(|file| !song.join(file).exists() && !Path::new(file).exists())
        .cloned()
        .collect();
    (files.len(), missing)
}

fn number_after(json: &str, key: &str) -> Option<f64> {
    let rest = json.split(&format!("\"{key}\":")).nth(1)?;
    rest.trim_start()
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e'))
        .next()?
        .parse()
        .ok()
}

#[test]
fn every_song_of_the_recital_plays_its_reference_on_ignitions_own_clock_and_lights() {
    let Some(recital) = std::env::var_os("IGNITION_RECITAL").map(PathBuf::from) else {
        eprintln!("IGNITION_RECITAL isn't set: the recital isn't played");
        return;
    };
    let base = tempfile::tempdir().expect("a folder");
    let copy = base.path().join("library");
    copy_tree(&recital, &copy);
    let songs = setlist(&copy);
    let (data, config, runtime) = (base.path().join("data"), base.path().join("config"), base.path().join("run"));
    for folder in [&data, &config, &runtime] {
        std::fs::create_dir_all(folder).expect("made");
    }
    let sacn = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    sacn.set_read_timeout(Some(Duration::from_millis(50))).expect("a timeout");
    let sacn_port = sacn.local_addr().expect("bound").port();
    let lights_port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("a port")
        .local_addr()
        .expect("bound")
        .port();

    let log = std::fs::File::create(base.path().join("ignition.log")).expect("a log");
    let app = Command::new(env!("CARGO_BIN_EXE_ignition"))
        .args(["--own-clock", "--null", "--headless", "--keep", "--setlist", "recital"])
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
            .map(|out| format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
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
    // Playing, and where it was put (the anchor, samples at `rate`).
    let transport = || {
        let json = ask(&["read.get_transport"]);
        let rate = json
            .split("\"rate\":")
            .nth(1)
            .and_then(|rest| number_after(&format!("\"r\":{rest}"), "r"))
            .unwrap_or(48_000.0);
        (
            json.contains("\"playing\":true"),
            number_after(&json, "anchor").map(|anchor| anchor / rate),
        )
    };

    // The set open, and the engine answering.
    let end = Instant::now() + Duration::from_secs(120);
    while !ask(&["read.get_set_performance"]).contains("\"current\"") {
        assert!(
            Instant::now() < end,
            "the set never opened:\n{}\n{}",
            ask(&["read.get_set_performance"]),
            log_tail()
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    eprintln!(
        "hearing: {}",
        ask(&["read.get_set_performance"])
            .split("\"hearing\"")
            .nth(1)
            .map_or("?", |rest| &rest[..rest.len().min(30)])
    );
    // Dark: the intro's first second, stopped (its show comes in at 42 s).
    let dark = light(&universe_one(&sacn, Duration::from_secs(3)).unwrap_or_else(|| panic!("no sACN on universe 1:\n{}", log_tail())));
    eprintln!("at the start, stopped: {} of 512 up, sum {}", dark.0, dark.1);

    let mut failed = Vec::new();
    for song in &songs {
        let started = Instant::now();
        let (files, missing) = reference_files(&copy.join("Songs").join(&song.title));
        let _ = ask(&["transport.stop"]);
        let asked = ask(&["perform.go_to_song", &format!("entry={}", song.entry)]);
        let end = Instant::now() + Duration::from_secs(45);
        let mut opened = false;
        while !opened && Instant::now() < end {
            let now = ask(&["read.get_followed_song"]);
            opened = now.contains(&format!("\"entry\":{}", song.entry)) || now.contains(&format!("\"entry\": {}", song.entry));
            std::thread::sleep(Duration::from_millis(200));
        }
        let length = number_after(
            &std::fs::read_to_string(copy.join("Songs").join(&song.title).join(format!("{}.song", song.title)))
                .unwrap_or_default()
                .replace("length ", "\"length\":"),
            "length",
        )
        .unwrap_or(120.0);
        // Played from 40% in, then from 60% if that place is dark.
        let mut best = (0, 0);
        let (mut playing, mut put) = (false, None);
        for fraction in [0.4, 0.6] {
            let _ = ask(&["transport.seek", &format!("seconds={:.2}", length * fraction)]);
            let _ = ask(&["transport.play"]);
            std::thread::sleep(Duration::from_millis(500));
            let levels = universe_one(&sacn, Duration::from_millis(2000)).unwrap_or_default();
            (playing, put) = transport();
            let now = light(&levels);
            if now.1 > best.1 {
                best = now;
            }
            if best.1 > dark.1 {
                break;
            }
        }
        let _ = ask(&["transport.stop"]);
        let lit = best.1 > dark.1;
        eprintln!(
            "{:28} entry {:2}: {} reference file(s), {} missing; {}; {} from {:.1} s of {length:.0}; {} ({} up, sum {}); {:.1?}",
            song.title,
            song.entry,
            files,
            missing.len(),
            if opened { "opened" } else { "NOT OPENED" },
            if playing { "playing" } else { "NOT PLAYING" },
            put.unwrap_or(f64::NAN),
            if lit { "lit" } else { "DARK" },
            best.0,
            best.1,
            started.elapsed()
        );
        if !(opened && lit && playing && files > 0 && missing.is_empty()) {
            failed.push(format!(
                "{}: opened {opened}, lit {lit}, playing {playing} from {put:?}, reference {files} missing {missing:?}; asked: {}",
                song.title,
                asked.chars().take(300).collect::<String>()
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} failed:\n{}\n\nlog:\n{}",
        failed.len(),
        songs.len(),
        failed.join("\n"),
        log_tail()
    );
}
