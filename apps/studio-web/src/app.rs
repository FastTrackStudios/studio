//! The page: the Launcher (`launcher_view::LauncherPage`) at the browser's
//! width, read from Drive (or the made-up library), a song's chart and
//! lyrics under it following where the set is playing. studio-ios's
//! `app`, with the library opened over the network instead of a disk.

use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::{DriveAccess as _, Level, OrgId, ShareLink, SignIn};
use launcher_model::device_mode::DeviceMode;
use launcher_model::navigation::{More, Tab, Where};
use launcher_model::{Does, RowKind, RunningOrder, SessionFacts, SongSheet};
use show_position::{ShowAction, ShowPlayer, SongOf};
use studio_web_assembly::AnyDrive;

use crate::library::{self, Library, SongRead};
use crate::opening::Opening;
use crate::{browser, fixture, show};

/// What the page opened: its library, where it starts, what plays.
#[derive(Clone)]
pub struct Ready {
    pub library: Library,
    pub start: Where,
    /// What plays the set, as the Session page's mode switch says.
    pub players: Rc<crate::players::Players>,
    /// How it was opened, said under the page (the made-up library, a link).
    pub note: Option<String>,
    /// Whether edits are saved to Drive (signed in; a link writes nothing yet).
    pub writes: bool,
    /// The device relay, when one is named (src/device.rs).
    pub relay: Option<crate::device::Relay>,
    /// The public demo this page is in, when it was opened on `/demo` (src/demo.rs).
    pub sandbox: Option<crate::demo::Sandbox>,
    /// The page's player sharing its transport with the demo's other visitors.
    pub shared: Option<Rc<crate::demo::Shared>>,
    /// Opened from a share link: the person it is for (None: everyone's).
    pub link_for: Option<Option<people::PersonKey>>,
    /// Nobody is signed in: the issuer to sign in with, and the way back.
    pub sign_in: Option<(SignIn, String)>,
    /// The account this browser is put on, for the person's other computers,
    /// and the way back.
    pub account: Option<(SignIn, String)>,
}

impl PartialEq for Ready {
    fn eq(&self, other: &Ready) -> bool {
        self.library == other.library && self.start == other.start && Rc::ptr_eq(&self.players, &other.players)
    }
}

/// What a browser lays out unlike Blitz: Chart's engraved page scrolls
/// itself (`flex: 1 1 0`, `height: 100%`), which Chrome sizes to nothing
/// in an auto-height column; the song body's height is handed down to it.
const WEB_CSS: &str = "
[data-studio-web] .ln-songbody:has([data-home-chart]) { display: flex; flex-direction: column; }
[data-studio-web] .ln-songbody > .ln-page:has([data-home-chart]) { flex: 1 1 0; min-height: 0; }
[data-studio-web] .content .ln-chart[data-home-sheet-page]:has([data-home-chart]) { flex: 1 1 0; min-height: 0; display: flex; flex-direction: column; }
[data-studio-web] [data-home-chart] { flex: 1 1 0; min-height: 0; }
[data-studio-web] .st [data-home-lyrics] { flex: 1 1 0; min-height: 0; height: auto !important; }
/* A note is read, then out of the way of the page's name. */
[data-note-passes=true] { animation: note-passes .4s 5s forwards; }
@keyframes note-passes { to { opacity: 0; visibility: hidden; } }
";

/// Session's page keeps clear of a phone's notch, its ground under it: at the
/// sides all of it, at the top the song's pages (the lists' bar does so by
/// itself, its colour running up to the glass). Not of the home bar: the foot
/// is low in its band, as iOS's own are. Ignition's stage is laid out to the
/// whole window.
const NOTCH_CSS: &str = "
[data-studio-web] { box-sizing: border-box; padding: 0 var(--notch-right, 0px) 0 var(--notch-left, 0px); }
[data-studio-web] .st { padding-top: env(safe-area-inset-top, 0px); }
";

/// Session kept on a phone's Home Screen: its own icon (`apps/session/web`),
/// and no browser round it, the page under the status bar (NOTCH_CSS).
#[component]
fn OnHomeScreen() -> Element {
    rsx! {
        document::Meta { name: "apple-mobile-web-app-capable", content: "yes" }
        document::Meta { name: "mobile-web-app-capable", content: "yes" }
        document::Meta { name: "apple-mobile-web-app-title", content: "Session" }
        document::Meta { name: "apple-mobile-web-app-status-bar-style", content: "black-translucent" }
        document::Link { rel: "manifest", href: "/manifest.webmanifest" }
        document::Link { rel: "apple-touch-icon", href: "/icon-192.png" }
    }
}

/// Whether `tab` shows the song: Chart, Lyrics, and the Session set's views.
fn reads_song(tab: Tab) -> bool {
    matches!(
        tab,
        Tab::Chart | Tab::Lyrics | Tab::Session | Tab::Mixer | Tab::Editor | Tab::SessionFx
    )
}

/// Whether the song is read again from tab `was` to `next`: the Session
/// set's pages edit it, one copy between them, and every other page, and
/// they when they're come back to, have what its file says.
fn is_read_again(was: Option<Tab>, next: Option<Tab>) -> bool {
    let edits = |tab: Option<Tab>| tab.and_then(Tab::set) == Some(launcher_model::navigation::TabSet::Session);
    was != next && !(edits(was) && edits(next))
}

/// Why the page didn't open.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// Nobody is signed in: sign in with this issuer, back to `callback`.
    SignIn { issuer: SignIn, callback: String },
    /// Anything else, in words.
    Said(String),
}

impl From<String> for Refused {
    fn from(words: String) -> Refused {
        Refused::Said(words)
    }
}

impl From<&str> for Refused {
    fn from(words: &str) -> Refused {
        Refused::Said(words.to_owned())
    }
}

impl From<drive_access::DriveError> for Refused {
    fn from(why: drive_access::DriveError) -> Refused {
        Refused::Said(why.to_string())
    }
}

