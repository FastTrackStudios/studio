//! A song on another of the person's computers, in this window (`docs/devices-and-modes.md`,
//! "The engine on another computer").
//!
//! Both ends are here. As a **home** ([`Here`]) this Session offers its
//! projects to the computers it's paired with, once a person has turned that
//! on, and opens the one they ask for in its own window. **Away**, it opens
//! one of theirs: the engine here answers with what's heard from there
//! (`studio_engine::Away`), its session and every window join that one's, and
//! nothing else in the window changes.
//!
//! What waits (a line, a pairing, a copy) does so on a thread of its own;
//! what the windows do is done in their frames ([`step`]).

pub(crate) mod account;
mod at_login;
pub(crate) mod doorkeeper;
mod here;
mod left;
pub(crate) mod rests;
mod shown;
pub(crate) mod songs;
mod turn;

pub(crate) use shown::{Computers, Elsewhere, EngineChip, as_a_set, open_again, use_far, use_known, use_shown};

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use carrier::{ConnectionAction, Invite, Network, PeerId};
pub(crate) use elsewhere_view::Pairing;
use elsewhere_view::{Line, There};
use home_machine::{
    desk::{House, News, Offered, Open, Say},
    effects::Reading,
};
use media::{MediaId, MediaPeaks};
use serde::Serialize;
use session::Author;
use sound_stream::{Counts, Hearing, Speaker};
use studio_assembly::remote::{
    self, Remote,
    journey::{Arrives, Journey, Listens, Way},
};
use studio_engine::Engine;
use telemetry::metric;

use self::{
    left::Left,
    turn::{Says, Turn},
};
use crate::{
    hub::{Hub, Rejoin},
    launcher::Places,
    studio::Recording as _,
};

/// This Session among the person's computers.
pub(crate) struct Machines {
    remote: Remote,
    /// What's kept of them, on this computer.
    folder: PathBuf,
    engine: Arc<Engine>,
    /// This computer's own session, shared here.
    local: Arc<dyn Network>,
    here: Arc<here::Here>,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    invite: Option<Invite>,
    pairing: Option<Pairing>,
    problem: Option<String>,
    visit: Option<Arc<Visit>>,
    listens: Listens,
    /// For the next frame.
    asked: Option<Asked>,
    /// When a frame last looked after the rest.
    looked: Option<Instant>,
    /// The song that was open here before.
    before: Option<PathBuf>,
    /// The others are answered here, for as long as this Session runs.
    turn: Option<Turn>,
    /// It was started for somebody at another device.
    for_others: bool,
}

/// What the windows are to do.
enum Asked {
    Go(Which),
    Back,
}

/// Which song there.
enum Which {
    /// The one that's open.
    Open,
    /// One it offers, or a copy of it.
    Offered(u64, bool),
    New(String, Option<f64>),
}

/// What a person asks for, whether in the window or through an agent.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum Do {
    /// Other computers may open this one's projects, or not.
    Offer {
        on: bool,
    },
    /// This room is silent while its sound is heard elsewhere.
    QuietHere {
        on: bool,
    },
    /// They may while Session is closed here too, or not.
    WhenClosed {
        on: bool,
    },
    /// Show a code to type at another computer.
    ShowCode,
    /// The code another computer shows.
    Pair {
        code: String,
    },
    Forget {
        key: String,
    },
    /// See what the computer `key` offers.
    Look {
        key: String,
    },
    /// Open one of its projects, or a copy of it.
    Open {
        project: u64,
        #[serde(default)]
        copy: bool,
    },
    /// Make a new one there, and open it.
    New {
        #[serde(default)]
        name: String,
        #[serde(default)]
        bpm: Option<f64>,
    },
    /// Go to the song it has open.
    Join,
    /// Back to this computer.
    Back,
    /// A buffer as short as the line allows, or a second and a half.
    Listen {
        closely: bool,
    },
    /// Sign in or out, and the account's devices.
    Account {
        ask: account::Ask,
    },
}

/// Everything a screen or an agent is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Shown {
    pub home: remote::Status,
    /// Whether this computer is reachable while Session is closed; none
    /// where it can't be.
    pub when_closed: Option<bool>,
    pub pairing: Option<Pairing>,
    pub problem: Option<String>,
    pub there: Option<There>,
}

