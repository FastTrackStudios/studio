//! The coordinator's show link in the apps (`docs/apps.md`): the Session
//! app hosts it, publishing where its set plays; Ignition started with
//! `--follow-session <host>` follows it, its own engine kept on the
//! coordinator's song and place (`show_follow::steer`).
//!
//! Each side is a thread of its own polled every [`TICK`], reading and
//! driving the engine as any client does (`engine.run`), so the windows'
//! frames never wait on the network.
//!
//! While it follows, Ignition's own presses (play, stop, a seek, another
//! song: its transport and progress bar) go to Session to do
//! ([`SessionLeader`], the engine's `Leader`), and Ignition goes where it's
//! then told. Unjoined, a press is done at home.

pub mod beside;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use actions::{Action, Request};
use carrier::PeerId;
use session::Author;
use setlist::{PerformAction, SetPerformer as _};
// `::`: this module shares the contract's name.
use ::show_follow::{Ask, Beside, Cue, Here, SetFiles};
use follower::{ChaseRules, Chaser, Followed, Follower, Move, Sections, Span, SyncStatus};
use project::Project as _;
use show_link::ShowHost;
use show_position::{ShowPosition, SongOf};
use studio_engine::{Engine, HeardNow, RolledOn};
use transport::{Transport as _, TransportAction};

/// How often each side looks.
pub(crate) const TICK: Duration = Duration::from_millis(10);
/// The port the show link listens on unless told (`STUDIO_SHOW_PORT`).
pub const PORT: u16 = 47_711;
/// A follower's own peer on the coordinator's relay: its process's, so
/// two followers never share one.
pub(crate) fn follower_peer() -> PeerId {
    PeerId(1_000 + u64::from(std::process::id()))
}

/// Where this machine's show-link pass is kept: `<data>/studio/show-link.pass`.
#[must_use]
pub fn pass_file(data_dir: Option<PathBuf>) -> Option<PathBuf> {
    data_dir.map(|data| data.join("studio").join("show-link.pass"))
}

/// The port asked for (`STUDIO_SHOW_PORT`), else [`PORT`].
#[must_use]
pub fn port(env: &dyn Fn(&str) -> Option<String>) -> u16 {
    env("STUDIO_SHOW_PORT").and_then(|port| port.parse().ok()).unwrap_or(PORT)
}

pub(crate) fn clock() -> f64 {
    // layout:allow(static) this process's clock for the link, from its first reading
    static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}

/// Where the engine's set is, stamped `now`, with the section playing
/// there by name (from `sections`, the song's as last read).
fn cue_of(engine: &Engine, now: f64, sections: &mut Sections) -> Cue {
    // The set gone on by itself, the song before is what's heard until the
    // next comes in: never the next one's name with this one's place.
    let HeardNow {
        performance,
        seconds,
        playing,
        plays_out,
    } = engine.heard_now();
    let song = performance.as_ref().map(|performance| SongOf {
        setlist: performance.setlist.0.clone(),
        song: performance
            .playable
            .iter()
            .position(|entry| *entry == performance.current)
            .unwrap_or(0),
    });
    let queued = performance.as_ref().and_then(|performance| performance.queued.clone());
    let entry = performance.map(|performance| performance.current.0);
    let read = || {
        let project = engine.project.state();
        song_base::sections(&project.marks)
            .into_iter()
            .map(|region| Span {
                start: region.start,
                end: region.end,
                name: region.name.clone(),
            })
            .collect()
    };
    let spans = if plays_out {
        sections.kept()
    } else {
        sections.of(entry, now, read)
    };
    let state = engine.transport.sent();
    let looping = state
        .active_loop()
        .filter(|_| !plays_out)
        .map(|range| (state.rate.seconds(range.start).0, state.rate.seconds(range.end).0));
    Cue {
        entry,
        position: ShowPosition {
            song,
            seconds,
            stamp: now,
            playing,
            // Practised at 80 %, what follows runs at 80 % between two
            // cues, not ahead and put back at each. To the thousandth: a
            // nudge smaller than that isn't sent.
            rate: (state.play_rate * 1_000.0).round() / 1_000.0,
            ..ShowPosition::default()
        },
        section: follower::section_at(spans, seconds).map(str::to_owned),
        looping,
        nth: follower::nth_at(spans, seconds),
        // The next song's, while this one plays out.
        queued: queued.filter(|_| !plays_out),
    }
}

/// The side that's followed: it says where its engine is to whoever joined
/// its carrier, and does what they ask.
pub(crate) struct Publisher {
    link: ShowHost,
    sections: Sections,
    /// What the set's songs are made of, being worked out for whoever asked.
    files: Option<mpsc::Receiver<Option<SetFiles>>>,
}

impl Publisher {
    pub(crate) fn on(carrier: carrier::CarrierRef) -> Publisher {
        Publisher {
            link: ShowHost::new(carrier),
            sections: Sections::default(),
            files: None,
        }
    }

