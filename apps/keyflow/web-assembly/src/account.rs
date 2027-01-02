//! The account's songs in a window whose charts are this device's: signing
//! in and out, its songs on Drive listed beside the charts here, and a chart
//! moved to it when that is asked for.
//!
//! - A chart here is kept at a whole path; an account's song at its place on
//!   Drive, `Studio/Songs/<Title>/<Title>.session` ([`is_theirs`]). Which it
//!   is says who reads it, who keeps it and whose marks go over it.
//! - Reading, writing, merging and what waits for a connection are the web
//!   app's own (this crate's library, unwritten and marks).
//! - A new chart is this device's, signed in or not.
//! - Signing out sends what isn't on Drive yet first. What can't be sent is
//!   said, and the person stays signed in, or has it kept as charts of this
//!   device; then nothing of the account is left here.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;

use crate::library::{self, Keeper, Unsaved};
use crate::made_here;
use crate::rooms::Rooms;
use crate::sets::{Reads, Whose, use_whose};
use crate::unwritten::Unwritten;
use annotations::Annotations;
use dioxus::prelude::*;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId, SignIn};
use futures_util::FutureExt as _;
use kept_drive_access::Kept;
use keyflow_drive::{Account, Listed, Waiting};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::live::Live;
use keyflow_pages::made_here::MadeHere;
use keyflow_pages::naming::filed;
use keyflow_pages::setlists::Setlists;
use keyflow_pages::sharing::Sharing;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::{Banner, MarksKept, Offer, Reader, Reading, Shelf};
use launcher_model::editing::{self, Playing};
use project::{Project as _, ProjectState};

/// The folder, beside a chart of this device, one moved to the account is
/// put aside in: Home lists nothing in it.
pub const ASIDE: &str = "Moved to your account";
/// How often the account's songs are listed again: while Drive is there, and while it isn't.
const LIST_AGAIN_MS: u32 = 5 * 60_000;
const REACH_AGAIN_MS: u32 = 20_000;
/// Songs in a row that can't be read, after which Drive isn't asked for more of them.
const MISSES: usize = 3;
/// How long signing out waits for a write under way, in steps.
const WRITING_STEP_MS: u32 = 100;
const WRITING_STEPS: usize = 200;

/// Whether `from` is a song of the account, by where it's kept.
pub fn is_theirs(from: &str) -> bool {
    from.starts_with("Studio/") && !Path::new(from).is_absolute()
}

/// A device that keeps its things in memory, for the tests of an app over this.
pub type InMemory = kept_drive_access::memory::Memory;

/// Something answered later.
pub type Later<T> = Pin<Box<dyn Future<Output = T>>>;

/// The device's own part in signing in and out.
pub trait Signs {
    /// Whether a sign-in is kept here.
    fn signed_in(&self) -> bool;
    /// The person asked to sign in with `issuer`, and that kept. Why not, else.
    fn sign_in(&self, issuer: Option<SignIn>) -> Later<Result<(), String>>;
    /// It's forgotten, with what Drive's client keeps.
    fn sign_out(&self);
    /// It ran out: what Drive's client keeps is forgotten, being its person's.
    fn ran_out(&self);
}

/// What the account is reached by, and where its things are kept here.
pub struct Place<D, S> {
    pub signs: Rc<dyn Signs>,
    /// Drive, for whoever is signed in now.
    pub drive: fn() -> D,
    /// The rooms `who`'s songs are shared in, over that Drive; none: they aren't.
    pub rooms: fn(&D, &OrgId, &str, &Account<Kept<D, S>>) -> Option<Rooms>,
    /// What shares `who`'s charts by link, over that Drive; none: nothing does.
    pub sharing: fn(&D, &OrgId, &str) -> Option<Sharing>,
    /// `orgs` let go of on it, before they're forgotten here.
    pub leave: fn(&D, &[OrgId]),
    /// What was read of Drive, for when it can't be reached.
    pub kept: S,
    /// Changes not on Drive yet. Never cleared whole: another window's, and
    /// what doesn't read back, are among them.
    pub unsent: S,
    /// The person's marks over the account's songs.
    pub marks: S,
    /// Where this device's charts are, for what can't be sent.
    pub charts: Option<PathBuf>,
    /// A chart of this device read; none: it doesn't read.
    pub entry: fn(&Path) -> Option<Entry>,
    /// Resolves once every write to this device's charts has ended: why the
    /// file of this one hasn't all that was changed in it, if it hasn't.
    pub settled: fn(&Path) -> Later<Result<(), String>>,
    /// The pages of the account's setlists: nobody's until someone signs in.
    pub sets: AccountSets,
}

/// The account's setlists in the window, and whether its page shows them.
#[derive(Clone)]
pub struct AccountSets {
    whose: Whose,
    shown: Signal<bool>,
}

/// The pages the account's setlists have in this window, whoever signs in to
/// it. `looked`: the setlists' page is up; `said` tells what couldn't be done.
pub fn use_account_sets(looked: ReadSignal<bool>, said: Callback<String>) -> AccountSets {
    let shown = use_signal(|| false);
    let today = use_hook(crate::sets::today);
    let seen = use_memo(move || looked() && shown());
    AccountSets {
        whose: use_whose(|| None, None, seen.into(), today, said),
        shown,
    }
}

/// The account, open in this window.
struct Open<D, S> {
    drive: D,
    kept: Kept<D, S>,
    account: Account<Kept<D, S>>,
    org: OrgId,
    who: String,
    unsaved: Unsaved,
    unwritten: Unwritten<S>,
    keeper: Rc<Keeper<Kept<D, S>, S>>,
    marks: MarksKept,
    rooms: Option<Rooms>,
    sets: Reads,
    /// The sign-in it was last opened with.
    sign_in: RefCell<Option<String>>,
}