/// A computer looked at; left when it's dropped.
struct Visit {
    key: String,
    name: String,
    rate: u32,
    journey: Arc<Journey>,
    arrives: Arc<Arriving>,
    projects: Mutex<Vec<Offered>>,
    /// The song on its way into this window, until it shows.
    coming: Mutex<Option<String>>,
    /// Numbers told last.
    told: Mutex<(Option<Instant>, Counts)>,
}

/// What comes from there, given to the engine here.
struct Arriving {
    engine: Arc<Engine>,
    inside: AtomicBool,
    was_up: AtomicBool,
    /// Whether it was said that this Session is older than the one there.
    is_behind: AtomicBool,
    open: Mutex<Open>,
    /// The song this window is at, once it isn't open there any more.
    closed: Mutex<Option<(u64, String)>>,
}

impl Arriving {
    fn is_inside(&self) -> bool {
        self.inside.load(Ordering::Acquire)
    }

    fn open(&self) -> Open {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn closed(&self) -> MutexGuard<'_, Option<(u64, String)>> {
        self.closed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the song this window is at there is called, closed there or not.
    fn song(&self) -> Option<String> {
        let project = self.open().project.or_else(|| self.closed().clone());
        project.filter(|_| self.is_inside()).map(|(_, name)| name)
    }
}

impl Arrives for Arriving {
    fn back(&self) {
        self.was_up.store(true, Ordering::Release);
        if self.is_inside() {
            self.engine.home_is_back();
        }
    }

    fn news(&self, news: News) {
        match news {
            News::Open(open) => {
                let open = open.as_it_is();
                let mut now = self.open.lock().unwrap_or_else(PoisonError::into_inner);
                let another = now.project != open.project;
                let was = std::mem::replace(&mut *now, open);
                let is_open = now.project.is_some();
                drop(now);
                if is_open {
                    *self.closed() = None;
                } else if self.is_inside() && was.project.is_some() {
                    *self.closed() = was.project;
                }
                if another && self.is_inside() {
                    self.engine.home_opened_another();
                }
            }
            news if self.is_inside() => self.engine.home_says(news),
            _ => {}
        }
    }

    fn unknown(&self) {
        if !self.is_behind.swap(true, Ordering::AcqRel) {
            self.engine.tell(
                "Session on the other computer is newer than this one, and some of it doesn't work here: update Session here.".into(),
            );
        }
    }

    fn sounds(&self, speaker: Speaker, hearing: Hearing) {
        self.engine.hear_home(speaker, hearing);
    }

    fn shows(&self, media: MediaId, peaks: Option<MediaPeaks>) {
        self.engine.home_shows(media, peaks);
    }

    fn shows_effects(&self, reading: Option<Reading>) {
        self.engine.home_shows_effects(reading);
    }
}

/// The way there, as the engine uses it.
struct Away(Arc<Journey>);

impl studio_engine::Away for Away {
    fn say(&self, say: Say) -> bool {
        self.0.say(say)
    }

    fn look_at(&self, media: &MediaId) {
        self.0.look_at(media);
    }

    fn look_into(&self, slots: Vec<u64>) {
        self.0.look_into(slots);
    }
}

// layout:allow(static) one a process, as its engine is: settings and agents reach it with no window at hand
static HERE: OnceLock<Arc<Machines>> = OnceLock::new();

/// This Session's, once it runs; none in the other apps.
pub(crate) fn machines() -> Option<&'static Arc<Machines>> {
    HERE.get()
}

/// What the song in this window is called, while it's another computer's.
pub(crate) fn song_there() -> Option<String> {
    machines()?.visit()?.arrives.song()
}

/// Session runs: other computers can be paired with and gone to, and come
/// here if that was left on. `invite` is into its own session on `local`;
/// `for_others`, it was started for one of them.
pub(crate) fn start(
    engine: &Arc<Engine>,
    local: &Arc<dyn Network>,
    invite: &Invite,
    places: launcher_home::Places,
    folder: PathBuf,
    for_others: bool,
) {
    let machines = Arc::new(Machines {
        remote: Remote::new(folder.clone(), crate::agent_devices::host_name()),
        folder,
        engine: Arc::clone(engine),
        local: Arc::clone(local),
        here: Arc::new(here::Here::new(Arc::clone(engine), places)),
        now: Mutex::new(Now {
            invite: Some(invite.clone()),
            for_others,
            ..Now::default()
        }),
    });
    let offering = Arc::clone(&machines);
    if HERE.set(machines).is_ok() {
        // Another may answer until now, and opening the line waits on the network.
        apart(move || offering.begin());
    }
}