    /// Whoever asked what the set's songs are made of is answered, once it's
    /// worked out on a thread of its own: it reads some of every recording.
    pub(crate) fn answer_files(&mut self, engine: &Arc<Engine>) {
        if let Some(files) = &self.files {
            match files.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Some(files)) => self.link.say_files(files),
                // No set open: whoever asked asks again.
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {}
            }
            self.files = None;
        }
        if self.link.files_asked() {
            let (engine, (say, files)) = (engine.clone(), mpsc::channel());
            let work = move || drop(say.send(engine.set_files()));
            match std::thread::Builder::new().name("set files".into()).spawn(work) {
                Ok(_) => self.files = Some(files),
                Err(why) => tracing::warn!(%why, "what the set's songs are made of isn't said"),
            }
        }
    }

    /// What was asked done and where `engine` is said, at `now`. Whether
    /// anyone follows.
    pub(crate) fn step(&mut self, engine: &Engine, now: f64) -> bool {
        for ask in self.link.poll(now) {
            if !engine.is_led() {
                do_asked(engine, ask);
            }
        }
        let followed = self.link.followers() > 0;
        if followed {
            self.link.publish(cue_of(engine, now, &mut self.sections), now);
        }
        followed
    }
}

/// The relay owns the listening socket and all accepted connections. Only
/// the publishing thread owns the relay, including while a bind is retried.
struct Control {
    commands: mpsc::Sender<(Command, mpsc::Sender<Result<(), String>>)>,
    status: Mutex<Status>,
    forced: Option<bool>,
    file: PathBuf,
}

enum Command {
    Enable(bool),
    Renew,
}

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Status {
    pub enabled: bool,
    pub forced: bool,
    pub listening: bool,
    pub peers: Vec<u64>,
    pub problem: Option<String>,
}

// layout:allow(static) one show publisher per application, shared by all windows and the agent
static CONTROL: std::sync::OnceLock<Control> = std::sync::OnceLock::new();

pub(crate) fn status() -> Option<Status> {
    CONTROL
        .get()
        .map(|c| c.status.lock().unwrap_or_else(PoisonError::into_inner).clone())
}

pub(crate) fn reveal() -> Result<String, String> {
    let control = CONTROL.get().ok_or("No show host")?;
    pass(None, Some(&control.file))
}

fn command(command: Command) -> Result<(), String> {
    let control = CONTROL.get().ok_or("No show host")?;
    let (done, reply) = mpsc::channel();
    control.commands.send((command, done)).map_err(|_| "Show host closed")?;
    reply.recv_timeout(Duration::from_secs(7)).map_err(|_| "Show host did not answer")?
}

pub(crate) fn renew() -> Result<(), String> {
    command(Command::Renew)
}

pub(crate) fn enable(engine: &Engine, enabled: bool) -> Result<(), String> {
    let control = CONTROL.get().ok_or("No show host")?;
    if control.forced.is_some() {
        return Err("Controlled by STUDIO_SHOW_LINK".into());
    }
    use device_settings::{DeviceAction, Following};
    engine
        .change_settings(DeviceAction::Following(if enabled { Following::Automatic } else { Following::Off }))
        .map_err(|e| e.to_string())?;
    command(Command::Enable(enabled))
}