/// The window's account: nobody's until someone signs in.
pub struct Theirs<D, S> {
    place: Place<D, S>,
    keyflow: Keyflow,
    /// How this device's own charts keep marks, and are read when only listed
    /// (a setlist's projects are).
    own_marks: Option<MarksKept>,
    own_read: Option<Reader>,
    open: RefCell<Option<Rc<Open<D, S>>>>,
    /// The one open when its sign-in ran out: taken up again, with what waits
    /// in it, when the same person signs in.
    ended: RefCell<Option<Rc<Open<D, S>>>>,
    /// The songs changed since the account was opened.
    changed: RefCell<BTreeSet<String>>,
    /// Which opening this is: work an earlier one began stops.
    turn: Cell<u64>,
}

/// A song's change that isn't on Drive.
struct Unsent {
    from: String,
    title: String,
    what: What,
}

enum What {
    Song(Box<ProjectState>),
    /// Text the song hasn't taken: it doesn't read as a chart yet.
    Text(String),
}

/// Signing out when something can't be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsendable {
    /// The person is asked, and stays signed in.
    Ask,
    /// Kept as charts of this device.
    KeepHere,
}

fn titles(titles: &[String]) -> String {
    match titles {
        [one] => format!("“{one}”"),
        [one, two] => format!("“{one}” and “{two}”"),
        [one, two, rest @ ..] => format!("“{one}”, “{two}” and {} more", rest.len()),
        [] => String::new(),
    }
}

/// The songs marked here whose marks may not be on Drive.
fn marked_key(who: &str) -> String {
    format!("marked/{who}")
}

async fn marked<S: Device>(device: &S, who: &str) -> Vec<String> {
    let list = device.get(&marked_key(who)).await;
    list.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
}

async fn set_marked<S: Device>(device: &S, who: &str, songs: &[String]) {
    match serde_json::to_vec(songs) {
        Ok(json) if !songs.is_empty() => {
            device.put(&marked_key(who), json).await;
        }
        _ => device.remove(&marked_key(who)).await,
    }
}

impl<D: DriveAccess + Clone + 'static, S: Device + Clone + 'static> Theirs<D, S> {
    /// The account of `keyflow`'s window, opened if someone is signed in here.
    pub fn new(place: Place<D, S>, keyflow: Keyflow) -> Rc<Theirs<D, S>> {
        let supply = keyflow.supply.peek().clone();
        let own_marks = supply.as_ref().and_then(|supply| supply.marks.clone());
        let theirs = Rc::new(Theirs {
            place,
            keyflow,
            own_marks,
            own_read: supply.and_then(|supply| supply.read.or_else(|| supply.sets?.read)),
            open: RefCell::default(),
            ended: RefCell::default(),
            changed: RefCell::default(),
            turn: Cell::default(),
        });
        if theirs.place.signs.signed_in() {
            theirs.run(|theirs| theirs.open());
        } else {
            theirs.nobody(None);
            let kept = theirs.place.kept.clone();
            dioxus::core::spawn_forever(async move { kept.clear().await });
        }
        theirs
    }

