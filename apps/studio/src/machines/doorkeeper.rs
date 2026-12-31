//! The doorkeeper, `session home`: this computer answers the person's other
//! devices while Session isn't running (`docs/devices-and-modes.md`).
//!
//! It's started as the person logs in ([`super::at_login`]), once they've
//! asked for that, and has no window, no engine and no sound card. It says
//! what songs there are; for whoever opens one, or makes one, it starts a
//! Session without a window and gives its turn up to it ([`super::turn`]), as
//! it does to a Session opened at the desk. When that ends it's back.
//!
//! Having given its turn up it begins again from nothing, as its newest
//! version, and waits as a process of a few pages that has opened no line.

use std::{
    io::{self, IsTerminal as _},
    os::unix::process::CommandExt as _,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant, SystemTime},
};

use home_machine::{
    desk::{Hand, House, Offered, Open},
    effects::Reading,
};
use launcher_home::Places;
use media::{MediaId, MediaPeaks};
use mixer::Levels;
use parameters::Address;
use studio_assembly::remote::{self, Remote};
use track::TrackId;
use transport::{TransportAction, TransportError, TransportState};

use super::{
    account,
    left::{Left, Then},
    songs::{self, Song},
    turn::{Says, Turn},
};

/// Open the song named for somebody at another device: what it adds to the
/// Session it starts.
pub(crate) const FOR_OTHERS: &str = "--for-others";
pub(crate) const TEMPO: &str = "--tempo";

/// `session home [--as <command>] [<what the Sessions it starts are given>]`.
#[derive(Debug, Clone, PartialEq)]
struct Starts {
    /// What starts Session: the newest one, when it leads there.
    command: PathBuf,
    given: Vec<String>,
}

impl Starts {
    fn parse(args: &[String], me: PathBuf) -> Result<Starts, String> {
        let (command, given) = match args {
            [flag, command, given @ ..] if flag == "--as" => (command.into(), given),
            given => (me, given),
        };
        if let Some(word) = given.iter().find(|word| !word.starts_with("--") || *word == "--as") {
            return Err(format!("{word}? session home [--as <command>] [--null | --offline]"));
        }
        Ok(Starts {
            command,
            given: given.to_vec(),
        })
    }

    /// What a Session that opens `song` is started with.
    fn args(&self, song: &Song) -> Vec<String> {
        let mut args = vec![song.folder.display().to_string(), FOR_OTHERS.into()];
        if let Some(bpm) = song.new.and_then(|new| new.bpm) {
            args.extend([TEMPO.into(), bpm.to_string()]);
        }
        args.extend(self.given.iter().cloned());
        args
    }

    fn session(&self, song: &Song) -> io::Result<Child> {
        // It names its song's folder as it goes: not for the system's
        // journal, which keeps what this program says.
        let says = || {
            if io::stderr().is_terminal() {
                Stdio::inherit()
            } else {
                Stdio::null()
            }
        };
        Command::new(&self.command)
            .args(self.args(song))
            .envs(of_the_desktop(&asked_of_systemd()))
            .stdin(Stdio::null())
            .stdout(says())
            .stderr(says())
            .spawn()
    }

    /// This program again from its start: comes back only when it can't.
    fn begin_again(&self, by: &Path) -> io::Error {
        Command::new(by).arg("home").arg("--as").arg(&self.command).args(&self.given).exec()
    }
}

/// The desktop came up after this was started, and a plug-in may need it.
fn asked_of_systemd() -> String {
    let said = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .stdin(Stdio::null())
        .output();
    said.map(|said| String::from_utf8_lossy(&said.stdout).into_owned())
        .unwrap_or_default()
}

