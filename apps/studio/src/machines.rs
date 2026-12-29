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
mod here;
mod shown;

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
use home_machine::desk::{News, Offered, Open, Say};
use listen_link::{Hears, Wanted};
use media::{MediaId, MediaPeaks};
use serde::Serialize;
use session::Author;
use sound_stream::{Counts, Hearing, Speaker};
use studio_assembly::{
    remote::{
        self, Remote,
        journey::{Arrives, Journey, Listens, Way},
    },
    shares::{self, Shared, Shares},
};
use studio_engine::Engine;
use telemetry::metric;

use crate::{
    hub::{Hub, Rejoin},
    launcher::Places,
    studio::Recording as _,
};

/// This Session among the person's computers.
pub(crate) struct Machines {
    remote: Remote,
    /// Links for whoever may only listen.
    shares: Shares,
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
}

/// What the windows are to do.
#[derive(Clone, Copy)]
enum Asked {
    /// A song there, or a copy of it; none, the one that's open.
    Go(Option<(u64, bool)>),
    Back,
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
    /// Go to the song it has open.
    Join,
    /// Back to this computer.
    Back,
    /// A buffer as short as the line allows, or a second and a half.
    Listen {
        closely: bool,
    },
    /// A link that lets whoever has it hear the open song, and nothing else:
    /// a day unless `hours` says otherwise.
    ShareSound {
        /// Whatever this computer plays, not the open song alone.
        #[serde(default)]
        everything: bool,
        #[serde(default)]
        label: String,
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        hours: Option<u32>,
    },
    /// That link is good no more: whoever listens by it is cut off.
    EndLink {
        number: u32,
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
    /// The links that are still good, and what's wrong with them.
    pub links: Vec<Shared>,
    pub links_problem: Option<String>,
    /// What the open song is called, when it's one a link can be for.
    pub song: Option<String>,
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
/// here if that was left on. `invite` is into its own session on `local`.
pub(crate) fn start(engine: &Arc<Engine>, local: &Arc<dyn Network>, invite: &Invite, places: launcher_home::Places, folder: PathBuf) {
    let shares = Shares::new(folder.clone());
    let remote = Remote::new(folder, crate::agent_devices::host_name());
    let machines = Arc::new(Machines {
        remote,
        shares,
        engine: Arc::clone(engine),
        local: Arc::clone(local),
        here: Arc::new(here::Here::new(Arc::clone(engine), places)),
        now: Mutex::new(Now {
            invite: Some(invite.clone()),
            ..Now::default()
        }),
    });
    let offering = Arc::clone(&machines);
    if HERE.set(machines).is_ok() {
        // Opening the line waits on the network.
        apart(move || {
            offering.offer();
            account::start(&offering);
        });
    }
}

fn apart(work: impl FnOnce() + Send + 'static) {
    if let Err(why) = std::thread::Builder::new().name("other computers".into()).spawn(work) {
        tracing::warn!(%why, "no thread for the other computers");
    }
}

/// The song open here, for the links that are for one.
struct OpenHere(Arc<Engine>);

impl shares::Stage for OpenHere {
    fn turn(&self) -> Option<u64> {
        self.0.song_turn()
    }

    fn heard(&self) -> Option<shares::SongHeard> {
        let studio_engine::SongHeard { turn, folder, from } = self.0.song_heard()?;
        Some(shares::SongHeard { turn, folder, from })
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
        self.shares.offer(shares::Offer {
            everything: self.engine.outgoing.clone(),
            song: self.engine.song_outgoing.clone(),
            rate,
            stage: Arc::new(OpenHere(Arc::clone(&self.engine))),
        });
    }

    /// Do it. What takes a while is done apart, and [`shown`](Self::shown)
    /// says how it went.
    pub(crate) fn act(self: &Arc<Self>, action: Do) {
        let machines = Arc::clone(self);
        match action {
            Do::Open { project, copy } => self.now().asked = Some(Asked::Go(Some((project, copy)))),
            Do::Join => self.now().asked = Some(Asked::Go(None)),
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
            Do::ShowCode => apart(move || machines.say(machines.remote.new_code().map(drop))),
            Do::Account { ask } => account::act(self, ask),
            Do::Forget { key } => {
                if self.visit().is_some_and(|visit| visit.key == key && !visit.arrives.is_inside()) {
                    self.now().visit = None;
                }
                // One of the account's is taken off it, which asks the server.
                apart(move || machines.say(machines.remote.forget(&key)));
            }
            Do::ShareSound {
                everything,
                label,
                password,
                hours,
            } => apart(move || {
                let hears = match machines.here.song() {
                    _ if everything => Ok(Hears::Everything),
                    Some((folder, name)) => Ok(shares::only(&folder, name)),
                    None => Err("open a song of this computer's first: the link is for that one".to_owned()),
                };
                let lasts = hours.map(|hours| Duration::from_secs(u64::from(hours) * 3_600));
                let given = hears.and_then(|hears| {
                    machines.shares.give(&Wanted {
                        label,
                        hears,
                        password,
                        lasts,
                    })
                });
                machines.say(given.map(drop));
            }),
            Do::EndLink { number } => self.say(self.shares.end(number)),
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
        let (links, links_problem) = self.shares.all();
        let song = self.here.song().map(|(_, name)| name);
        let now = self.now();
        Shown {
            home,
            links,
            links_problem,
            song,
            pairing: now.pairing.clone(),
            problem: now.problem.clone(),
            there: now.visit.as_ref().map(|visit| visit.shown(now.listens)),
        }
    }

    /// Go to the song `there`, on the opening's own thread.
    fn enter(&self, visit: &Visit, project: Option<(u64, bool)>) -> Result<(), String> {
        let open = match project {
            Some((project, copy)) => visit.journey.open(project, copy)?,
            None => visit.arrives.open(),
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
        Some(Asked::Go(project)) => go(machines, hub, project, now_ms).map(|()| true),
        Some(Asked::Back) => back(machines, hub, places, now_ms).map(|()| true),
    }
}

fn go(machines: &Arc<Machines>, hub: &mut Hub, project: Option<(u64, bool)>, now_ms: f64) -> Result<(), String> {
    let visit = machines.visit().ok_or("choose a computer first")?;
    if machines.engine.recording() {
        return Err("stop recording first".into());
    }
    let name = project.map_or_else(
        || visit.arrives.open().project.map(|(_, name)| name),
        |(id, _)| {
            let projects = visit.projects.lock().unwrap_or_else(PoisonError::into_inner);
            projects.iter().find(|project| project.id == id).map(|project| project.name.clone())
        },
    );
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
            let entered = entering.enter(&there, project);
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
