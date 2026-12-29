//! The door: every refusal, typed (no pass, a wrong pass, another user, a
//! folder others can read); the pass handed over once through a ticket and
//! gone from the disk once picked up, and never shown; the host stopping
//! tells every joined window. And the lock: a second Studio on a hosted
//! folder joins, a stale lock is taken over, two takers leave one host.
//! Waits are on the carrier's own condition, never a fixed time.

use std::{os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};

use crate::{
    Admit, Relay, SocketNetwork, Traffic,
    door::{self, DoorError, Pass},
    join, join_with,
    lock::{self, Claim, LOCK},
};
use carrier::{Carrier, CarrierError, Event, Invite, Network, PeerId, Refusal, To};

fn private() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a folder");
    std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o700)).expect("made private");
    door::private_folder(folder.path()).expect("private");
    folder
}

fn relay_in(folder: &Path, admit: Admit) -> (Relay, Pass) {
    let pass = Pass::mint().expect("a pass");
    let relay = Relay::start_with(&folder.join("s.sock"), pass.clone(), admit, Traffic::default()).expect("a relay");
    (relay, pass)
}

fn refused(joined: Result<crate::SocketCarrier, DoorError>) -> Refusal {
    match joined {
        Err(DoorError::Refused(reason)) => reason,
        Err(other) => panic!("not refused: {other}"),
        Ok(_) => panic!("let in"),
    }
}

fn network(folder: &Path) -> SocketNetwork {
    SocketNetwork::in_folder(folder.to_path_buf(), Traffic::default(), |carrier| -> carrier::CarrierRef {
        Arc::new(carrier)
    })
}

#[test]
fn two_networks_of_one_process_share_side_by_side() {
    let folder = private();
    let (first, second) = (network(folder.path()), network(folder.path()));
    let one = first.ready_to_share().expect("the first answers");
    let two = second.ready_to_share().expect("and so does the second");
    assert_ne!(one, two, "each on a socket of its own");
}

#[test]
fn a_peer_without_the_pass_is_refused() {
    let folder = private();
    let (relay, _) = relay_in(folder.path(), Admit::default());
    assert_eq!(refused(join(relay.path(), PeerId(1), None)), Refusal::NoToken);
}

#[test]
fn a_wrong_pass_is_refused() {
    let folder = private();
    let (relay, _) = relay_in(folder.path(), Admit::default());
    let other = Pass::mint().expect("another pass");
    assert_eq!(refused(join(relay.path(), PeerId(1), Some(&other))), Refusal::WrongToken);
}

#[test]
fn a_process_of_another_user_is_refused_even_with_the_pass() {
    let folder = private();
    let (relay, pass) = relay_in(
        folder.path(),
        Admit {
            user: door::me().wrapping_add(1),
        },
    );
    assert_eq!(refused(join(relay.path(), PeerId(1), Some(&pass))), Refusal::WrongOwner);
}

#[test]
fn a_folder_others_can_read_is_refused_both_ways() {
    let folder = private();
    let (relay, pass) = relay_in(folder.path(), Admit::default());
    std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o755)).expect("opened up");
    assert_eq!(
        refused(join(relay.path(), PeerId(1), Some(&pass))),
        Refusal::NotPrivate,
        "no pass goes to a socket others can reach"
    );
    let opened = folder.path().join("open");
    std::fs::create_dir(&opened).expect("a folder");
    std::fs::set_permissions(&opened, std::fs::Permissions::from_mode(0o755)).expect("open");
    assert!(
        matches!(
            Relay::start(&opened.join("s.sock"), pass),
            Err(DoorError::Refused(Refusal::NotPrivate))
        ),
        "no relay in a folder others can reach"
    );
}

