//! The account's open charts, each shared with everyone else who has it open
//! (`keyflow-live-assembly`): this person's other devices, and whoever else
//! is in the org. They meet in a document on Drive named by the song, over
//! the connection the page has to Drive already, with its sign-in.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use drive_access::{DocPath, DriveAccess, OrgId, Subscription};
use drive_carrier::DriveCarrier;
use keyflow_drive::Account;
use keyflow_live_assembly::{Person, Together};
use keyflow_pages::live::Live;
use keyflow_pages::state::Entry;
use project::{Project as _, ProjectState};
use web_drive_access::WebDrive;
pub use web_drive_access::{Heard, Met};

/// How often what arrived is taken in and what changed sent, ms: with someone
/// else there, and alone.
const TOGETHER_MS: u32 = 40;
const ALONE_MS: u32 = 250;

/// How long before the file is looked at again for a version someone here
/// began from, ms.
const LOOK_AGAIN_MS: f64 = 5_000.0;

/// How long a new version of the file is left before it's looked at, ms: one
/// written here is told of as it is written, and is no news a moment later.
const NEWS_MS: f64 = 2_000.0;

/// The newest version of a file Drive told of, by its hash.
type News = Rc<RefCell<Option<String>>>;

/// What a room asks of the account its song is kept in.
trait Files {
    /// The version of the song the page read or last wrote; none: it isn't this account's.
    fn base(&self, at: &DocPath) -> Option<ProjectState>;
    /// Whether the song is on Drive: until then its name isn't its own.
    fn is_kept(&self, at: &DocPath) -> bool;
    /// Whether `hash` is the version the page read or last wrote.
    fn is_at(&self, at: &DocPath, hash: &str) -> bool;
    /// Keeps the file's newest version on Drive in `news`, until dropped.
    fn watch(&self, at: &DocPath, news: News) -> Option<Subscription>;
    /// Read the song again, and take in what someone outside the room changed.
    fn look(&self, at: DocPath, together: Together);
}

impl<D: DriveAccess + Clone + 'static> Files for Account<D> {
    fn base(&self, at: &DocPath) -> Option<ProjectState> {
        Account::base(self, at)
    }

    fn is_kept(&self, at: &DocPath) -> bool {
        Account::is_kept(self, at)
    }

    fn is_at(&self, at: &DocPath, hash: &str) -> bool {
        Account::is_at(self, at, hash)
    }

    fn watch(&self, at: &DocPath, news: News) -> Option<Subscription> {
        Account::watch(self, at, move |hash| *news.borrow_mut() = Some(hash))
    }

    fn look(&self, at: DocPath, together: Together) {
        let account = self.clone();
        dioxus::core::spawn_forever(async move {
            let room = together.room().clone();
            let mine = room.song().state();
            let mut merged = taking_in(&together);
            if let Err(why) = account.look(&at, &mine, &|text| room.includes(text), &mut merged).await {
                tracing::debug!(%why, "keyflow: the chart's file can't be looked at now");
            }
        });
    }
}

/// Does what someone outside the room changed on the room's copy, as that is
/// by now: it was edited while the file was read.
pub fn taking_in(together: &Together) -> impl FnMut(Vec<project::ProjectAction>, &ProjectState) -> Option<ProjectState> + 'static {
    let (room, by) = (together.room().clone(), together.author().peer());
    move |_, theirs| {
        let text = session_text::to_text(theirs);
        if !room.includes(&text) {
            let (_, actions) = keyflow_drive::merge(&room.base(), &room.song().state(), &text)?;
            if !actions.is_empty() {
                room.song().execute_all(actions).ok()?;
            }
        }
        room.took_in(theirs, by);
        let now = room.song().state();
        room.writes(&now);
        Some(now)
    }
}

/// A chart opened in this page.
struct Open {
    at: Rc<RefCell<String>>,
    together: Together,
}

/// What the others are told this is.
const DEVICE: session::DeviceKind = if cfg!(target_arch = "wasm32") {
    session::DeviceKind::Browser
} else if cfg!(target_os = "ios") {
    session::DeviceKind::Phone
} else {
    session::DeviceKind::Desktop
};

/// How a page says something to the others in a document; dropped, it has left.
pub type Say = Box<dyn Fn(String)>;

/// Comes into the document named so on Drive, telling what is heard there.
type Meets = dyn Fn(&str, Box<dyn FnMut(Met)>) -> Say;

/// Where a chart's pump is: the room it is in, and when the file was last looked at.
#[derive(Default)]
pub struct Place {
    room: Option<(String, DriveCarrier, Say)>,
    looked: Option<f64>,
    news: News,
    /// When what's in `news` was first found to be none of ours.
    news_since: Option<f64>,
    watched: Option<Subscription>,
}

