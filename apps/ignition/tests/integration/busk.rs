//! The Console's busk over the lights' link (what the iPhone sends), with
//! the recital's set open and with no set at all: GO MODE set to Queued, a
//! library look (as the Looks page asks for one) and its energy wait (the
//! badge's Queued: nothing lands),
//! GO lands them (sACN brighter than before), Black out darkens the stage.
//! Ignition headless on its own clock, stopped, so only the busk moves the
//! lights.
//!
//! `IGNITION_RECITAL` names the recital's library (`recital-library.sh`);
//! without it only the no-set half runs.

use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use ignition_link::{DeskLink, Status};
use launcher_model::{
    busk::{BuskPress, Change, GoMode, Hold},
    live_fx::LightAsk,
};

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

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

fn sum(levels: &[u8]) -> u32 {
    levels.iter().map(|level| u32::from(*level)).sum()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            if entry.file_name() != "Media" {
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

/// Ignition opened on `library` (the set `recital` when `set`), busked
/// over the link: Queued waits, GO lands, Black out darkens.
fn busk(library: Option<&Path>) {
    let base = tempfile::tempdir().expect("a folder");
    let copy = base.path().join("library");
    match library {
        Some(library) => copy_tree(library, &copy),
        None => {
            for folder in ["Songs", "Setlists"] {
                std::fs::create_dir_all(copy.join(folder)).expect("made");
            }
        }
    }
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
    let mut command = Command::new(env!("CARGO_BIN_EXE_ignition"));
    command.args(["--own-clock", "--null", "--headless", "--keep"]);
    if library.is_some() {
        command.args(["--setlist", "recital"]);
    }
    let app = command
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
    let said = || std::fs::read_to_string(base.path().join("ignition.log")).unwrap_or_default();
    let which = if library.is_some() { "with the recital" } else { "with no set" };

    // The link, as the phone joins it.
    let pass_file = super::lights_link_pass(base.path(), &data);
    let end = Instant::now() + Duration::from_secs(120);
    while !pass_file.exists() {
        assert!(Instant::now() < end, "{which}: the lights' link never opened:\n{}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
    let pass = lan_carrier::Pass::load_or_mint(&pass_file).expect("the pass");
    let carrier = lan_carrier::join(SocketAddr::from(([127, 0, 0, 1], lights_port)), carrier::PeerId(7), &pass).expect("the phone joins");
    let mut link = DeskLink::new(Arc::new(carrier));
    let poll_until = |link: &mut DeskLink, what: &str, most: Duration, done: &dyn Fn(&DeskLink) -> bool| {
        let end = Instant::now() + most;
        while !done(link) {
            assert!(
                Instant::now() < end,
                "{which}: {what} never came (busk {:?}, status {:?}):\n{}",
                link.busk(),
                link.status(now_ms()),
                said()
            );
            link.poll(now_ms());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    poll_until(&mut link, "the link up with the busk", Duration::from_secs(30), &|link| {
        link.busk().is_some() && matches!(link.status(now_ms()), Status::Up { .. })
    });

    if library.is_none() {
        // No song: the desktop pairs its default venue (Room 138, #1397:
        // Ignition opens lit and its presses play), so the lights go out
        // on universe 1. The busk answers: Queued, the holds, GO.
        assert!(
            universe_one(&sacn, Duration::from_secs(3)).is_some(),
            "{which}: no sACN from the default venue:\n{}",
            said()
        );
        link.press(BuskPress::SetGoMode(GoMode::Queued)).expect("sent");
        link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
        poll_until(&mut link, "Queued and Black out", Duration::from_secs(10), &|link| {
            link.busk()
                .is_some_and(|busk| busk.go == GoMode::Queued && busk.hold == Some(Hold::BlackOut))
        });
        link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
        link.press(BuskPress::Change {
            change: Change::Energy(0.5),
            at: now_ms(),
        })
        .expect("sent");
        poll_until(&mut link, "the energy waiting", Duration::from_secs(10), &|link| {
            link.busk()
                .is_some_and(|busk| busk.hold.is_none() && busk.pending.energy == Some(0.5))
        });
        link.press(BuskPress::Go).expect("sent");
        poll_until(&mut link, "GO landing it", Duration::from_secs(10), &|link| {
            link.busk()
                .is_some_and(|busk| busk.pending.energy.is_none() && (busk.energy - 0.5).abs() < 1e-6)
        });
        eprintln!("{which}: sACN from the default venue; Queued, Black out and GO answered over the link");
        return;
    }
    // Dark to start from: Black out held.
    if link.busk().is_some_and(|busk| busk.hold != Some(Hold::BlackOut)) {
        link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    }
    poll_until(&mut link, "Black out held", Duration::from_secs(10), &|link| {
        link.busk().is_some_and(|busk| busk.hold == Some(Hold::BlackOut))
    });
    let dark = sum(&universe_one(&sacn, Duration::from_secs(2)).unwrap_or_else(|| panic!("{which}: no sACN on universe 1:\n{}", said())));
    // Black out let go, Queued: a look and energy pressed wait for GO.
    link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    link.press(BuskPress::SetGoMode(GoMode::Queued)).expect("sent");
    link.press(BuskPress::Change {
        change: Change::Look(None),
        at: now_ms(),
    })
    .expect("sent");
    link.press(BuskPress::Go).expect("sent");
    poll_until(&mut link, "Queued, nothing held", Duration::from_secs(10), &|link| {
        link.busk().is_some_and(|busk| busk.hold.is_none() && busk.go == GoMode::Queued)
    });
    let before = sum(&universe_one(&sacn, Duration::from_secs(2)).unwrap_or_default());
    // A library look, as the phone's Looks page asks for one: seeded on the
    // desk through the venue's roles, then pressed (and held by Queued).
    link.ask(LightAsk::FromLibrary("cinematic-hang".into())).expect("sent");
    link.press(BuskPress::Change {
        change: Change::Energy(0.9),
        at: now_ms(),
    })
    .expect("sent");
    poll_until(&mut link, "the look waiting", Duration::from_secs(10), &|link| {
        link.busk().is_some_and(|busk| busk.pending.look.is_some())
    });
    let waiting = sum(&universe_one(&sacn, Duration::from_secs(2)).unwrap_or_default());
    link.press(BuskPress::Go).expect("sent");
    poll_until(&mut link, "GO landed it", Duration::from_secs(10), &|link| {
        link.busk().is_some_and(|busk| busk.pending.look.is_none())
    });
    let end = Instant::now() + Duration::from_secs(10);
    let gone = loop {
        link.poll(now_ms());
        let now = sum(&universe_one(&sacn, Duration::from_millis(300)).unwrap_or_default());
        if now > before || Instant::now() > end {
            break now;
        }
    };
    link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    poll_until(&mut link, "Black out held again", Duration::from_secs(10), &|link| {
        link.busk().is_some_and(|busk| busk.hold == Some(Hold::BlackOut))
    });
    let blacked = sum(&universe_one(&sacn, Duration::from_secs(2)).unwrap_or_default());
    eprintln!("{which}: black out {dark}, nothing up {before}, look queued {waiting}, after GO {gone}, black out again {blacked}");
    assert_eq!(waiting, before, "{which}: a queued look changed the stage before GO");
    assert!(gone > before, "{which}: GO didn't light the look ({gone} vs {before}):\n{}", said());
    assert!(blacked < gone, "{which}: Black out didn't darken the stage ({blacked} vs {gone})");
}

#[test]
fn the_console_busks_over_the_link_with_no_set_queued_waits_for_go() {
    busk(None);
}

#[test]
fn the_console_busks_over_the_link_on_the_recital_queued_waits_for_go() {
    match std::env::var_os("IGNITION_RECITAL") {
        Some(library) => busk(Some(Path::new(&library))),
        None => eprintln!("IGNITION_RECITAL isn't set: the recital isn't busked"),
    }
}
