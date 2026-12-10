//! The page: the Launcher (`launcher_view::LauncherPage`) at the browser's
//! width, read from Drive (or the made-up library), a song's chart and
//! lyrics under it following where the set is playing. studio-ios's
//! `app`, with the library opened over the network instead of a disk.

use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::{DriveAccess as _, OrgId, ShareToken};
use launcher_model::navigation::{Opened, Tab, Where};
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
    pub player: Rc<dyn ShowPlayer>,
    /// How it was opened, said under the page (the made-up library, a link).
    pub note: Option<String>,
}

impl PartialEq for Ready {
    fn eq(&self, other: &Ready) -> bool {
        self.library == other.library && self.start == other.start && Rc::ptr_eq(&self.player, &other.player)
    }
}

/// The library `opening` asks for, opened.
///
/// # Errors
///
/// Drive refused or couldn't be reached, or the link opens nothing (the words).
pub async fn open(opening: Opening) -> Result<Ready, String> {
    let config = match opening.fixture {
        true => None,
        false => browser::config().await,
    };
    let (drive, mut note) = match &config {
        Some(config) => (AnyDrive::Web(studio_web_assembly::web_drive(&config.drive, opening.share.clone().map(ShareToken))), None),
        None => (AnyDrive::Fake(fixture::drive(browser::today_days())?), Some("The made-up library: no Drive is configured here.".to_owned())),
    };
    let (org, shared) = match &opening.share {
        Some(token) => {
            let shared = drive.open_share(&ShareToken(token.clone())).await.map_err(|why| why.to_string())?;
            (shared.org.id.clone(), Some(shared))
        }
        None => {
            let orgs = drive.orgs().await.map_err(|why| why.to_string())?;
            let org = match &opening.org {
                Some(wanted) => orgs.into_iter().find(|org| org.id.0 == *wanted || org.name == *wanted),
                None => orgs.into_iter().next(),
            };
            (org.ok_or("no organization to open")?.id, None)
        }
    };
    let library = library::open(drive, OrgId(org.0)).await.map_err(|why| why.to_string())?;
    let setlist = match (&shared, &opening.setlist) {
        (Some(shared), _) => Some(library::setlist_at(&library.store, &shared.setlist).ok_or("the link's setlist isn't there")?),
        (None, Some(name)) => library::setlist_named(&library.store, name),
        (None, None) => None,
    };
    if let Some(shared) = &shared {
        note = Some(format!("Shared with you by {} · {:?}", shared.org.name, shared.level).replace("View", "view only"));
    }
    let player: Rc<dyn ShowPlayer> = match opening.follow.as_deref() {
        #[cfg(target_arch = "wasm32")]
        Some(url) => Rc::new(show::RemotePlayer::connect(url)?),
        _ => Rc::new(show::ClockPlayer::default()),
    };
    Ok(Ready { start: opening.at(setlist), library, player, note })
}