/// The song this Session was started for, for somebody at another device,
/// didn't open: the doorkeeper tells them.
pub(crate) fn didnt_open(why: &str) {
    let Some(data) = crate::library::platform().data_dir else { return };
    if let Err(why) = turn::say(&data.join("studio"), &Says::DidntOpen(why.to_owned())) {
        tracing::warn!(%why, "whoever asked for the song isn't told why it didn't open");
    }
}

/// Where the song this Session is opened for somebody on was left, as it
/// was last open for one.
pub(crate) fn left_at(song: &Path) -> Option<f64> {
    Left::place_in(&crate::library::platform().data_dir?.join("studio"), song)
}

/// Whether somebody is here from another device.
pub(crate) fn has_guests() -> bool {
    machines().is_some_and(|machines| !machines.remote.status().here_now.is_empty())
}

/// This Session ends: whoever is at its song from another device goes on with
/// it, if this computer is reachable while Session is closed.
pub(crate) fn ends(engine: &Engine) {
    use transport::Transport as _;

    let Some(machines) = machines() else { return };
    let Some(song) = engine.session_folder().filter(|_| !machines.is_away()) else {
        return;
    };
    let for_others = machines.now().for_others;
    let goes_on = !for_others && has_guests() && at_login::here().is_some_and(|login| login.is_on());
    if !for_others && !goes_on {
        return;
    }
    let transport = engine.transport.state();
    let left = Left {
        song,
        seconds: transport.rate.seconds(transport.position_at(engine.transport.now())).0.max(0.0),
        at_ms: launcher_home::unix_ms(),
        goes_on,
    };
    if let Err(why) = left.keep(&machines.folder) {
        tracing::warn!(%why, "where the song was left isn't kept for its person's other devices");
    }
}

/// Other devices reach this computer while Session is closed on it, or don't.
fn when_closed(on: bool) -> Result<(), String> {
    let login = at_login::here().ok_or("this computer can't start Session by itself yet")?;
    let me = std::env::current_exe().map_err(|why| why.to_string())?;
    let bin = dirs::home_dir().map(|home| home.join(".local/bin"));
    login.turn(on, &at_login::command(bin.as_deref(), &me))
}

fn apart(work: impl FnOnce() + Send + 'static) {
    if let Err(why) = std::thread::Builder::new().name("other computers".into()).spawn(work) {
        tracing::warn!(%why, "no thread for the other computers");
    }
}

/// The device's frames a second.
fn rate_of(engine: &Engine) -> u32 {
    engine.device_status().config.map_or(48_000, |config| config.rate.hz())
}

impl Machines {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn visit(&self) -> Option<Arc<Visit>> {
        self.now().visit.clone()
    }

    /// Whether the song in this window is another computer's.
    pub(crate) fn is_away(&self) -> bool {
        self.engine.is_elsewhere()
    }

    /// Answer the others from now on, once it's this Session's turn.
    /// One the doorkeeper started for one of them tells it that the song is
    /// open, and ends if it can't have its turn.
    fn begin(self: &Arc<Self>) {
        let for_others = self.now().for_others;
        let says = Says::MyTurn(for_others.then(|| House::open_now(&*self.here)));
        let (began, mut fails, mut has_account) = (Instant::now(), 0, false);
        let turn = loop {
            match Turn::ask_for(&self.folder, &says) {
                Ok(Some(turn)) => break Some(turn),
                Ok(None) => fails = 0,
                Err(why) => {
                    tracing::warn!(%why, "whose turn it is to answer the other devices isn't known");
                    fails += 1;
                    // A disk that knows no locks: as if it were alone.
                    if fails == 3 {
                        break None;
                    }
                }
            }
            if for_others && began.elapsed() > ITS_TURN {
                crate::launch::stop("another Session answers the other devices");
                return;
            }
            if !has_account && began.elapsed() > ACCOUNT_WAITS {
                has_account = true;
                account::start(self);
            }
            std::thread::sleep(ASKS_AGAIN);
        };
        // The one before may have come to know another.
        self.remote.read_again();
        self.now().turn = turn;
        self.offer();
        if !has_account {
            account::start(self);
        }
    }