#[test]
fn the_right_pass_is_let_in_and_the_socket_is_the_users_alone() {
    let folder = private();
    let (relay, pass) = relay_in(folder.path(), Admit::default());
    let carrier = join(relay.path(), PeerId(1), Some(&pass)).expect("let in");
    assert_eq!(carrier.me(), PeerId(1));
    let mode = std::fs::metadata(relay.path()).expect("the socket").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn a_refusal_reaches_the_session_as_the_contract_s_error() {
    let folder = private();
    let host = network(folder.path());
    let shared = host.share(PeerId(1)).expect("shared");
    let socket = shared.invite.0.trim_start_matches("unix:").to_owned();
    // Somebody picks up the ticket first and keeps it; a stranger then
    // knocks, finds none, and is asked for a pass it hasn't got.
    door::private_folder(folder.path()).expect("still private");
    let stranger = join(Path::new(&socket), PeerId(9), None);
    assert_eq!(refused(stranger), Refusal::NoToken);
    let elsewhere = network(folder.path());
    let wrong = elsewhere.connect(&Invite("unix:relative.sock".into()), PeerId(2)).err();
    assert_eq!(wrong, Some(CarrierError::NotLoopback));
    drop(shared);
}

#[test]
fn the_pass_is_picked_up_once_and_is_gone_from_the_disk() {
    let folder = private();
    let host = network(folder.path());
    let shared = host.share(PeerId(1)).expect("shared");
    let socket = shared.invite.0.trim_start_matches("unix:").to_owned();
    let ticket = door::ticket_path(Path::new(&socket));
    assert!(ticket.exists(), "the ticket is laid for the first window");
    let mode = std::fs::metadata(&ticket).expect("the ticket").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let pass = std::fs::read_to_string(&ticket).expect("the ticket reads");
    assert!(pass.len() >= 32, "a pass of 32 random bytes");
    assert!(
        !shared.invite.0.contains(&pass) && !format!("{:?}", shared.invite).contains(&pass),
        "the invite holds no pass"
    );
    // Two other processes' windows (networks that don't host it) come in.
    let (first, second) = (network(folder.path()), network(folder.path()));
    let one = first.connect(&shared.invite, PeerId(2)).expect("the first window comes in");
    assert!(!ticket.exists(), "picked up and gone");
    let two = second
        .connect(&shared.invite, PeerId(3))
        .expect("the second knocks, finds a new ticket and comes in");
    assert!(!ticket.exists(), "gone again");
    assert_eq!((one.me(), two.me()), (PeerId(2), PeerId(3)));
}

#[test]
fn the_pass_is_never_shown() {
    let pass = Pass::mint().expect("a pass");
    assert_eq!(format!("{pass:?}"), "Pass(…)");
}

#[test]
fn when_the_host_stops_every_joined_window_hears_it() {
    let folder = private();
    let (relay, pass) = relay_in(folder.path(), Admit::default());
    let gone = crate::HostGone::default();
    let window = join_with(relay.path(), PeerId(2), Some(&pass), Traffic::default(), gone.clone()).expect("let in");
    assert!(!window.host_gone());
    let socket = relay.path().to_path_buf();
    drop(relay);
    assert!(window.wait(Duration::from_secs(10)), "the end arrives");
    assert!(window.host_gone(), "the window knows the host stopped");
    assert!(gone.wait(Some(Duration::from_secs(10))), "and so does whoever waits on it");
    assert!(!socket.exists(), "the socket is gone");
    assert!(!door::ticket_path(&socket).exists(), "and its ticket");
}

#[test]
fn a_second_studio_on_a_hosted_folder_joins_the_host() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let Claim::Host(held) = lock::claim(session.path(), relay.path()).expect("claimed") else {
        panic!("the first hosts");
    };
    assert_eq!(held.holder().pid, std::process::id());
    match lock::claim(session.path(), &runtime.path().join("other.sock")).expect("claimed") {
        Claim::Join(holder) => assert_eq!(holder.socket, relay.path()),
        Claim::Host(_) => panic!("opened twice"),
    }
    assert_eq!(
        lock::hosted(session.path()).map(|holder| holder.socket),
        Some(relay.path().to_path_buf())
    );
    drop(held);
    assert!(!session.path().join(LOCK).exists(), "letting go removes the lock");
}

#[test]
fn a_stale_lock_from_a_dead_host_is_taken_over() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let dead = runtime.path().join("dead.sock");
    std::fs::write(session.path().join(LOCK), format!("pid 999999\nsocket {}\n", dead.display())).expect("a stale lock");
    assert_eq!(lock::hosted(session.path()), None, "nobody answers there");
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let Claim::Host(held) = lock::claim(session.path(), relay.path()).expect("claimed") else {
        panic!("a dead host's lock is taken over");
    };
    assert_eq!(
        held.took_over.as_ref().map(|holder| (holder.pid, holder.socket.clone())),
        Some((999_999, dead))
    );
    assert_eq!(lock::hosted(session.path()).map(|holder| holder.pid), Some(std::process::id()));
    let leftovers: Vec<_> = std::fs::read_dir(session.path())
        .expect("the folder")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(leftovers, [std::ffi::OsString::from(LOCK)], "no stale or staged files are left");
}