impl Place {
    /// Whether the file at `path` was changed outside the room a while ago,
    /// and hasn't been read since.
    fn is_behind(&mut self, files: &dyn Files, path: &DocPath, now: f64) -> bool {
        let is_news = self.news.borrow().as_ref().is_some_and(|hash| !files.is_at(path, hash));
        if !is_news {
            self.news_since = None;
            return false;
        }
        now - *self.news_since.get_or_insert(now) >= NEWS_MS
    }
}

/// What somebody who came by a link may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guest {
    pub edits: bool,
    /// Drive lets them in to the others.
    pub meets: bool,
}

/// The page's rooms.
#[derive(Clone)]
pub struct Rooms {
    meets: Rc<Meets>,
    org: OrgId,
    who: String,
    files: Rc<dyn Files>,
    /// Each chart opened, by where it's kept: one closed is still here, for
    /// what is written of it afterwards.
    open: Rc<RefCell<Vec<Open>>>,
    /// Whoever is here came by a link, not as one of the org's own.
    guest: Option<Guest>,
    /// How often they were stopped: a chart shared before then no longer is.
    stops: Rc<Cell<u64>>,
}

impl PartialEq for Rooms {
    fn eq(&self, other: &Rooms) -> bool {
        Rc::ptr_eq(&self.open, &other.open)
    }
}