    /// What this computer gives the others.
    fn offer(self: &Arc<Self>) {
        let machines = Arc::clone(self);
        let rate = rate_of(&self.engine);
        self.here.offered_at(rate);
        // Nothing but changes to the song open here gets in with them.
        let door = self.here.door();
        self.remote.offer(remote::Offer {
            house: self.here.clone(),
            sound: self.engine.outgoing.clone(),
            rate,
            inside: Arc::new(move |peer: PeerId| {
                let invite = machines.now().invite.clone();
                let invite = invite.ok_or_else(|| carrier::CarrierError::Unreachable {
                    why: "no session is shared here".into(),
                })?;
                Ok(door.through(machines.local.connect(&invite, peer)?))
            }),
        });
    }

    /// Do it. What takes a while is done apart, and [`shown`](Self::shown)
    /// says how it went.
    pub(crate) fn act(self: &Arc<Self>, action: Do) {
        let machines = Arc::clone(self);
        match action {
            Do::Open { project, copy } => self.now().asked = Some(Asked::Go(Which::Offered(project, copy))),
            Do::New { name, bpm } => self.now().asked = Some(Asked::Go(Which::New(name, bpm))),
            Do::Join => self.now().asked = Some(Asked::Go(Which::Open)),
            Do::Back => self.now().asked = Some(Asked::Back),
            Do::Listen { closely } => {
                let listens = if closely { Listens::Closely } else { Listens::Mixing };
                self.now().listens = listens;
                if let Some(visit) = self.visit() {
                    visit.journey.listen(listens);
                }
            }
            Do::Look { key } => apart(move || {
                let looked = machines.look(&key);
                machines.say(looked);
            }),
            Do::Pair { code } => {
                self.now().pairing = Some(Pairing::Trying);
                apart(move || {
                    let paired = match machines.remote.pair_with(&code) {
                        Ok(name) => Pairing::Paired(name),
                        Err(why) => Pairing::Failed(why),
                    };
                    machines.now().pairing = Some(paired);
                });
            }
            Do::Offer { on } => apart(move || machines.say(machines.remote.turn_on(on))),
            Do::QuietHere { on } => self.say(self.remote.keep_quiet_here(on)),
            Do::WhenClosed { on } => apart(move || machines.say(when_closed(on))),
            Do::ShowCode => apart(move || machines.say(machines.remote.new_code().map(drop))),
            Do::Account { ask } => account::act(self, ask),
            Do::Forget { key } => {
                if self.visit().is_some_and(|visit| visit.key == key && !visit.arrives.is_inside()) {
                    self.now().visit = None;
                }
                // One of the account's is taken off it, which asks the server.
                apart(move || machines.say(machines.remote.forget(&key)));
            }
        }
    }

    fn say(&self, done: Result<(), String>) {
        self.now().problem = done.err();
    }