/// What's in `environment`, a line each, and not in this program's own.
fn of_the_desktop(environment: &str) -> Vec<(String, String)> {
    let lines = environment.lines().filter_map(|line| line.split_once('='));
    // One in quotes has signs in it that nothing here needs.
    let plain = lines.filter(|(_, value)| !value.starts_with("$'"));
    plain
        .filter(|(name, _)| std::env::var_os(name).is_none())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Which build a command leads to.
#[derive(Debug, Clone, PartialEq)]
struct Build(PathBuf, Option<SystemTime>, u64);

impl Build {
    fn of(command: &Path) -> Option<Build> {
        let program = command.canonicalize().ok()?;
        let about = program.metadata().ok()?;
        Some(Build(program, about.modified().ok(), about.len()))
    }
}

/// Whether another build was installed, and has rested since: an install
/// writes several files.
struct Newer {
    began_as: Option<Build>,
    seen: Option<(Build, Instant)>,
}

impl Newer {
    const RESTS: Duration = Duration::from_secs(10);

    fn is_installed(&mut self, build: Option<Build>, now: Instant) -> bool {
        let Some(build) = build.filter(|build| self.began_as.as_ref().is_some_and(|began| began != build)) else {
            self.seen = None;
            return false;
        };
        match &self.seen {
            Some((seen, since)) if *seen == build => now.saturating_duration_since(*since) >= Self::RESTS,
            _ => {
                self.seen = Some((build, now));
                false
            }
        }
    }
}

/// How often it looks whether it's stopped, or another version is installed.
const LOOKS: Duration = Duration::from_secs(1);
/// How long a window at the desk takes to have the folder of its song.
const COMES_WITHIN: Duration = Duration::from_secs(10);
/// The longest a song is waited for as a Session opens it.
const OPENS_WITHIN: Duration = Duration::from_secs(300);

/// Keep the door, until this program is told to end.
///
/// # Errors
///
/// It can't, in words.
pub(crate) fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|why| why.to_string())?;
    let starts = Starts::parse(args, me.clone())?;
    let began_as = Build::of(&starts.command);
    let platform = crate::library::platform();
    let data = platform
        .data_dir
        .clone()
        .ok_or("this computer names no folder for what Session keeps")?;
    let folder = data.join("studio");

    let mine = Turn::take(&folder).transpose().unwrap_or_else(|| {
        eprintln!("session: a Session answers this computer's other devices: waiting for it to end");
        Turn::wait(&folder)
    });
    let mut turn = mine.map_err(|why| format!("{}: {why}", folder.display()))?;
    if Build::of(&starts.command).is_some_and(|build| Some(build) != began_as) {
        // It waited for days, maybe, and is an old one.
        drop(turn);
        return Err(starts.begin_again(&starts.command).to_string());
    }
    // As it is now, for the same reason.
    let config = studio_config::load(env, &platform, &crate::library::read_file).map_err(|why| format!("the configuration: {why}"))?;
    let places = Places::of(&config, Some(&data), env);
    crate::launch::stop_on_signal();
    let sockets = agent_socket::runtime_path();
    let door = agent_socket::private_folder(&sockets)
        .and_then(|_| turn.is_asked_for(&folder, &sockets))
        .map_err(|why| format!("{}: {why}", sockets.display()))?;

    let keeper = Arc::new(Keeper::new(places, starts.clone()));
    let (mut comes_at_the_desk, mut goes_on) = (None, None);
    match Left::just_now(&folder, launcher_home::unix_ms()) {
        Some((song, Then::AtTheDesk)) => {
            // Said from the first word on: whoever was at it waits.
            keeper.comes_at_the_desk(Some(&song));
            comes_at_the_desk = Some((song, Instant::now()));
        }
        Some((song, Then::GoesOn)) => goes_on = Some(song),
        _ => {}
    }
    let remote = Remote::new(folder.clone(), crate::this_device::name());
    remote.offer(remote::Offer {
        house: keeper.clone(),
        sound: remote::silence(),
        rate: RATE,
        inside: Arc::new(|_| {
            Err(carrier::CarrierError::Unreachable {
                why: "no song is open".into(),
            })
        }),
        song: Arc::new(|| None),
    });
    if let Err(why) = account::known_to(&remote) {
        tracing::warn!(%why, "the account's devices aren't known");
    }
    // Somebody was at it as the window it was in closed.
    if let Some(song) = goes_on {
        let keeper = Arc::clone(&keeper);
        super::apart(move || {
            // What went wrong names the song.
            if keeper.opened(Song { folder: song, new: None }, false).is_err() {
                tracing::warn!("the song a window was closed on isn't open for whoever was at it");
            }
        });
    }
    eprintln!("session: this computer's songs can be opened from its person's other devices");
    let mut newer = Newer { began_as, seen: None };
    let by = loop {
        let Some(said) = door.hears(LOOKS) else {
            if crate::launch::is_stopped() {
                remote.leave();
                return Ok(());
            }
            remote.look_again_on_the_disk();
            if let Some((song, since)) = &comes_at_the_desk
                && !comes(song, since.elapsed())
            {
                keeper.comes_at_the_desk(None);
                comes_at_the_desk = None;
            }
            if keeper.is_opening() {
                continue;
            }
            let_go_of_the_ended();
            // Nothing is open here: whoever is on the line calls again.
            if newer.is_installed(Build::of(&starts.command), Instant::now()) {
                remote.leave();
                break starts.command.clone();
            }
            continue;
        };
        match said.says.clone() {
            Says::DidntOpen(why) => {
                keeper.didnt_open(why);
                said.done();
            }
            Says::MySong(song) if keeper.lets_go_of(&song) => said.done(),
            Says::MySong(_) => said.not_mine(),
            Says::MyTurn(open) => {
                keeper.gives_way(open);
                remote.leave();
                drop(door);
                drop(turn);
                said.done();
                return Err(goes_after(&starts, begins_as(&starts, &newer.began_as, me)));
            }
        }
    };
    drop(door);
    drop(turn);
    Err(goes_after(&starts, by))
}