impl Rooms {
    /// `account`'s songs, met over `drive` as `who`.
    pub fn new<D: DriveAccess + Clone + 'static>(drive: WebDrive, org: OrgId, who: &str, account: Account<D>) -> Rooms {
        let meets = move |doc: &str, met: Box<dyn FnMut(Met)>| -> Say {
            let crowd = drive.meet(doc, met);
            Box::new(move |said| crowd.say(said))
        };
        Rooms::met(Rc::new(meets), org, who, account)
    }

    /// As [`Rooms::new`], over whatever `meets`.
    pub fn met<D: DriveAccess + Clone + 'static>(meets: Rc<Meets>, org: OrgId, who: &str, account: Account<D>) -> Rooms {
        Rooms {
            meets,
            org,
            who: who.to_owned(),
            files: Rc::new(account),
            open: Rc::default(),
            guest: None,
            stops: Rc::default(),
        }
    }

    /// These rooms, for somebody who came by a link: they write no file, and
    /// change a chart only while somebody who does is there.
    #[must_use]
    pub fn for_guest(self, guest: Guest) -> Rooms {
        Rooms {
            guest: Some(guest),
            ..self
        }
    }

    /// Whether whoever is here came by a link.
    #[must_use]
    pub fn is_guests(&self) -> bool {
        self.guest.is_some()
    }

    /// Why `together` can't be changed by whoever is here, when it can't.
    pub(crate) fn bars(&self, together: &Together) -> Arc<keyflow_pages::live::Bars> {
        let Some(guest) = self.guest else { return Arc::new(|| None) };
        let room = together.room().clone();
        Arc::new(move || {
            let why = match guest {
                Guest { meets: false, .. } => crate::guest::NOT_LIVE,
                Guest { edits: false, .. } => "You were sent this chart to look at: ask for an edit link to change it",
                _ if room.keeper().is_some() => return None,
                _ => "Nobody who keeps this chart has it open, so it can't be changed just now",
            };
            Some(why.to_owned())
        })
    }

    /// Nobody is signed in any more: every chart leaves its room now, and
    /// nothing done to one since is told to anyone.
    pub fn stop(&self) {
        self.stops.set(self.stops.get() + 1);
        for open in self.open.borrow().iter() {
            open.together.leave();
        }
    }

    /// The chart kept at `at`, as it's shared; none: it was never opened here.
    #[must_use]
    pub fn of(&self, at: &str) -> Option<Together> {
        let open = self.open.borrow();
        open.iter().find(|open| *open.at.borrow() == at).map(|open| open.together.clone())
    }

    /// The chart kept at `from` is kept at `to` from now on, a song of its own.
    pub fn moved(&self, from: &str, to: &str) {
        for open in self.open.borrow().iter() {
            let mut at = open.at.borrow_mut();
            if *at == from {
                to.clone_into(&mut at);
                // The next step comes into the new song's room.
                open.together.leave();
            }
        }
    }

    /// `entry` open here, shared while its [`Live`] is kept. None: it isn't one
    /// of the account's songs, or it has no document.
    #[must_use]
    pub fn live(&self, entry: &Entry) -> Option<Live> {
        let (together, at) = self.opened(entry, now_ms())?;
        let keep = Arc::new(());
        let live = Live {
            barred: self.bars(&together),
            ..together.live(Arc::new(now_ms), keep.clone())
        };
        dioxus::core::spawn_forever(self.clone().share(together, at, Arc::downgrade(&keep)));
        Some(live)
    }

    /// `entry` as it's shared, in no room yet, and where it's kept.
    pub fn opened(&self, entry: &Entry, now: f64) -> Option<(Together, Rc<RefCell<String>>)> {
        // Shared or not this time: what it was when last open is never written again.
        self.open.borrow_mut().retain(|before| *before.at.borrow() != entry.from);
        let song = entry.song.as_deref()?;
        let base = self.files.base(&DocPath::new(&entry.from)?)?;
        let person = Person {
            name: shown(&self.who),
            author: session::Author {
                person: session::PersonId(hash(&self.who) & 0xFFFF_FFFF),
                device: session::DeviceId(random()),
            },
            device: DEVICE,
            edits: self.guest.is_none_or(|guest| guest.edits),
            keeps: self.guest.is_none(),
        };
        let opened = Together::open(&base, &person, now)
            .map_err(|why| why.to_string())
            .and_then(|together| {
                // Changed here since that version, and not written yet.
                let since = session_text::import(&session_text::to_text(song), &base).map_err(|why| why.to_string())?;
                if !since.is_empty() {
                    together.room().song().execute_all(since).map_err(|why| why.to_string())?;
                    together.room().began_changed(random());
                }
                let holds = session_text::to_text(&together.room().song().state()) == session_text::to_text(song);
                holds
                    .then_some(together)
                    .ok_or_else(|| "the document doesn't hold the whole song".to_owned())
            });
        let together = match opened {
            Ok(together) => together,
            Err(why) => {
                tracing::warn!(%why, "keyflow: the chart isn't shared");
                return None;
            }
        };
        let at = Rc::new(RefCell::new(entry.from.clone()));
        self.open.borrow_mut().push(Open {
            at: at.clone(),
            together: together.clone(),
        });
        Some((together, at))
    }

    /// The pump: `together` in the room of the song kept at `at`, until nobody
    /// keeps it.
    async fn share(self, together: Together, at: Rc<RefCell<String>>, kept: Weak<()>) {
        let mut place = Place::default();
        let stops = self.stops.get();
        while kept.strong_count() > 0 {
            if self.stops.get() != stops {
                return;
            }
            let alone = self.turn(&together, &at.borrow().clone(), &mut place, now_ms());
            web_page::sleep(if alone { ALONE_MS } else { TOGETHER_MS }).await;
        }
        // What was changed just before it was closed.
        if self.stops.get() == stops {
            self.turn(&together, &at.borrow().clone(), &mut place, now_ms());
        }
        together.leave();
    }

    /// One turn of the pump, for the song kept at `at`: into its room when it
    /// has one, what arrived taken in, what changed said. Whether nobody else
    /// is there.
    pub fn turn(&self, together: &Together, at: &str, place: &mut Place, now: f64) -> bool {
        if place.room.as_ref().is_some_and(|(room, ..)| room != at) {
            place.room = None;
        }
        let path = DocPath::new(at).filter(|path| self.files.is_kept(path) && self.guest.is_none_or(|guest| guest.meets));
        if let (None, Some(path)) = (&place.room, &path) {
            let carrier = DriveCarrier::new(carrier::PeerId(together.author().peer()));
            let hears = carrier.clone();
            let say = (self.meets)(
                &drive_carrier::room(&self.org.0, path.as_str()),
                Box::new(move |met| match met {
                    Met::There => hears.online(),
                    Met::Cut => hears.cut(),
                    Met::Heard(heard) => match heard.json {
                        Some(said) => hears.heard(heard.peer, &said),
                        None => hears.left(heard.peer),
                    },
                }),
            );
            let vouched = carrier.clone();
            together.enter(Arc::new(carrier.clone()), Arc::new(move |peer| vouched.standing(peer)), now);
            place.room = Some((at.to_owned(), carrier, say));
            place.news = News::default();
            place.watched = self.files.watch(path, place.news.clone());
        }
        let tick = together.step(now);
        let mut alone = true;
        if let Some((_, carrier, say)) = &place.room {
            carrier.take_outgoing().into_iter().for_each(say);
            alone = carrier::Carrier::peers(carrier).is_empty();
        }
        let Some(path) = path else { return alone };
        // Only whoever writes the file takes in what changed outside: two would do it twice.
        let is_behind = place.is_behind(&*self.files, &path, now) && together.room().is_settled() && together.room().keeps();
        if (tick.look || is_behind) && place.looked.is_none_or(|looked| now - looked >= LOOK_AGAIN_MS) {
            place.looked = Some(now);
            self.files.look(path, together.clone());
        }
        alone
    }
}

/// How `who` (an account's e-mail address, or its name) is shown to the others.
fn shown(who: &str) -> String {
    match who.split('@').next().unwrap_or_default().trim() {
        "" => "Someone".to_owned(),
        name => name.to_owned(),
    }
}

/// FNV-1a, as the desktop numbers a person: one colour on every device.
fn hash(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A number no other window has.
fn random() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Math::random().to_bits() << 12) ^ js_sys::Math::random().to_bits()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::hash::{BuildHasher as _, RandomState};
        RandomState::new().hash_one(0)
    }
}

/// Milliseconds since 1970.
fn now_ms() -> f64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}