/// Duplicated while it's open, a song's folder has a copy of its lock.
#[test]
fn a_copy_of_a_hosted_folder_is_hosted_by_itself_and_the_original_stays_hosted() {
    let (songs, runtime, runtime_of_the_copy) = (tempfile::tempdir().expect("a folder"), private(), private());
    let (song, copy) = (songs.path().join("Song"), songs.path().join("Song copy"));
    std::fs::create_dir(&song).expect("a song");
    std::fs::create_dir(&copy).expect("a copy");
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let _held = lock::claim(&song, relay.path()).expect("claimed");
    std::fs::copy(song.join(LOCK), copy.join(LOCK)).expect("the lock is copied with the rest");

    assert_eq!(lock::hosted(&copy), None, "the original's host isn't the copy's");
    let (other, _) = relay_in(runtime_of_the_copy.path(), Admit::default());
    let Claim::Host(copys) = lock::claim(&copy, other.path()).expect("claimed") else {
        panic!("the copy joined the original's session");
    };
    assert_eq!(copys.took_over, None, "nobody hosted the copy before");
    assert_eq!(lock::hosted(&copy).map(|holder| holder.socket), Some(other.path().to_path_buf()));
    assert_eq!(lock::hosted(&song).map(|holder| holder.socket), Some(relay.path().to_path_buf()));
}

#[test]
fn a_folder_renamed_while_it_is_open_is_still_hosted() {
    let (songs, runtime) = (tempfile::tempdir().expect("a folder"), private());
    let (song, renamed) = (songs.path().join("Song"), songs.path().join("A better name"));
    std::fs::create_dir(&song).expect("a song");
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let _held = lock::claim(&song, relay.path()).expect("claimed");
    std::fs::rename(&song, &renamed).expect("renamed");
    assert_eq!(lock::hosted(&renamed).map(|holder| holder.socket), Some(relay.path().to_path_buf()));
    assert!(matches!(
        lock::claim(&renamed, &runtime.path().join("other.sock")),
        Ok(Claim::Join(_))
    ));
}

#[test]
fn a_lock_an_older_studio_wrote_is_joined_as_before() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let text = format!("pid 7\nsocket {}\n", relay.path().display());
    std::fs::write(session.path().join(LOCK), text).expect("a lock that doesn't name its folder");
    assert_eq!(lock::hosted(session.path()).map(|holder| holder.pid), Some(7));
    assert!(matches!(
        lock::claim(session.path(), &runtime.path().join("other.sock")),
        Ok(Claim::Join(_))
    ));
}

#[test]
fn a_torn_lock_is_stale_too() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    std::fs::write(session.path().join(LOCK), "pid").expect("half a lock");
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    assert!(matches!(lock::claim(session.path(), relay.path()), Ok(Claim::Host(_))));
}

/// A process of its own that's there until its stdin closes.
fn another_program() -> std::process::Child {
    std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a process")
}

/// `folder`'s lock as `pid` has it, held until the file is dropped.
fn held_by(pid: u32, folder: &Path, socket: &Path, closing: bool) -> std::fs::File {
    let text = format!("pid {pid}\nsocket {}\n{}", socket.display(), if closing { "closing\n" } else { "" });
    std::fs::write(folder.join(LOCK), text).expect("a lock");
    let file = std::fs::File::open(folder.join(LOCK)).expect("the lock");
    file.lock().expect("held");
    file
}

#[test]
fn a_host_that_begins_to_close_is_neither_joined_nor_opened_twice() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let Claim::Host(held) = lock::claim(session.path(), relay.path()).expect("claimed") else {
        panic!("the first hosts");
    };
    assert_eq!(lock::closing(session.path()), None, "it isn't yet");
    held.closing();
    // Its relay answers still: what it says goes first.
    assert_eq!(lock::hosted(session.path()), None, "nobody joins it any more");
    assert_eq!(lock::closing(session.path()).map(|holder| holder.pid), Some(std::process::id()));
    let other = runtime.path().join("other.sock");
    let why = lock::claim(session.path(), &other).expect_err("it has the song still");
    assert_eq!(why.kind(), std::io::ErrorKind::ResourceBusy, "{why}");
    drop(held);
    assert!(matches!(lock::claim(session.path(), &other), Ok(Claim::Host(_))), "let go of: free");
}

