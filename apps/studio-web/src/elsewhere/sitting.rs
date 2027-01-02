//! Sitting in this browser at another computer: what a person asks for done
//! over the line, and what comes given to the page's signals.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use drive_access::SignIn;
use elsewhere_view::{Account, Do, Known, Line, Pairing, Shapes, Song, There, Unsent, Way};
use home_machine::desk::{News, Offered, Open, Say};
use home_machine::effects::Question;
use launcher_model::SongSheet;
use session::{Author, DeviceId, DeviceKind, PersonId};
use sound_stream::Moment;
use studio_web_assembly::elsewhere::{Elsewhere, Heard, Listens, Signed, Visit, Way as Desk, after};
use time::SampleRate;
use timeline_view_model::source::Source as _;
use transport::TransportAction;

use super::{Keeps, SongThere};
use crate::library::SongRead;

/// The signals it sets.
#[derive(Clone, Copy)]
pub struct Signals {
    pub known: Signal<Known>,
    pub there: Signal<Option<SongThere>>,
    pub read: Signal<Option<Rc<SongRead>>>,
    pub came: Signal<u32>,
}

pub struct Sitting {
    here: Elsewhere,
    /// Where its person may sign in, and the way back; none: nowhere.
    account: Option<(SignIn, String)>,
    asked_ms: Cell<f64>,
    signals: Signals,
    now: RefCell<Now>,
    /// Songs opened, ever.
    opened: Cell<u32>,
    looked_ms: Cell<f64>,
}

#[derive(Default)]
struct Now {
    /// When the account server's page began to take this one's place. The
    /// person may come back by the browser's own button.
    signing_in: Option<f64>,
    pairing: Option<Pairing>,
    problem: Option<String>,
    at: Option<Rc<Computer>>,
    /// Being called: its key and its name.
    calls: Option<(String, String)>,
}

/// The computer looked at; left when it's dropped.
struct Computer {
    key: String,
    name: String,
    visit: Rc<Visit>,
    /// Its frames a second, once it has said.
    rate: Rc<Cell<Option<SampleRate>>>,
    now: RefCell<Seen>,
}

#[derive(Default)]
struct Seen {
    was_up: bool,
    open: Open,
    projects: Vec<Offered>,
    /// On the way here from there.
    opening: Option<String>,
    closely: bool,
    song: Option<Taken>,
    keeps: Keeps,
    /// The song that isn't open there any more, until it is here again.
    closed: Option<(u64, String)>,
}

/// The song there, taken part in.
struct Taken {
    there: SongThere,
    /// Which it is, there.
    project: Option<(u64, String)>,
    began_ms: f64,
    /// All of it has been here, once.
    whole: bool,
    /// The version its chart was read at, and when the song last changed.
    read: Option<u64>,
    changed: (u64, f64),
    /// Recordings being asked about.
    asking: Rc<Cell<usize>>,
    /// The screen is kept on for it.
    awake: bool,
    /// The version whose changes that haven't got there are written down, and
    /// when they were.
    kept: (Option<u64>, f64),
}

/// Which song there.
#[derive(Clone)]
enum Which {
    /// Join the song being shown. A list row also names the song it expects.
    Open(Option<u64>),
    /// One it offers, or a copy of it.
    Offered(u64, bool),
    New(String, Option<f64>),
}

/// A sample rate until that computer says its own.
const LIKELY: u32 = 48_000;
/// Recordings asked about at once.
const MOST_ASKED: usize = 4;
/// A chart is read again once the song has rested this long.
const RESTS_MS: f64 = 700.0;
/// A computer that's being started is waited for this long.
const STARTS_WITHIN_MS: f64 = 60_000.0;
/// It says that no song is open any more: believed after this long, for what
/// it said before it opened one may come after.
const GONE_FOR_MS: f64 = 1_500.0;
/// A song that's said to have nothing in it is believed after this long.
const EMPTY_FOR_MS: f64 = 5_000.0;
/// How often the list and the line are looked at.
const LOOKS_MS: f64 = 250.0;
/// How often the account is asked for its computers, while the page is seen.
const ASKS_MS: f64 = 60_000.0;
/// How long the way to the account server's page takes, at most.
const GOES_MS: f64 = 10_000.0;
/// The computer whose song was open when the page went away.
const SAT_AT: &str = "fts-sat-at";

/// What the song asks of its line.
struct Through(Rc<Visit>, Rc<Cell<Option<SampleRate>>>);

impl Way for Through {
    fn say(&self, say: Say) -> bool {
        self.0.say(say)
    }

    fn heard(&self) -> (Option<Moment>, u64) {
        self.0.heard()
    }

