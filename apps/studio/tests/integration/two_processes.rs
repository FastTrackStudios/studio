//! The gate's run (G4), as one test of two real Studio processes: the R1
//! fixture (`multitrack-click.RPP`, its media generated as `fixture.toml`
//! says) made a session folder; `studio` started on it hosts it and plays
//! through the null device (the playhead moves on, sound leaves the
//! device); a second `studio` started on the same folder joins it through
//! the launcher (the lock, the socket, the ticket) instead of opening it
//! twice, and draws the same waveforms (it finds the session's media in the
//! host's folder) and keeps to the host's place, its stop, seek and play done
//! by the host; a fader moved in one window shows in the other, an item moved in
//! the other shows in the first; the host stops and quits, the joined
//! window hears it and ends; both exit cleanly, and the folder holds the
//! edits, with no lock, socket or ticket left behind.
//!
//! Each process is driven over stdin and stdout (`studio --drive`). The
//! test waits on their answers, each bounded, never on a clock: nothing
//! here sleeps. Nothing binds a port; telemetry doesn't export; the
//! children's home, configuration and runtime folders are the test's own.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Duration,
};

use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use serde_json::{Value, json};
use studio_engine::{Config, Output};
use track::TrackId;

/// How long any one answer may take: generous, as a cold start on a busy
/// machine is slow. Only a hang ever waits this long.
const ANSWER: Duration = Duration::from_secs(60);
const RATE: u32 = 48_000;

fn r1() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP")
}

/// `seconds` of a sine at `hz`, `db` below full scale (or a click on every
/// beat at 120 bpm, `hz` 0), as `fixture.toml` asks for R1's media.
fn write_wav(path: &Path, hz: f64, db: f64, seconds: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("a WAV file");
    let gain = 10f64.powf(db / 20.0);
    for n in 0..RATE * seconds {
        let t = f64::from(n) / f64::from(RATE);
        let sample = if hz > 0.0 {
            (std::f64::consts::TAU * hz * t).sin() * gain
        } else if n % (RATE / 2) < 480 {
            gain
        } else {
            0.0
        };
        writer.write_sample(sample as f32).expect("a sample");
    }
    writer.finalize().expect("written");
}