/// The library `opening` asks for, opened.
///
/// # Errors
///
/// Nobody signed in, Drive refused or couldn't be reached, or the link
/// opens nothing.
pub async fn open(opening: Opening, progress: library::Progress) -> Result<Ready, Refused> {
    let config = match opening.fixture {
        true => None,
        false => browser::config().await,
    };
    let link = opening.share.clone().map(|(org, token)| ShareLink { org: OrgId(org), token });
    #[cfg(feature = "session-pages")]
    let on_account = config.as_ref().and_then(|config| {
        let server = crate::elsewhere::account(config.account.as_deref(), &browser::origin())?;
        Some((server, config.callback.clone()))
    });
    #[cfg(not(feature = "session-pages"))]
    let on_account = None;
    // `/demo`: the live sandbox the deploy names, joined with no sign-in (src/demo.rs).
    let sandbox = match (opening.demo, &config) {
        (true, Some(config)) => match &config.demo {
            Some(demo) => Some(crate::demo::enter(demo.api(&config.drive), demo.space()).await?),
            None => return Err("There is no demo on this site.".into()),
        },
        (true, None) => return Err("There is no demo on this site.".into()),
        (false, _) => None,
    };
    let (mut drive, mut note) = match &config {
        Some(config) => {
            // The issuer coming back: the code traded, the page goes back where it began.
            if studio_web_assembly::sign_in::is_callback(&config.callback) {
                #[cfg(feature = "session-pages")]
                if crate::elsewhere::came_back(on_account.as_ref()).await {
                    return Err("Signed in: going back…".into());
                }
                studio_web_assembly::sign_in::finish(&config.callback, &browser::home()).await?;
                return Err("Signed in: going back…".into());
            }
            // The demo is a guest's: its own API, and no sign-in sent whoever is signed in here.
            let drive = match (&sandbox, &link) {
                (Some(sandbox), _) => AnyDrive::Web(studio_web_assembly::guest_drive(&sandbox.api)),
                (None, Some(link)) => AnyDrive::Web(studio_web_assembly::web_drive(&config.drive, Some(link.clone()))),
                (None, None) => AnyDrive::Kept(studio_web_assembly::kept_drive(&config.drive)),
            };
            (drive, None)
        }
        None => (
            AnyDrive::Fake(fixture::drive(browser::today_days())?),
            Some("The made-up library: no Drive is configured here.".to_owned()),
        ),
    };
    // Whose changes are kept on this device: nobody's in the demo, by a
    // link, or on the made-up library.
    let mut account = None;
    let mut sign_in = None;
    let (org, shared) = match (&sandbox, &link) {
        (Some(sandbox), _) => (OrgId(sandbox.space.clone()), None),
        (None, Some(link)) => {
            let shared = drive.open_share(link).await?;
            (shared.org.clone(), Some(shared))
        }
        (None, None) => {
            let mut session = drive.session().await?;
            if !session.signed_in {
                let (Some(issuer), Some(config)) = (session.sign_in.take(), &config) else {
                    return Err("Drive here has no sign-in: open a share link".into());
                };
                // The hub is its people's sets: nothing of it without them.
                if crate::product::get().app == launcher_model::navigation::App::FastTrackStudio {
                    return Err(Refused::SignIn {
                        issuer,
                        callback: config.callback.clone(),
                    });
                }
                // The app all the same, every place where it is signed in,
                // over a library with nothing in it.
                sign_in = Some((issuer, config.callback.clone()));
                let (empty, org) = fixture::nothing();
                drive = AnyDrive::Fake(empty);
                session.default = Some(org.clone());
                session.orgs = vec![org];
            }
            let asked = opening.org.as_ref().filter(|_| sign_in.is_none());
            let org = match asked {
                Some(wanted) => session.orgs.iter().find(|org| org.0 == *wanted).cloned(),
                None => session.default.clone().or_else(|| session.orgs.first().cloned()),
            };
            let why = match (asked, session.orgs.is_empty()) {
                // A new account: Drive's organizations come with the sign-in.
                (_, true) => {
                    "you're signed in, but not in an organization yet. Ask its owner to add you, or open a share link you were sent"
                }
                (Some(_), false) => "you're not in the organization this address names. Open the app without ?org= for your own",
                (None, false) => "no organization to open",
            };
            account = (config.is_some() && sign_in.is_none()).then_some(session.who);
            (org.ok_or(why)?, None)
        }
    };
    let library = library::open(drive, org, progress).await?;
    #[cfg(target_arch = "wasm32")]
    if let Some(who) = &account {
        library::keep_here(&library, who.as_deref()).await;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _: Option<Option<String>> = account;
    let setlist = match (&shared, &opening.setlist) {
        (Some(shared), _) => Some(library::shared_setlist(&library.store, shared).ok_or("the link's setlist isn't there")?),
        (None, Some(name)) => library::setlist_named(&library.store, name),
        (None, None) if sandbox.is_some() => first_setlist(&library, browser::today_days()),
        (None, None) => None,
    };
    let link_person = shared.as_ref().map(|shared| shared.person.clone());
    if let Some(shared) = &shared {
        let level = match shared.level {
            Level::View => "view only",
            Level::Comment => "can comment",
            Level::Edit => "can edit",
        };
        note = Some(format!("{} · shared with you · {level}", shared.project.name));
    }
    // Sound only in the modes that need it: the engine, following a show
    // link itself when asked; else the clock, or another device's player.
    let media = match &config {
        Some(config) => crate::engine::Media::Drive {
            api: sandbox.as_ref().map_or_else(|| config.drive.clone(), |sandbox| sandbox.api.clone()),
            org: library.org.0.clone(),
        },
        None => crate::engine::Media::Plain(format!("{}media/", crate::engine::engine_base())),
    };
    let product = crate::product::get();
    let follow = opening.follow.clone();
    let made_from = library.clone();
    let make = move |mode: DeviceMode| -> crate::players::Made {
        match (mode.opens_audio(), follow.as_deref()) {
            // Ignition or Signal joined to another device follows it, and leaves the sound to it.
            (true, follow) if follow.is_none() || product.plays_tracks() => {
                let engine = crate::engine::EnginePlayer::new(made_from.clone(), media.clone(), follow.map(str::to_owned), product.hears());
                (Rc::new(engine.clone()), Some(engine))
            }
            #[cfg(target_arch = "wasm32")]
            (_, Some(url)) => match show::RemotePlayer::connect(url) {
                Ok(remote) => (Rc::new(remote), None),
                Err(_) => (Rc::new(show::ClockPlayer::default()), None),
            },
            _ => (Rc::new(show::ClockPlayer::default()), None),
        }
    };
    let mode = product.mode(opening.mode);
    let players = crate::players::Players::new(
        DeviceMode {
            mode,
            ..DeviceMode::default()
        },
        make,
    );
    // A link writes nothing yet (Drive's "not built yet" 2); the made-up library writes to memory.
    let writes = shared.is_none() && sign_in.is_none();
    // A split app lands on a set (docs/apps.md; Ignition on its live page): the one asked
    // for, else the next one Home lists. A song on another computer: Home, where the
    // computers are, until that computer has said it (`elsewhere`).
    #[cfg(feature = "session-pages")]
    let away = opening.setlist.as_deref().is_some_and(crate::elsewhere::is);
    #[cfg(not(feature = "session-pages"))]
    let away = false;
    let setlist = match (setlist, product.app.view(), opening.place) {
        (None, Some(_), None) if !opening.realtime && !away => first_setlist(&library, browser::today_days()),
        (setlist, ..) => setlist,
    };
    // As this app has it: another app's place (`/signal` on Session) opens Home, and
    // the page says where it lives.
    if let Some(place) = opening.elsewhere(product.app) {
        let lives = place.owner().map_or("another app", |app| app.name());
        note = Some(format!("{} is in {lives}, not {}", place.name(), product.app.name()));
    }
    let start = opening.in_app(product.app, setlist);
    // The demo is no device an agent reaches.
    let ours = config.as_ref().and_then(|config| config.devices.clone());
    let relay = crate::device::Relay::of(opening.device.clone(), ours).filter(|_| sandbox.is_none() && sign_in.is_none());
    let shared = sandbox
        .as_ref()
        .map(|sandbox| crate::demo::Shared::join(players.clone(), &library.drive, sandbox));
    let link_for = link_person.map(|person| person.map(people::PersonKey));
    Ok(Ready {
        start,
        library,
        players,
        note,
        writes,
        relay,
        sandbox,
        shared,
        link_for,
        sign_in,
        account: on_account,
    })
}

/// The setlist a split app lands on: the first Home lists from today
/// on (not studio work), else the last before it.
fn first_setlist(library: &Library, today: i64) -> Option<setlist::SetlistId> {
    let today = launcher_model::date_of(today);
    let sets: Vec<_> = library::home(&library.store, today)
        .setlists
        .into_iter()
        .filter(|card| !card.studio)
        .collect();
    sets.iter()
        .find(|card| card.date.is_none_or(|date| date >= today))
        .or(sets.last())
        .map(|card| card.id.clone())
}

/// Whether the Session set's pages are a thumb's at `width`.
fn session_touched(width: f64) -> bool {
    #[cfg(feature = "session-pages")]
    return crate::session_touched::is_touched(width);
    #[cfg(not(feature = "session-pages"))]
    {
        let _ = width;
        false
    }
}

/// Whether this app opens songs on the person's other computers: Session,
/// and Studio, which has all it has.
#[cfg(feature = "session-pages")]
fn product_has_computers() -> bool {
    let app = crate::product::get().app;
    app.has(launcher_model::navigation::TabSet::Session)
}

/// The page, once its library is open.
#[component]
pub fn Studio(ready: Ready) -> Element {
    let Ready {
        library,
        start,
        players,
        note,
        writes,
        relay,
        sandbox,
        shared,
        sign_in,
        account,
        ..
    } = ready;
    use_hook(|| {
        if let Some((issuer, callback)) = sign_in {
            let press = move |()| studio_web_assembly::sign_in::begin(&issuer, &callback, &browser::home());
            provide_context(launcher_view::editing::SignIn(Callback::new(press)));
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = relay; // Only a browser links.
    // In the demo the transport is shared with everyone in the sandbox.
    let player: Rc<dyn ShowPlayer> = match &shared {
        Some(shared) => shared.clone(),
        None => players.clone(),
    };
    // A song on another of this person's computers plays there.
    #[cfg(feature = "session-pages")]
    let away = crate::elsewhere::use_away(account);
    #[cfg(feature = "session-pages")]
    let either = use_hook(|| Rc::new(crate::elsewhere::Either::new(player, away.clone())));
    #[cfg(feature = "session-pages")]
    let player: Rc<dyn ShowPlayer> = either.clone();
    #[cfg(all(feature = "session-pages", target_arch = "wasm32"))]
    if product_has_computers() && sandbox.is_none() {
        away.use_library();
    }
    #[cfg(feature = "session-pages")]
    let forward = Some(players.forward());
    #[cfg_attr(
        not(feature = "session-pages"),
        expect(unused_mut, reason = "only the Session views' mode switch changes it")
    )]
    let mut mode = use_signal(|| players.mode());
    let keeps_clear = crate::product::get().app == launcher_model::navigation::App::Session;
    let width = browser::use_page_width(keeps_clear);
    // Ignition's busk, one for its tabs (the Console's and the pages'): its
    // presses go to the stage page's engine (crate::lights).
    let busk = use_signal(launcher_model::busk::Busk::default);
    use_context_provider(|| launcher_view::BuskShared(busk));
    #[cfg(feature = "session-pages")]
    use_context_provider(session_touch::Stay::new);
    let today = launcher_model::date_of(browser::today_days());
    let store = library.store.clone();
    let mut listed = use_signal({
        let store = store.clone();
        move || library::home(&store, today)
    });
    let mut at = use_signal(|| Where {
        app: crate::product::get().app,
        ..Where::default()
    });
    let mut order = use_signal(|| None::<RunningOrder>);
    let session = use_signal(|| None::<SessionFacts>);
    let mut song = use_signal(|| None::<SongSheet>);
    let mut chart = use_signal(|| None::<Rc<SongRead>>);
    let mut said = use_signal(|| None::<String>);
    // What the engine can't play of a song, once it was read and pressed away.
    let mut silent_read = use_signal(|| None::<String>);
    let mut position = use_signal(|| player.position());
    // Where the song shown is, seconds; negative when it isn't the one playing.
    let mut seconds = use_signal(|| -1.0_f64);
    // The set `id`, from the library or another computer.
    let running = {
        let store = store.clone();
        #[cfg(feature = "session-pages")]
        let away = away.clone();
        move |id: &setlist::SetlistId| {
            #[cfg(feature = "session-pages")]
            if crate::elsewhere::is(&id.0) {
                return away.order();
            }
            if id.0.starts_with("session-") {
                return listed
                    .peek()
                    .sessions
                    .iter()
                    .find(|card| card.single_id() == *id)
                    .map(|card| card.single());
            }
            library::running_order(&store, id)
        }
    };
    let read_shown = {
        let store = store.clone();
        #[cfg(feature = "session-pages")]
        let away = away.clone();
        move |next: &Where| {
            #[cfg(feature = "session-pages")]
            if library::setlist_of(&next.stack).is_some_and(|id| crate::elsewhere::is(&id.0)) {
                let read = away.read.peek().clone();
                song.set(read.as_ref().map(|read| read.sheet.clone()));
                chart.set(read);
                return;
            }
            let read = order.peek().as_ref().and_then(|order| {
                let read = library::read_song(&store, order, next.song)?;
                Some(library::charted_in_its_sets_key(&store, order, read))
            });
            song.set(read.as_ref().map(|read| read.sheet.clone()));
            chart.set(read.map(Rc::new));
        }
    };
    // The set playing, shown or not: the song playing is the one it was,
    // whatever number it has now.
    let mut kept = use_hook(|| CopyValue::new(None::<(String, Vec<setlist::EntryId>)>));
    let keep_place = {
        let (running, player) = (running.clone(), player.clone());
        move || {
            let Some(song) = player.position().song else { return };
            let Some(now) = running(&setlist::SetlistId(song.setlist.clone())) else {
                return;
            };
            let now: Vec<_> = now.songs().iter().map(|row| row.entry).collect();
            let was = kept.replace(Some((song.setlist.clone(), now.clone())));
            let was = was.filter(|(set, _)| *set == song.setlist);
            if let Some(to) = was.and_then(|(_, was)| library::renumbered(&was, &now, song.song)) {
                player.renumbered(to);
                position.set(player.position());
            }
        }
    };
    use_effect({
        let keep_place = keep_place.clone();
        move || {
            let playing = position.read().song.as_ref().map(|song| song.setlist.clone());
            if playing.is_some() && playing != kept.peek().as_ref().map(|(set, _)| set.clone()) {
                keep_place.clone()();
            }
        }
    });
    // The set shown read again: the song shown is the one it was.
    let reread = {
        let running = running.clone();
        move |id: &setlist::SetlistId| {
            let (was, now) = (order.peek().clone(), running(id));
            if let (Some(was), Some(now)) = (was.filter(|was| was.id == *id), &now) {
                let entries = |order: &RunningOrder| order.songs().iter().map(|row| row.entry).collect::<Vec<_>>();
                let (was, now) = (entries(&was), entries(now));
                let shown = at.peek().song;
                if library::setlist_of(&at.peek().stack).as_ref() == Some(id)
                    && let Some(to) = library::renumbered(&was, &now, shown)
                {
                    at.write().song = to;
                }
            }
            order.set(now);
        }
    };
    let go = {
        let (store, library, running) = (store.clone(), library.clone(), running.clone());
        let reread = reread.clone();
        let read_shown = read_shown.clone();
        move |next: Where| {
            let was = at.peek().clone();
            // Whatever moved keeps this app's places and tabs.
            let next = next.within(was.app);
            let next = if next.app == launcher_model::navigation::App::Session
                && session_touched(width())
                && next.tab() == Some(Tab::Overview)
                && library::setlist_of(&next.stack).is_some()
            {
                next.show_tab(Tab::Session)
            } else {
                next
            };
            match library::setlist_of(&next.stack) {
                Some(id) if order.peek().as_ref().map(|order| &order.id) != Some(&id) => {
                    let opened = running(&id);
                    // Its songs' sessions fetched, then the order and the song shown read again.
                    if let Some(opened) = opened.clone() {
                        let (library, mut read_shown, mut reread) = (library.clone(), read_shown.clone(), reread.clone());
                        spawn(async move {
                            library::fetch_sessions(&library, &opened).await;
                            if order.peek().as_ref().map(|order| &order.id) == Some(&opened.id) {
                                reread(&opened.id);
                                read_shown(&at.peek().clone());
                            }
                        });
                    }
                    order.set(opened);
                }
                Some(_) => {}
                None => order.set(None),
            }
            let anew = was.song != next.song || was.top() != next.top() || is_read_again(was.tab(), next.tab());
            if next.tab().is_some_and(reads_song) && (chart.peek().is_none() || anew) {
                read_shown.clone()(&next);
            }
            if next.top().is_none() {
                listed.set(library::home(&store, today));
            }
            said.set(None);
            at.set(next);
        }
    };
    // A song came from another computer: shown, on the Session set's first
    // page, and whenever its chart was read again.
    #[cfg(feature = "session-pages")]
    {
        let (gone_there, came, either) = (go.clone(), away.came, either.clone());
        // Once: the next song that comes was pressed.
        let was_on = use_hook(|| Rc::new(std::cell::Cell::new(crate::elsewhere::page_asked(&Opening::from_page()))));
        use_effect(move || {
            if came() == 0 {
                return;
            }
            either.go_there();
            order.set(None);
            // Opened again while its pages are looked at: on the same page.
            let here = at.peek().clone();
            if library::setlist_of(&here.stack).is_some_and(|id| crate::elsewhere::is(&id.0)) {
                return gone_there.clone()(here);
            }
            let set = launcher_model::navigation::Opened::Setlist(setlist::SetlistId(elsewhere_view::SET.into()));
            let next = Where::at(here.place).within(crate::product::get().app);
            gone_there.clone()(
                next.push(set)
                    .show_tab(Tab::Session)
                    .show_tab(was_on.take().unwrap_or(Tab::Session)),
            );
        });
        let (go, read, read_shown) = (go.clone(), away.read, read_shown.clone());
        use_effect(move || {
            let gone = read.read().is_none();
            let here = at.peek().clone();
            if !library::setlist_of(&here.stack).is_some_and(|id| crate::elsewhere::is(&id.0)) {
                return;
            }
            match gone {
                // Left: Home, where the computers are.
                true => go.clone()(Where::at(launcher_model::navigation::Place::Home).within(here.app)),
                false => read_shown.clone()(&here),
            }
        });
    }
    // Where the page was asked to open, once.
    use_hook({
        let mut go = go.clone();
        move || go(start.clone())
    });
    // The address bar follows the page, and the browser's Back goes back one.
    #[cfg(target_arch = "wasm32")]
    {
        use crate::address::{Trail, bar};
        let trail = use_hook(|| Rc::new(std::cell::RefCell::new(Trail::new(bar::step(), at.peek().clone()))));
        // A share link and the demo are how the page is reached: their address stays.
        let kept = use_hook(|| {
            let opening = Opening::from_page();
            opening.share.is_some() || opening.demo
        });
        use_effect({
            let trail = trail.clone();
            move || {
                let now = at();
                let step = trail.borrow_mut().moved(&now);
                if let Some(step) = step {
                    bar::show(step, &now, kept);
                }
            }
        });
        let gone = use_callback({
            let (mut go, store) = (go.clone(), store.clone());
            move |n: usize| {
                let been = trail.borrow_mut().gone_to(n);
                let to = been.unwrap_or_else(|| {
                    // From before a reload.
                    let opening = Opening::from_page();
                    let setlist = opening.setlist.as_ref().and_then(|name| library::setlist_named(&store, name));
                    let to = opening.in_app(at.peek().app, setlist);
                    trail.borrow_mut().found(to.clone());
                    to
                });
                go(Where {
                    sheet: false,
                    drawer: false,
                    ..to
                });
            }
        });
        let runtime = dioxus::core::Runtime::current();
        use_hook(move || {
            std::rc::Rc::new(bar::on_gone(move |n| {
                let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
                gone.call(n);
            }))
        });
    }
    // Over the rig's own page: shown when its foot asks for the setlists,
    // away again at Home, which is the rig.
    let over = try_use_context::<OverRig>();
    // Each press once: what `go` reads would run this again.
    let mut answered = use_hook(|| CopyValue::new(0_usize));
    use_effect({
        let mut go = go.clone();
        move || {
            let asked = over.map_or(0, |over| (over.asked)());
            if answered.replace(asked) != asked {
                let app = at.peek().app;
                go(Where::at(launcher_model::navigation::Place::Setlists).within(app));
            }
        }
    });
    use_effect(move || {
        let is_home = {
            let at = at.read();
            at.stack.is_empty()
                && matches!(
                    at.place,
                    launcher_model::navigation::Place::Home | launcher_model::navigation::Place::Rig
                )
        };
        if let Some(OverRig { mut shown, .. }) = over {
            shown.set(!is_home);
        }
    });
    // What another device changes on Drive, read again and shown.
    // Drive's changes and saves land in drive-client's callbacks, outside
    // Dioxus: each enters the page's runtime before it touches a signal.
    let runtime = dioxus::core::Runtime::current();
    // The page as a device an agent elsewhere can reach, when its owner
    // lets agents in (src/device.rs): kept for the page's life.
    #[cfg(target_arch = "wasm32")]
    use_hook({
        let page: Rc<dyn crate::device::Page> = Rc::new(DevicePage {
            player: player.clone(),
            store: store.clone(),
            order,
            runtime: runtime.clone(),
        });
        move || {
            spawn(async move {
                // A link may name any relay: only the deploy's is told who this is.
                let token = match &relay {
                    Some(relay) if relay.ours => studio_web_assembly::sign_in::fresh_token(60_000.0).await,
                    _ => None,
                };
                if let Some(link) = crate::device::start(relay, token, crate::product::get().app.name(), page) {
                    std::mem::forget(link);
                }
            });
        }
    });
    let refresh = {
        let (store, read_shown, runtime, players) = (store.clone(), read_shown.clone(), runtime.clone(), players.clone());
        let (reread, keep_place) = (reread.clone(), keep_place.clone());
        move || {
            let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
            keep_place.clone()();
            let mut listed = listed;
            listed.set(library::home(&store, today));
            let id = order.peek().as_ref().map(|order| order.id.clone());
            if let Some(id) = id {
                reread.clone()(&id);
            }
            // The sound follows it as the chart does.
            if let Some(engine) = players.engine() {
                engine.refreshed();
            }
            if at.peek().tab().is_some_and(reads_song) {
                read_shown.clone()(&at.peek().clone());
            }
        }
    };
    // The setlists changed on their pages, where Drive takes what's written.
    {
        let told = {
            let (refresh, runtime) = (refresh.clone(), runtime.clone());
            move |wrong: Option<String>| {
                let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
                let mut said = said;
                said.set(wrong);
                refresh();
            }
        };
        let mut go = go.clone();
        let made = move |set: setlist::SetlistId| {
            let next = at.peek().push(launcher_model::navigation::Opened::Setlist(set));
            go(next);
        };
        crate::set_editing::use_editing(&library, writes, listed, told, made);
    }
    let _watching = use_hook({
        let (library, refresh) = (library.clone(), refresh.clone());
        move || Rc::new(library::watch(&library, refresh))
    });
    // Opened with no network: what others changed meanwhile is heard once there is one.
    use_hook({
        let (library, refresh) = (library.clone(), refresh.clone());
        move || spawn(library::keep_up(library, refresh))
    });
    // An edit saved to Drive: written over the version read, or (changed
    // elsewhere first) read again and said.
    #[cfg(feature = "session-pages")]
    let keep_session = {
        let (library, refresh, runtime) = (library.clone(), refresh.clone(), runtime.clone());
        move |file: std::path::PathBuf| -> crate::session_view::Keep {
            let (library, refresh, runtime) = (library.clone(), refresh.clone(), runtime.clone());
            Rc::new(move |was: &project::ProjectState, project: &project::ProjectState| {
                // Another device's change is in the file and not on this page yet: shown.
                if library::keep_session(&library, &file, was, project) {
                    refresh();
                }
                save_sessions(&library, said, refresh.clone(), runtime.clone());
            })
        }
    };
    // Leaving with what isn't on Drive yet asks first: a session's edits are
    // on this page alone.
    #[cfg(feature = "session-pages")]
    use_hook({
        let leaving = library.clone();
        move || {
            browser::warn_while(move || writes && !crate::demo::resetting() && leaving.unwritten());
        }
    });
    // Each frame: where the player is, and where the song shown is.
    use_future({
        let player = player.clone();
        #[cfg(feature = "session-pages")]
        let away = away.clone();
        move || {
            let player = player.clone();
            #[cfg(feature = "session-pages")]
            let away = away.clone();
            async move {
                loop {
                    browser::next_frame().await;
                    let now = show::now_ms();
                    #[cfg(feature = "session-pages")]
                    away.tick(now);
                    let mut here = player.position();
                    // A song played to its end rolls on to the next (the last stops).
                    if here.playing
                        && let Some(playing) = &here.song
                        && let Some((length, songs)) =
                            order
                                .peek()
                                .as_ref()
                                .filter(|order| order.id.0 == playing.setlist)
                                .and_then(|order| {
                                    let songs = order.songs();
                                    let length = songs.get(playing.song).and_then(|row| match &row.what {
                                        RowKind::Song { length, .. } => *length,
                                        _ => None,
                                    })?;
                                    Some((length, songs.len()))
                                })
                        && here.at(now) >= length
                    {
                        // A moment late is a frame's; more, nobody looked (the
                        // screen off) as the set went on.
                        let late = Some(here.at(now) - length).filter(|late| *late > 1.0).unwrap_or(0.0);
                        let _ = player.act(&ShowAction::Ended { length, songs, late });
                        here = player.position();
                    }
                    if *position.peek() != here {
                        position.set(here.clone());
                    }
                    let shown = library::setlist_of(&at.peek().stack).map(|id| SongOf {
                        setlist: id.0,
                        song: at.peek().song,
                    });
                    let now_at = if shown.is_some() && here.song == shown {
                        here.at(now)
                    } else {
                        -1.0
                    };
                    if (*seconds.peek() - now_at).abs() > 1e-4 {
                        seconds.set(now_at);
                    }
                }
            }
        }
    });
    // The set playing on to its next song: Chart and Lyrics follow it.
    {
        let go = go.clone();
        use_effect(move || {
            let Some(playing) = position.read().song.clone() else { return };
            let here = at.peek().clone();
            let shows = library::setlist_of(&here.stack).is_some_and(|id| id.0 == playing.setlist);
            if shows
                && (matches!(here.tab(), Some(Tab::Chart | Tab::Lyrics))
                    || (session_touched(*width.peek()) && here.set() == Some(launcher_model::navigation::TabSet::Session)))
                && here.song != playing.song
            {
                go.clone()(Where {
                    song: playing.song,
                    ..here
                });
            }
        });
    }
    let act = {
        let player = player.clone();
        move |action: ShowAction| {
            if let Err(why) = player.act(&action) {
                said.set(Some(why.to_string()));
            }
            position.set(player.position());
        }
    };
    // Song `n` of `setlist`: paused or on again when it's the one playing,
    // else played from its start.
    let listen = {
        let (player, act) = (player.clone(), act.clone());
        move |setlist: &setlist::SetlistId, n: usize| {
            let here = player.position();
            let wanted = SongOf {
                setlist: setlist.0.clone(),
                song: n,
            };
            act.clone()(match here.song == Some(wanted.clone()) {
                true if here.playing => ShowAction::Pause,
                true => ShowAction::Play,
                false => ShowAction::PlayFrom {
                    song: wanted,
                    seconds: 0.0,
                },
            });
        }
    };
    // Song shown to `seconds`: sought when it's the one playing, else cued there.
    let seek = {
        let (player, act) = (player.clone(), act.clone());
        Callback::new(move |to: f64| {
            let Some(id) = library::setlist_of(&at.peek().stack) else { return };
            let shown = SongOf {
                setlist: id.0,
                song: at.peek().song,
            };
            act.clone()(match player.position().song == Some(shown.clone()) {
                true => ShowAction::Seek { seconds: to.max(0.0) },
                false => ShowAction::Cue {
                    song: shown,
                    seconds: to.max(0.0),
                },
            });
        })
    };
    // Another song of the set, from a thumb's pages: playing on if it was.
    #[cfg(feature = "session-pages")]
    let open_song = {
        let (go, act, player) = (go.clone(), act.clone(), player.clone());
        EventHandler::new(move |n: usize| {
            let here = at.peek().clone();
            let Some(id) = library::setlist_of(&here.stack) else { return };
            if player.position().playing {
                act.clone()(ShowAction::PlayFrom {
                    song: SongOf { setlist: id.0, song: n },
                    seconds: 0.0,
                });
            }
            go.clone()(Where { song: n, ..here });
        })
    };
    #[cfg(feature = "session-pages")]
    let levels: crate::session_view::Levels = use_hook(|| {
        let (players, away, either) = (players.clone(), away.clone(), either.clone());
        Rc::new(move || match away.there.peek().as_ref().filter(|_| either.is_there()) {
            Some(there) => there.song.borrow_mut().levels(),
            None => players.engine().map(|engine| engine.levels()).unwrap_or_default(),
        })
    });
    // The song's mastering section heard here: another computer's song is
    // heard there, by its own switch.
    #[cfg(feature = "session-pages")]
    let mastering: crate::session_view::Mastering = use_hook(|| {
        let players = players.clone();
        Rc::new(move |said: Option<bool>| {
            let here = at.peek();
            let (Some(engine), Some(id)) = (players.engine(), library::setlist_of(&here.stack)) else {
                return Default::default();
            };
            let song = SongOf {
                setlist: id.0,
                song: here.song,
            };
            if let Some(on) = said {
                engine.hear_mastering(&song, on);
            }
            engine.mastering(&song)
        })
    });
    let on_does = {
        let (mut go, act, listen) = (go.clone(), act.clone(), listen.clone());
        move |does: Does| {
            let index = |from: Option<setlist::EntryId>| {
                from.and_then(|from| order.peek().as_ref()?.songs().iter().position(|row| row.entry == from))
            };
            match does {
                Does::Open(path) if session_touched(width()) && at.peek().app == launcher_model::navigation::App::Session => {
                    let card = listed.peek().sessions.iter().find(|card| card.path == path).cloned();
                    if let Some(card) = card {
                        go(Where::at(launcher_model::navigation::Place::Sessions)
                            .within(launcher_model::navigation::App::Session)
                            .push(launcher_model::navigation::Opened::Setlist(card.single_id()))
                            .show_tab(Tab::Session));
                    }
                }
                Does::Go(next) => go(next),
                Does::Listen { setlist, from, then } => {
                    let n = index(from).unwrap_or(then.song);
                    go(then);
                    listen.clone()(&setlist, n);
                }
                // A page asked for from More: shown, nothing played.
                Does::PlaySetlist { on: Some(more), .. } => {
                    // Read out first: `go` writes it.
                    let here = at.peek().clone();
                    match more {
                        More::Session => go(here.show_tab(Tab::Session)),
                        More::Mixer => go(here.show_tab(Tab::Mixer)),
                        _ => {
                            go(Where { sheet: false, ..here });
                            said.set(Some("The lights are in Ignition".to_owned()));
                        }
                    }
                }
                Does::PlaySetlist { setlist, from, .. } => listen.clone()(&setlist, index(from).unwrap_or(0)),
                Does::Guide => {
                    // Read before acting: acting writes the position.
                    let on = !position.peek().guide;
                    act.clone()(ShowAction::Guide { on });
                }
                // Ignition's step of the engine's song: the web's Home has
                // the song showing, so it steps that.
                Does::StepSong(by) => {
                    let songs = order.peek().as_ref().map_or(0, |order| order.songs().len());
                    let next = at.peek().step_song(by, songs);
                    go(next);
                }
                Does::Section(by) => {
                    let to = chart
                        .peek()
                        .as_ref()
                        .and_then(|read| library::section_step(&library::section_starts(&read.page), seconds.peek().max(0.0), by));
                    if let Some(to) = to {
                        seek.call(to);
                    }
                }
                Does::NewProject | Does::Open(_) | Does::Project | Does::LightingSettings | Does::AddPeople => {
                    said.set(Some(
                        "Making and editing projects is a desktop Studio's for now: this page reads the set.".to_owned(),
                    ));
                }
                // Keyflow's own, in its own window.
                Does::OpenSong { .. } | Does::Nothing => {}
            }
        }
    };
    // One handler for the page and Ignition's transport bar: a press made
    // into what it does as Home makes it (`launcher_model::press`).
    let on_does = EventHandler::new(on_does);
    #[cfg(feature = "lights-pages")]
    let on_press = EventHandler::new(move |pressed: launcher_model::Press| {
        // Read before the call: it writes `at`.
        let does = launcher_model::press(&listed.peek(), &at.peek(), order.peek().as_ref(), pressed);
        on_does.call(does);
    });
    let shows_playing =
        library::setlist_of(&at.read().stack).is_some_and(|id| position.read().song.as_ref().is_some_and(|song| song.setlist == id.0));
    let playing = shows_playing && position.read().playing;
    let guide = position.read().guide;
    let tab = at.read().tab();
    // The song's bar: the foot's, and a laptop Ignition's beside the stage.
    let project = use_memo(move || chart.read().as_ref().map(|read| read.project.clone()).unwrap_or_default());
    let playhead = use_memo(move || seconds().max(0.0) as f32);
    // Where the song is for Ignition's arrangement on a laptop.
    #[cfg(feature = "lights-pages")]
    let song_at = use_memo(move || seconds().max(0.0));
    let progress = rsx! {
        progress_view::ProgressBar { project, playhead, on_seek: seek, height: "2.25rem".to_owned(), compact: true }
    };
    #[cfg(feature = "session-pages")]
    let on_play = {
        let (act, listen) = (act.clone(), listen.clone());
        use_callback(move |()| {
            let Some(id) = library::setlist_of(&at.peek().stack) else { return };
            // The library's: the song shown, whichever of the set was on.
            if !crate::elsewhere::is(&id.0) {
                let n = at.peek().song;
                return listen.clone()(&id, n);
            }
            // Read before acting: acting writes the position.
            let on = position.peek().playing;
            act.clone()(match on {
                true => ShowAction::Pause,
                false => ShowAction::Play,
            });
        })
    };
    let page = match tab {
        #[cfg(feature = "session-pages")]
        Some(tab @ (Tab::Session | Tab::Mixer | Tab::Editor | Tab::SessionFx)) => match (chart(), library::setlist_of(&at.read().stack)) {
            (Some(read), Some(id)) => {
                let n = at.read().song;
                let file = order.read().as_ref().and_then(|order| match &order.songs().get(n)?.what {
                    RowKind::Song { folder: Some(folder), .. } => library::session_file(&store, std::path::Path::new(folder)),
                    _ => None,
                });
                let keep = file.filter(|_| writes).map(keep_session.clone());
                let there = away.there.read().clone().filter(|_| crate::elsewhere::is(&id.0));
                let song = SongOf { setlist: id.0, song: n };
                let title = order
                    .read()
                    .as_ref()
                    .and_then(|order| Some(order.songs().get(n)?.title.clone()))
                    .unwrap_or_default();
                let touched = crate::session_touched::is_touched(width());
                let played = crate::session_view::Played {
                    player: player.clone(),
                    forward: forward.clone(),
                    keep,
                    levels: Some(levels.clone()),
                    mastering: (there.is_none() && players.engine().is_some()).then(|| mastering.clone()),
                    rests: players.rests(),
                };
                let set_mode = {
                    let players = players.clone();
                    EventHandler::new(move |picked: DeviceMode| {
                        players.set_mode(picked);
                        mode.set(picked);
                    })
                };
                let line = there.as_ref().map(|_| {
                    let away = away.clone();
                    (ReadSignal::from(away.known), EventHandler::new(move |asked| away.act(asked)))
                });
                let touch = touched.then(|| crate::session_touched::Touched {
                    width: width(),
                    songs: order.read().as_ref().map(crate::session_touched::set_songs).unwrap_or_default(),
                    read: read.clone(),
                    on_open: open_song,
                    mode: mode(),
                    on_mode: set_mode,
                });
                let props = crate::session_view::SessionViewsProps {
                    tab,
                    project: match &there {
                        Some(_) => project::ProjectState::default(),
                        None => read.project.clone(),
                    },
                    song,
                    played,
                    touch,
                    there,
                    line,
                };
                rsx! {
                    div { style: "position:absolute; inset:0;",
                        if touched {
                            crate::split::Split { chunk: crate::split::Chunk::Session(props) }
                        } else {
                            crate::strip::Strip { title, project, playhead, playing: playing && seconds() >= 0.0, progress: progress.clone(), on_play, on_seek: seek,
                                match line {
                                    Some(line) => rsx! { crate::elsewhere::Line { line } },
                                    None => rsx! { launcher_view::ModeSwitch { mode: mode(), on_mode: set_mode } },
                                }
                            }
                            div { style: "position:absolute; inset:{crate::strip::STRIP_PX}px 0 0 0;", crate::split::Split { chunk: crate::split::Chunk::Session(props) } }
                        }
                    }
                }
            }
            _ => rsx! {},
        },
        #[cfg(feature = "signal-pages")]
        Some(tab @ (Tab::Signal | Tab::Switches | Tab::Macros | Tab::Browser)) => {
            let props = crate::signal::SignalTabProps {
                tab,
                library: Some(library.clone()),
                door: Some(crate::players::Door(players.clone())),
                whole: false,
                of_song: None,
            };
            rsx! { crate::split::Split { chunk: crate::split::Chunk::Signal(props) } }
        }
        #[cfg(feature = "lights-pages")]
        Some(tab) if tab.is_lights() => {
            let song = (shows_playing && seconds() >= 0.0).then_some(seconds());
            let n = at.read().song;
            let folder = order.read().as_ref().and_then(|order| match &order.songs().get(n)?.what {
                RowKind::Song { folder: Some(folder), .. } => Some(folder.clone()),
                _ => None,
            });
            // A laptop's width: the song's arrangement under the stage, as the
            // desktop's (the Console beside the stage).
            let wide = width() > launcher_view::PHONE_WIDTH;
            let on_play = Callback::new(move |play: bool| {
                if play != playing {
                    on_press.call(launcher_model::Press::PlaySong);
                }
            });
            let arranged = wide.then(|| crate::lights::Arranged {
                project: project.into(),
                position: song_at.into(),
                playing,
                on_seek: seek,
                on_play,
            });
            let on_open = EventHandler::new(move |tab: Tab| {
                // Read before the call: it writes `at`.
                let there = at.peek().show_tab(tab);
                on_does.call(Does::Go(there));
            });
            let props = crate::lights::LightsTabProps {
                tab,
                library: library.clone(),
                seconds: song,
                at: song_at.into(),
                playing,
                progress: Some(
                    rsx! { progress_view::ProgressBar { project, playhead, on_seek: seek, height: "2.25rem".to_owned(), compact: true } },
                ),
                folder,
                project: project.into(),
                on_seek: seek,
                arranged,
                on_open: Some(on_open),
            };
            rsx! { crate::split::Split { chunk: crate::split::Chunk::Ignition(props) } }
        }
        #[cfg(feature = "chart-pages")]
        Some(Tab::Chart | Tab::Lyrics) => match chart() {
            Some(read) => {
                rsx! { crate::sheet::SheetPage { tab: tab.unwrap_or(Tab::Chart), read, width: launcher_view::page_width(width()), seconds, on_seek: seek } }
            }
            None => rsx! {},
        },
        _ => rsx! {},
    };
    let launcher = move |foot: bool| {
        // A set without this song (an empty one, say) has no page of its own
        // to leave it from: the launcher's foot does.
        let gone = order
            .read()
            .as_ref()
            .is_some_and(|order| order.songs().get(at.read().song).is_none());
        let touch = session_touched(width()) && !gone;
        #[cfg(feature = "session-pages")]
        let start = Some(rsx! {session_touch::Start{}});
        #[cfg(not(feature = "session-pages"))]
        let start = None::<Element>;
        rsx! { launcher_view::LauncherPage { start, home: listed, at, order, session, song, width, page, on_does, playing, guide, progress: Some(progress.clone()), foot, touch, without: vec![Tab::SessionFx] } }
    };
    // Ignition is its own window, its pages with their own foot; the other
    // apps are Home's.
    #[cfg(all(feature = "lights-pages", not(feature = "split")))]
    let body = if crate::product::get().app == launcher_model::navigation::App::Ignition {
        rsx! { crate::lights::IgnitionWindow { at, order, on_press, launcher: launcher(false) } }
    } else {
        launcher(true)
    };
    #[cfg(not(all(feature = "lights-pages", not(feature = "split"))))]
    let body = launcher(true);
    // Under an Ignition phone's strip, whose right has the live state: a
    // thin line, clear of the page's first row.
    let note_at = if crate::product::get().app == launcher_model::navigation::App::Ignition && width() <= launcher_view::PHONE_WIDTH {
        "top:53px; padding:0 8px; font:10px/15px system-ui, sans-serif;"
    } else if crate::product::get().app == launcher_model::navigation::App::Session && !session_touched(width()) {
        // Under the places: its views go up to the top, and have the mode switch at the bottom right.
        "right:auto; left:12px; bottom:12px; max-width:204px; padding:4px 10px; font:11px system-ui, sans-serif;"
    } else {
        "top:8px; padding:4px 10px; font:11px system-ui, sans-serif;"
    };
    #[cfg(feature = "session-pages")]
    let away_notice = {
        let said = matches!(tab, Some(Tab::Session | Tab::Mixer | Tab::Editor | Tab::SessionFx));
        rsx! { crate::elsewhere::Notice { known: away.known, said } }
    };
    #[cfg(not(feature = "session-pages"))]
    let away_notice = rsx! {};
    let note_passes = session_touched(width());
    // What of the song on this page can't play, until something else is said.
    let silent = players
        .engine()
        .filter(|_| position.read().song.is_some())
        .and_then(|engine| engine.silent())
        .filter(|words| silent_read.read().as_ref() != Some(words));
    let silent_now = silent.clone();
    // A song elsewhere has its own strip there on a wide page, which says
    // whose it is.
    #[cfg(feature = "session-pages")]
    let note = note.filter(|_| note_passes || !library::setlist_of(&at.read().stack).is_some_and(|id| crate::elsewhere::is(&id.0)));
    rsx! {
        div {
            "data-studio-web": "",
            "data-mode": mode().mode.name().to_lowercase(),
            style: "position:fixed; inset:0; background:var(--desk, #000); display:flex; flex-direction:column;",
            style { {WEB_CSS} }
            if keeps_clear {
                style { {NOTCH_CSS} }
                OnHomeScreen {}
            }
            if let Some(sandbox) = sandbox {
                crate::demo::Banner { sandbox, playing: position.read().playing, song: position.read().song.as_ref().map(|song| song.song) }
            }
            div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;", {body} }
            {away_notice}
            if let Some(words) = said().or(silent) {
                div { "data-said": "", style: "position:absolute; left:16px; right:16px; bottom:84px; padding:10px 14px; border-radius:12px; background:var(--surface-2, #24262c); color:var(--ink, #dfe2e8); font:13px system-ui, sans-serif; text-align:center;", onclick: move |_| if said.peek().is_some() { said.set(None) } else { silent_read.set(silent_now.clone()) }, "{words}" }
            }
            if let Some(note) = note {
                div { "data-note": "", "data-note-passes": "{note_passes}", style: "position:absolute; right:12px; {note_at} border-radius:10px; background:var(--pill, #1b1d22); color:var(--ink-3, #9aa0aa); pointer-events:none;", "{note}" }
            }
        }
    }
}

/// How long opening runs before the page says it is taking long, and before it
/// stops waiting and says why (the last step it was on).
const SLOW_SECS: u32 = 20;
const GIVE_UP_SECS: u32 = 150;

/// Opening: the library being read, or why it can't be. Never silent: what it is
/// doing is on the splash as it goes, a slow open says so, a stuck one gives up
/// with the step it was on, and a panic is shown too (`browser::show_panic`).
#[component]
pub fn App() -> Element {
    use_hook(browser::keep_page);
    #[cfg(any(feature = "session-pages", feature = "signal-pages"))]
    effect_panel::window::use_less_motion(browser::less_motion);
    let opening = use_hook(Opening::from_page);
    #[cfg(feature = "signal-pages")]
    if crate::product::get().app == launcher_model::navigation::App::Signal && opening.wants_rig_first() {
        return rsx! { RigAndSets { opening } };
    }
    rsx! { Page { opening } }
}

/// The setlists over the rig's own page: how many times they were asked
/// for, and whether they show now.
#[derive(Clone, Copy)]
pub(crate) struct OverRig {
    pub(crate) asked: Signal<usize>,
    pub(crate) shown: Signal<bool>,
}

/// Signal's site at its root: the rig at once, with no library to open and
/// no sign-in. Its setlists open over it when they're first asked for, and
/// the rig plays on beneath; Home there is the rig again.
#[cfg(feature = "signal-pages")]
#[component]
fn RigAndSets(opening: Opening) -> Element {
    let OverRig { mut asked, mut shown } = use_context_provider(|| OverRig {
        asked: Signal::new(0),
        shown: Signal::new(false),
    });
    let to_sets = use_callback(move |()| {
        shown.set(true);
        asked += 1;
    });
    use_context_provider(|| crate::signal::ToSets(to_sets));
    let props = crate::signal::SignalTabProps {
        tab: launcher_model::navigation::Tab::Signal,
        library: None,
        door: None,
        whole: true,
        of_song: None,
    };
    let theme = crate::product::get().theme_css();
    rsx! {
        style { {theme} }
        // Keep the live rig laid out behind the setlists. Removing its boxes
        // while the foot switch changes leaves stale layout children in Blitz.
        div { "data-studio-web": "", "data-signal-rig-first": "",
            style: "position:fixed; inset:0; background:var(--desk, #000); display:flex;",
            visibility: if shown() { "hidden" } else { "visible" },
            style { {WEB_CSS} }
            crate::split::Split { chunk: crate::split::Chunk::Signal(props) }
        }
        if asked() > 0 {
            div { "data-over-rig": "{shown}", style: if shown() { "position:fixed; inset:0;" } else { "display:none;" },
                Page { opening }
            }
        }
    }
}

/// The rig beneath, when the setlists couldn't be opened over it.
#[component]
fn BackToRig() -> Element {
    let over = try_use_context::<OverRig>();
    rsx! {
        if let Some(OverRig { mut shown, .. }) = over {
            button {
                "data-back-to-rig": "",
                style: "height:44px; padding:0 24px; border-radius:22px; border:0; background:var(--accent, #2dd4bf); color:var(--accent-ink, #04211d); font:600 15px system-ui, sans-serif; cursor:pointer;",
                onclick: move |_| shown.set(false),
                "Rig"
            }
        }
    }
}

/// The library and Studio's pages over it.
#[component]
fn Page(opening: Opening) -> Element {
    let name = crate::product::get().name();
    let progress = use_signal(String::new);
    let mut slow = use_signal(|| false);
    use_future(move || async move {
        browser::sleep(SLOW_SECS * 1000).await;
        slow.set(true);
    });
    let mut ready = use_resource(move || {
        let opening = opening.clone();
        let say: library::Progress = Rc::new(move |text| {
            let mut progress = progress;
            progress.set(text);
        });
        async move {
            let work = Box::pin(open(opening, say));
            let limit = Box::pin(browser::sleep(GIVE_UP_SECS * 1000));
            match futures_util::future::select(work, limit).await {
                futures_util::future::Either::Left((done, _)) => done,
                futures_util::future::Either::Right(_) => Err(Refused::Said(format!(
                    "it took longer than {GIVE_UP_SECS} s (last step: {})",
                    progress.peek()
                ))),
            }
        }
    });
    // Asked for again after it couldn't open: tried again.
    let over = try_use_context::<OverRig>();
    use_effect(move || {
        let again = over.is_some_and(|over| (over.asked)() > 1);
        if again && matches!(&*ready.peek(), Some(Err(_))) {
            ready.restart();
        }
    });
    let theme = crate::product::get().theme_css();
    let screen = match &*ready.read() {
        None => rsx! {
            div {
                "data-opening": "",
                role: "status",
                "aria-live": "polite",
                style: "position:fixed; inset:0; background:var(--desk, #000); color:var(--ink-3, #9aa0aa); display:flex; flex-direction:column; gap:8px; align-items:center; justify-content:center; font:15px system-ui, sans-serif; padding:24px; text-align:center;",
                div { "Opening {name}…" }
                div { "data-opening-progress": "", style: "font-size:13px; opacity:.75;", "{progress}" }
                if slow() {
                    div { "data-opening-slow": "", style: "font-size:13px; max-width:28em;", "This is taking longer than it should. If it does not move, reload the page." }
                }
                BackToRig {}
            }
        },
        Some(Err(Refused::SignIn { issuer, callback })) => {
            let (issuer, callback) = (issuer.clone(), callback.clone());
            rsx! {
                div { "data-sign-in": "", style: "position:fixed; inset:0; background:var(--desk, #000); color:var(--ink, #dfe2e8); display:flex; flex-direction:column; gap:18px; align-items:center; justify-content:center; font:15px system-ui, sans-serif; padding:24px; text-align:center;",
                    div { style: "font-size:22px; font-weight:700;", "{name}" }
                    div { style: "color:var(--ink-3, #9aa0aa);", "Sign in to open your setlists." }
                    button {
                        style: "padding:12px 28px; border-radius:999px; border:0; background:var(--accent, #2dd4bf); color:var(--accent-ink, #04211d); font:600 15px system-ui, sans-serif; cursor:pointer;",
                        onclick: move |_| studio_web_assembly::sign_in::begin(&issuer, &callback, &browser::home()),
                        "Sign in"
                    }
                }
            }
        }
        Some(Err(Refused::Said(why))) => rsx! {
            div { "data-opening-failed": "", style: "position:fixed; inset:0; background:var(--desk, #000); color:var(--ink, #dfe2e8); display:flex; flex-direction:column; gap:18px; align-items:center; justify-content:center; font:15px system-ui, sans-serif; padding:24px; text-align:center;",
                div { "{name} couldn't open: {why}" }
                BackToRig {}
            }
        },
        // FastTrackStudio is the hub: its own pages, the Launcher's Chart under a song.
        #[cfg(feature = "hub-pages")]
        Some(Ok(ready)) if crate::product::get().app == launcher_model::navigation::App::FastTrackStudio => {
            rsx! { crate::hub::Hub { ready: ready.clone() } }
        }
        Some(Ok(ready)) => rsx! { Studio { ready: ready.clone() } },
    };
    rsx! {
        // This app's own tokens (launcher-view's theme), under every screen of it.
        style { {theme} }
        {screen}
    }
}

/// What the page holds, as the device link asks for it (src/device.rs).
#[cfg(target_arch = "wasm32")]
struct DevicePage {
    player: Rc<dyn ShowPlayer>,
    store: Rc<studio_web_assembly::Store>,
    order: Signal<Option<RunningOrder>>,
    runtime: Rc<dioxus::core::Runtime>,
}

#[cfg(target_arch = "wasm32")]
impl crate::device::Page for DevicePage {
    fn player(&self) -> &dyn ShowPlayer {
        &*self.player
    }
    fn order(&self) -> Option<RunningOrder> {
        let _inside = dioxus::core::RuntimeGuard::new(self.runtime.clone());
        self.order.peek().clone()
    }
    fn lights(&self, order: &RunningOrder) -> Vec<(setlist::EntryId, launcher_model::SongLights)> {
        launcher_home::song_lights(&library::InMemory(&self.store), order)
    }
    fn now(&self) -> f64 {
        show::now_ms()
    }
}

/// What was edited written to Drive soon, and what came of it said.
#[cfg(feature = "session-pages")]
fn save_sessions(library: &Library, said: Signal<Option<String>>, refresh: impl Fn() + 'static, runtime: Rc<dioxus::core::Runtime>) {
    library::save_soon(library, move |saved| {
        let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
        let mut said = said;
        let elsewhere = matches!(&saved, Ok(saved) if saved.lost + saved.conflicts.len() + saved.copies.len() > 0);
        // A session's edits are on this page alone until they're on Drive.
        match crate::set_editing::wrong(saved, false) {
            Some(why) => said.set(Some(why)),
            // Said while it wasn't saved, and it is now.
            None if said.peek().as_deref().is_some_and(crate::set_editing::says_unsaved) => said.set(None),
            None => {}
        }
        if elsewhere {
            refresh();
        }
    });
}

#[cfg(all(test, feature = "signal-pages"))]
mod tests {
    use headless_window::Headless;

    use super::*;

    /// A window of the tests, its presses in time.
    struct Hand {
        window: Headless,
        now: f64,
    }

    impl Hand {
        fn press(&mut self, selector: &str) {
            let spot = self.window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
            self.window.down(spot, self.now);
            self.window.up(spot, self.now + 40.0);
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..20 {
                self.now += 50.0;
                self.window.settle(self.now);
            }
        }

        fn sees(&self, selector: &str) -> bool {
            self.window.find(selector).is_some()
        }
    }

    #[test]
    fn signals_rig_page_opens_the_setlists_over_the_rig_and_home_is_the_rig_again() {
        let opening = crate::opening::parse("/home", "fixture").expect("an address");
        assert!(opening.wants_rig_first());
        let props = RigAndSetsProps { opening };
        let window = Headless::new(VirtualDom::new_with_props(RigAndSets, props), (1440, 900), 0.0);
        let mut hand = Hand { window, now: 0.0 };
        hand.settle();
        assert!(hand.sees("[data-signal-whole]"), "the rig, at once");
        assert!(!hand.sees("[data-over-rig]"), "nothing opened yet");

        hand.press("[data-foot=way-out]");
        assert!(hand.sees("[data-over-rig=true]"), "the setlists");
        assert!(hand.sees("[data-home-place=Setlists]"));

        hand.press("[data-home-place=Home]");
        assert!(
            hand.sees("[data-signal-whole]") && !hand.sees("[data-over-rig=true]"),
            "Home is the rig"
        );

        hand.press("[data-foot=way-out]");
        assert!(hand.sees("[data-over-rig=true]"), "asked for again");
    }
}