/// Which program it is from now on: `me` still, unless another build was
/// installed since. That's asked of what the command leads to, which may be a
/// script that starts this one.
fn begins_as(starts: &Starts, began_as: &Option<Build>, me: PathBuf) -> PathBuf {
    if Build::of(&starts.command) == *began_as {
        me
    } else {
        starts.command.clone()
    }
}

/// It begins again, as `by`: why it couldn't, when this comes back.
fn goes_after(starts: &Starts, by: PathBuf) -> String {
    let why = starts.begin_again(&by);
    // This build may be gone from the disk.
    tracing::warn!(%why, "it begins again by the command that starts it");
    format!("it couldn't begin again: {}", starts.begin_again(&starts.command))
}

/// Whether the window at the desk that wanted `song`, `since` then, is still
/// on its way: it has the song's folder until it asks for its turn.
fn comes(song: &Path, since: Duration) -> bool {
    let has_it = || studio_assembly::folder_host(song).is_some() || studio_assembly::folder_closing(song).is_some();
    since < COMES_WITHIN || (since < OPENS_WITHIN && has_it())
}

const AT_THE_DESK: &str = "Session was opened there just now: open the song again";

/// Said of the sound and the transport while there's no song.
const RATE: u32 = 48_000;

/// This computer as a home with no song open.
struct Keeper {
    places: Places,
    starts: Starts,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// What's being opened, by name.
    opening: Option<String>,
    /// Open in the Session that answers from now on.
    open: Option<Open>,
    /// Whoever waits for the Session that was started, and the song it's
    /// started for.
    waits: Option<(PathBuf, mpsc::Sender<Result<Open, String>>)>,
}