/// The page, once its library is open.
#[component]
pub fn Studio(ready: Ready) -> Element {
    let Ready { library, start, player, note } = ready;
    let width = browser::use_width();
    let today = launcher_model::date_of(browser::today_days());
    let store = library.store.clone();
    let mut listed = use_signal({
        let store = store.clone();
        move || library::home(&store, today)
    });
    let mut at = use_signal(Where::default);
    let mut order = use_signal(|| None::<RunningOrder>);
    let session = use_signal(|| None::<SessionFacts>);
    let mut song = use_signal(|| None::<SongSheet>);
    let mut chart = use_signal(|| None::<Rc<SongRead>>);
    let mut said = use_signal(|| None::<String>);
    let mut position = use_signal(|| player.position());
    // Where the song shown is, seconds; negative when it isn't the one playing.
    let mut seconds = use_signal(|| -1.0_f64);
    let read_shown = {
        let store = store.clone();
        move |next: &Where| {
            let read = order.peek().as_ref().and_then(|order| library::read_song(&store, order, next.song));
            song.set(read.as_ref().map(|read| read.sheet.clone()));
            chart.set(read.map(Rc::new));
        }
    };
    let go = {
        let (store, library) = (store.clone(), library.clone());
        let read_shown = read_shown.clone();
        move |next: Where| {
            let was = at.peek().clone();
            match library::setlist_of(&next.stack) {
                Some(id) if order.peek().as_ref().map(|order| &order.id) != Some(&id) => {
                    let opened = library::running_order(&store, &id);
                    // Its songs' sessions fetched, then the order and the song shown read again.
                    if let Some(opened) = opened.clone() {
                        let (store, library, mut read_shown) = (store.clone(), library.clone(), read_shown.clone());
                        spawn(async move {
                            library::fetch_sessions(&library, &opened).await;
                            if order.peek().as_ref().map(|order| &order.id) == Some(&opened.id) {
                                order.set(library::running_order(&store, &opened.id));
                                read_shown(&at.peek().clone());
                            }
                        });
                    }
                    order.set(opened);
                }
                Some(_) => {}
                None => order.set(None),
            }
            if matches!(next.tab(), Some(Tab::Chart | Tab::Lyrics)) && (chart.peek().is_none() || was.song != next.song || was.top() != next.top()) {
                read_shown.clone()(&next);
            }
            if next.top().is_none() {
                listed.set(library::home(&store, today));
            }
            said.set(None);
            at.set(next);
        }
    };
    // Where the page was asked to open, once.
    use_hook({
        let mut go = go.clone();
        move || go(start.clone())
    });
    // Each frame: where the player is, and where the song shown is.
    use_future({
        let player = player.clone();
        move || {
            let player = player.clone();
            async move {
                loop {
                    browser::next_frame().await;
                    let now = show::now_ms();
                    let mut here = player.position();
                    // A song played to its end rolls on to the next (the last stops).
                    if here.playing
                        && let Some(playing) = &here.song
                        && let Some((length, songs)) = order.peek().as_ref().filter(|order| order.id.0 == playing.setlist).and_then(|order| {
                            let songs = order.songs();
                            let length = songs.get(playing.song).and_then(|row| match &row.what {
                                RowKind::Song { length, .. } => *length,
                                _ => None,
                            })?;
                            Some((length, songs.len()))
                        })
                        && here.at(now) >= length
                    {
                        let _ = player.act(&ShowAction::Ended { length, songs });
                        here = player.position();
                    }
                    if *position.peek() != here {
                        position.set(here.clone());
                    }
                    let shown = library::setlist_of(&at.peek().stack).map(|id| SongOf { setlist: id.0, song: at.peek().song });
                    let now_at = if shown.is_some() && here.song == shown { here.at(now) } else { -1.0 };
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
            if shows && matches!(here.tab(), Some(Tab::Chart | Tab::Lyrics)) && here.song != playing.song {
                go.clone()(Where { song: playing.song, ..here });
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
            let wanted = SongOf { setlist: setlist.0.clone(), song: n };
            act.clone()(match here.song == Some(wanted.clone()) {
                true if here.playing => ShowAction::Pause,
                true => ShowAction::Play,
                false => ShowAction::PlayFrom { song: wanted, seconds: 0.0 },
            });
        }
    };
    // Song shown to `seconds`: sought when it's the one playing, else cued there.
    let seek = {
        let (player, act) = (player.clone(), act.clone());
        Callback::new(move |to: f64| {
            let Some(id) = library::setlist_of(&at.peek().stack) else { return };
            let shown = SongOf { setlist: id.0, song: at.peek().song };
            act.clone()(match player.position().song == Some(shown.clone()) {
                true => ShowAction::Seek { seconds: to.max(0.0) },
                false => ShowAction::Cue { song: shown, seconds: to.max(0.0) },
            });
        })
    };
    let on_does = {
        let (mut go, act, listen) = (go.clone(), act.clone(), listen.clone());
        move |does: Does| {
            let index = |from: Option<setlist::EntryId>| from.and_then(|from| order.peek().as_ref()?.songs().iter().position(|row| row.entry == from));
            match does {
                Does::Go(next) => go(next),
                Does::Listen { setlist, from, then } => {
                    let n = index(from).unwrap_or(then.song);
                    go(then);
                    listen.clone()(&setlist, n);
                }
                Does::PlaySetlist { setlist, from, .. } => listen.clone()(&setlist, index(from).unwrap_or(0)),
                Does::Guide => {
                    // Read before acting: acting writes the position.
                    let on = !position.peek().guide;
                    act.clone()(ShowAction::Guide { on });
                }
                Does::Section(by) => {
                    let to = chart.peek().as_ref().and_then(|read| library::section_step(&library::section_starts(&read.page), seconds.peek().max(0.0), by));
                    if let Some(to) = to {
                        seek.call(to);
                    }
                }
                Does::NewProject | Does::Open(_) | Does::Project | Does::LightingSettings | Does::AddPeople => {
                    said.set(Some("Making and editing projects is a desktop Studio's for now: this page reads the set.".to_owned()));
                }
                Does::Nothing => {}
            }
        }
    };
    let shows_playing = library::setlist_of(&at.read().stack).is_some_and(|id| position.read().song.as_ref().is_some_and(|song| song.setlist == id.0));
    let playing = shows_playing && position.read().playing;
    let guide = position.read().guide;
    let tab = at.read().tab();
    let page = match tab {
        Some(tab) if tab.is_lights() => rsx! { crate::lights::LightsTab { tab, realtime: matches!(at.read().top(), Some(Opened::Realtime)), width: width() } },
        Some(Tab::Chart | Tab::Lyrics) => match chart() {
            Some(read) => rsx! { crate::sheet::SheetPage { tab: tab.unwrap_or(Tab::Chart), read, width: launcher_view::page_width(width()), seconds, on_seek: seek } },
            None => rsx! {},
        },
        _ => rsx! {},
    };
    let project = use_memo(move || chart.read().as_ref().map(|read| read.project.clone()).unwrap_or_default());
    let playhead = use_memo(move || seconds().max(0.0) as f32);
    let progress = Some(rsx! {
        progress_view::ProgressBar { project, playhead, on_seek: seek, height: "2.25rem".to_owned(), compact: true }
    });
    rsx! {
        div {
            "data-studio-web": "",
            style: "position:fixed; inset:0; background:#000; display:flex; flex-direction:column;",
            div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;",
                launcher_view::LauncherPage { home: listed, at, order, session, song, width, page, on_does, playing, guide, progress }
            }
            if let Some(words) = said() {
                div { "data-said": "", style: "position:absolute; left:16px; right:16px; bottom:84px; padding:10px 14px; border-radius:12px; background:#24262c; color:#dfe2e8; font:13px system-ui, sans-serif; text-align:center;", onclick: move |_| said.set(None), "{words}" }
            }
            if let Some(note) = note {
                div { "data-note": "", style: "position:absolute; right:12px; top:8px; padding:4px 10px; border-radius:10px; background:#1b1d22cc; color:#9aa0aa; font:11px system-ui, sans-serif; pointer-events:none;", "{note}" }
            }
        }
    }
}

/// Opening: the library being read, or why it can't be.
#[component]
pub fn App() -> Element {
    let opening = use_hook(Opening::from_page);
    let ready = use_resource(move || open(opening.clone()));
    match &*ready.read() {
        None => rsx! {
            div { "data-opening": "", style: "position:fixed; inset:0; background:#000; color:#9aa0aa; display:flex; align-items:center; justify-content:center; font:15px system-ui, sans-serif;", "Opening Studio…" }
        },
        Some(Err(why)) => rsx! {
            div { "data-opening-failed": "", style: "position:fixed; inset:0; background:#000; color:#dfe2e8; display:flex; align-items:center; justify-content:center; font:15px system-ui, sans-serif; padding:24px; text-align:center;", "Studio couldn't open: {why}" }
        },
        Some(Ok(ready)) => rsx! { Studio { ready: ready.clone() } },
    }
}
