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
pub(crate) mod send_mix;
mod shown;
pub(crate) mod songs;
mod turn;

pub(crate) use shown::{Elsewhere, EngineChip, as_a_set, open_again, use_far, use_known, use_library, use_shown};

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use carrier::{ConnectionAction, Invite, Network, PeerId};
pub(crate) use elsewhere_view::Pairing;
use elsewhere_view::{Line, There};
use home_machine::{
    desk::{House, News, Offered, Open, Say},
    effects::{Question, Reading},
};
use media::{MediaId, MediaPeaks};
use project::Project as _;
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
    left::{Left, Then},
    turn::{Answer, Door, Said, Says, Turn},
};
use crate::{
    hub::{Hub, Rejoin},
    launcher::{FolderLocks, Places},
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
    #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
    inbox: Option<crate::review::background::Inbox>,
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
    /// What was asked for there was refused: the window stays at its song.
    stays: bool,
    /// When a frame last looked after the rest.
    looked: Option<Instant>,
    /// The song that was open here before.
    before: Option<PathBuf>,
    /// The others are answered here, for as long as this Session runs.
    turn: Option<Turn>,
    /// It was started for somebody at another device, and has no window.
    for_others: bool,
    /// Since when nobody is at its song.
    alone: Option<Instant>,
    /// It ends for a window at the desk.
    lets_go: bool,
}

/// What the windows are to do.
enum Asked {
    Go(Which),
    Back,
}

/// Which song there.
enum Which {
    /// Join the song being shown. A list row also names the song it expects.
    Open(Option<u64>),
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
    /// Steps made here that wait for the line.
    waiting: AtomicU32,
    /// Whether it was said that this Session is older than the one there.
    is_behind: AtomicBool,
    open: Mutex<Open>,
    kits: sound_layers_view::Replies,
    review: Mutex<Option<(u64, home_machine::desk::ReviewReport)>>,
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
            News::Kit { number, answer } => self.kits.receive(number, answer),
            News::Review { project, report } if self.is_inside() => {
                *self.review.lock().unwrap_or_else(PoisonError::into_inner) = Some((project, report));
            }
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