/// R1 as a session folder: its media, and the REAPER project imported and saved.
fn r1_session(folder: &Path) {
    let media = folder.join("Media");
    std::fs::create_dir_all(&media).expect("the media folder");
    write_wav(&media.join("click.wav"), 0.0, -6.0, 16);
    write_wav(&media.join("bass.wav"), 55.0, -12.0, 16);
    write_wav(&media.join("keys.wav"), 440.0, -18.0, 16);
    let engine = studio::start_engine(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(folder).expect("a session folder");
    engine.open(&r1()).expect("R1 imports");
    engine.save().expect("saved");
}

/// A `studio --drive` process, its answers read on a thread of their own.
struct Studio {
    name: &'static str,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    /// Where its stderr goes, and its partner's, when they're kept: said
    /// when it goes quiet.
    said: Vec<PathBuf>,
}

impl Studio {
    fn start(name: &'static str, folder: &Path, places: &Places, extra: &[&str]) -> Studio {
        let mut child = Command::new(env!("CARGO_BIN_EXE_studio"))
            .arg(folder)
            .arg("--drive")
            .args(extra)
            .env("OTEL_SDK_DISABLED", "true")
            .env("XDG_RUNTIME_DIR", &places.runtime)
            .env("HOME", &places.home)
            .env("XDG_CONFIG_HOME", places.home.join("config"))
            .env("XDG_DATA_HOME", places.home.join("data"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("studio starts");
        let stdin = child.stdin.take().expect("its stdin");
        let stdout = BufReader::new(child.stdout.take().expect("its stdout"));
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        let mut studio = Studio {
            name,
            child,
            stdin,
            lines,
            said: Vec::new(),
        };
        assert_eq!(studio.next()["event"], "ready", "{name} is ready");
        studio
    }

    /// Its next answer.
    fn next(&mut self) -> Value {
        let line = self.lines.recv_timeout(ANSWER).unwrap_or_else(|why| {
            let exit = self.child.try_wait().ok().flatten();
            let said: String = self
                .said
                .iter()
                .map(|path| format!("--- {}:\n{}\n", path.display(), std::fs::read_to_string(path).unwrap_or_default()))
                .collect();
            panic!("{} said nothing ({why:?}; exit {exit:?}); what they said:\n{said}", self.name)
        });
        serde_json::from_str(&line).unwrap_or_else(|why| panic!("{} said {line:?}: {why}", self.name))
    }

    fn ask(&mut self, command: Value) -> Value {
        writeln!(self.stdin, "{command}")
            .and_then(|()| self.stdin.flush())
            .expect("a command sent");
        self.next()
    }

    /// The window runs `action` (a contract's action, named `contract.name`).
    fn does(&mut self, name: &str, action: impl serde::Serialize) {
        let mut action = serde_json::to_value(action).expect("an action");
        action["action"] = json!(name);
        let done = self.ask(json!({ "cmd": "do", "action": action }));
        assert_eq!(done["ok"], true, "{}: {name}: {done}", self.name);
    }

    /// Wait until the window shows `shows`: its status when it does.
    fn shows(&mut self, shows: Value) -> Value {
        let seen = self.ask(json!({ "cmd": "until", "shows": shows, "within_ms": ANSWER.as_millis() as u64 }));
        assert_eq!(seen["ok"], true, "{} never showed {shows}: {seen}", self.name);
        seen["status"].clone()
    }

    /// Wait for it to end: its stdout closes, then it's reaped.
    fn ends(mut self) -> std::process::ExitStatus {
        loop {
            match self.lines.recv_timeout(ANSWER) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("{} didn't end", self.name),
            }
        }
        self.child.wait().expect("reaped")
    }
}

impl Drop for Studio {
    /// A test that fails leaves no process behind: this one, by its handle.
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The children's own folders.
struct Places {
    runtime: PathBuf,
    home: PathBuf,
}

impl Places {
    /// The children's folders under `root`, private.
    fn under(root: &Path) -> Places {
        let places = Places {
            runtime: root.join("run"),
            home: root.join("home"),
        };
        for folder in [&places.runtime, &places.home] {
            std::fs::create_dir_all(folder).expect("a folder");
            std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700)).expect("private");
        }
        places
    }
}

#[test]
#[ignore = "integration: two real Studio processes (the studio binary), one hosting the session and one joining over a socket"]
fn a_folder_left_locked_by_a_host_that_died_is_hosted_again() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    let song = root.path().join("Song");
    r1_session(&song);
    let dead = places.runtime.join("fts-studio").join("session-1-0.sock");
    std::fs::write(song.join(".session-host"), format!("pid 1\nsocket {}\n", dead.display())).expect("a lock left behind");

    let mut host = Studio::start("the new host", &song, &places, &["--null"]);
    host.shows(json!({ "tracks": ["Click", "Bass", "Keys"] }));
    assert_eq!(
        host.ask(json!({ "cmd": "status" }))["device"],
        "null",
        "it hosts (and plays), it didn't try to join"
    );
    let lock = std::fs::read_to_string(song.join(".session-host")).expect("the lock");
    assert!(lock.contains(&format!("pid {}", host.child.id())), "the lock is taken over: {lock}");
    assert_eq!(host.ask(json!({ "cmd": "quit" }))["ok"], true);
    assert!(host.ends().success());
    assert!(!song.join(".session-host").exists(), "and let go on quitting");
}

/// Spawn `studio --drive` on `folder` without waiting for it, its stderr
/// kept in `said`.
fn spawn(folder: &Path, places: &Places, said: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_studio"))
        .arg(folder)
        .args(["--drive", "--null"])
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", &places.runtime)
        .env("HOME", &places.home)
        .env("XDG_CONFIG_HOME", places.home.join("config"))
        .env("XDG_DATA_HOME", places.home.join("data"))
        .env("RUST_LOG", "warn")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(said).expect("a file for what it says"))
        .spawn()
        .expect("studio starts")
}

impl Studio {
    /// A process spawned already, driven from now on.
    fn driving(name: &'static str, mut child: Child, said: &[PathBuf]) -> Studio {
        let stdin = child.stdin.take().expect("its stdin");
        let stdout = BufReader::new(child.stdout.take().expect("its stdout"));
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        let mut studio = Studio {
            name,
            child,
            stdin,
            lines,
            said: said.to_vec(),
        };
        assert_eq!(studio.next()["event"], "ready", "{name} is ready");
        studio
    }
}