    /// `work` done in the window's own time.
    pub fn run<F: Future<Output = ()> + 'static>(self: &Rc<Self>, work: impl FnOnce(Rc<Self>) -> F) {
        dioxus::core::spawn_forever(work(self.clone()));
    }

    fn offer<F: Future<Output = ()> + 'static>(self: &Rc<Self>, label: &str, work: impl Fn(Rc<Self>) -> F + 'static) -> Offer {
        // Weakly: the window's state holds the button, and this holds the window's state.
        let this = Rc::downgrade(self);
        Offer {
            label: label.to_owned(),
            press: Rc::new(move || {
                if let Some(this) = this.upgrade() {
                    this.run(&work);
                }
            }),
        }
    }

    fn out(self: &Rc<Self>) -> Offer {
        self.offer("Sign out", |this| this.sign_out(Unsendable::Ask))
    }

    /// Home's line above the charts, its button and the quieter ones.
    fn say(&self, text: impl Into<String>, offer: Option<Offer>, also: Vec<Offer>) {
        let mut supply = self.keyflow.supply;
        if let Some(supply) = &mut *supply.write() {
            supply.banner = Some(Banner { text: text.into(), offer });
            supply.also = also;
        }
    }

    /// Nobody is signed in: `why` they aren't any more, or it didn't work.
    fn nobody(self: &Rc<Self>, why: Option<&str>) {
        let how = "These charts are on this device. Sign in to have the songs of your account here too.";
        let text = why.map_or_else(|| how.to_owned(), |why| format!("{why} {how}"));
        self.say(text, Some(self.offer("Sign in", Self::sign_in)), Vec::new());
    }

    /// A new opening, or none any more: what the last began stops.
    fn begin(&self) -> u64 {
        self.turn.set(self.turn.get() + 1);
        self.turn.get()
    }

    /// Ask the person to sign in, then open what is theirs.
    pub async fn sign_in(self: Rc<Self>) {
        let turn = self.begin();
        self.say("Signing in…", None, Vec::new());
        let session = match (self.place.drive)().session().await {
            Ok(session) => session,
            Err(why) => {
                let why = match why {
                    DriveError::Unreachable { .. } => "There is no connection to sign in over.".to_owned(),
                    why => format!("Signing in didn't work: {why}."),
                };
                return self.nobody(Some(&why));
            }
        };
        let again = self.offer("Sign in again", Self::sign_in);
        self.say(
            "Finish signing in on the page that opens, then come back here.",
            Some(again),
            Vec::new(),
        );
        match self.place.signs.sign_in(session.sign_in).await {
            Ok(()) => self.open().await,
            // Asked again meanwhile: that one says how it went.
            Err(why) if self.turn.get() == turn => self.nobody(Some(&format!("You aren't signed in: {why}."))),
            Err(_) => {}
        }
    }

    /// The songs of whoever is signed in, listed beside the charts here.
    pub async fn open(self: Rc<Self>) {
        let turn = self.begin();
        let still = || self.turn.get() == turn;
        self.say("Opening your account's songs…", None, vec![self.out()]);
        let drive = (self.place.drive)();
        let kept = Kept::new(drive.clone(), self.place.kept.clone());
        let session = kept.session().await;
        if !still() {
            return;
        }
        let again = |label| self.offer(label, Self::open);
        let session = match session {
            Ok(session) if session.signed_in => session,
            _ if !self.place.signs.signed_in() => {
                // What's typed is the charts' first, and put away for them.
                self.behind();
                let open = self.open.borrow().clone();
                self.forget_songs();
                if let Some(open) = open {
                    // Whoever signs in next finds nothing of theirs, nor sends it.
                    (self.place.leave)(&open.drive, std::slice::from_ref(&open.org));
                    *self.ended.borrow_mut() = Some(open);
                }
                self.place.signs.ran_out();
                return self.nobody(Some(
                    "Your sign-in ran out. What you changed is kept, and is sent when you sign in again.",
                ));
            }
            // Taken for a stranger with a sign-in kept: it couldn't be renewed just now.
            Ok(_) | Err(DriveError::Unreachable { .. } | DriveError::SignedOut) => {
                self.say(
                    "Your account can't be reached, and this device has none of its songs yet.",
                    Some(again("Try again")),
                    vec![self.out()],
                );
                return self.reach_again(turn).await;
            }
            Err(why) => {
                return self.say(
                    format!("Your account can't be opened: {why}"),
                    Some(again("Try again")),
                    vec![self.out()],
                );
            }
        };
        let Some(org) = session.default.clone().or_else(|| session.orgs.first().cloned()) else {
            return self.say(
                "You're signed in, but not in an organization yet, so there are no songs to open.",
                Some(again("Try again")),
                vec![self.out()],
            );
        };
        let who = session.who.unwrap_or_default();
        // Open before: the same, with what waits in it and the places it has on this device.
        let before = self.open.borrow().clone().or_else(|| self.ended.borrow_mut().take());
        let (open, resumed) = match before {
            Some(open) if open.org == org && open.who == who => {
                // It is told of the sign-in there is now.
                let _ = open.kept.session().await;
                (open, Vec::new())
            }
            another => {
                // Someone else's: nothing of theirs stays in the window, and
                // what waits is put away under their name.
                if another.is_some() && self.open.borrow().is_some() {
                    self.behind();
                    self.forget_songs();
                }
                if let Some(another) = another {
                    (self.place.leave)(&another.drive, std::slice::from_ref(&another.org));
                }
                self.opened(drive, kept, org, who).await
            }
        };
        *open.sign_in.borrow_mut() = self.place.kept.signed_in();
        let listed = open.account.songs(|_| {}).await;
        if !still() {
            return;
        }
        *self.open.borrow_mut() = Some(open.clone());
        self.supply(&open);
        self.show(&open, listed.as_deref().unwrap_or_default(), &resumed);
        self.say_how(&open, &listed);
        self.offer_here(&open).await;
        if !still() {
            return;
        }
        open.keeper.resume();
        self.run(|this| async move {
            this.send_marks(&open).await;
        });
        self.list_again(turn, listed.ok()).await;
    }

    /// `who`'s songs in `org`, opened, and the changes to them an earlier
    /// window couldn't send, which this one will.
    async fn opened(&self, drive: D, kept: Kept<D, S>, org: OrgId, who: String) -> (Rc<Open<D, S>>, Vec<OpenChart>) {
        let account = Account::new(kept.clone(), org.clone());
        let unwritten = Unwritten::new(self.place.unsent.clone(), &org, Some(&who));
        let unsaved = Unsaved::default();
        let resumed = unwritten.resume(&account).await;
        for chart in &resumed {
            unsaved.changed(&chart.from, chart.clone());
        }
        let rooms = (self.place.rooms)(&drive, &org, &who, &account);
        let keeper = Keeper::new(account.clone(), self.keyflow, unsaved.clone(), unwritten.clone(), rooms.clone());
        let marks = self.marks(&account, &who);
        let device = self.place.unsent.clone();
        let sets = crate::sets::reads(kept.clone(), org.clone(), device.clone(), Some(&who));
        let open = Open {
            drive,
            kept,
            account,
            org,
            who,
            unsaved,
            unwritten,
            keeper,
            marks,
            rooms,
            sets,
            sign_in: RefCell::default(),
        };
        (Rc::new(open), resumed)
    }

    /// The window given the account: its songs' reader, its marks, its place on Home.
    fn supply(self: &Rc<Self>, open: &Rc<Open<D, S>>) {
        let banner = Banner {
            text: String::new(),
            offer: None,
        };
        let theirs = library::supply(&open.account, &open.unsaved, banner);
        let this = Rc::downgrade(self);
        let bring = move |entry: &Entry| {
            if let Some(this) = this.upgrade() {
                let entry = entry.clone();
                this.run(|this| this.bring(entry));
            }
        };
        let (own, account) = (self.own_marks.clone(), open.marks.clone());
        let marks = move |from: &str, mine: Annotations| match (is_theirs(from), &own) {
            (true, _) => (account.0)(from, mine),
            (false, Some(own)) => (own.0)(from, mine),
            // As a window with nowhere to keep them has it.
            (false, None) => Box::pin(async move { Ok(mine) }),
        };
        let (own_read, their_read) = (self.own_read.clone(), theirs.read);
        let read = move |entry: &Entry| match if is_theirs(&entry.from) { &their_read } else { &own_read } {
            Some(read) => (read.0)(entry),
            None => Box::pin(async { Err("nothing here can read it".to_owned()) }) as Reading,
        };
        let AccountSets { whose, shown } = &self.place.sets;
        whose.read_from(Some(open.sets.clone()));
        let mut supply = self.keyflow.supply;
        if let Some(supply) = &mut *supply.write() {
            supply.account_sets = Some(keyflow_pages::setlists::AccountSets {
                name: "Your account".to_owned(),
                sets: Setlists {
                    // The account's charts are songs of its library already.
                    add_chart: None,
                    ..whose.sets.clone()
                },
                shown: *shown,
            });
            supply.whose = Some(format!("{}/{}", open.org.0, open.who));
            supply.sharing = (self.place.sharing)(&open.drive, &open.org, &open.who);
            supply.read = Some(Reader(Rc::new(read)));
            supply.marks = Some(MarksKept(Rc::new(marks)));
            supply.shelf = Some(Shelf {
                name: "Your account".to_owned(),
                holds: is_theirs,
                bring: Rc::new(bring),
            });
        }
    }

    /// Home's list with the account's `songs`, and those only here yet.
    fn show(&self, open: &Open<D, S>, songs: &[Listed], resumed: &[OpenChart]) {
        let mut library = self.keyflow.library;
        let now = library.peek().clone();
        let (had, mut all): (Vec<Entry>, Vec<Entry>) = now.iter().cloned().partition(|entry| is_theirs(&entry.from));
        let mut theirs = library::entries(songs);
        for entry in &mut theirs {
            // Named or read here since.
            if let Some(was) = had.iter().find(|was| was.from == entry.from) {
                entry.clone_from(was);
            }
        }
        let new_here = had
            .into_iter()
            .filter(|was| open.unsaved.latest(&was.from).is_some() || self.keyflow.is_open(&was.from));
        let made_away = resumed.iter().map(|chart| Entry {
            title: chart.title.clone(),
            from: chart.from.clone(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        });
        for entry in new_here.chain(made_away) {
            if theirs.iter().all(|there| there.from != entry.from) {
                theirs.push(entry);
            }
        }
        all.extend(theirs);
        if all != now {
            library.set(all);
        }
    }

    /// Whose songs these are, or why they're as they are.
    fn say_how(self: &Rc<Self>, open: &Open<D, S>, listed: &Result<Vec<Listed>, DriveError>) {
        let again = || Some(self.offer("Try again", Self::open));
        let (text, offer) = match listed {
            Ok(_) if open.kept.away() => (
                "No connection: your account's songs as last seen here. What you change is kept, and sent when it is back.".to_owned(),
                again(),
            ),
            Ok(_) if open.who.is_empty() => (format!("Signed in to {}", open.org.0), None),
            Ok(_) => (format!("Signed in as {} · {}", open.who, open.org.0), None),
            Err(why) => (format!("Your account's songs couldn't be listed: {why}"), again()),
        };
        self.say(text, offer, vec![self.out()]);
    }

    /// Opened again by itself once Drive may be there.
    async fn reach_again(self: Rc<Self>, turn: u64) {
        web_page::sleep(REACH_AGAIN_MS).await;
        if self.turn.get() == turn {
            self.run(Self::open);
        }
    }

    /// The songs listed again now and then, for what other devices make; each
    /// kept on this device as it's listed, to open with no network.
    async fn list_again(self: Rc<Self>, turn: u64, mut songs: Option<Vec<Listed>>) {
        loop {
            let open = self.open.borrow().clone();
            let Some(open) = open.filter(|_| self.turn.get() == turn) else {
                return;
            };
            let away = songs.is_none() || open.kept.away();
            if let Some(songs) = songs.filter(|_| !away) {
                self.keep_ahead(&open, turn, songs).await;
            }
            web_page::sleep(if away { REACH_AGAIN_MS } else { LIST_AGAIN_MS }).await;
            if self.turn.get() != turn {
                return;
            }
            // Another window here signed someone else in.
            if self.place.signs.signed_in() && *open.sign_in.borrow() != self.place.kept.signed_in() {
                return self.run(Self::open);
            }
            let listed = open.account.songs(|_| {}).await;
            if self.turn.get() != turn {
                return;
            }
            // Its sign-in ran out: said, as when the app is opened.
            if !self.place.signs.signed_in() {
                return self.run(Self::open);
            }
            if let Ok(songs) = &listed {
                self.show(&open, songs, &[]);
                self.offer_here(&open).await;
            }
            if away || listed.is_err() || open.kept.away() {
                self.say_how(&open, &listed);
            }
            songs = listed.ok();
        }
    }

    /// Each of `songs` kept here at the version listed, one at a time.
    async fn keep_ahead(&self, open: &Open<D, S>, turn: u64, songs: Vec<Listed>) {
        let mut misses = 0;
        for song in songs {
            let Some(hash) = &song.hash else { continue };
            misses = if open.kept.keep(&open.org, &song.path, hash).await {
                0
            } else {
                misses + 1
            };
            // Drive has gone away: the next list's songs are tried.
            if misses == MISSES || self.turn.get() != turn {
                return;
            }
        }
    }

    /// `entry`, one of the account's songs, opened in the window: shared with
    /// whoever else has it open. None: it can't be, and is the window's alone.
    pub fn live(&self, entry: &Entry) -> Option<Live> {
        let rooms = self.open.borrow().as_ref()?.rooms.clone()?;
        rooms.live(entry)
    }

    /// The account open in the window, as it reads its files. None: nobody's is.
    pub fn account(&self) -> Option<Account<Kept<D, S>>> {
        Some(self.open.borrow().as_ref()?.account.clone())
    }

    /// `chart`, one of the account's, changed in the window: put away on this
    /// device and written to Drive.
    pub fn changed(&self, chart: OpenChart) {
        let open = self.open.borrow().clone();
        let Some(open) = open else {
            tracing::warn!("keyflow: a song of an account no longer open here changed");
            return;
        };
        self.changed.borrow_mut().insert(chart.from.clone());
        open.keeper.changed(chart);
    }

    /// The app is behind the others, and may be killed there: what's typed is
    /// the charts', and put away.
    pub fn behind(&self) {
        drop(self.keyflow.open_charts());
        self.put_away();
    }

    /// The app is going away, perhaps for good: what isn't on Drive is put
    /// away here now, for the next time it's opened.
    pub fn put_away(&self) {
        let open = self.open.borrow().clone();
        let Some(open) = open else { return };
        for from in self.changed.borrow().iter() {
            // The device answers at once: nothing here waits.
            if open.keeper.put_away(from).now_or_never() != Some(true) {
                tracing::warn!("keyflow: a change couldn't be put away as the app closed");
            }
        }
    }

    /// How the account's songs keep marks: here at once, on Drive when it's
    /// there. Which songs have some is noted until they are known to be there.
    fn marks(&self, account: &Account<Kept<D, S>>, who: &str) -> MarksKept {
        let device = self.place.marks.clone();
        let keeps = crate::marks::kept(device.clone(), Some((account.clone(), who.to_owned())));
        let who = who.to_owned();
        MarksKept(Rc::new(move |from: &str, mine: Annotations| {
            let (device, who, from, keeps) = (device.clone(), who.clone(), from.to_owned(), keeps.clone());
            Box::pin(async move {
                if mine != Annotations::default() {
                    let mut songs = marked(&device, &who).await;
                    if !songs.contains(&from) {
                        songs.push(from.clone());
                        set_marked(&device, &who, &songs).await;
                    }
                }
                (keeps.0)(&from, mine).await
            })
        }))
    }

    /// The marks made here sent to Drive; the songs whose couldn't be.
    async fn send_marks(&self, open: &Open<D, S>) -> Vec<String> {
        let device = &self.place.marks;
        let (mut left, mut sent) = (Vec::new(), Vec::new());
        for from in marked(device, &open.who).await {
            let mine = crate::marks::here(device, &open.who, &from).await;
            let is_sent = match (DocPath::new(&from), &mine) {
                (Some(song), Some(mine)) => open.account.keep_marks(&song, &open.who, mine).await.is_ok(),
                _ => true,
            };
            if is_sent && !crate::marks::has_unread(device, &open.who, &from).await {
                sent.push((from, mine));
            } else {
                left.push(from);
            }
        }
        // One marked while these were sent is still to send.
        let mut still = marked(device, &open.who).await;
        for (from, mine) in sent {
            if crate::marks::here(device, &open.who, &from).await == mine {
                still.retain(|marked| *marked != from);
            }
        }
        set_marked(device, &open.who, &still).await;
        left
    }

    /// What of the account isn't on Drive, once everything that can be has been sent.
    async fn unsent(&self, open: &Open<D, S>) -> Vec<Unsent> {
        // What's typed is the charts' first, and sent.
        drop(self.keyflow.open_charts());
        let songs: Vec<Entry> = {
            let library = self.keyflow.library.peek();
            library.iter().filter(|entry| is_theirs(&entry.from)).cloned().collect()
        };
        for _ in 0..WRITING_STEPS {
            open.keeper.flush().await;
            if !songs.iter().any(|entry| open.unsaved.writing(&entry.from)) {
                break;
            }
            web_page::sleep(WRITING_STEP_MS).await;
        }
        let charts = self.keyflow.open_charts();
        let mut unsent = Vec::new();
        for entry in &songs {
            let chart = charts.iter().find(|chart| chart.from == entry.from);
            let typed = match chart {
                Some(chart) => chart.untaken.is_some().then(|| chart.text.clone()),
                None => self.keyflow.typed_unread(&entry.from),
            };
            let song = || {
                let waiting = open.unsaved.latest(&entry.from).and_then(|chart| chart.song);
                // Another device with it open writes it, and has all that was entered here:
                // until it does, that is waiting.
                let together = open.rooms.as_ref().and_then(|rooms| rooms.of(&entry.from));
                if waiting.is_none() && together.is_some_and(|together| together.room().keeper().is_some()) {
                    return None;
                }
                // One Drive refused isn't waiting: it is only in its tab. Its document
                // has what a merge just brought in, before the page has read it.
                let in_tab = || {
                    let document = self.keyflow.live_of(&entry.from);
                    let document = document.map(|live| Box::new(live.project.latest().project));
                    document.or_else(|| chart?.song.clone())
                };
                let song = waiting.or_else(in_tab)?;
                let path = DocPath::new(&entry.from)?;
                let Waiting { was, now, base, .. } = open.account.waiting(&path, &entry.title, &song)?;
                (base.is_none() || was != now).then_some(What::Song(song))
            };
            if let Some(what) = typed.map(What::Text).or_else(song) {
                unsent.push(Unsent {
                    from: entry.from.clone(),
                    title: entry.title.clone(),
                    what,
                });
            }
        }
        unsent
    }

    /// Whether every change to the setlists is on Drive, those an earlier
    /// window left too.
    async fn sets_sent(&self, open: &Open<D, S>) -> bool {
        let sent = self.place.sets.whose.sent(WRITING_STEP_MS * 100).await;
        let key = setlist_drive::on_device::key(&open.org, Some(&open.who));
        sent && !setlist_drive::on_device::left_something(&self.place.unsent, &key).await
    }

    /// Sign out, once what was changed is on Drive (or, asked to, here).
    pub async fn sign_out(self: Rc<Self>, unsendable: Unsendable) {
        let open = self.open.borrow().clone();
        let mut unsent = Vec::new();
        let mut sets_left = false;
        if let Some(open) = &open {
            self.say("Sending what you changed…", None, Vec::new());
            // What's typed last: from its answer to the charts closing nothing
            // is waited for, so nothing can be changed in between.
            let marks_left = self.send_marks(open).await;
            sets_left = !self.sets_sent(open).await;
            unsent = self.unsent(open).await;
            let mut names: Vec<String> = unsent.iter().map(|song| song.title.clone()).collect();
            for from in &marks_left {
                let name = DocPath::new(from).map(|path| keyflow_drive::title_of(&path)).unwrap_or_default();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            if sets_left {
                names.push("your setlists".to_owned());
            }
            match unsendable {
                _ if names.is_empty() => {}
                Unsendable::Ask => {
                    let text = format!(
                        "You're still signed in: what you changed in {} couldn't be sent to your account.",
                        titles(&names)
                    );
                    return self.say(
                        text,
                        Some(self.offer("Try again", |this| this.sign_out(Unsendable::Ask))),
                        vec![
                            self.offer("Keep it on this device and sign out", |this| this.sign_out(Unsendable::KeepHere)),
                            self.offer("Stay signed in", Self::open),
                        ],
                    );
                }
                Unsendable::KeepHere => {
                    if let Err(why) = self.keep_here(&unsent) {
                        let stay = self.offer("Stay signed in", Self::open);
                        return self.say(format!("You're still signed in: {why}."), Some(stay), Vec::new());
                    }
                }
            }
        }
        self.begin();
        self.leave(open.as_deref()).await;
        if let Some(open) = &open {
            // They are charts of this device now.
            for song in &unsent {
                open.unwritten.done(&song.from).await;
            }
        }
        self.nobody(Some(match sets_left {
            false => "You're signed out.",
            // As its marks do: a set is of the account's songs, and nothing without them.
            true => "You're signed out. What you changed in your setlists waits here, and is sent when you sign in again.",
        }));
    }

    /// Each of `songs` made a chart of this device, by a name nothing there has.
    fn keep_here(&self, songs: &[Unsent]) -> Result<(), String> {
        for song in songs {
            let folder = self.place.charts.as_ref().ok_or("there is no folder here to keep charts in")?;
            let kept = keep_in(folder, song).map_err(|why| format!("{} couldn't be kept here: {why}", song.title))?;
            if let Some(entry) = (self.place.entry)(&kept) {
                let mut library = self.keyflow.library;
                library.write().insert(0, entry);
            }
        }
        Ok(())
    }

    /// The account's songs out of the window: their tabs, their rows, what's
    /// remembered of them.
    fn forget_songs(&self) {
        let keyflow = self.keyflow;
        let mut songs: BTreeSet<String> = keyflow.library.peek().iter().map(|entry| entry.from.clone()).collect();
        songs.extend(keyflow.open_charts().into_iter().map(|chart| chart.from));
        for from in songs.iter().filter(|from| is_theirs(from)) {
            keyflow.close_at(from);
        }
        if let Some(rooms) = self.open.borrow().as_ref().and_then(|open| open.rooms.as_ref()) {
            rooms.stop();
        }
        let mut library = keyflow.library;
        if library.peek().iter().any(|entry| is_theirs(&entry.from)) {
            library.write().retain(|entry| !is_theirs(&entry.from));
        }
        let mut supply = keyflow.supply;
        if let Some(supply) = &mut *supply.write() {
            supply.read.clone_from(&self.own_read);
            supply.shelf = None;
            supply.account_sets = None;
            supply.made_here = None;
            supply.whose = None;
            supply.sharing = None;
            supply.marks.clone_from(&self.own_marks);
        }
        let AccountSets { whose, mut shown } = self.place.sets.clone();
        shown.set(false);
        whose.read_from(None);
        self.changed.borrow_mut().clear();
        *self.open.borrow_mut() = None;
    }

    /// Nothing of the account left here, but marks that aren't on Drive: they
    /// wait for the same person, as anyone else's kept here do.
    async fn leave(&self, open: Option<&Open<D, S>>) {
        let songs: Vec<String> = {
            let library = self.keyflow.library.peek();
            let theirs = library.iter().filter(|entry| is_theirs(&entry.from));
            theirs.map(|entry| entry.from.clone()).collect()
        };
        for from in &songs {
            self.keyflow.forget_typed(from);
        }
        self.forget_songs();
        if let Some(open) = open {
            // What still waits is kept elsewhere by now, or was sent.
            while open.unsaved.done().is_some() {}
            open.unsaved.forget_refused();
            (self.place.leave)(&open.drive, std::slice::from_ref(&open.org));
        }
        self.place.signs.sign_out();
        self.place.kept.clear().await;
        if let Some(open) = open {
            let device = &self.place.marks;
            let left = marked(device, &open.who).await;
            for from in songs.iter().filter(|from| !left.contains(from)) {
                crate::marks::forget(device, &open.who, from).await;
            }
        }
    }

    /// `entry`, a chart of this device, made a song of the account; the one
    /// here is put aside once it's on Drive.
    pub async fn bring(self: Rc<Self>, entry: Entry) {
        let open = self.open.borrow().clone();
        let Some(open) = open else { return };
        self.say(format!("Moving “{}” to your account…", entry.title), None, vec![self.out()]);
        let said = match self.moved(&open, &entry).await {
            Ok(said) => std::iter::once(format!("“{}” is in your account now.", said.title))
                .chain(said.of_note)
                .chain(said.aside)
                .collect::<Vec<_>>()
                .join(" "),
            Err(why) => format!("“{}” is still on this device: {why}", entry.title),
        };
        if self.open.borrow().is_some() {
            self.say(said, None, vec![self.out()]);
        }
    }

    /// This device's charts offered to the account: asked, the first time
    /// someone has it here. Unanswered, they stay.
    async fn offer_here(self: &Rc<Self>, open: &Rc<Open<D, S>>) {
        let key = made_here::asked_key(&open.org, &open.who);
        let device = &self.place.unsent;
        let first = device.get(&key).await.is_none();
        let still = self.open.borrow().as_ref().is_some_and(|now| Rc::ptr_eq(now, open));
        let before = self.keyflow.supply.peek().as_ref().and_then(|supply| supply.made_here.clone());
        if !still || before.as_ref().is_some_and(|before| before.moving) {
            return;
        }
        let this = Rc::downgrade(self);
        let made = MadeHere {
            account: made_here::called(&open.org, &open.who),
            // The device's setlists are its folder's, for every Studio app here, and never leave it.
            sets: 0,
            charts: self.own_charts().len(),
            asks: before.as_ref().map_or(first, |before| before.asks),
            moving: false,
            said: before.as_ref().and_then(|before| before.said.clone()),
            seen: made_here::seen(device, &key),
            moves: match &before {
                Some(before) => before.moves.clone(),
                None => Rc::new(move || {
                    if let Some(this) = this.upgrade() {
                        this.run(Self::bring_all);
                    }
                }),
            },
        };
        let is_any = made.charts > 0 || made.said.is_some();
        made_here::show(self.keyflow, Some(made).filter(|_| is_any));
    }

    /// The charts of this device that can be songs of an account: its own
    /// files, but for a song with more than its chart and what a setlist here plays.
    fn own_charts(&self) -> Vec<Entry> {
        let played = self.played_here();
        let library = self.keyflow.library.peek();
        let own = library
            .iter()
            .filter(|entry| !entry.snippet && Path::new(&entry.from).is_absolute());
        own.filter(|entry| !played.contains(&entry.from) && goes(Path::new(&entry.from)).is_ok())
            .cloned()
            .collect()
    }

    /// Where the songs of this device's setlists are.
    fn played_here(&self) -> BTreeSet<String> {
        let sets = self.keyflow.supply.peek().as_ref().and_then(|supply| supply.sets.clone());
        let Some(sets) = sets else { return BTreeSet::new() };
        let shelf = sets.shelf.peek();
        let entries = shelf.setlists.setlists().flat_map(|set| {
            let of = |entry: &setlist::Entry| Playing {
                setlist: set.id.clone(),
                entry: entry.id,
            };
            set.entries.iter().map(of)
        });
        entries
            .filter_map(|playing| editing::open_entry(&shelf, &playing))
            .filter_map(|open| Some((sets.projects.0)(&open).ok()?.from))
            .collect()
    }

    /// Every chart of this device's own moved, the person having said so.
    pub async fn bring_all(self: Rc<Self>) {
        let open = self.open.borrow().clone();
        let before = self.keyflow.supply.peek().as_ref().and_then(|supply| supply.made_here.clone());
        let (Some(open), Some(before)) = (open, before) else { return };
        let charts = self.own_charts();
        let made = |charts: usize| MadeHere {
            charts,
            asks: false,
            ..before.clone()
        };
        made_here::show(
            self.keyflow,
            Some(MadeHere {
                moving: true,
                said: None,
                ..made(charts.len())
            }),
        );
        let (mut moved, mut of_note) = (0, Vec::new());
        for entry in &charts {
            let went = self.moved(&open, entry).await;
            // Signed out meanwhile: the rest stay.
            if !self.open.borrow().as_ref().is_some_and(|now| Rc::ptr_eq(now, &open)) {
                return;
            }
            match went {
                Ok(said) => {
                    moved += 1;
                    of_note.extend(said.of_note.iter().map(|note| format!("“{}”: {note}", said.title)));
                }
                Err(why) => of_note.push(format!("“{}” is still on this device: {why}.", entry.title)),
            }
        }
        if moved > 0 {
            of_note.push(format!("What was here is in the folder “{ASIDE}”."));
        }
        let gone = if moved > 0 { made(moved).counted() } else { String::new() };
        made_here::show(
            self.keyflow,
            Some(MadeHere {
                moving: false,
                said: Some(made_here::told(&gone, &before.account, &of_note)),
                ..made(self.own_charts().len())
            }),
        );
    }

    async fn moved(&self, open: &Open<D, S>, entry: &Entry) -> Result<Moved, String> {
        // What's typed in it is in its file first, and nobody goes on editing it there.
        let from = PathBuf::from(&entry.from);
        let charts = self.keyflow.open_charts();
        let chart = charts.iter().find(|chart| chart.from == entry.from);
        if chart.is_some_and(|chart| chart.song.is_none() && chart.text.trim().is_empty()) {
            return Err("there is nothing in it".to_owned());
        }
        for is_closed in [false, true] {
            // Open still when it can't go: what isn't in its file is only there.
            if is_closed {
                self.keyflow.close_at(&entry.from);
            }
            (self.place.settled)(&from).await?;
            if self.keyflow.typed_unread(&entry.from).is_some() {
                return Err("something typed in it doesn't read yet. Open it, mend that, and move it then".to_owned());
            }
        }
        let entry = (self.place.entry)(&from).ok_or("its file doesn't read")?;
        let goes = goes(&from)?;
        let taken = |path: &DocPath| self.keyflow.library.peek().iter().any(|entry| entry.from == path.as_str());
        let (title, path, state) = made_here::song_of(&open.account, &entry, taken)?;
        let lost = match &entry.song {
            Some(_) => Vec::new(),
            None => keyflow_drive::what_changed(&entry.text, &state, &title).lost,
        };
        let saved = open.account.write(&path, state, &mut |_, _| None).await;
        let (path, title) = match saved.map_err(|why| why.to_string())? {
            keyflow_drive::Saved::Copied { path, title } => (path, title),
            _ => (path, title),
        };
        let mut library = self.keyflow.library;
        library.write().push(Entry {
            title: title.clone(),
            from: path.as_str().to_owned(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        });
        // The person's own marks go along.
        let marks = match &self.own_marks {
            Some(own) => (own.0)(&entry.from, Annotations::default()).await,
            None => Ok(Annotations::default()),
        };
        let marks = match marks {
            Ok(marks) if marks != Annotations::default() => (open.marks.0)(path.as_str(), marks).await.map(|_| ()),
            other => other.map(|_| ()),
        };
        let mut said = Vec::new();
        if !lost.is_empty() {
            said.push(format!("Its song doesn't hold: {}.", lost.join("; ")));
        }
        if let Err(why) = marks {
            said.push(format!("Your marks on it didn't go along: {why}."));
        }
        // Opened again while it was sent, and changed: that is only in the one here.
        let is_as_sent = (self.place.settled)(&from).await.is_ok()
            && !self.keyflow.is_open(&entry.from)
            && (self.place.entry)(&from).is_some_and(|now| now.text == entry.text && now.song == entry.song);
        if !is_as_sent {
            said.push("The one here was opened or changed meanwhile, and stays here.".to_owned());
            return Ok(Moved {
                title,
                of_note: said,
                aside: None,
            });
        }
        let mut aside = None;
        match put_aside(&goes) {
            Ok(()) => {
                library.write().retain(|listed| listed.from != entry.from);
                aside = Some(format!("The one that was here is in the folder “{ASIDE}”."));
            }
            Err(why) => said.push(format!("The one here couldn't be put aside, and is still listed: {why}.")),
        }
        Ok(Moved {
            title,
            of_note: said,
            aside,
        })
    }
}

/// A chart of this device that is a song of the account now.
struct Moved {
    title: String,
    /// What isn't as one would think.
    of_note: Vec<String>,
    /// Where the one here went.
    aside: Option<String>,
}

/// What goes with the chart at `from`: itself, or its song's folder, with the marks made over it.
///
/// # Errors
///
/// It's a song with more than its chart (recordings, lights): only Session takes those along.
pub fn goes(from: &Path) -> Result<Vec<PathBuf>, String> {
    let marks = |path: &Path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".annotations.json"))
    };
    let folder = from.parent().ok_or("it is in no folder")?;
    let files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|why| why.to_string())?
        .filter_map(|file| file.ok().map(|file| file.path()))
        .collect();
    if from.extension().is_none_or(|ext| ext != "session") {
        let stem = from.file_stem().unwrap_or_default().to_string_lossy().into_owned() + ".";
        let its = |path: &&PathBuf| marks(path) && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&stem));
        return Ok(std::iter::once(from.to_owned()).chain(files.iter().filter(its).cloned()).collect());
    }
    if folder.file_name() != from.file_stem() || files.iter().any(|path| path != from && !marks(path)) {
        return Err("it is a song with more than its chart (its recordings). Move it with Session".to_owned());
    }
    Ok(vec![folder.to_owned()])
}