/// A socket in `folder` as a host on its way out has it, or one with too much
/// to do: whoever connects is sent away unheard.
fn deaf(folder: &Path) -> std::path::PathBuf {
    let socket = folder.join("going.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("a socket");
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            drop(connection);
        }
    });
    socket
}

/// Its song was opened a second time, and both wrote it.
#[test]
fn a_host_that_does_not_answer_keeps_its_song_on_a_drive_that_shows_no_file_locks() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let mut other = another_program();
    // Held by nobody, as far as this drive says.
    drop(held_by(other.id(), session.path(), &deaf(runtime.path()), false));
    assert_eq!(lock::closing(session.path()).map(|holder| holder.pid), Some(other.id()));
    let mine = runtime.path().join("mine.sock");
    let why = lock::claim(session.path(), &mine).expect_err("it has the song still");
    assert_eq!(why.kind(), std::io::ErrorKind::ResourceBusy, "{why}");
    other.kill().expect("ended");
    other.wait().expect("reaped");
    assert!(matches!(lock::claim(session.path(), &mine), Ok(Claim::Host(_))), "gone: free");
}

#[test]
fn a_socket_that_takes_a_connection_and_resets_it_is_a_host_that_is_closing() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let socket = deaf(runtime.path());
    let mut other = another_program();
    let held = held_by(other.id(), session.path(), &socket, false);
    assert_eq!(lock::hosted(session.path()), None, "a connection alone isn't an answer");
    assert_eq!(lock::closing(session.path()).map(|holder| holder.pid), Some(other.id()));
    drop(held);
    other.kill().expect("ended");
    other.wait().expect("reaped");
    assert_eq!(lock::closing(session.path()), None, "gone, it isn't closing any more");
}

#[test]
fn whoever_starts_meanwhile_waits_until_the_closing_one_is_gone_and_then_has_the_folder() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let mut other = another_program();
    let pid = other.id();
    let held = held_by(pid, session.path(), &runtime.path().join("gone.sock"), true);
    let long = std::time::Duration::from_secs(60);
    // It ends only once the wait has said so: the wait can't have been for nothing.
    let closed = lock::until_closed(session.path(), long, |holder| {
        assert_eq!(holder.pid, pid, "and says who is waited for");
        other.kill().expect("ended");
        other.wait().expect("reaped");
        drop(held);
    });
    assert!(closed);
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let Claim::Host(mine) = lock::claim(session.path(), relay.path()).expect("claimed") else {
        panic!("it's gone");
    };
    assert_eq!(mine.took_over.as_ref().map(|holder| holder.pid), Some(pid));
    assert!(lock::until_closed(session.path(), long, |_| panic!("nobody is closing it")));
}

#[test]
fn one_that_never_finishes_closing_is_not_waited_for_for_ever() {
    let (session, runtime) = (tempfile::tempdir().expect("a session"), private());
    let _held = held_by(std::process::id(), session.path(), &runtime.path().join("gone.sock"), true);
    assert!(!lock::until_closed(session.path(), std::time::Duration::ZERO, |_| {}));
}

#[test]
fn a_folder_named_like_the_word_is_not_closing() {
    let (songs, runtime) = (tempfile::tempdir().expect("a folder"), private());
    let song = songs.path().join("A\nclosing\nsong");
    std::fs::create_dir(&song).expect("a song");
    let (relay, _) = relay_in(runtime.path(), Admit::default());
    let _held = lock::claim(&song, relay.path()).expect("claimed");
    assert_eq!(lock::hosted(&song).map(|holder| holder.socket), Some(relay.path().to_path_buf()));
}