impl Keeper {
    fn new(places: Places, starts: Starts) -> Keeper {
        Keeper {
            places,
            starts,
            now: Mutex::default(),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `song`, or a `copy` of it, opened in a Session of its own.
    fn opened(&self, song: Song, copy: bool) -> Result<Open, String> {
        {
            let mut now = self.now();
            if let Some(opening) = &now.opening {
                return Err(format!("{opening} is still opening there"));
            }
            now.opening = Some(song.name());
        }
        let song = if copy { songs::copied(&self.places, &song) } else { Ok(song) };
        let opened = song.and_then(|song| self.in_a_session(&song));
        let mut now = self.now();
        (now.opening, now.waits) = (None, None);
        opened
    }

    fn in_a_session(&self, song: &Song) -> Result<Open, String> {
        let (tell, told) = mpsc::channel();
        self.now().waits = Some((song.folder.clone(), tell));
        let mut session = self
            .starts
            .session(song)
            .map_err(|why| format!("Session couldn't be started there: {why}"))?;
        let until = Instant::now() + OPENS_WITHIN;
        loop {
            match told.recv_timeout(Duration::from_millis(100)) {
                Ok(opened) => {
                    if opened.is_err() {
                        // It has the song's folder until it's gone.
                        end(&session);
                    }
                    return opened;
                }
                Err(_) if Instant::now() > until => {
                    end(&session);
                    return Err("it's taking too long to open there".into());
                }
                Err(_) => {}
            }
            if let Ok(Some(how)) = session.try_wait() {
                // It says why before it ends, when it can.
                let why = told.try_recv();
                tracing::warn!(%how, "a Session started for another device ended before its song was open");
                return why.unwrap_or_else(|_| Err("Session ended there before the song was open: try it again".into()));
            }
        }
    }

    /// The Session it started for somebody says why it can't open the song.
    fn didnt_open(&self, why: String) {
        if let Some((_, waits)) = self.now().waits.take() {
            // Whoever asked may have gone.
            _ = waits.send(Err(why));
        }
    }

    /// A window at the desk wants `song`: the Session that is still opening it
    /// for somebody ends. Whether there was one.
    fn lets_go_of(&self, song: &Path) -> bool {
        let waits = self.now().waits.take_if(|(opening, _)| opening == song);
        if let Some((_, waits)) = &waits {
            _ = waits.send(Err(AT_THE_DESK.into()));
        }
        waits.is_some()
    }

    /// `song` is being opened in a window at the desk, or isn't any more.
    fn comes_at_the_desk(&self, song: Option<&Path>) {
        self.now().opening = song.map(studio_engine::song_name);
    }

    /// Another Session answers from now on: `with` the song it was started
    /// for, or one opened at the desk.
    fn gives_way(&self, with: Option<Open>) {
        let mut now = self.now();
        let waits = now.waits.take();
        now.open = with.clone();
        if let Some((_, waits)) = waits {
            let opened = with.ok_or_else(|| AT_THE_DESK.to_owned());
            // Whoever asked may have gone.
            _ = waits.send(opened);
        }
    }

    fn is_opening(&self) -> bool {
        self.now().opening.is_some()
    }
}

/// The Sessions it started that have ended, also those from before it began
/// again: they're gone once this process, still the same, has asked.
fn let_go_of_the_ended() {
    // SAFETY: asks about this process's own children, and is told nothing.
    // None is waited for elsewhere: that's only while something is opening.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}

fn end(session: &Child) {
    if let Ok(pid) = libc::pid_t::try_from(session.id()) {
        // SAFETY: a child of this process that hasn't been waited for: the
        // number is still its own.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

impl House for Keeper {
    fn library(&self) -> Vec<home_machine::desk::Listing> {
        songs::library(&self.places, self.open_now().project, None)
    }

    fn projects(&self) -> Vec<Offered> {
        songs::offered(&self.places, None).into_iter().map(|(_, offered)| offered).collect()
    }

    fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        self.opened(songs::find(&self.places, project, None)?, copy)
    }

    fn new_song(&self, name: &str, bpm: Option<f64>) -> Result<Open, String> {
        self.opened(songs::new_one(&self.places, name, bpm)?, false)
    }

    fn open_now(&self) -> Open {
        let now = self.now();
        now.open.clone().unwrap_or_else(|| Open {
            opening: now.opening.clone(),
            ..Open::default()
        })
    }

    fn make_move(&self, _action: TransportAction) -> Result<(), TransportError> {
        Err(TransportError::NotPlaying)
    }

    fn transport(&self) -> (u64, TransportState) {
        (0, TransportState::new(time::SampleRate::constant(RATE), 120.0))
    }

    fn levels(&self) -> (u64, Levels, Vec<(TrackId, Levels)>) {
        (0, Levels::default(), Vec::new())
    }

    fn measure_afresh(&self) {}

    fn save(&self) {}

    fn hand(&self, _on: Address, _does: Hand) {}

    fn hands_off(&self) {}

    fn peaks(&self, _media: &MediaId, _fine: bool) -> Option<MediaPeaks> {
        None
    }

    fn effects(&self, _slots: &[u64]) -> Reading {
        Reading {
            clock: 0,
            effects: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A home whose Session is a script that does `what`.
    fn keeper(root: &Path, what: &str) -> Arc<Keeper> {
        let command = root.join("session");
        std::fs::write(&command, format!("#!/bin/sh\necho \"$@\" > {}/started\n{what}\n", root.display())).unwrap();
        std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
        let starts = Starts {
            command,
            given: vec!["--null".into()],
        };
        Arc::new(Keeper::new(songs::tests::places_in(root), starts))
    }

    /// What the last one was started with.
    fn started(root: &Path) -> String {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            match std::fs::read_to_string(root.join("started")) {
                Ok(words) if words.ends_with('\n') => return words.trim().to_owned(),
                _ => assert!(Instant::now() < until, "it's started"),
            }
            std::thread::yield_now();
        }
    }

    fn a_song(root: &Path) -> u64 {
        let folder = root.join("Songs/A song");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("A song.session"), "").unwrap();
        home_machine::desk::project_id(&folder.display().to_string())
    }

    fn open(name: &str) -> Open {
        Open {
            project: Some((7, name.into())),
            holds: (3, 9),
            opening: None,
        }
    }

    #[test]
    fn a_song_is_opened_by_a_session_it_starts_and_told_open_once_that_has_it() {
        let root = tempfile::tempdir().unwrap();
        let project = a_song(root.path());
        let keeper = keeper(root.path(), "exec sleep 20");
        assert_eq!(keeper.projects().len(), 1);
        let asks = {
            let keeper = Arc::clone(&keeper);
            std::thread::spawn(move || keeper.open(project, false))
        };
        assert_eq!(
            started(root.path()),
            format!("{} --for-others --null", root.path().join("Songs/A song").display())
        );
        let now = keeper.open_now();
        assert_eq!((now.project, now.opening.as_deref()), (None, Some("A song")));
        assert_eq!(keeper.new_song("Another", None), Err("A song is still opening there".into()));
        assert!(keeper.is_opening());

        keeper.gives_way(Some(open("A song")));
        assert_eq!(asks.join().unwrap(), Ok(open("A song")));
        assert_eq!(keeper.open_now(), open("A song"), "and so says the line until it ends");
    }

    #[test]
    fn a_new_song_is_named_and_at_the_tempo_asked_for() {
        let root = tempfile::tempdir().unwrap();
        let keeper = keeper(root.path(), "exec sleep 20");
        let asks = {
            let keeper = Arc::clone(&keeper);
            std::thread::spawn(move || keeper.new_song("Blue sky", Some(92.5)))
        };
        assert_eq!(
            started(root.path()),
            format!("{} --for-others --tempo 92.5 --null", root.path().join("Songs/Blue sky").display())
        );
        keeper.gives_way(Some(open("Blue sky")));
        assert_eq!(asks.join().unwrap(), Ok(open("Blue sky")));
        assert!(keeper.new_song("Too fast", Some(5_000.0)).is_err());
    }

    #[test]
    fn a_session_that_ends_before_the_song_is_open_is_said_so_and_the_door_is_kept() {
        let root = tempfile::tempdir().unwrap();
        let project = a_song(root.path());
        let keeper = keeper(root.path(), "exit 3");
        let why = keeper.open(project, false).unwrap_err();
        assert!(why.starts_with("Session ended there"), "{why}");
        assert_eq!(keeper.open_now(), Open::default());
        std::fs::remove_file(root.path().join("session")).unwrap();
        let why = keeper.open(project, false).unwrap_err();
        assert!(why.starts_with("Session couldn't be started there"), "{why}");
        assert!(!keeper.is_opening(), "and it can be asked again");
    }

    #[test]
    fn what_that_session_says_is_said_to_whoever_asked() {
        let root = tempfile::tempdir().unwrap();
        let project = a_song(root.path());
        let keeper = keeper(root.path(), "exec sleep 20");
        for desk in [false, true] {
            let asks = {
                let keeper = Arc::clone(&keeper);
                std::thread::spawn(move || keeper.open(project, false))
            };
            while keeper.now().waits.is_none() {
                std::thread::yield_now();
            }
            if desk {
                keeper.gives_way(None);
                assert_eq!(asks.join().unwrap(), Err(AT_THE_DESK.into()));
            } else {
                keeper.didnt_open("the drive isn't there".into());
                assert_eq!(asks.join().unwrap(), Err("the drive isn't there".into()));
            }
        }
    }

    /// Whether the program that wrote its number to `file` is gone.
    fn is_gone(file: &Path) -> bool {
        let number: libc::pid_t = std::fs::read_to_string(file).unwrap().trim().parse().unwrap();
        // SAFETY: a child of this process, asked about and told nothing.
        unsafe { libc::waitpid(number, std::ptr::null_mut(), libc::WNOHANG) != 0 }
    }

    #[test]
    fn a_window_at_the_desk_has_the_song_that_was_still_opening_for_somebody() {
        let root = tempfile::tempdir().unwrap();
        let project = a_song(root.path());
        let number = root.path().join("number");
        let keeper = keeper(root.path(), &format!("echo $$ > {}; exec sleep 60", number.display()));
        let asks = {
            let keeper = Arc::clone(&keeper);
            std::thread::spawn(move || keeper.open(project, false))
        };
        let until = Instant::now() + Duration::from_secs(20);
        while !std::fs::read_to_string(&number).is_ok_and(|text| text.ends_with('\n')) {
            assert!(Instant::now() < until, "it's started");
            std::thread::yield_now();
        }
        assert!(!keeper.lets_go_of(Path::new("/songs/Another")));
        assert!(keeper.lets_go_of(&root.path().join("Songs/A song")));
        assert_eq!(asks.join().unwrap(), Err(AT_THE_DESK.into()));
        while !is_gone(&number) {
            assert!(Instant::now() < until, "the Session it started holds the song's folder no longer");
            std::thread::yield_now();
        }
        assert!(!keeper.lets_go_of(&root.path().join("Songs/A song")), "it has none now");
    }

    #[test]
    fn whoever_was_at_a_song_reads_that_it_opens_at_the_desk() {
        let root = tempfile::tempdir().unwrap();
        a_song(root.path());
        let keeper = keeper(root.path(), "exit 3");
        let song = root.path().join("Songs/A song");
        keeper.comes_at_the_desk(Some(&song));
        assert_eq!(keeper.open_now().opening.as_deref(), Some("A song"));
        assert!(keeper.new_song("Another", None).is_err(), "one at a time");
        keeper.comes_at_the_desk(None);
        assert_eq!(keeper.open_now(), Open::default());
        assert!(comes(&song, Duration::ZERO), "it takes a moment to have the folder");
        assert!(!comes(&song, COMES_WITHIN), "it never came");
    }

    #[test]
    fn it_begins_again_as_the_newest_build_there_is() {
        let root = tempfile::tempdir().unwrap();
        let command = root.path().join("session");
        std::fs::write(&command, "one").unwrap();
        let starts = Starts {
            command: command.clone(),
            given: Vec::new(),
        };
        let (began_as, me) = (Build::of(&command), PathBuf::from("/installs/one/session"));
        assert_eq!(begins_as(&starts, &began_as, me.clone()), me);
        std::fs::write(&command, "another").unwrap();
        assert_eq!(begins_as(&starts, &began_as, me), command);
    }

    #[test]
    fn it_takes_what_starts_session_and_what_that_is_given() {
        let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let me = || PathBuf::from("/me");
        let starts = Starts::parse(&words("--as /bin/session --null"), me()).unwrap();
        assert_eq!((starts.command, starts.given), ("/bin/session".into(), words("--null")));
        assert_eq!(Starts::parse(&[], me()).unwrap().command, me());
        for wrong in ["song", "--as", "--null --as /bin/session"] {
            assert!(Starts::parse(&words(wrong), me()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn another_build_is_begun_as_once_its_files_have_rested() {
        let build = |size| Some(Build("/session".into(), None, size));
        let mut newer = Newer {
            began_as: build(1),
            seen: None,
        };
        let begins = Instant::now();
        let after = |seconds| begins + Duration::from_secs(seconds);
        assert!(!newer.is_installed(build(1), after(60)));
        assert!(!newer.is_installed(build(2), after(61)));
        assert!(!newer.is_installed(build(3), after(75)), "still being written");
        assert!(!newer.is_installed(build(3), after(80)));
        assert!(!newer.is_installed(None, after(84)), "gone for a moment");
        assert!(!newer.is_installed(build(3), after(85)));
        assert!(newer.is_installed(build(3), after(95)));
    }

    #[test]
    fn what_only_the_desktop_knows_is_added_and_nothing_of_its_own_is_changed() {
        let said = "PATH=/elsewhere\nSOME_SCREEN_OF_THIS_TEST=:7\nQUOTED=$'a\\nb'\nno line";
        assert_eq!(of_the_desktop(said), [("SOME_SCREEN_OF_THIS_TEST".to_owned(), ":7".to_owned())]);
    }
}