/// `paths`, beside each other, moved into the folder [`ASIDE`] there.
fn put_aside(paths: &[PathBuf]) -> std::io::Result<()> {
    for path in paths {
        let folder = path.parent().unwrap_or(Path::new(".")).join(ASIDE);
        std::fs::create_dir_all(&folder)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Never in the place of one put there before.
        let to = (1..)
            .map(|n| folder.join(if n == 1 { name.clone() } else { format!("{n} {name}") }))
            .find(|to| !to.exists())
            .expect("a name not taken");
        std::fs::rename(path, to)?;
    }
    Ok(())
}

/// `song` written in `folder` as a chart of this device, by a name nothing there has.
fn keep_in(folder: &Path, song: &Unsent) -> std::io::Result<PathBuf> {
    let name = filed(&song.title);
    let titles = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") });
    let (to, text) = match &song.what {
        What::Text(text) => {
            let to = titles.map(|title| folder.join(format!("{title}.kf"))).find(|to| !to.exists());
            (to.expect("a name not taken"), text.clone())
        }
        What::Song(state) => {
            let place = titles.map(|title| (folder.join(&title), title)).find(|(place, _)| !place.exists());
            let (place, title) = place.expect("a name not taken");
            std::fs::create_dir_all(&place)?;
            (place.join(format!("{title}.session")), session_text::to_text(state))
        }
    };
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&to)?;
    std::io::Write::write_all(&mut file, text.as_bytes())?;
    file.sync_all()?;
    Ok(to)
}