    /// Call the computer `key`, and ask what it has once it answers.
    fn look(&self, key: &str) -> Result<(), String> {
        let visit = match self.visit() {
            Some(visit) if visit.key == key => visit,
            Some(visit) if visit.arrives.is_inside() => {
                return Err(format!("the song in this window is on {}: come back from there first", visit.name));
            }
            _ => {
                let known = self.remote.status().known;
                let machine = known.into_iter().find(|machine| machine.key == key);
                let name = machine.ok_or("this computer isn't paired with that one")?.name;
                let arrives = Arc::new(Arriving {
                    engine: Arc::clone(&self.engine),
                    inside: AtomicBool::new(false),
                    was_up: AtomicBool::new(false),
                    is_behind: AtomicBool::new(false),
                    open: Mutex::default(),
                    closed: Mutex::default(),
                });
                let rate = rate_of(&self.engine);
                let listens = self.now().listens;
                let journey = self.remote.go(key, rate, listens, arrives.clone())?;
                let visit = Arc::new(Visit {
                    key: key.into(),
                    name,
                    rate,
                    journey: Arc::new(journey),
                    arrives,
                    projects: Mutex::default(),
                    coming: Mutex::default(),
                    told: Mutex::default(),
                });
                self.now().visit = Some(Arc::clone(&visit));
                visit
            }
        };
        let is_it = || self.visit().is_some_and(|now| Arc::ptr_eq(&now, &visit));
        while is_it() {
            match visit.journey.told().desk {
                Way::Trying => std::thread::sleep(LOOKS),
                Way::NotLetIn => {
                    return Err(format!("{} doesn't let this computer in: pair them again there", visit.name));
                }
                Way::Up => {
                    let projects = visit.journey.projects()?;
                    *visit.projects.lock().unwrap_or_else(PoisonError::into_inner) = projects;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn shown(&self) -> Shown {
        let home = self.remote.status();
        let now = self.now();
        Shown {
            home,
            when_closed: at_login::here().map(|login| login.is_on()),
            pairing: now.pairing.clone(),
            problem: now.problem.clone(),
            there: now.visit.as_ref().map(|visit| visit.shown(now.listens)),
        }
    }

    /// Go to the song `there`, on the opening's own thread.
    fn enter(&self, visit: &Visit, which: Which) -> Result<(), String> {
        let open = match which {
            Which::Offered(project, copy) => visit.journey.open(project, copy)?,
            Which::New(name, bpm) => visit.journey.new_song(name, bpm)?,
            Which::Open => visit.arrives.open(),
        };
        if open.project.is_none() {
            return Err(format!("no song is open on {}", visit.name));
        }
        if !visit.arrives.inside.swap(true, Ordering::AcqRel) {
            self.now().before = self.engine.session_folder();
            self.engine.go_elsewhere(Arc::new(Away(Arc::clone(&visit.journey))));
            self.engine.home_is_back();
            self.connection(ConnectionAction::Disconnect)?;
            self.engine.set_session_network(visit.journey.network());
            self.connection(ConnectionAction::Connect { invite: invite_there() })?;
        }
        visit.journey.hear();
        // A copy just made is among them now.
        if let Ok(projects) = visit.journey.projects() {
            *visit.projects.lock().unwrap_or_else(PoisonError::into_inner) = projects;
        }
        // Everything of it here before the window shows it.
        let until = Instant::now() + ALL_OF_IT;
        let mut stays = None;
        let comes = || {
            let said = visit.arrives.open();
            // Named while it's still being read there, with nothing in it yet.
            said.opening.is_some() || said.project != open.project || said.holds != size_of(&self.engine)
        };
        while comes() {
            if visit.journey.told().desk == Way::NotLetIn {
                return Err(format!("{} doesn't let this computer in any more", visit.name));
            }
            // Asked again every few seconds, and what's open here may be on
            // its way to be kept.
            if self.engine.stays_behind() {
                if stays.get_or_insert_with(Instant::now).elapsed() > STAYS {
                    return Err(format!(
                        "the song open here was never saved, so the one on {} can't take its place: save it first",
                        visit.name
                    ));
                }
            } else {
                stays = None;
            }
            if Instant::now() > until {
                return Err(format!(
                    "the song didn't come from {}: the line may be too slow just now",
                    visit.name
                ));
            }
            std::thread::sleep(LOOKS);
        }
        Ok(())
    }

    fn connection(&self, action: ConnectionAction) -> Result<Option<serde_json::Value>, String> {
        self.engine
            .run(actions::Request {
                by: Author::LOCAL,
                action: action.into(),
            })
            .map_err(|why| why.to_string())
    }

    /// This computer's own session again, with what's opened in it next.
    fn come_back(&self, hub: &mut Hub, places: &Places, now_ms: f64) -> Result<(), String> {
        if let Some(visit) = self.now().visit.take() {
            visit.arrives.inside.store(false, Ordering::Release);
        }
        self.connection(ConnectionAction::Disconnect)?;
        self.engine.come_home();
        self.engine.set_session_network(Arc::clone(&self.local));
        let shared = self.connection(ConnectionAction::Share)?;
        let invite = shared
            .as_ref()
            .and_then(|status| status["invite"].as_str())
            .ok_or("sharing gave no invite")?;
        let invite = Invite(invite.to_owned());
        if let Some(socket) = invite.0.strip_prefix("unix:") {
            places.locks.share_on(PathBuf::from(socket));
        }
        self.now().invite = Some(invite.clone());
        hub.change_session(rejoining(Arc::clone(&self.local), invite), now_ms);
        Ok(())
    }

    /// What the line has been like, for telemetry: numbers alone.
    fn tell(&self) {
        if let Some(visit) = self.visit().filter(|visit| visit.arrives.is_inside()) {
            visit.tell();
        }
        self.here.tell(&self.remote.listeners());
    }
}

/// The other computer has one session, and its line leads into it whatever
/// the invite says: one of this computer's shape, for a session host takes
/// no other.
fn invite_there() -> Invite {
    Invite("127.0.0.1:1".into())
}

fn rejoining(network: Arc<dyn Network>, invite: Invite) -> Rejoin {
    Box::new(move |peer| {
        network
            .connect(&invite, PeerId(peer))
            .map(|carrier| (carrier, invite.clone()))
            .map_err(|why| format!("rejoining the session: {why}"))
    })
}

const LOOKS: Duration = Duration::from_millis(50);
/// How often it asks for its turn to answer, while another Session does.
const ASKS_AGAIN: Duration = Duration::from_secs(1);
/// How long one that was started for somebody waits for it: nobody could
/// come in to it.
const ITS_TURN: Duration = Duration::from_secs(15);
/// The account doesn't wait longer: its devices are known here all the same.
const ACCOUNT_WAITS: Duration = Duration::from_secs(3);
/// The longest a song is waited for as it comes from the other computer.
const ALL_OF_IT: Duration = Duration::from_secs(120);
/// And as the one open here doesn't make room for it.
const STAYS: Duration = Duration::from_secs(10);
/// How often the line's numbers go to telemetry.
const TELLS: Duration = Duration::from_secs(10);

/// How many tracks and items the engine's song has.
fn size_of(engine: &Engine) -> (u32, u32) {
    let song = project::Project::state(&*engine.project);
    (song.tracks.len() as u32, song.items.all().len() as u32)
}

impl Visit {
    fn coming(&self) -> MutexGuard<'_, Option<String>> {
        self.coming.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shown(&self, listens: Listens) -> There {
        let told = self.journey.told();
        let sound = told.sound;
        let open = self.arrives.open();
        let ms = |time: Option<Duration>| time.map(|time| time.as_millis() as u64);
        There {
            key: self.key.clone(),
            name: self.name.clone(),
            line: match told.desk {
                Way::Up => Line::Up,
                Way::NotLetIn => Line::NotLetIn,
                Way::Trying if self.arrives.was_up.load(Ordering::Acquire) => Line::Dropped,
                Way::Trying => Line::Connecting,
            },
            open_id: open.project.as_ref().map(|(id, _)| *id),
            open: open.project.map(|(_, name)| name),
            opening: open.opening.or_else(|| self.coming().clone()),
            closed: self.arrives.closed().clone().filter(|_| self.arrives.is_inside()),
            projects: self.projects.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            inside: self.arrives.is_inside(),
            closely: listens == Listens::Closely,
            sounds: sound.sounds,
            waits_for_a_tap: false,
            direct: sound.direct,
            delay_ms: ms(sound.delay),
            round_trip_ms: ms(sound.round_trip),
            breaks: sound.counts.breaks,
            rates_differ: sound.cannot.then_some((sound.rate, self.rate)),
            converted: (sound.rate != 0 && sound.rate != self.rate).then_some((sound.rate, self.rate)),
        }
    }

    fn tell(&self) {
        let told = self.journey.told().sound;
        let mut last = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if last.0.is_some_and(|at| at.elapsed() < TELLS) {
            return;
        }
        let before = std::mem::replace(&mut *last, (Some(Instant::now()), told.counts)).1;
        let (Some(delay), Some(round_trip)) = (told.delay, told.round_trip) else {
            return;
        };
        let since = |now: u64, before: u64| now.saturating_sub(before);
        tracing::info!(
            { metric::REMOTE_DELAY_MS } = delay.as_secs_f64() * 1e3,
            { metric::REMOTE_ROUND_TRIP_MS } = round_trip.as_secs_f64() * 1e3,
            { metric::REMOTE_BREAKS } = since(told.counts.breaks, before.breaks),
            { metric::REMOTE_LATE_FRAMES } = since(told.counts.late, before.late),
            { metric::REMOTE_REPEATED_FRAMES } = since(told.counts.repeated, before.repeated),
            end = "away",
            route = if told.direct == Some(true) { "direct" } else { "relay" },
            "a song on another computer"
        );
    }
}

/// A song here is wanted, whatever is in the window: back from another
/// computer first, if that's where it was.
pub(crate) fn back_first(hub: &mut Hub, places: &Places, now_ms: f64) -> Result<(), String> {
    match machines() {
        Some(machines) if machines.is_away() => machines.come_back(hub, places, now_ms),
        _ => Ok(()),
    }
}

/// What's asked of the windows, done in a frame of the first: why it wasn't,
/// for the window to say, or whether a song began to open. `opened` is how an
/// open that ended in this frame went.
pub(crate) fn step(hub: &mut Hub, places: &Rc<Places>, now_ms: f64, opened: Option<&Result<(), String>>) -> Result<bool, String> {
    let Some(machines) = machines() else { return Ok(false) };
    let begun = machines.here.step(hub, places, now_ms, opened);
    if hub.opening_in_window() {
        return Ok(begun);
    }
    let looks = {
        let mut now = machines.now();
        let looks = now.looked.is_none_or(|at| at.elapsed() >= LOOKS);
        if looks {
            now.looked = Some(Instant::now());
        }
        looks
    };
    if looks {
        let quiet = machines.remote.is_heard_elsewhere() && machines.remote.status().quiet_here;
        machines.engine.quiet_here(quiet);
        if machines.here.offered_at_another(rate_of(&machines.engine)) {
            let offering = Arc::clone(machines);
            apart(move || offering.offer());
        }
        machines.tell();
    }
    // Never got there, or not all of it: this computer's song again.
    let failed = matches!(opened, Some(Err(_))) && machines.is_away();
    let asked = machines.now().asked.take().or(failed.then_some(Asked::Back));
    match asked {
        None => Ok(false),
        Some(Asked::Go(which)) => go(machines, hub, which, now_ms).map(|()| true),
        Some(Asked::Back) => back(machines, hub, places, now_ms).map(|()| true),
    }
}

fn go(machines: &Arc<Machines>, hub: &mut Hub, which: Which, now_ms: f64) -> Result<(), String> {
    let visit = machines.visit().ok_or("choose a computer first")?;
    if machines.engine.recording() {
        return Err("stop recording first".into());
    }
    let name = match &which {
        Which::Open => visit.arrives.open().project.map(|(_, name)| name),
        Which::Offered(id, _) => {
            let projects = visit.projects.lock().unwrap_or_else(PoisonError::into_inner);
            projects
                .iter()
                .find(|project| project.id == *id)
                .map(|project| project.name.clone())
        }
        Which::New(name, _) => Some(if name.is_empty() { "a new song".into() } else { name.clone() }),
    };
    let name = name.unwrap_or_else(|| visit.name.clone());
    crate::launcher::leave_setlist(hub, now_ms);
    let was_inside = visit.arrives.is_inside();
    let (entering, there) = (Arc::clone(machines), Arc::clone(&visit));
    *visit.coming() = Some(name.clone());
    let asked = Arc::clone(&visit);
    let began = hub.open_apart(
        &name,
        loading::Opening::Elsewhere,
        move |engine| {
            engine.loading.report(loading::Report::Working {
                stage: loading::Stage::Reading,
                name: there.name.clone(),
            });
            let entered = entering.enter(&there, which);
            entering.say(entered.clone());
            if entered.is_err() {
                *there.coming() = None;
            }
            entered
        },
        Box::new(move |hub, now_ms| {
            *visit.coming() = None;
            if was_inside {
                hub.follow(now_ms);
            } else {
                hub.change_session(rejoining(visit.journey.network(), invite_there()), now_ms);
            }
            Ok(())
        }),
    );
    if began.is_err() {
        *asked.coming() = None;
    }
    began
}

/// The song that was open here before, else the last one, else a new one.
fn back(machines: &Machines, hub: &mut Hub, places: &Rc<Places>, now_ms: f64) -> Result<(), String> {
    let before = machines.now().before.take();
    let last = || places.recents().list().first().map(|recent| PathBuf::from(&recent.path));
    let there = |folder: &PathBuf| Path::new(folder).is_dir();
    match before.filter(there).or_else(last).filter(there) {
        Some(folder) => crate::launcher::open_project(hub, places, &folder, now_ms),
        None => crate::launcher::new_project(hub, places, now_ms).map(drop),
    }
}