    fn shows_effects(&self, number: u64, reading: Option<Reading>) {
        self.engine.home_shows_effects(number, reading);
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

    fn look_into(&self, question: Question) {
        self.0.look_into(question);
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

/// So many steps made in this window wait for the line to that computer.
pub(crate) fn waits(steps: u32) {
    if let Some(visit) = machines().and_then(|machines| machines.visit()) {
        visit.arrives.waiting.store(steps, Ordering::Relaxed);
    }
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
        remote: Remote::new(folder.clone(), crate::this_device::name()),
        folder,
        engine: Arc::clone(engine),
        local: Arc::clone(local),
        #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
        inbox: crate::review::background::Inbox::start(engine),
        here: Arc::new(here::Here::new(Arc::clone(engine), places)),
        now: Mutex::new(Now {
            invite: Some(invite.clone()),
            for_others,
            ..Now::default()
        }),
    });
    account::teams::open(engine, &machines.remote);
    // The relay leads to whoever called with the computer's key last.
    machines.remote.waits(true);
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

/// Where `song` was left as it was last open for somebody at another device:
/// for the next one, or for a window that has it from them just now.
pub(crate) fn left_at(song: &Path, for_others: bool) -> Option<f64> {
    let folder = crate::library::platform().data_dir?.join("studio");
    if for_others {
        Left::place_in(&folder, song)
    } else {
        Left::place_just_now(&folder, song, launcher_home::unix_ms())
    }
}

/// Whether somebody is at the song here from another device.
pub(crate) fn has_guests() -> bool {
    machines().is_some_and(|machines| machines.remote.has_guests())
}

/// Whether somebody is at the song of this Session, which has no window: at
/// another device, or in a window that joined it.
pub(crate) fn somebody_is_here(is: bool) {
    if let Some(machines) = machines() {
        let mut now = machines.now();
        now.alone = if is { None } else { now.alone.or_else(|| Some(Instant::now())) };
    }
}

/// A window here wants the song in `folder`, which another Session has open.
/// When that one has no window and was opened for somebody at another device,
/// it lets go of it: [`until_let_go`] waits for that. `Some(false)`: it's
/// playing for them, or at work. None: it's a Session of another kind.
pub(crate) fn lets_go(folder: &Path) -> Option<bool> {
    // The other apps open no songs for anybody elsewhere.
    if crate::launch::product() != crate::launch::Product::Session {
        return None;
    }
    let data = crate::library::platform().data_dir?;
    let song = std::path::absolute(folder).ok()?;
    match turn::say(&data.join("studio"), &Says::MySong(song)) {
        Ok(Answer::Done(_)) => Some(true),
        Ok(Answer::NotNow) => Some(false),
        Ok(Answer::Nobody) => None,
        Err(why) => {
            tracing::warn!(%why, "the Session that answers the other devices doesn't say whether it lets go of its song");
            None
        }
    }
}

/// Wait until the Session that [`lets_go`] of the song in `folder` is gone:
/// what was changed for its person is on the disk then. Whether it is.
pub(crate) fn until_let_go(folder: &Path) -> bool {
    let until = Instant::now() + LETS_GO_WITHIN;
    // It answers at its door until it has begun to close.
    while studio_assembly::folder_host(folder).is_some() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    studio_assembly::until_folder_closed(folder, until.saturating_duration_since(Instant::now()), |_| {})
}

/// This Session ends. Whoever is at its song from another device goes on with
/// it: in the window that has it next, or, if this computer is reachable
/// while Session is closed, without one.
pub(crate) fn ends(engine: &Engine) {
    let Some(machines) = machines() else { return };
    if let Some(song) = engine.session_folder().filter(|_| !machines.is_away()) {
        machines.leaves(song, engine);
    }
    // They call again at once, and find who answers next.
    if !machines.remote.status().here_now.is_empty() {
        machines.remote.leave();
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

    pub(crate) fn kits(&self) -> Option<sound_layers_view::KitHost> {
        let visit = self.visit()?;
        let journey = visit.journey.clone();
        Some(visit.arrives.kits.host(move |say| journey.say(say)))
    }

    fn visit(&self) -> Option<Arc<Visit>> {
        self.now().visit.clone()
    }

    /// Whether the song in this window is another computer's.
    pub(crate) fn is_away(&self) -> bool {
        self.engine.is_elsewhere()
    }

    /// Keep where `song` was left, and say who has it next.
    fn leaves(&self, song: PathBuf, engine: &Engine) {
        use transport::Transport as _;

        let (for_others, lets_go) = {
            let now = self.now();
            (now.for_others, now.lets_go)
        };
        let is_reachable = || at_login::here().is_some_and(|login| login.is_on());
        let then = match (for_others, lets_go) {
            (true, true) => Then::AtTheDesk,
            (true, false) => Then::Rests,
            (false, _) if self.remote.has_guests() && is_reachable() => Then::GoesOn,
            (false, _) => return,
        };
        let transport = engine.transport.state();
        let left = Left {
            song,
            seconds: transport.rate.seconds(transport.position_at(engine.transport.now())).0.max(0.0),
            at_ms: launcher_home::unix_ms(),
            then,
        };
        if let Err(why) = left.keep(&self.folder) {
            tracing::warn!(%why, "where the song was left isn't kept for its person's other devices");
        }
    }

    /// Answer the others from now on, once it's this Session's turn.
    /// One the doorkeeper started for one of them tells it that the song is
    /// open, and ends if it can't have its turn.
    fn begin(self: &Arc<Self>) {
        let for_others = self.now().for_others;
        let says = Says::MyTurn(for_others.then(|| House::open_now(&*self.here)));
        let (began, mut fails, mut has_account) = (Instant::now(), 0, false);
        let mut turn = loop {
            self.remote.look_again_on_the_disk();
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
        self.remote.look_again_on_the_disk();
        self.remote.waits(false);
        let door = turn.as_mut().filter(|_| for_others).and_then(|turn| self.door_of(turn));
        self.now().turn = turn;
        self.offer();
        if !has_account {
            account::start(self);
        }
        // Another program here may change what's known of them, and a window
        // at the desk may want the song.
        loop {
            match &door {
                Some(door) => door.hears(ASKS_AGAIN).into_iter().for_each(|said| self.is_asked(said)),
                None => std::thread::sleep(ASKS_AGAIN),
            }
            self.remote.look_again_on_the_disk();
        }
    }

    /// Where a window at the desk asks this Session, which has none.
    fn door_of(&self, turn: &mut Turn) -> Option<Door> {
        let sockets = agent_socket::runtime_path();
        let door = agent_socket::private_folder(&sockets).and_then(|()| turn.is_asked_for(&self.folder, &sockets));
        door.inspect_err(|why| tracing::warn!(%why, "a window at the desk can only join the song"))
            .ok()
    }

    /// This Session, which has no window, is asked for its song or its turn
    /// by one that has: it ends for it, unless that would break off what goes
    /// on here for somebody. The turn alone isn't given by a Session somebody
    /// is at, for the other has another song.
    fn is_asked(&self, said: Said) {
        let alone = self.now().alone;
        let looks = rests::Looks::at(&self.engine, alone.is_none());
        let is_it = |song: &Path| self.engine.session_folder().is_some_and(|open| is_same(&open, song));
        let gives = match &said.says {
            Says::MySong(song) if is_it(song) => !looks.is_busy(),
            Says::MyTurn(None) => !looks.is_busy() && alone.is_some_and(|since| since.elapsed() >= rests::GONE),
            _ => return said.not_mine(),
        };
        if !gives {
            return said.not_now();
        }
        self.now().lets_go = true;
        crate::launch::stop("its song goes on in a window here");
        said.done();
    }

    /// What this computer gives the others.
    fn offer(self: &Arc<Self>) {
        let machines = Arc::clone(self);
        let rate = rate_of(&self.engine);
        self.here.offered_at(rate);
        // Nothing but changes to the song open here gets in with them.
        let door = self.here.door();
        let engine = Arc::clone(&self.engine);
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
            song: Arc::new(move || {
                let folder = engine.session_folder()?;
                let state = engine.project.state();
                let plays = audio_item::sources(state.items.all()).map(MediaId::from).collect();
                Some(remote::Song { folder, plays })
            }),
        });
    }

    /// The person here listens where the song is, or no more. Not a [`Do`]:
    /// an agent may send those, and this is the owner's alone.
    fn undisturbed(&self, on: bool) {
        if let Some(visit) = self.visit() {
            visit.arrives.engine.listen_undisturbed(on);
        }
    }

    /// Do it. What takes a while is done apart, and [`shown`](Self::shown)
    /// says how it went.
    pub(crate) fn act(self: &Arc<Self>, action: Do) {
        let machines = Arc::clone(self);
        match action {
            Do::Open { project, copy } => self.goes(Which::Offered(project, copy)),
            Do::New { name, bpm } => self.goes(Which::New(name, bpm)),
            Do::Join => self.goes(Which::Open(None)),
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

    /// In the next frame. What went wrong before is said no longer.
    fn goes(&self, which: Which) {
        let mut now = self.now();
        (now.asked, now.problem) = (Some(Asked::Go(which)), None);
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
                    waiting: AtomicU32::new(0),
                    is_behind: AtomicBool::new(false),
                    open: Mutex::default(),
                    kits: Default::default(),
                    review: Mutex::default(),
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
        let began = Instant::now();
        let is_it = || self.visit().is_some_and(|now| Arc::ptr_eq(&now, &visit));
        while is_it() {
            match visit.journey.told().desk {
                Way::Trying if began.elapsed() > Duration::from_secs(15) => return Err(format!("{} is offline", visit.name)),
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
    fn enter(&self, visit: &Visit, which: Which, locks: &FolderLocks) -> Result<(), String> {
        let open = match which {
            Which::Offered(project, copy) => visit.journey.open(project, copy),
            Which::New(name, bpm) => visit.journey.new_song(name, bpm),
            Which::Open(expected) => visit.arrives.open().for_join(expected),
        };
        let open = open.inspect_err(|_| {
            // The song it's at is as it was.
            self.now().stays = visit.arrives.is_inside() && visit.arrives.closed().is_none();
        })?;
        if open.project.is_none() {
            return Err(format!("no song is open on {}", visit.name));
        }
        if !visit.arrives.inside.swap(true, Ordering::AcqRel) {
            self.now().before = self.engine.session_folder();
            self.engine.go_elsewhere(Arc::new(Away(Arc::clone(&visit.journey))));
            self.engine.home_is_back();
            leave_local(&self.engine, locks)?;
            self.engine.set_session_network(visit.journey.network());
            connection(&self.engine, ConnectionAction::Connect { invite: invite_there() })?;
        }
        visit.journey.hear();
        // A copy just made is among them now.
        if let Ok(projects) = visit.journey.projects() {
            *visit.projects.lock().unwrap_or_else(PoisonError::into_inner) = projects;
        }
        // Everything of it here before the window shows it.
        let until = Instant::now() + ALL_OF_IT;
        let (mut stays, mut gone) = (None, None);
        let comes = || {
            let said = visit.arrives.open();
            // Named while it's still being read there, with nothing in it yet.
            said.opening.is_some() || said.project != open.project || said.holds != size_of(&self.engine)
        };
        while comes() {
            if visit.journey.told().desk == Way::NotLetIn {
                return Err(format!("{} doesn't let this computer in any more", visit.name));
            }
            let said = visit.arrives.open();
            if visit.journey.told().desk == Way::Up && said.project.is_none() && said.opening.is_none() {
                // What was said before it opened may still be on its way.
                if gone.get_or_insert_with(Instant::now).elapsed() > GONE {
                    return Err(closed_too_soon(&visit.name));
                }
            } else {
                gone = None;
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

    /// This computer's own session again, with what's opened in it next.
    fn come_back(&self, hub: &mut Hub, places: &Places, now_ms: f64) -> Result<(), String> {
        if let Some(visit) = self.now().visit.take() {
            visit.arrives.inside.store(false, Ordering::Release);
        }
        connection(&self.engine, ConnectionAction::Disconnect)?;
        self.engine.come_home();
        self.engine.set_session_network(Arc::clone(&self.local));
        let shared = connection(&self.engine, ConnectionAction::Share)?;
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

/// Whether they're one folder, by whatever way it was come to.
fn is_same(one: &Path, other: &Path) -> bool {
    one == other
        || one
            .canonicalize()
            .is_ok_and(|one| other.canonicalize().is_ok_and(|other| one == other))
}

const LOOKS: Duration = Duration::from_millis(50);
/// The longest a Session without a window takes to end for one that has: as
/// long as a drive may be busy with its last changes.
const LETS_GO_WITHIN: Duration = Duration::from_secs(40);
/// How often it asks for its turn to answer, while another Session does.
const ASKS_AGAIN: Duration = Duration::from_secs(1);
/// How long one that was started for somebody waits for it: nobody could
/// come in to it.
const ITS_TURN: Duration = Duration::from_secs(15);
/// The account doesn't wait longer: its devices are known here all the same.
const ACCOUNT_WAITS: Duration = Duration::from_secs(3);
/// The longest a song is waited for as it comes from the other computer.
const ALL_OF_IT: Duration = Duration::from_secs(120);
/// And once that computer says no song is open any more.
const GONE: Duration = Duration::from_secs(2);
/// And as the one open here doesn't make room for it.
const STAYS: Duration = Duration::from_secs(10);
/// How often the line's numbers go to telemetry.
const TELLS: Duration = Duration::from_secs(10);

fn closed_too_soon(computer: &str) -> String {
    format!("the song was closed on {computer} before all of it was here: open it again")
}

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
            listening: self.arrives.engine.listening().filter(|_| self.arrives.is_inside()),
            waiting: self.arrives.waiting.load(Ordering::Relaxed),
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

fn connection(engine: &Engine, action: ConnectionAction) -> Result<Option<serde_json::Value>, String> {
    engine
        .run(actions::Request {
            by: Author::LOCAL,
            action: action.into(),
        })
        .map_err(|why| why.to_string())
}

/// Stop advertising the old relay only once the local session has ended.
/// The next local open takes the folder again on the new relay.
pub(crate) fn leave_local(engine: &Engine, locks: &FolderLocks) -> Result<(), String> {
    connection(engine, ConnectionAction::Disconnect)?;
    locks.let_go();
    Ok(())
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
    #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
    if let Some(inbox) = &machines.inbox {
        inbox.apply(&machines.engine);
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
        // One without a window that nobody is at any more plays into an
        // empty room, until it stops or they're back.
        let alone = machines.now().alone.is_some();
        let quiet = machines.remote.is_heard_elsewhere() && machines.remote.status().quiet_here;
        machines.engine.quiet_here(quiet || alone);
        if machines.here.offered_at_another(rate_of(&machines.engine)) {
            let offering = Arc::clone(machines);
            apart(move || offering.offer());
        }
        machines.tell();
    }
    // Never got there, or not all of it: this computer's song again.
    let failed = matches!(opened, Some(Err(_))) && !std::mem::take(&mut machines.now().stays) && machines.is_away();
    let asked = machines.now().asked.take().or(failed.then_some(Asked::Back));
    match asked {
        None => Ok(false),
        Some(Asked::Go(which)) => go(machines, hub, places.locks.clone(), which, now_ms).map(|()| true),
        Some(Asked::Back) => back(machines, hub, places, now_ms).map(|()| true),
    }
}

fn go(machines: &Arc<Machines>, hub: &mut Hub, locks: FolderLocks, which: Which, now_ms: f64) -> Result<(), String> {
    let visit = machines.visit().ok_or("choose a computer first")?;
    if machines.engine.recording() {
        return Err("stop recording first".into());
    }
    let name = match &which {
        Which::Open(_) => visit.arrives.open().project.map(|(_, name)| name),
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
            let entered = entering.enter(&there, which, &locks);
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

#[cfg(not(any(target_arch = "wasm32", target_os = "ios", test)))]
pub(crate) fn review_identity() -> Option<String> {
    let account = machines()?.remote.status().account?;
    if !account.signed_in || account.lapsed {
        return None;
    }
    account.address
}