    fn rate(&self) -> SampleRate {
        self.1.get().unwrap_or(SampleRate::constant(LIKELY))
    }

    fn may(
        &self,
        session: &session::Session,
        by: session::Author,
        project: &project::ProjectState,
        edits: &[project::ProjectAction],
    ) -> Result<(), session::SessionError> {
        actions::claims::check(session, by, project, edits)
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// Which computer this tab sits at, for when it's loaded again.
fn remember(key: Option<&str>) {
    if let Some(storage) = storage() {
        let _ = match key {
            Some(key) => storage.set_item(SAT_AT, key),
            None => storage.remove_item(SAT_AT),
        };
    }
}

impl Sitting {
    pub fn here(signals: Signals, account: Option<(SignIn, String)>) -> Rc<Sitting> {
        let sitting = Rc::new(Sitting {
            here: Elsewhere::here(crate::engine::engine_base()),
            account,
            // At the first look.
            asked_ms: Cell::new(-ASKS_MS),
            signals,
            now: RefCell::default(),
            opened: Cell::new(0),
            looked_ms: Cell::new(0.0),
        });
        sitting.tell();
        // Loaded again in the middle of it (a phone does, for its memory). At
        // another address something else was asked for.
        let at_it = crate::opening::Opening::from_page().setlist.as_deref().is_some_and(super::is);
        if let Some(key) = storage().filter(|_| at_it).and_then(|storage| storage.get_item(SAT_AT).ok()?) {
            let again = Rc::clone(&sitting);
            spawn_forever(async move {
                if again.look(&key, None).await.is_ok() {
                    let done = again.enter(Which::Open(None)).await;
                    if done.is_err() {
                        // Not at every load: its songs are listed.
                        remember(None);
                    }
                    again.say(done);
                }
            });
        }
        sitting
    }

    fn at(&self) -> Option<Rc<Computer>> {
        self.now.borrow().at.clone()
    }

    fn say(&self, done: Result<(), String>) {
        self.now.borrow_mut().problem = done.err();
        self.tell();
    }

    pub fn act(self: &Rc<Self>, asked: Do) {
        let sitting = Rc::clone(self);
        match asked {
            Do::SignIn => {
                let Some((server, callback)) = &self.account else { return };
                self.now.borrow_mut().signing_in = Some(crate::show::now_ms());
                self.tell();
                studio_web_assembly::sign_in::begin_once(server, callback, &crate::browser::home());
            }
            Do::Confirm => {
                let Some((server, _)) = &self.account else { return };
                crate::browser::open_beside(&format!("{}/account/profile", server.issuer.trim_end_matches('/')));
            }
            Do::SignOut => {
                let Some((server, _)) = &self.account else { return };
                if self.here.signed().signed_in {
                    self.leave_if(|_| true);
                }
                self.here.sign_out(server);
                self.say(Ok(()));
            }
            Do::Pair { code } => {
                self.now.borrow_mut().pairing = Some(Pairing::Trying);
                self.tell();
                spawn_forever(async move {
                    match sitting.here.pair(&code).await {
                        // It was paired for its songs: they're listed.
                        Ok((key, name)) => {
                            sitting.now.borrow_mut().pairing = Some(Pairing::Paired(name));
                            sitting.act(Do::Look { key });
                        }
                        Err(why) => sitting.now.borrow_mut().pairing = Some(Pairing::Failed(why)),
                    }
                    sitting.tell();
                });
            }
            Do::Forget { key } => {
                let on_account = self.here.known().iter().any(|one| one.key == key && one.by_account.is_some());
                let Some((server, _)) = self.account.clone().filter(|_| on_account) else {
                    self.leave_if(|at| at.key == key);
                    return self.say(self.here.forget(&key));
                };
                spawn_forever(async move {
                    let done = sitting.here.remove(&server, &key).await;
                    if done.is_ok() {
                        sitting.leave_if(|at| at.key == key);
                    }
                    sitting.say(done);
                });
            }
            Do::Look { key } => {
                if self.now.borrow().calls.as_ref().is_some_and(|(called, _)| *called == key) {
                    return;
                }
                // Pressed again: closed, unless its song is open here.
                let shut = self.at().filter(|at| at.key == key && at.now.borrow().song.is_none());
                if shut.is_some_and(|at| !at.now.borrow().projects.is_empty()) {
                    self.leave_if(|_| true);
                    return self.say(Ok(()));
                }
                spawn_forever(async move {
                    let looked = sitting.look(&key, None).await;
                    sitting.say(looked);
                });
            }
            Do::Open { project, copy } => self.go(Which::Offered(project, copy)),
            Do::New { name, bpm } => self.go(Which::New(name, bpm)),
            Do::Join => self.go(Which::Open(None)),
            Do::Back => {
                self.leave_if(|_| true);
                self.say(Ok(()));
            }
            Do::Listen { closely } => {
                if let Some(at) = self.at() {
                    at.now.borrow_mut().closely = closely;
                    at.visit.listen(if closely { Listens::Closely } else { Listens::Mixing });
                }
                self.tell();
            }
            Do::Undisturbed { on } => {
                if let Some(at) = self.at()
                    && let Some(taken) = &at.now.borrow().song
                {
                    taken.there.song.borrow().listens(Some(on));
                }
            }
        }
    }

    fn leave_if(&self, leaves: impl Fn(&Computer) -> bool) {
        if !self.at().is_some_and(|at| leaves(&at)) {
            return;
        }
        self.now.borrow_mut().at = None;
        remember(None);
        let Signals { mut there, mut read, .. } = self.signals;
        there.set(None);
        read.set(None);
    }

    /// Call the computer `key`, and ask what it has once it answers.
    async fn look(&self, key: &str, pressed: Option<Visit>) -> Result<(), String> {
        let at = match self.at().filter(|at| at.key == key) {
            Some(at) => at,
            None => {
                let machine = self.here.known().into_iter().find(|machine| machine.key == key);
                let name = machine.ok_or("this browser isn't paired with that computer")?.name;
                self.now.borrow_mut().calls = Some((key.into(), name.clone()));
                self.tell();
                let visit = match pressed {
                    Some(visit) => Ok(visit),
                    None => self.here.visit(key).await,
                };
                self.now.borrow_mut().calls = None;
                let visit = Rc::new(visit?);
                self.leave_if(|_| true);
                let at = Rc::new(Computer {
                    key: key.into(),
                    name,
                    visit,
                    rate: Rc::default(),
                    now: RefCell::default(),
                });
                self.now.borrow_mut().at = Some(Rc::clone(&at));
                self.tell();
                at
            }
        };
        let until = crate::show::now_ms() + 15_000.0;
        while self.at().is_some_and(|now| Rc::ptr_eq(&now, &at)) {
            if crate::show::now_ms() > until {
                return Err(format!("{} is offline", at.name));
            }
            match at.visit.way() {
                Desk::Trying => after(Duration::from_millis(50)).await,
                Desk::NotLetIn => return Err(format!("{} doesn't let this browser in: pair them again there", at.name)),
                Desk::Up => {
                    let projects = at.visit.projects().await?;
                    at.now.borrow_mut().projects = projects;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// In the press itself: the loudspeaker opens now or never.
    fn go(self: &Rc<Self>, which: Which) {
        if let Some(at) = self.at() {
            let rate = at.rate.get().map_or(LIKELY, |rate| rate.hz());
            at.visit.pressed(rate);
        }
        let sitting = Rc::clone(self);
        spawn_forever(async move {
            let entered = sitting.enter(which).await;
            sitting.say(entered);
        });
    }

    /// Go to a song there.
    async fn enter(&self, which: Which) -> Result<(), String> {
        let at = self.at().ok_or("choose a computer first")?;
        let named = {
            let now = at.now.borrow();
            let named = |id: u64| {
                now.projects
                    .iter()
                    .find(|project| project.id == id)
                    .map(|project| project.name.clone())
            };
            match &which {
                Which::Open(_) => now.open.project.clone().map(|(_, name)| name),
                Which::Offered(id, _) => named(*id),
                Which::New(name, _) => Some(if name.is_empty() { "a new song".to_owned() } else { name.clone() }),
            }
        };
        // What went wrong before is no word on this.
        self.now.borrow_mut().problem = None;
        // Come back to, before that computer has said which it is.
        at.now.borrow_mut().opening = Some(named.unwrap_or_else(|| "the song there".to_owned()));
        self.tell();
        let entered = self.entered(&at, which).await;
        at.now.borrow_mut().opening = None;
        if entered.is_err() && !at.now.borrow().song.as_ref().is_some_and(|song| song.whole) {
            at.now.borrow_mut().song = None;
        }
        entered
    }

    async fn entered(&self, at: &Rc<Computer>, which: Which) -> Result<(), String> {
        // One opened where none was is where it was left there.
        let before = at.now.borrow().open.project.clone();
        let asked = !matches!(which, Which::Open(_));
        let is_new = matches!(which, Which::New(..));
        let open = match which {
            Which::Offered(project, copy) => opened_there(at, project, copy).await?,
            Which::New(name, bpm) => at.visit.new_song(name, bpm).await?,
            // What it has open is among the first things it says.
            Which::Open(expected) => {
                let until = crate::show::now_ms() + 5_000.0;
                // Not waited for once it has said that none is.
                let may_come = || {
                    let now = at.now.borrow();
                    let told = now.was_up && now.keeps == Keeps::Up && now.open.opening.is_none();
                    now.open.project.is_none() && !told
                };
                while may_come() && crate::show::now_ms() < until {
                    after(Duration::from_millis(50)).await;
                }
                at.now.borrow().open.clone().for_join(expected)?
            }
        };
        if open.project.is_none() {
            return Err(format!("no song is open on {}", at.name));
        }
        self.take_part(at, &open);
        if is_new && let Some(song) = &mut at.now.borrow_mut().song {
            // There's nothing in it to wait for.
            song.began_ms -= EMPTY_FOR_MS;
        }
        remember(Some(&at.key));
        let mut gone_since = None;
        let whole = || at.now.borrow().song.as_ref().is_none_or(|song| song.whole);
        let until = crate::show::now_ms() + 180_000.0;
        while !whole() {
            if at.visit.way() == Desk::NotLetIn {
                return Err(format!("{} doesn't let this browser in any more", at.name));
            }
            if crate::show::now_ms() > until {
                return Err(format!("the song didn't come from {}: the line may be too slow just now", at.name));
            }
            let is_gone = {
                let now = at.now.borrow();
                now.keeps == Keeps::Not && now.open.opening.is_none()
            };
            if !is_gone {
                gone_since = None;
            } else if crate::show::now_ms() - *gone_since.get_or_insert_with(crate::show::now_ms) > GONE_FOR_MS {
                return Err(format!(
                    "the song was closed on {} before all of it was here: open it again",
                    at.name
                ));
            }
            after(Duration::from_millis(50)).await;
        }
        // Only now: taking in a long song holds the page up for seconds, and
        // the sound would begin that far behind.
        after(Duration::from_millis(100)).await;
        if asked && before.is_some() && open.project != before {
            self.rewind(at);
        }
        at.visit.hear();
        // A copy just made is among them now.
        if let Ok(projects) = at.visit.projects().await {
            at.now.borrow_mut().projects = projects;
        }
        Ok(())
    }

    /// That computer's transport stays where it was in the song before.
    fn rewind(&self, at: &Computer) {
        let now = at.now.borrow();
        let Some(taken) = &now.song else { return };
        let mut song = taken.there.song.borrow_mut();
        for action in [TransportAction::Stop, TransportAction::Seek { seconds: 0.0 }] {
            // Refused, it's away: the line says so.
            let _ = song.execute(action.into(), crate::show::now_ms());
        }
    }

    /// An empty copy of what's open there, to be filled from its session.
    fn take_part(&self, at: &Computer, open: &Open) {
        let mut now = at.now.borrow_mut();
        let stays = now.keeps != Keeps::Not && now.song.as_ref().is_some_and(|song| song.project == open.project);
        now.keeps = Keeps::Up;
        if stays {
            return;
        }
        let me = self.here.number().unwrap_or_default();
        self.opened.set(self.opened.get() + 1);
        let author = Author {
            person: PersonId(me),
            // Each copy counts its own changes from nothing.
            device: DeviceId(me ^ u64::from(self.opened.get()) ^ (js_sys::Date::now() as u64).rotate_left(20)),
        };
        let device = if crate::browser::touched() {
            DeviceKind::Phone
        } else {
            DeviceKind::Browser
        };
        let way = Rc::new(Through(Rc::clone(&at.visit), Rc::clone(&at.rate)));
        let replies = sound_layers_view::Replies::default();
        let send = way.clone();
        let kit = replies.host(move |say| send.say(say));
        let song = Song::new(
            (author, self.here.name(), device),
            studio_web_assembly::copy(author.peer()),
            at.visit.carrier(author.peer()),
            way,
            crate::show::now_ms(),
        );
        now.song = Some(Taken {
            there: SongThere {
                kit,
                replies,
                song: Rc::new(RefCell::new(song)),
                shapes: Arc::new(Shapes::default()),
                opened: self.opened.get(),
            },
            project: open.project.clone(),
            began_ms: crate::show::now_ms(),
            whole: false,
            read: None,
            changed: (0, 0.0),
            asking: Rc::default(),
            awake: false,
            kept: (None, 0.0),
        });
    }

    pub fn tick(&self, now_ms: f64) {
        if let Some((server, _)) = self.account.clone().filter(|_| now_ms - self.asked_ms.get() >= ASKS_MS) {
            self.asked_ms.set(now_ms);
            let here = self.here.clone();
            spawn_forever(async move { here.ask_again(&server).await });
        }
        if let Some(at) = self.at() {
            // Taken off the account, or this browser was: no line is left to it.
            if !self.here.known().iter().any(|one| one.key == at.key) {
                self.leave_if(|_| true);
                return self.tell();
            }
            if self.here.is_elsewhere() {
                self.leave_if(|_| true);
                return self.say(Err("the song went on in another tab: open it here again to have it back".into()));
            }
            self.take_in(&at);
            self.begin_again(&at);
            self.keep(&at, now_ms);
            keeps_unsent(&at, now_ms);
        }
        if now_ms - self.looked_ms.get() >= LOOKS_MS {
            self.looked_ms.set(now_ms);
            self.tell();
        }
    }

    fn take_in(&self, at: &Computer) {
        for heard in at.visit.news() {
            let mut now = at.now.borrow_mut();
            match heard {
                Heard::Up => {
                    now.was_up = true;
                    now.keeps = now.keeps.line(true, crate::show::now_ms());
                    if let Some(song) = &now.song {
                        song.there.song.borrow_mut().line_is_new();
                    }
                }
                Heard::Down => {
                    now.keeps = now.keeps.line(false, crate::show::now_ms());
                    if let Some(song) = &now.song {
                        song.there.song.borrow_mut().line_is_down();
                    }
                }
                Heard::Unknown => {
                    drop(now);
                    self.say(Err(format!(
                        "this page is out of date: load it again, for {} says things it doesn't know",
                        at.name
                    )));
                }
                Heard::News(News::Open(open)) => {
                    let open = open.as_it_is();
                    let was = now.song.as_ref().and_then(|song| song.project.clone());
                    let another = now.song.is_some() && (was != open.project || now.keeps == Keeps::Not);
                    now.open = open.clone();
                    if open.project.is_some() {
                        drop(now);
                        if another {
                            self.take_part(at, &open);
                        }
                        at.now.borrow_mut().keeps = Keeps::Up;
                    } else if now.keeps != Keeps::Not {
                        now.keeps = Keeps::said(false, was.is_some());
                        drop(now);
                        if was.is_some() {
                            self.closed(at, was);
                        }
                    }
                }
                Heard::News(News::Kit { number, answer }) => {
                    if let Some(song) = &now.song {
                        song.there.replies.receive(number, answer);
                    }
                }
                Heard::News(news) => {
                    if let News::Transport { state, .. } = &news {
                        at.rate.set(Some(state.rate));
                    }
                    if let Some(song) = &now.song {
                        song.there.song.borrow_mut().hear(news);
                    }
                }
            }
        }
    }

    /// The song isn't open there any more: it stays here as it was, for
    /// whoever is at it to ask for again. What never got there is said to be
    /// gone.
    fn closed(&self, at: &Computer, was: Option<(u64, String)>) {
        let mut now = at.now.borrow_mut();
        now.closed = was;
        let mut unheard = false;
        if let Some(taken) = &mut now.song {
            unheard = taken.there.song.borrow().is_unheard();
            if let (true, Some((project, _))) = (unheard, &taken.project) {
                keep_unsent(&at.key, *project, None);
            }
            if std::mem::take(&mut taken.awake) {
                at.visit.stay_awake(false);
            }
        }
        drop(now);
        if unheard {
            self.say(Err(lost_changes(&at.name)));
        }
        self.tell();
    }

    /// That computer opened the song anew (it was started again), or doesn't
    /// take this page's copy for it: a new one is fetched. What was changed
    /// here and never got there is said to be gone, for a page has nowhere to
    /// keep it.
    fn begin_again(&self, at: &Computer) {
        let mut now = at.now.borrow_mut();
        if !now.keeps.is_up(crate::show::now_ms()) {
            return;
        }
        let unheard = match &now.song {
            Some(taken) if taken.there.song.borrow().is_over() => {
                if let Some((project, _)) = &taken.project {
                    keep_unsent(&at.key, *project, None);
                }
                taken.there.song.borrow().is_unheard()
            }
            _ => return,
        };
        now.song = None;
        let open = now.open.clone();
        drop(now);
        if unheard {
            self.say(Err(lost_changes(&at.name)));
        }
        if open.project.is_some() {
            self.take_part(at, &open);
        }
    }

    /// What was done in the song before the page was loaded again, and hadn't
    /// got there: done now, or said to be gone.
    fn take_back(&self, at: &Computer) {
        let mut now = at.now.borrow_mut();
        let Some(taken) = &mut now.song else { return };
        let Some((project, _)) = taken.project else { return };
        let Some(unsent) = kept_unsent(&at.key, project) else { return };
        let is_back = taken.there.song.borrow_mut().take_back(unsent);
        // Written again, or no more.
        taken.kept = (Some(u64::MAX), 0.0);
        drop(now);
        if !is_back {
            self.say(Err(lost_changes(&at.name)));
        }
    }

    /// The song kept up with, and shown once all of it is here.
    fn keep(&self, at: &Computer, now_ms: f64) {
        let mut now = at.now.borrow_mut();
        if !now.keeps.is_up(now_ms) {
            return;
        }
        let said = (now.open.project.clone(), now.open.holds);
        let mut still_opening = now.open.opening.is_some();
        let Some(taken) = &mut now.song else { return };
        // Opened by hand there, it's named before it's read.
        still_opening |= said.1 == (0, 0) && now_ms - taken.began_ms < EMPTY_FOR_MS;
        let (version, held, title, plays) = {
            let mut song = taken.there.song.borrow_mut();
            song.tick(now_ms);
            let title = taken.project.as_ref().map(|(_, name)| name.clone());
            (song.version(), song.holds(), title, song.shown().playing)
        };
        if taken.awake != plays {
            taken.awake = plays;
            at.visit.stay_awake(plays);
        }
        ask_what_they_look_like(&at.visit, taken);
        ask_what_effects_show(&at.visit, &taken.there.song);
        if taken.changed.0 != version {
            taken.changed = (version, now_ms);
        }
        if !taken.whole {
            // What it last said may still be of the song before, or of none.
            if still_opening || (&taken.project, held) != (&said.0, said.1) {
                return;
            }
            taken.whole = true;
            drop(now);
            // What this page did here before it was loaded again.
            self.take_back(at);
            return;
        }
        let first = taken.read.is_none();
        if first || (taken.read != Some(version) && now_ms - taken.changed.1 >= RESTS_MS) {
            taken.read = Some(version);
            let sheet = SongSheet {
                number: 1,
                of: 1,
                title: title.unwrap_or_default(),
                ..SongSheet::default()
            };
            let project = taken.there.song.borrow().project().clone();
            let there = taken.there.clone();
            now.closed = None;
            drop(now);
            let mut read = self.signals.read;
            read.set(Some(Rc::new(launcher_home::read_project(sheet, project))));
            if first {
                self.tell();
                let (mut shows, mut came) = (self.signals.there, self.signals.came);
                shows.set(Some(there));
                came += 1;
            }
        }
    }

    /// Who a comment is by here: the person whose account this browser is
    /// on, the same on each of their devices, or the browser itself; none
    /// before it's known at all.
    fn writer(&self) -> Option<comment::Writer> {
        if let Some((account, name)) = self.here.signed().me {
            let person = account::person_of(&account);
            return Some(comment::Writer::person(person.0, &name.unwrap_or_else(|| self.here.name())));
        }
        let number = self.here.number()?;
        Some(comment::Writer::signed_out(&number.to_string(), &self.here.name()))
    }

    /// The signals set to how things are.
    fn tell(&self) {
        let now = self.now.borrow();
        let signing_in = now.signing_in.is_some_and(|since| crate::show::now_ms() - since < GOES_MS);
        let next = Known {
            account: self.account.as_ref().map(|_| shown(self.here.signed(), signing_in)),
            me: self.writer(),
            computers: self.here.known(),
            pairing: now.pairing.clone(),
            problem: now.problem.clone(),
            there: match &now.calls {
                Some((key, name)) if now.at.is_none() => Some(There::called(key.clone(), name.clone())),
                _ => now.at.as_ref().map(|at| at.shown()),
            },
        };
        let mut known = self.signals.known;
        drop(now);
        if *known.peek() != next {
            known.set(next);
        }
    }
}

/// The account as the list of computers shows it.
fn shown(signed: Signed, signing_in: bool) -> Account {
    let says = match (&signed.problem, signed.signed_in) {
        _ if signing_in => String::new(),
        (Some(why), true) => format!("{} Your computers go on as they were.", elsewhere_view::sentence(why)),
        (Some(why), false) => elsewhere_view::sentence(why),
        (None, true) => "When you sign out, this browser forgets your computers.".into(),
        (None, false) => String::new(),
    };
    Account {
        signed_in: signed.signed_in.then(|| signed.address.unwrap_or_else(|| "Signed in".into())),
        signing_in,
        unconfirmed: signed.unconfirmed,
        says,
    }
}

/// The recordings drawn asked about, a few at a time: roughly, for that's all
/// a page has room for in a long song.
fn ask_what_they_look_like(visit: &Rc<Visit>, song: &Taken) {
    while song.asking.get() < MOST_ASKED
        && let Some(media) = song.there.shapes.next()
    {
        song.asking.set(song.asking.get() + 1);
        let (visit, shapes, asking) = (Rc::clone(visit), Arc::clone(&song.there.shapes), Rc::clone(&song.asking));
        spawn_forever(async move {
            let peaks = visit.looks_like(media.clone(), false).await;
            asking.set(asking.get() - 1);
            if peaks.is_none() {
                // It's still working them out, or away: asked again when it's next drawn.
                after(Duration::from_secs(1)).await;
            }
            shapes.shows(media, peaks);
        });
    }
}

/// The effects drawn asked about, when it's time to.
fn ask_what_effects_show(visit: &Rc<Visit>, song: &Rc<RefCell<Song>>) {
    let Some(Question { number, slots }) = song.borrow_mut().looks_into() else {
        return;
    };
    let (visit, song) = (Rc::clone(visit), Rc::clone(song));
    spawn_forever(async move {
        let reading = visit.effects_show(slots).await;
        song.borrow_mut().shows_effects(number, reading);
    });
}

/// Have `project` opened there. The line may go before it answers, for that
/// computer is being started, or this one was locked meanwhile: it's asked
/// again once the line is back and nothing is being opened there. A copy
/// isn't, for it may have been made.
async fn opened_there(at: &Computer, project: u64, copy: bool) -> Result<Open, String> {
    const LOOKS: f64 = 50.0;
    loop {
        let why = match at.visit.open(project, copy).await {
            Ok(open) => return Ok(open),
            Err(why) => why,
        };
        // That the line went is known a moment later.
        after(Duration::from_millis(300)).await;
        if copy {
            return Err(why);
        }
        // Counted in looks: a page that's locked looks at nothing.
        let (mut went, mut waited) = (false, 0.0);
        loop {
            let is_opening = || at.now.borrow().open.opening.is_some();
            match at.visit.way() {
                Desk::Trying => (went, waited) = (true, waited + LOOKS),
                Desk::Up if is_opening() => waited = 0.0,
                _ => break,
            }
            if waited > STARTS_WITHIN_MS {
                return Err(why);
            }
            after(Duration::from_millis(LOOKS as u64)).await;
        }
        let is_there = at.now.borrow().open.project.as_ref().is_some_and(|(id, _)| *id == project);
        if !went && !is_there {
            return Err(why);
        }
    }
}

/// Where what was changed here in the song `project` of the computer `key` and
/// hasn't got there is kept: the page may be loaded again, or be put away by
/// the phone, before the line is back.
fn unsent_place(key: &str, project: u64) -> Option<(web_sys::Storage, String)> {
    let storage = web_sys::window()?.local_storage().ok()??;
    Some((storage, format!("fts-unsent.{key}.{project}")))
}

/// How often that's written, at most.
const WRITES_MS: f64 = 500.0;

fn kept_unsent(key: &str, project: u64) -> Option<Unsent> {
    let (storage, place) = unsent_place(key, project)?;
    Unsent::from_text(&storage.get_item(&place).ok()??)
}

fn keep_unsent(key: &str, project: u64, unsent: Option<&str>) {
    let Some((storage, place)) = unsent_place(key, project) else {
        return;
    };
    let kept = match unsent {
        Some(unsent) => storage.set_item(&place, unsent),
        None => storage.remove_item(&place),
    };
    if kept.is_err() {
        web_sys::console::warn_1(&"this browser doesn't keep what waits for the line".into());
    }
}

/// What waits for the line, written as it changes.
fn keeps_unsent(at: &Computer, now_ms: f64) {
    let mut now = at.now.borrow_mut();
    let Some(taken) = now.song.as_mut().filter(|taken| taken.whole) else {
        return;
    };
    let Some((project, _)) = &taken.project else { return };
    let song = taken.there.song.borrow();
    let is = song.has_unsent().then(|| song.version());
    if song.is_over() || is == taken.kept.0 || now_ms - taken.kept.1 < WRITES_MS {
        return;
    }
    let unsent = song.unsent().and_then(|unsent| unsent.to_text());
    keep_unsent(&at.key, *project, unsent.as_deref());
    drop(song);
    taken.kept = (is, now_ms);
}

fn lost_changes(computer: &str) -> String {
    format!("the last changes made here didn't get into the song on {computer}: look them over and make them again")
}

impl Computer {
    fn shown(&self) -> There {
        let now = self.now.borrow();
        let sound = self.visit.told();
        let ms = |time: Option<Duration>| time.map(|time| time.as_millis() as u64);
        There {
            key: self.key.clone(),
            name: self.name.clone(),
            line: match self.visit.way() {
                Desk::Up => Line::Up,
                Desk::NotLetIn => Line::NotLetIn,
                Desk::Trying if now.was_up => Line::Dropped,
                Desk::Trying => Line::Connecting,
            },
            open_id: now.open.project.as_ref().map(|(id, _)| *id),
            open: now.open.project.clone().map(|(_, name)| name),
            opening: now.opening.clone().or_else(|| now.open.opening.clone()).or_else(|| {
                // Open again there: on its way here.
                now.closed.as_ref()?;
                now.open.project.clone().map(|(_, name)| name)
            }),
            closed: now.closed.clone(),
            projects: now.projects.clone(),
            inside: now.closed.is_some() || now.song.as_ref().is_some_and(|song| song.whole),
            closely: now.closely,
            sounds: sound.sounds,
            waits_for_a_tap: now.song.is_some() && self.visit.sounds() != Some(true),
            direct: sound.direct,
            delay_ms: ms(sound.delay),
            round_trip_ms: ms(sound.round_trip),
            breaks: sound.counts.breaks,
            rates_differ: sound.cannot.then_some((sound.rate, 0)),
            converted: None,
            listening: now.song.as_ref().and_then(|taken| taken.there.song.borrow().listening()),
            waiting: now.song.as_ref().map_or(0, |taken| taken.there.song.borrow().waiting()),
        }
    }
}

impl Sitting {
    pub fn use_library(self: &Rc<Self>) {
        use elsewhere_view::Library;
        const SAVED: &str = "fts-other-sessions";
        let store = || web_sys::window()?.local_storage().ok()?;
        let mut cache = use_signal(|| {
            store()
                .and_then(|s| s.get_item(SAVED).ok()?)
                .and_then(|s| serde_json::from_str::<Library>(&s).ok())
                .unwrap_or_default()
        });
        let known = self.signals.known;
        let mut pending = use_signal(|| None::<(String, u64)>);
        let list = use_memo(move || cache.read().list(&known.read(), pending.read().as_ref()));
        let browse = self.here.clone();
        use_future(move || {
            let browse = browse.clone();
            async move {
                loop {
                    let mut next = cache.peek().clone();
                    next.retain(&known.peek());
                    if *cache.peek() != next {
                        cache.set(next.clone());
                    }
                    for machine in browse.known() {
                        match browse.library(&machine.key).await {
                            Err(studio_web_assembly::elsewhere::AskError::Refused(_)) => next.refused(&machine.key),
                            result => next.heard(&machine.key, result.ok()),
                        }
                        next.retain(&known.peek());
                        if *cache.peek() != next {
                            cache.set(next.clone());
                        }
                    }
                    if let (Some(store), Ok(text)) = (store(), serde_json::to_string(&next)) {
                        _ = store.set_item(SAVED, &text);
                    }
                    after(Duration::from_secs(30)).await;
                }
            }
        });
        let sitting = self.clone();
        let connect = use_callback(move |(key, project, which): (String, u64, Which)| {
            if pending.peek().is_some() {
                return;
            }
            pending.set(Some((key.clone(), project)));
            let sitting = sitting.clone();
            let pressed = if let Some(at) = sitting.at().filter(|at| at.key == key) {
                at.visit.pressed(at.rate.get().map_or(LIKELY, |rate| rate.hz()));
                None
            } else {
                sitting.here.pressed(&key, LIKELY)
            };
            spawn(async move {
                let result = match sitting.look(&key, pressed).await {
                    Ok(()) if sitting.at().is_some_and(|at| at.key == key) => sitting.enter(which).await,
                    Ok(()) => Ok(()),
                    Err(why) => Err(why),
                };
                pending.set(None);
                sitting.say(result);
            });
        });
        let settings = self.clone();
        let back = self.clone();
        let there = self.signals.there;
        use_context_provider(|| launcher_view::OtherSessions {
            create_here: false,
            set: elsewhere_view::SET,
            settings: Callback::new(move |()| {
                let settings = settings.clone();
                rsx! { elsewhere_view::Computers { known, apart: crate::browser::on_home_screen(), on: move |asked| settings.act(asked) } }
            }),
            list,
            open: Callback::new(move |device: launcher_model::OnDevice| {
                let which = if device.open {
                    Which::Open(Some(device.project))
                } else {
                    Which::Offered(device.project, false)
                };
                connect.call((device.key, device.project, which));
            }),
            copy: Callback::new(move |device: launcher_model::OnDevice| {
                connect.call((device.key, device.project, Which::Offered(device.project, true)))
            }),
            new: Callback::new(move |(key, name, bpm)| connect.call((key, 0, Which::New(name, Some(bpm))))),
            leave: Callback::new(move |()| back.act(Do::Back)),
            pause: Callback::new(move |()| {
                if let Some(at) = there.peek().as_ref() {
                    _ = at.song.borrow_mut().execute(TransportAction::Stop.into(), crate::show::now_ms());
                }
            }),
        });
    }
}