#[test]
#[ignore = "integration: two real Studio processes (the studio binary), one hosting the session and one joining over a socket"]
fn two_studios_started_on_one_folder_at_once_leave_one_host_and_one_joined() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    for round in 0..10 {
        // A new session, made by whichever hosts it.
        let song = root.path().join(format!("Song {round}"));
        let said = [
            root.path().join(format!("first {round}.txt")),
            root.path().join(format!("second {round}.txt")),
        ];
        let (first, second) = (spawn(&song, &places, &said[0]), spawn(&song, &places, &said[1]));
        let mut both = [
            Studio::driving("the first", first, &said),
            Studio::driving("the second", second, &[said[1].clone(), said[0].clone()]),
        ];
        let devices: Vec<String> = both
            .iter_mut()
            .map(|studio| {
                studio.ask(json!({ "cmd": "status" }))["device"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let hosts: Vec<usize> = (0..2).filter(|n| devices[*n] == "null").collect();
        assert_eq!(
            hosts.len(),
            1,
            "round {round}: one hosts (and plays), the other joined: {devices:?}"
        );
        let (host, guest) = (hosts[0], 1 - hosts[0]);
        assert_eq!(devices[guest], "joined", "round {round}");
        both[guest].shows(json!({ "others": 1 }));
        let lock = std::fs::read_to_string(song.join(".session-host")).expect("the host's lock");
        assert!(
            lock.contains(&format!("pid {}", both[host].child.id())),
            "round {round}: the lock names the host: {lock}"
        );
        let [first, second] = both;
        let (mut host, mut guest) = if host == 0 { (first, second) } else { (second, first) };
        assert_eq!(host.ask(json!({ "cmd": "quit" }))["ok"], true);
        assert_eq!(guest.next()["event"], "host_gone", "round {round}");
        assert!(host.ends().success() && guest.ends().success(), "round {round}: both exit cleanly");
        assert!(!song.join(".session-host").exists(), "round {round}: the lock is let go");
        // The one folder, opened once: it opens again cleanly.
        let engine = studio::start_engine(Config {
            output: Output::Offline,
            ..Config::default()
        })
        .expect("an offline engine");
        engine
            .open(&song)
            .unwrap_or_else(|why| panic!("round {round}: the folder reopens: {why}"));
    }
}

/// Quit, and started again at once: the new one waits for the old one and
/// has the song to itself, every time.
#[test]
#[ignore = "integration: two real Studio processes (the studio binary), one hosting the session and one joining over a socket"]
fn a_studio_started_while_the_last_one_closes_opens_the_song_itself() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    let song = root.path().join("Song");
    r1_session(&song);
    let mut last = Studio::start("the first", &song, &places, &["--null"]);
    for round in 0..8 {
        let said = root.path().join(format!("said {round}.txt"));
        assert_eq!(last.ask(json!({ "cmd": "quit" }))["ok"], true);
        let next = spawn(&song, &places, &said);
        let mut next = Studio::driving("the next", next, std::slice::from_ref(&said));
        let words = std::fs::read_to_string(&said).unwrap_or_default();
        next.shows(json!({ "tracks": ["Click", "Bass", "Keys"] }));
        assert_eq!(
            next.ask(json!({ "cmd": "status" }))["device"],
            "null",
            "round {round}: it hosts (and plays), it didn't join the one closing:\n{words}"
        );
        assert!(last.ends().success(), "round {round}: the last one ends as ever");
        let lock = std::fs::read_to_string(song.join(".session-host")).expect("the lock");
        assert!(
            lock.contains(&format!("pid {}", next.child.id())) && !lock.contains("closing"),
            "round {round}: the lock is the new one's: {lock}"
        );
        last = next;
    }
    assert_eq!(last.ask(json!({ "cmd": "quit" }))["ok"], true);
    assert!(last.ends().success());
}

#[test]
#[ignore = "integration: two real Studio processes (the studio binary), one hosting the session and one joining over a socket"]
fn two_studio_processes_open_r1_play_it_edit_together_and_close_cleanly() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    let song = root.path().join("Song");
    r1_session(&song);
    let names = json!(["Click", "Bass", "Keys"]);

    // The host: opens R1's folder, plays through the null device.
    let mut host = Studio::start("the host", &song, &places, &["--null"]);
    assert_eq!(host.shows(json!({ "tracks": names }))["device"], "null");
    host.does("transport.play", json!({}));
    let playing = host.shows(json!({ "playing_past": 0.5 }));
    assert_eq!(playing["shown_playing"], true, "the transport bar shows it playing: {playing}");
    assert!(
        playing["device_frames"].as_u64().unwrap_or(0) >= u64::from(RATE / 2),
        "the device's clock ran: {playing}"
    );
    let loudest = playing["device_loudest"].as_f64().unwrap_or(0.0);
    assert!(loudest > 0.05, "sound left the device: {playing}");
    let lock = std::fs::read_to_string(song.join(".session-host")).expect("the host's lock");
    assert!(
        lock.contains(&format!("pid {}", host.child.id())),
        "the lock names the host: {lock}"
    );

    // The second window: the same folder, joined through the launcher.
    let mut guest = Studio::start("the second window", &song, &places, &[]);
    guest.shows(json!({ "tracks": names }));
    // The same waveforms in both: the second window finds the session's
    // media in the host's folder, not its own working folder.
    let hosts = host.shows(json!({ "waveforms": 3 }))["waveforms"].clone();
    let guests = guest.shows(json!({ "waveforms": 3 }))["waveforms"].clone();
    assert_eq!(
        hosts.as_object().map(serde_json::Map::len),
        Some(3),
        "the host draws all three files: {hosts}"
    );
    assert_eq!(guests, hosts, "the second window draws the same waveforms as the host");
    let guest_status = guest.shows(json!({ "others": 1 }));
    assert_eq!(guest_status["device"], "joined", "a joined window plays nothing itself");
    host.shows(json!({ "others": 1 }));

    // An edit in each, seen in the other.
    host.does(
        "mixer.set_volume",
        MixerAction::SetVolume {
            id: StripId::Track(TrackId(2)),
            gain: 0.5,
        },
    );
    guest.shows(json!({ "gain": [2, 0.5] }));
    guest.does(
        "item.move_item",
        ItemAction::MoveItem {
            id: ItemId(2),
            track: TrackId(2),
            position: 4.0,
        },
    );
    host.shows(json!({ "item": [2, 2, 4.0] }));
    let still = host.ask(json!({ "cmd": "status" }));
    assert!(
        still["seconds"].as_f64().unwrap_or(0.0) > playing["seconds"].as_f64().unwrap_or(0.0),
        "still playing: {still}"
    );

    // The joined window is where the host is, and its presses are the
    // host's to do.
    guest.shows(json!({ "playing_past": playing["seconds"] }));
    guest.does("transport.stop", json!({}));
    host.shows(json!({ "playing": false }));
    guest.shows(json!({ "playing": false }));
    guest.does("transport.seek", json!({ "seconds": 20.0 }));
    host.shows(json!({ "playing_past": 19.9 }));
    guest.does("transport.play", json!({}));
    let on = host.shows(json!({ "playing_past": 20.5 }));
    assert_eq!(on["playing"], true, "{on}");
    let along = guest.shows(json!({ "playing_past": 20.5 }));
    assert_eq!(along["device_loudest"], 0.0, "it's heard in the host alone: {along}");

    // Stop, and close the host: the joined window hears it and ends.
    host.does("transport.stop", json!({}));
    assert_eq!(host.ask(json!({ "cmd": "quit" }))["ok"], true);
    assert_eq!(guest.next()["event"], "host_gone", "the joined window is told");
    assert!(host.ends().success(), "the host exits cleanly");
    assert!(guest.ends().success(), "the joined window exits cleanly");

    // The folder: the edits kept, no lock left; nothing left in the runtime folder.
    assert!(!song.join(".session-host").exists(), "the host's lock is gone");
    let leftovers: Vec<_> = std::fs::read_dir(places.runtime.join("fts-studio"))
        .expect("the runtime folder")
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert!(leftovers.is_empty(), "no socket or ticket is left: {leftovers:?}");
    let reopened = studio::start_engine(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    reopened.open(&song).expect("the folder reopens");
    let project = project::Project::state(&*reopened.project);
    let tracks: Vec<&str> = project.tracks.all().iter().map(|track| track.name.as_str()).collect();
    assert_eq!(tracks, ["Click", "Bass", "Keys"]);
    assert_eq!(project.mixer.strip(TrackId(2)).gain, 0.5, "the fader moved in the host");
    let item = project.items.get(ItemId(2)).expect("the bass's item");
    assert_eq!(
        (item.track, item.position),
        (TrackId(2), 4.0),
        "the item moved in the second window"
    );
}

impl Studio {
    /// Send the process a signal: `STOP` is a computer that hangs, `CONT` it
    /// going on, `KILL` one that dies with nothing said.
    fn signal(&self, signal: &str) {
        let sent = Command::new("kill").args(["-s", signal, &self.child.id().to_string()]).status();
        assert!(sent.expect("kill runs").success(), "{} takes {signal}", self.name);
    }

    fn turns(&mut self, track: u64, gain: f64) {
        let id = StripId::Track(TrackId(track));
        self.does("mixer.set_volume", MixerAction::SetVolume { id, gain });
    }
}

/// Four processes at once: one comes late, one hangs for longer than anybody
/// is waited for and goes on, one dies, and at last the host dies. Everyone
/// left has every edit each time, and the next host has the song with all of
/// it, saved or not.
#[test]
#[ignore = "integration: four real Studio processes (the studio binary), one hosting the session and three joining over a socket"]
fn four_studios_keep_every_edit_through_a_late_one_a_hang_and_two_deaths() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    let song = root.path().join("Song");
    r1_session(&song);
    let mut host = Studio::start("the host", &song, &places, &["--null"]);
    let mut anna = Studio::start("Anna", &song, &places, &[]);
    let mut ben = Studio::start("Ben", &song, &places, &[]);
    host.shows(json!({ "others_are": 2 }));
    host.does("transport.play", json!({}));
    host.turns(1, 0.9);
    anna.turns(2, 0.8);
    ben.turns(3, 0.7);

    // Late: everything done so far, and where it plays.
    let mut late = Studio::start("the late one", &song, &places, &[]);
    for (track, gain) in [(1, 0.9), (2, 0.8), (3, 0.7)] {
        late.shows(json!({ "gain": [track, gain] }));
    }
    late.shows(json!({ "playing_past": 0.5 }));
    for studio in [&mut host, &mut anna, &mut ben, &mut late] {
        studio.shows(json!({ "others_are": 3 }));
    }

    // A hang: gone from the others, whose work goes on, and all there after.
    anna.signal("STOP");
    for studio in [&mut host, &mut ben, &mut late] {
        studio.shows(json!({ "others_are": 2 }));
    }
    late.turns(1, 0.6);
    ben.shows(json!({ "gain": [1, 0.6] }));
    anna.signal("CONT");
    anna.shows(json!({ "gain": [1, 0.6] }));
    anna.turns(2, 0.5);
    for studio in [&mut host, &mut ben, &mut late] {
        studio.shows(json!({ "gain": [2, 0.5] }));
        studio.shows(json!({ "others_are": 3 }));
    }

    // A death: what it did just before is everybody's.
    ben.turns(3, 0.4);
    host.shows(json!({ "gain": [3, 0.4] }));
    ben.signal("KILL");
    drop(ben);
    for studio in [&mut host, &mut anna, &mut late] {
        studio.shows(json!({ "others_are": 2 }));
        studio.shows(json!({ "gain": [3, 0.4] }));
    }

    // The host dies: the others are told, and whoever starts next hosts the
    // song as they all had it. Nobody saved it.
    late.turns(1, 0.3);
    host.shows(json!({ "gain": [1, 0.3] }));
    host.signal("KILL");
    drop(host);
    for mut studio in [anna, late] {
        assert_eq!(studio.next()["event"], "host_gone", "{}", studio.name);
        assert!(studio.ends().success());
    }
    let mut next = Studio::start("the next host", &song, &places, &["--null"]);
    let mut again = Studio::start("Anna again", &song, &places, &[]);
    assert_eq!(next.ask(json!({ "cmd": "status" }))["device"], "null", "it hosts");
    for studio in [&mut next, &mut again] {
        for (track, gain) in [(1, 0.3), (2, 0.5), (3, 0.4)] {
            studio.shows(json!({ "gain": [track, gain] }));
        }
    }
    assert_eq!(next.ask(json!({ "cmd": "quit" }))["ok"], true);
    assert_eq!(again.next()["event"], "host_gone");
    assert!(next.ends().success() && again.ends().success());
    assert!(!song.join(".session-host").exists(), "nothing is left behind");
}

/// An agent on the running Studio, through MCP (`studio mcp`).
#[path = "agents/mcp.rs"]
mod agents;