pub fn host(engine: Arc<Engine>, file: PathBuf, port: u16, setting: Option<String>) -> Result<(), String> {
    let (commands, rx) = mpsc::channel();
    let forced = setting.map(|s| s != "0");
    let mut enabled = forced.unwrap_or(engine.device_settings().following == device_settings::Following::Automatic);
    let status = Mutex::new(Status {
        enabled,
        forced: forced.is_some(),
        ..Status::default()
    });
    CONTROL
        .set(Control {
            commands,
            status,
            forced,
            file,
        })
        .map_err(|_| "Already hosting")?;
    let control = CONTROL.get().expect("installed above");
    std::thread::Builder::new()
        .name("show host".into())
        .spawn(move || {
            let state = || control.status.lock().unwrap_or_else(PoisonError::into_inner);
            let mut active = None;
            let mut acknowledge: Option<mpsc::Sender<Result<(), String>>> = None;
            loop {
                if enabled && active.is_none() {
                    match studio_assembly::lights_link(&control.file, port, show_link::HOST) {
                        Ok(link) => {
                            let publisher = Publisher::on(link.carrier.clone());
                            active = Some((link, publisher));
                            let mut current = state();
                            current.listening = true;
                            current.problem = None;
                        }
                        Err(why) => state().problem = Some(format!("Port {port} unavailable ({why}). Retrying…")),
                    }
                }
                if let Some(done) = acknowledge.take() {
                    drop(done.send(Ok(())));
                }
                if let Some((link, publisher)) = &mut active {
                    publisher.step(&engine, clock());
                    publisher.answer_files(&engine);
                    state().peers = link
                        .relay
                        .peers()
                        .into_iter()
                        .filter(|p| *p != show_link::HOST)
                        .map(|p| p.0)
                        .collect();
                }
                match rx.recv_timeout(if active.is_some() { TICK } else { Duration::from_secs(2) }) {
                    Ok((Command::Enable(on), done)) => {
                        if enabled == on {
                            drop(done.send(Ok(())));
                            continue;
                        }
                        acknowledge = Some(done);
                        enabled = on;
                    }
                    Ok((Command::Renew, done)) => {
                        if let Err(why) = studio_assembly::renew_pass(&control.file) {
                            let message = format!("Pass unchanged ({why})");
                            state().problem = Some(message.clone());
                            drop(done.send(Err(message)));
                            continue;
                        }
                        acknowledge = Some(done);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                active = None;
                *state() = Status {
                    enabled,
                    forced: forced.is_some(),
                    ..Status::default()
                };
            }
        })
        .map(drop)
        .map_err(|why| format!("Show host: {why}"))
}

/// `address` with the show link's own port when it names none.
pub(crate) fn with_port(address: &str) -> String {
    if address.contains(':') {
        address.to_owned()
    } else {
        format!("{address}:{PORT}")
    }
}

/// Ignition's side: the coordinator at `address` (`host[:port]`, the
/// port [`PORT`] unless given) dialled with `pass`, and a thread keeping
/// the engine on its song and place for as long as the app runs.
///
/// # Errors
/// The pass isn't one, or the address can't be dialled.
pub fn follow(engine: Arc<Engine>, address: &str, pass: &str) -> Result<(), String> {
    let address = with_port(address);
    let dial = studio_assembly::dial_lights(&address, follower_peer().0, pass)
        .map_err(|why| format!("following the session at {address}: {why}"))?;
    eprintln!("ignition: following the session at {address}");
    let mut following = Following::led(&engine, Follower::studio(address, dial.carrier()));
    std::thread::Builder::new()
        .name("show follow".into())
        .spawn(move || {
            let mut was = "waiting";
            let mut trouble = None;
            loop {
                // Why it isn't joined (the pass, the address), said once a change.
                let now_trouble = dial.trouble();
                if now_trouble != trouble {
                    if let Some(why) = &now_trouble {
                        eprintln!("ignition: the session link: {why}");
                    }
                    trouble = now_trouble;
                }
                let status = following.step(&engine, clock());
                if status.kind() != was {
                    let source = following.link.source().label();
                    tracing::info!(?status, %source, "the session link");
                    eprintln!("ignition: the session link: {status:?} (following {source})");
                    was = status.kind();
                }
                std::thread::sleep(TICK);
            }
        })
        .map(drop)
        .map_err(|why| format!("the show follower's thread: {why}"))
}

/// An engine kept on the song and place of the one followed, a step at a
/// time.
pub(crate) struct Following {
    pub(crate) link: Follower,
    leader: Arc<SessionLeader>,
    asked: mpsc::Receiver<Ask>,
    chaser: Chaser,
    set: SessionSet,
    /// The leader's loop, once refused here ([`go_round`]).
    round: Option<Option<(f64, f64)>>,
    going: Option<Going>,
    /// Its moves within the song are made here too, on the same bar line,
    /// and till when one that lands is left to itself.
    mirrors: Option<f64>,
}

impl Following {
    /// `engine`'s presses are asked of whoever `link` follows, from now on.
    pub(crate) fn led(engine: &Engine, link: Follower) -> Following {
        let (leader, asked) = SessionLeader::new();
        engine.set_leader(Some(leader.clone()));
        engine.chase(true);
        // Heard by its reference (Ignition), the reference chases the
        // leader as an ear wants it (bent, kept from pitch); else the
        // lights' rule (a seek past 40 ms).
        let rules = if engine.hearing().is_reference() {
            ChaseRules::AUDIO
        } else {
            ChaseRules::LIGHTS
        };
        Following {
            link,
            leader,
            asked,
            chaser: Chaser::new(rules),
            set: SessionSet::default(),
            round: None,
            going: None,
            mirrors: None,
        }
    }

    /// [`led`](Self::led), playing all it plays: heard, so bent into place
    /// and never cut, its queued moves made here too.
    pub(crate) fn in_step(engine: &Engine, link: Follower) -> Following {
        Following {
            chaser: Chaser::new(ChaseRules::AUDIO),
            mirrors: Some(f64::NEG_INFINITY),
            ..Following::led(engine, link)
        }
    }

    /// Nobody leads `engine` any more: it plays on as it does, at the rate
    /// the show goes, its presses its own.
    pub(crate) fn let_go(self, engine: &Engine) -> Follower {
        engine.set_leader(None);
        let rate = self.link.followed(clock()).map_or(1.0, |followed| followed.rate);
        let action = Action::Transport(TransportAction::SetPlayRate { rate });
        if let Err(why) = engine.run(Request { by: Author::LOCAL, action }) {
            tracing::warn!(%why, "still bent toward the show it followed");
        }
        engine.chase(false);
        self.link
    }

    /// What came heard, and `engine` moved to where the leader is, at `now`.
    /// How the link stands.
    pub(crate) fn step(&mut self, engine: &Engine, now: f64) -> SyncStatus {
        self.link.poll(now);
        let status = self.link.sync(now, None);
        let up = matches!(status, SyncStatus::Up { .. });
        let followed = self.link.followed(now);
        let set = &mut self.set;
        let led = match &followed {
            Some(followed) if !self.leader.by_hand() || up => steering(|| {
                set.led(open_set(engine).as_deref(), followed, now, |setlist, from| {
                    open_as_led(engine, setlist, from)
                })
            }),
            _ => true,
        };
        self.leader.stands(up && led);
        for ask in self.asked.try_iter() {
            let songs: Vec<u64> = engine
                .performer()
                .and_then(|performer| performer.performance())
                .map(|performance| performance.playable.iter().map(|entry| entry.0).collect())
                .unwrap_or_default();
            let entry = followed.as_ref().and_then(|followed| followed.entry);
            let ask = match ask {
                Ask::Seek { .. } => ask.pressed_in(meant_in(self.going, entry, now), &songs),
                _ => ask.pressed_in(entry, &songs),
            };
            if let Ask::GoToSong { entry: to, .. } = ask {
                self.going = Some(Going { from: entry, to, at: now });
            }
            if !self.link.ask(ask) {
                tracing::info!(?ask, "following the session: not joined, the press is nobody's");
            }
        }
        if let Some(followed) = followed.filter(|_| led && !self.leader.by_hand()) {
            steering(|| {
                if self.lands(engine, &followed, up, now) {
                    return;
                }
                steer(engine, &mut self.chaser, &followed, up, now);
                go_round(engine, &mut self.round, &followed);
            });
        }
        status
    }

    /// The leader's queued move made here too, when it is to be. Whether one
    /// lands about now: each lands by itself, and between the two they are
    /// at different places for a moment.
    fn lands(&mut self, engine: &Engine, followed: &Followed, up: bool, now: f64) -> bool {
        let Some(until) = self.mirrors else { return false };
        let here = engine.heard_now();
        let Some(performance) = here.performance.filter(|performance| Some(performance.current.0) == followed.entry) else {
            return false;
        };
        let (ours, theirs) = (performance.queued, self.link.queued());
        let left = ours.as_ref().map(|ours| ours.lands_at - here.seconds);
        let until = if left.is_some_and(|left| (-0.1..LANDS_WITHIN).contains(&left)) {
            now + LANDS_WITHIN * 1_000.0
        } else {
            until
        };
        self.mirrors = Some(until);
        let landing = now < until;
        if !up || !here.playing || !followed.playing {
            return landing;
        }
        let wanted = match (theirs, &ours) {
            (Some(theirs), Some(ours)) if is_same_move(theirs, ours) => return landing,
            // Landed here already, or about to: too late for another.
            (Some(_), _) if landing => return true,
            (Some(theirs), _) => Some(theirs.clone()),
            // Gone from there: landed, unless that one plays on as it was.
            (None, Some(_)) if (followed.seconds - here.seconds).abs() > ChaseRules::AUDIO.jump_after => return landing,
            (None, Some(ours)) if ours.lands_at - here.seconds < 0.05 => return landing,
            (None, Some(_)) => None,
            (None, None) => return landing,
        };
        if wanted.is_none() {
            self.mirrors = Some(f64::NEG_INFINITY);
        }
        if let Err(why) = engine.mirror_move(wanted) {
            tracing::warn!(%why, "the show's next move isn't made here");
        }
        false
    }
}

/// A queued move this near, seconds, is left to land; and for as long after.
const LANDS_WITHIN: f64 = 0.5;

/// Whether two computers have the same move coming, the numbers of one having
/// been written down and read again.
fn is_same_move(a: &setlist::QueuedMove, b: &setlist::QueuedMove) -> bool {
    use setlist::MoveTo;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let to = match (&a.to, &b.to) {
        (MoveTo::Section { start: a, .. }, MoveTo::Section { start: b, .. }) | (MoveTo::End { start: a }, MoveTo::End { start: b }) => {
            near(*a, *b)
        }
        (MoveTo::Stop { fade_ms: a }, MoveTo::Stop { fade_ms: b }) => a == b,
        _ => false,
    };
    to && near(a.lands_at, b.lands_at) && a.count_in == b.count_in
}

/// The pass a follower dials with: given (`--session-pass`,
/// `STUDIO_SHOW_PASS`), else this machine's own (a coordinator on the
/// same machine).
///
/// # Errors
/// None given, and this machine's can't be read.
pub fn pass(given: Option<String>, pass_file: Option<&Path>) -> Result<String, String> {
    if let Some(pass) = given {
        return Ok(pass);
    }
    let file = pass_file.ok_or("no pass given (--session-pass) and no data folder to find this machine's")?;
    studio_assembly::link_pass(file).map_err(|why| format!("the show link's pass in {}: {why}", file.display()))
}

/// The pass of a computer stood by for: `given` for this run, else the one
/// kept in `typed` once it was typed, else this machine's `own` (both on
/// one machine).
pub(crate) fn link_pass_of(given: Option<String>, typed: Option<PathBuf>, own: Option<PathBuf>) -> Result<String, String> {
    pass(given, typed.filter(|file| file.exists()).or(own).as_deref())
}

/// The setlist open in `engine`, by its id.
pub(crate) fn open_set(engine: &Engine) -> Option<String> {
    let performance = engine.performer()?.performance()?;
    Some(performance.setlist.0)
}

/// Session's setlist opened here at its song.
fn open_as_led(engine: &Engine, setlist: &str, from: u64) -> Opened {
    let action = Action::Perform(PerformAction::OpenSetlist {
        setlist: setlist::SetlistId(setlist.to_owned()),
        from: Some(setlist::EntryId(from)),
    });
    match engine.run(Request { by: Author::LOCAL, action }) {
        Ok(_) => Opened::Yes,
        Err(why) => {
            tracing::warn!(setlist, from, ?why, "following the session: its setlist won't open here");
            match why {
                // The song's session was opened and refused, what played stopped.
                actions::Refusal::Perform(setlist::PerformError::Stage { .. }) => Opened::Refused,
                _ => Opened::NotHere,
            }
        }
    }
}

/// How opening Session's setlist here went.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Opened {
    Yes,
    /// It, or its song, isn't on this device (yet): asking again costs nothing.
    NotHere,
    /// Its song doesn't open: trying stops what plays here, so it's tried
    /// once for each song Session goes to.
    Refused,
}

/// How long until a setlist that wouldn't open is tried again (its files
/// may still be on their way), ms.
const SET_AGAIN_MS: f64 = 10_000.0;

/// Which setlist Session leads this device in: an entry is numbered within
/// its set, so the same number in another set is another song.
#[derive(Default)]
struct SessionSet {
    /// Session's setlist and song that wouldn't open here, when, and how.
    refused: Option<(String, u64, f64, Opened)>,
}

impl SessionSet {
    /// Whether what Session says is a place in what's open here (`ours`).
    /// Its setlist is opened (`open`, whether it did) when another is, or
    /// none. Not led, this device keeps what it's playing and its presses
    /// are its own: Session has no setlist open (started again in the
    /// middle of the show), or one that isn't here.
    fn led(&mut self, ours: Option<&str>, followed: &Followed, now: f64, open: impl FnOnce(&str, u64) -> Opened) -> bool {
        let (theirs, entry) = match (followed.setlist.as_deref(), followed.entry) {
            (Some(theirs), Some(entry)) if ours != Some(theirs) => (theirs, entry),
            // A project alone on both, or nothing said of the set.
            (_, None) => return ours.is_none(),
            _ => {
                self.refused = None;
                return true;
            }
        };
        if self.refused.as_ref().is_some_and(|(set, song, at, how)| match how {
            Opened::NotHere => set == theirs && *song == entry && now - at < SET_AGAIN_MS,
            _ => set == theirs && *song == entry,
        }) {
            return false;
        }
        let opened = open(theirs, entry);
        self.refused = (opened != Opened::Yes).then(|| (theirs.to_owned(), entry, now, opened));
        opened == Opened::Yes
    }
}

/// Both sets go on to their next song by themselves, a moment apart: this
/// one, gone on (`rolled`), is left to it while the show plays the last
/// moment of the song before, and until the next has come in here too. Gone
/// back in that song (Session goes round its last section), it's followed.
fn rolls_with(rolled: Option<RolledOn>, followed: &Followed) -> bool {
    followed.playing
        && rolled.is_some_and(|rolled| {
            if followed.entry == Some(rolled.from.0) {
                followed.seconds > rolled.end - 1.0
            } else {
                // `to` isn't known while it's opened here.
                !rolled.landed && (followed.entry == Some(rolled.to.0) || rolled.to == rolled.from)
            }
        })
}

/// `engine` moved to where `followed` is, by `chaser`'s moves.
///
/// With the link down (not `up`) it's only the last word carried on: a set
/// that has gone on here by itself isn't taken back to the song before.
fn steer(engine: &Engine, chaser: &mut Chaser, followed: &Followed, up: bool, now: f64) {
    if rolls_with(engine.rolled(), followed) {
        return;
    }
    let HeardNow {
        performance,
        seconds,
        playing,
        ..
    } = engine.heard_now();
    let entry = performance.map(|performance| performance.current.0);
    if !up && entry != followed.entry {
        return;
    }
    chaser.plays_at(engine.transport.sent().play_rate);
    for step in chaser.moves(followed, Here { entry, seconds, playing }, now) {
        let action = match step {
            Move::GoToSong { entry } => Action::Perform(PerformAction::GoToSong {
                entry: setlist::EntryId(entry),
            }),
            Move::Seek { seconds } => Action::Transport(TransportAction::Seek { seconds }),
            Move::Play => Action::Transport(TransportAction::Play),
            Move::Stop => Action::Transport(TransportAction::Stop),
            Move::Rate { rate } => Action::Transport(TransportAction::SetPlayRate { rate }),
        };
        if let Err(why) = engine.run(Request { by: Author::LOCAL, action }) {
            tracing::warn!(?step, ?why, "following the session: refused");
        }
    }
}

/// Session's loop taken up here: turned back on its own frame, and the set
/// not gone on past it. One `refused` isn't tried again until it changes.
fn go_round(engine: &Engine, refused: &mut Option<Option<(f64, f64)>>, followed: &Followed) {
    let here = engine.heard_now();
    let (entry, theirs) = (here.performance.map(|performance| performance.current.0), followed.looping);
    if !followed.playing || !here.playing || entry != followed.entry || *refused == Some(theirs) {
        return;
    }
    let state = engine.transport.sent();
    let ours = state
        .loop_range
        .filter(|_| state.looping)
        .map(|range| (state.rate.seconds(range.start).0, state.rate.seconds(range.end).0));
    let looping = |on| Action::Transport(TransportAction::SetLooping { on });
    let actions = match (theirs, ours) {
        (Some((start, end)), Some((from, to))) if (start - from).abs() < 0.001 && (end - to).abs() < 0.001 => return,
        (Some((start, end)), _) => vec![Action::Transport(TransportAction::SetLoopRange { start, end }), looping(true)],
        (None, Some(_)) => vec![looping(false)],
        (None, None) => return,
    };
    *refused = None;
    for action in actions {
        if let Err(why) = engine.run(Request { by: Author::LOCAL, action }) {
            tracing::warn!(?theirs, ?why, "following the session round its loop: refused");
            *refused = Some(theirs);
        }
    }
}

thread_local! {
    // layout:allow(static) whether this thread is the follower steering its own engine (its moves aren't presses to send)
    static STEERING: Cell<bool> = const { Cell::new(false) };
}

/// `moves` made by the follower itself: no presses to send.
fn steering<T>(moves: impl FnOnce() -> T) -> T {
    STEERING.with(|on| on.set(true));
    let done = moves();
    STEERING.with(|on| on.set(false));
    done
}

/// Where Ignition's presses go while it follows Session: asked there over
/// the show link (by the follow thread, which owns the link). Not its own
/// steering, and not while unjoined: those are done at home.
struct SessionLeader {
    asks: Mutex<mpsc::Sender<Ask>>,
    joined: AtomicBool,
    /// Pressed here with Session gone: this device is run by hand until
    /// Session is back. Else it carries on from what it last heard, which
    /// would put back every press.
    by_hand: AtomicBool,
}

impl SessionLeader {
    /// Not joined yet, and where the presses it takes arrive.
    fn new() -> (Arc<SessionLeader>, mpsc::Receiver<Ask>) {
        let (asks, asked) = mpsc::channel();
        let leader = SessionLeader {
            asks: Mutex::new(asks),
            joined: AtomicBool::new(false),
            by_hand: AtomicBool::new(false),
        };
        (Arc::new(leader), asked)
    }

    /// Whether Session is `joined` now.
    fn stands(&self, joined: bool) {
        self.joined.store(joined, Ordering::Relaxed);
        if joined {
            self.by_hand.store(false, Ordering::Relaxed);
        }
    }

    fn by_hand(&self) -> bool {
        self.by_hand.load(Ordering::Relaxed)
    }

    fn send(&self, ask: Option<Ask>) -> Option<()> {
        let ask = ask.filter(|_| !STEERING.with(Cell::get))?;
        if !self.joined.load(Ordering::Relaxed) {
            self.by_hand.store(true, Ordering::Relaxed);
            return None;
        }
        // The follow thread gone (the app closing): the press is nobody's.
        let _ = self.asks.lock().unwrap_or_else(PoisonError::into_inner).send(ask);
        Some(())
    }
}

impl studio_engine::Leader for SessionLeader {
    fn transport(&self, action: &TransportAction) -> Option<Result<(), transport::TransportError>> {
        self.send(ask_of_transport(action)).map(Ok)
    }

    fn perform(&self, action: &PerformAction) -> Option<Result<(), actions::Refusal>> {
        // Another set chosen here with Session gone: not put back.
        if matches!(action, PerformAction::OpenSetlist { .. } | PerformAction::CloseSetlist)
            && !STEERING.with(Cell::get)
            && !self.joined.load(Ordering::Relaxed)
        {
            self.by_hand.store(true, Ordering::Relaxed);
        }
        self.send(ask_of_perform(action)).map(Ok)
    }
}

/// A play, stop or seek as Session is asked it; anything else stays home.
fn ask_of_transport(action: &TransportAction) -> Option<Ask> {
    match action {
        TransportAction::Play => Some(Ask::Play),
        TransportAction::Stop => Some(Ask::Stop),
        TransportAction::Seek { seconds } | TransportAction::SeekNow { seconds } => Some(Ask::Seek {
            seconds: *seconds,
            from: None,
        }),
        // The engine's own (a block's locate, a seek let go of) and this
        // device's settings (tempo, loop, click, meter, rate).
        TransportAction::LocateOnBlock { .. }
        | TransportAction::LocateAt { .. }
        | TransportAction::StopAt { .. }
        | TransportAction::CancelSeek
        | TransportAction::SetTempo { .. }
        | TransportAction::SetLoopRange { .. }
        | TransportAction::SetLooping { .. }
        | TransportAction::SetMetronome { .. }
        | TransportAction::SetMeter { .. }
        | TransportAction::SetPlayRate { .. }
        | TransportAction::SetPlayRateAt { .. }
        | TransportAction::SetPlayPreservePitch { .. } => None,
    }
}

/// A setlist move as Session is asked it; anything else stays home.
fn ask_of_perform(action: &PerformAction) -> Option<Ask> {
    match action {
        PerformAction::GoToSong { entry } => Some(Ask::GoToSong {
            entry: entry.0,
            beside: None,
        }),
        PerformAction::NextSong => Some(Ask::NextSong),
        PerformAction::PreviousSong => Some(Ask::PreviousSong),
        PerformAction::PlaySetlist => Some(Ask::Play),
        PerformAction::StopSetlist => Some(Ask::Stop),
        // The set opened or shut, live or not, how it's heard: this
        // device's own.
        PerformAction::OpenSetlist { .. } | PerformAction::CloseSetlist | PerformAction::SetLive { .. } | PerformAction::Hear { .. } => {
            None
        }
        // Within a song, on its bar lines: Session isn't asked those.
        PerformAction::VampSection
        | PerformAction::ReleaseVamp
        | PerformAction::JumpToSection { .. }
        | PerformAction::NextSection { .. }
        | PerformAction::PreviousSection { .. }
        | PerformAction::RepeatSection
        | PerformAction::SkipSection
        | PerformAction::StopSetAt { .. }
        | PerformAction::CountIn { .. }
        | PerformAction::CancelQueued
        | PerformAction::SetStemMute { .. }
        | PerformAction::SetStemLevel { .. }
        | PerformAction::ResetStems
        | PerformAction::StartPad
        | PerformAction::StopPad { .. }
        | PerformAction::SetPadLevel { .. }
        | PerformAction::NudgeTempo { .. }
        | PerformAction::ResetTempo => None,
    }
}

/// A song asked of Session, and the one followed as it was.
#[derive(Clone, Copy)]
struct Going {
    from: Option<u64>,
    to: u64,
    at: f64,
}

/// The song a seek is meant in, following `entry`: the one just asked for,
/// until Session is heard to have gone (or hasn't, a while on).
fn meant_in(going: Option<Going>, entry: Option<u64>, now: f64) -> Option<u64> {
    match going {
        Some(going) if going.from == entry && now - going.at < follower::SONG_AGAIN_MS => Some(going.to),
        _ => entry,
    }
}

/// What a follower asked, done by Session's engine as its own press.
fn do_asked(engine: &Engine, ask: Ask) {
    if let Ask::GoToSong {
        beside: Some(Beside { from, .. }),
        ..
    }
    | Ask::Seek { from: Some(from), .. } = ask
    {
        let open = engine.performer().and_then(|performer| performer.performance());
        if open.is_some_and(|open| open.current.0 != from) {
            tracing::info!(?ask, "a follower's press: of a song left already");
            return;
        }
    }
    let action = match ask {
        Ask::GoToSong {
            beside: Some(Beside { after, .. }),
            ..
        } => Action::Perform(match after {
            true => PerformAction::NextSong,
            false => PerformAction::PreviousSong,
        }),
        Ask::Play => Action::Transport(TransportAction::Play),
        Ask::Stop => Action::Transport(TransportAction::Stop),
        Ask::Seek { seconds, .. } => Action::Transport(TransportAction::Seek { seconds }),
        Ask::GoToSong { entry, beside: None } => Action::Perform(PerformAction::GoToSong {
            entry: setlist::EntryId(entry),
        }),
        Ask::NextSong => Action::Perform(PerformAction::NextSong),
        Ask::PreviousSong => Action::Perform(PerformAction::PreviousSong),
    };
    if let Err(why) = engine.run(Request { by: Author::LOCAL, action }) {
        tracing::warn!(?ask, ?why, "a follower's press: refused");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(setlist: Option<&str>, entry: Option<u64>) -> Followed {
        Followed {
            entry,
            setlist: setlist.map(str::to_owned),
            seconds: 0.0,
            playing: true,
            section: None,
            nth: 1,
            rate: 1.0,
            looping: None,
        }
    }

    #[test]
    fn a_seek_right_after_another_song_is_meant_in_that_one() {
        let going = Some(Going {
            from: Some(4),
            to: 5,
            at: 0.0,
        });
        assert_eq!(meant_in(going, Some(4), 20.0), Some(5));
        assert_eq!(meant_in(going, Some(5), 40.0), Some(5));
        assert_eq!(meant_in(going, Some(6), 60.0), Some(6), "gone on since");
        assert_eq!(meant_in(going, Some(4), 5_000.0), Some(4), "it never opened");
        assert_eq!(meant_in(None, Some(4), 0.0), Some(4));
    }

    /// Both sets roll from song 3 into 4, a moment apart: neither undoes the
    /// other's. Another song pressed, or a stop, is followed at once.
    #[test]
    fn a_set_rolling_on_with_session_s_is_left_to_it() {
        let playing = |entry, seconds| Followed {
            seconds,
            ..at(Some("sunday"), Some(entry))
        };
        let on = RolledOn {
            from: setlist::EntryId(3),
            end: 200.0,
            to: setlist::EntryId(4),
            landed: false,
        };
        let rolled = Some(on);
        let landed = Some(RolledOn { landed: true, ..on });
        let opening = Some(RolledOn { to: on.from, ..on });
        assert!(rolls_with(rolled, &playing(3, 199.6)), "gone on here first");
        assert!(rolls_with(rolled, &playing(4, 0.1)), "there first");
        assert!(rolls_with(opening, &playing(4, 0.1)), "there while it opens here");
        assert!(rolls_with(landed, &playing(3, 201.5)), "its link gone quiet as it went on");
        assert!(!rolls_with(landed, &playing(4, 0.1)), "in it together: kept in time");
        assert!(!rolls_with(rolled, &playing(3, 180.0)), "round its last section again");
        assert!(!rolls_with(rolled, &playing(7, 0.0)));
        assert!(!rolls_with(None, &playing(4, 0.0)));
        let stopped = Followed {
            playing: false,
            ..playing(3, 199.6)
        };
        assert!(!rolls_with(rolled, &stopped));
    }

    /// Entry 3 of another set is another song: Session's set is opened, and
    /// until it can be, nothing here is steered by its numbers.
    #[test]
    fn session_leads_only_in_its_own_setlist() {
        let mut set = SessionSet::default();
        let never = |_: &str, _: u64| -> Opened { panic!("nothing to open") };
        assert!(set.led(Some("sunday"), &at(Some("sunday"), Some(3)), 0.0, never));
        let mut asked = None;
        let monday = at(Some("monday"), Some(3));
        assert!(set.led(Some("sunday"), &monday, 0.0, |setlist, entry| {
            asked = Some((setlist.to_owned(), entry));
            Opened::Yes
        }));
        assert_eq!(asked, Some(("monday".to_owned(), 3)));
        // Not here: this device goes on as it was, and it's tried again later.
        assert!(!set.led(Some("sunday"), &monday, 0.0, |_, _| Opened::NotHere));
        assert!(!set.led(Some("sunday"), &monday, 100.0, never));
        // Its next song may be.
        assert!(set.led(Some("sunday"), &at(Some("monday"), Some(4)), 100.0, |_, _| Opened::Yes));
        assert!(!set.led(Some("sunday"), &monday, 0.0, |_, _| Opened::NotHere));
        assert!(set.led(Some("sunday"), &monday, SET_AGAIN_MS, |_, _| Opened::Yes));
        // Its song won't open: trying again would stop what plays here.
        assert!(!set.led(Some("sunday"), &monday, 0.0, |_, _| Opened::Refused));
        assert!(!set.led(Some("sunday"), &monday, 10.0 * SET_AGAIN_MS, never));
        assert!(set.led(Some("sunday"), &at(Some("monday"), Some(4)), 0.0, |_, _| Opened::Yes));
        // Session started again with nothing open: the set here is this device's.
        assert!(!set.led(Some("sunday"), &at(None, None), 0.0, never));
        // A project alone on both: followed by its place.
        assert!(set.led(None, &at(None, None), 0.0, never));
    }

    /// Session gone, a press here is done here and stays done: what was
    /// last heard steers no more until Session is back.
    #[test]
    fn a_press_with_session_gone_runs_this_device_by_hand_until_it_is_back() {
        let (leader, asked) = SessionLeader::new();
        leader.stands(true);
        assert!(leader.send(Some(Ask::Stop)).is_some(), "joined: asked of Session");
        leader.stands(false);
        assert!(!leader.by_hand(), "it carries on by itself while nothing is pressed");
        assert!(steering(|| leader.send(Some(Ask::Play))).is_none());
        assert!(!leader.by_hand(), "its own steering is no press");
        assert!(leader.send(Some(Ask::Stop)).is_none(), "done here");
        assert!(leader.by_hand());
        leader.stands(false);
        assert!(leader.by_hand());
        leader.stands(true);
        assert!(!leader.by_hand());
        assert_eq!(asked.try_iter().count(), 1);
    }
}