#[test]
fn two_takers_at_the_same_moment_leave_one_host_every_time() {
    let runtime = private();
    for round in 0..200 {
        let session = tempfile::tempdir().expect("a session");
        let start = Arc::new(std::sync::Barrier::new(2));
        let takers: Vec<_> = (0..2)
            .map(|n| {
                let (start, folder) = (start.clone(), session.path().to_path_buf());
                let pass = Pass::mint().expect("a pass");
                let relay = Relay::start_with(
                    &runtime.path().join(format!("r{round}-{n}.sock")),
                    pass,
                    Admit::default(),
                    Traffic::default(),
                )
                .expect("a relay");
                std::thread::spawn(move || {
                    start.wait();
                    let claim = lock::claim(&folder, relay.path()).expect("claimed");
                    let hosts = matches!(claim, Claim::Host(_));
                    // The winner holds its lock until both have looked.
                    (hosts, claim, relay)
                })
            })
            .collect();
        let claims: Vec<_> = takers.into_iter().map(|taker| taker.join().expect("a taker")).collect();
        let hosts = claims.iter().filter(|(hosts, _, _)| *hosts).count();
        assert_eq!(hosts, 1, "round {round}: one host, the other joins it");
        for (hosts, claim, _) in &claims {
            if let (false, Claim::Join(holder)) = (hosts, claim) {
                let winner = claims
                    .iter()
                    .find(|(hosts, _, _)| *hosts)
                    .map(|(_, _, relay)| relay.path().to_path_buf());
                assert_eq!(Some(holder.socket.clone()), winner, "round {round}: the loser joins the winner");
            }
        }
    }
}

/// Session sockets and tickets left by a process that's gone are cleared;
/// a live process's, and anything else, are left.
#[test]
fn sockets_left_by_a_process_that_is_gone_are_cleared_and_others_left() {
    let dir = tempfile::tempdir().unwrap();
    let gone = 4_194_000 + std::process::id() % 1000;
    let mine = std::process::id();
    let names = [
        format!("session-{gone}-0.sock"),
        format!("session-{gone}-0.sock.ticket"),
        format!("clock-{gone}.sock"),
        format!("session-{mine}-0.sock"),
        format!("clock-{mine}.sock"),
        format!("session-{gone}-x.sock"),
        "control-1.sock".into(),
        ".session-host".into(),
    ];
    for name in &names {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    assert_eq!(crate::clear_dead(dir.path()), 3);
    let mut left: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    let mut expected: Vec<String> = names[3..].to_vec();
    expected.sort();
    assert_eq!(left, expected);
}

#[test]
fn a_live_writer_on_a_shared_drive_is_not_stale_when_its_local_socket_is_unreachable() {
    let session = tempfile::tempdir().unwrap();
    let runtime = private();
    let elsewhere = runtime.path().join("another-machine.sock");
    let Claim::Host(held) = lock::claim(session.path(), &elsewhere).unwrap() else {
        panic!("the first hosts")
    };
    let local = runtime.path().join("here.sock");
    let why = lock::claim(session.path(), &local).unwrap_err();
    assert!(why.to_string().contains("another Session"));
    assert!(
        std::fs::read_to_string(session.path().join(LOCK))
            .unwrap()
            .contains("another-machine.sock")
    );
    drop(held);
    assert!(matches!(lock::claim(session.path(), &local), Ok(Claim::Host(_))));
}

/// The clock of the process a session is joined in is found by the session's
/// invite alone, and is one a process.
#[test]
fn whoever_joins_a_session_finds_the_clock_of_its_process() {
    let folder = private();
    let traffic = Traffic::default();
    let network = || {
        SocketNetwork::in_folder(folder.path().to_path_buf(), traffic.clone(), |carrier| -> carrier::CarrierRef {
            Arc::new(carrier)
        })
    };
    let (host, joined) = (network(), network());
    let session = host.share(PeerId(7)).expect("shared");
    assert!(
        matches!(
            joined.connect_clock(&session.invite, PeerId(9)),
            Err(CarrierError::Unreachable { .. })
        ),
        "not there yet"
    );
    let clock = host.share_clock(PeerId(1)).expect("a clock");
    assert!(host.share_clock(PeerId(1)).is_err(), "one a process");
    let follower = joined.connect_clock(&session.invite, PeerId(9)).expect("found");
    clock.carrier.send(To::Peer(PeerId(9)), b"3.5 s".to_vec()).expect("sent");
    assert!(traffic.settle(Duration::from_secs(10)));
    let said = Event::Received {
        from: PeerId(1),
        bytes: b"3.5 s".to_vec(),
    };
    assert!(follower.receive().contains(&said));
    drop(clock);
    let left = std::fs::read_dir(folder.path()).expect("the folder");
    let clocks = left.filter(|entry| {
        entry
            .as_ref()
            .is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with("clock-"))
    });
    assert_eq!(clocks.count(), 0, "gone with what kept it");
}
