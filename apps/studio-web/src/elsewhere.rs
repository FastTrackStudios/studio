//! A song on another of the person's computers, in this page
//! (`docs/devices-and-modes.md`, "The engine on another computer"): it opens
//! like a set of one song ([`elsewhere_view::SET`]), so Chart, Lyrics, Mixer, the arrangement
//! and the transport are the ones every song has. Its copy and its line are
//! `elsewhere-view`'s and `studio-web-assembly`'s; this has them take turns
//! with the page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use drive_access::SignIn;
use elsewhere_view::{Do, Known, SET, Shapes, Song};
use launcher_model::RunningOrder;
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition, SongOf};
use view_shell::Source as _;

use crate::library::SongRead;

/// Whether `set` is the one on another computer.
pub fn is(set: &str) -> bool {
    set == SET
}

/// FastTrackStudio's account server, and the one domain it sends a login for
/// Session back to.
const SERVER: &str = "https://auth.fasttrackstudio.app";
const DOMAIN: &str = "https://session.fasttrackstudio.app";

/// The account server a person signs in at on the page from `origin`: the
/// one its deploy has `named`, else ours, on Session's own domain. None:
/// nobody can, and a code is the way to a computer.
pub fn account(named: Option<&str>, origin: &str) -> Option<SignIn> {
    let issuer = named.or_else(|| (origin == DOMAIN).then_some(SERVER))?;
    (!issuer.is_empty()).then(|| SignIn {
        issuer: issuer.into(),
        client_id: "session".into(),
    })
}

/// On the callback page: whether the issuer came back with a login that puts
/// this browser on its person's account. Then the page is on its way back.
pub async fn came_back(account: Option<&(SignIn, String)>) -> bool {
    #[cfg(target_arch = "wasm32")]
    if let Some((server, callback)) = account {
        let here = studio_web_assembly::elsewhere::Elsewhere::here(crate::engine::engine_base());
        return here.came_back(server, callback, &crate::browser::home()).await;
    }
    let _ = account;
    false
}

/// What the page knows of the computers, and what it asks of them.
pub type LineTo = (ReadSignal<Known>, EventHandler<Do>);

/// How high [`Over`] is.
pub const OVER_PX: u32 = 56;

/// Over a wide page's views of the song, for the page has no window's title
/// strip: the transport, `progress` (the song's bar) and the line. The space
/// bar plays and stops.
#[component]
pub fn Over(
    project: ReadSignal<project::ProjectState>,
    playhead: ReadSignal<f32>,
    playing: bool,
    progress: Element,
    line: LineTo,
    on_play: Callback<()>,
    on_seek: EventHandler<f64>,
) -> Element {
    crate::browser::use_space(on_play);
    let song = use_memo(move || progress_view_model::song(&project.read()));
    let at = move || f64::from(*playhead.peek());
    let presses = app_frame::transport::Presses {
        back: EventHandler::new(move |()| on_seek.call(progress_view_model::back(&song.peek(), at()))),
        play: EventHandler::new(move |()| on_play.call(())),
        stop: EventHandler::new(move |()| {
            if playing {
                on_play.call(());
            }
        }),
        record: None,
        forward: EventHandler::new(move |()| {
            if let Some(next) = progress_view_model::forward(&song.peek(), at()) {
                on_seek.call(next);
            }
        }),
    };
    let shown = app_frame::transport::Shown {
        playing,
        ..Default::default()
    };
    let (known, on) = line;
    let known = known.read();
    rsx! {
        div { "data-over": "", style: "position:absolute; inset:0 0 auto 0; height:{OVER_PX}px; box-sizing:border-box; display:flex; align-items:center; gap:16px; padding:0 16px; background:#0b0c0f; border-bottom:1px solid #1c1c21;",
            app_frame::transport::TransportPill { shown, presses }
            div { style: "flex:1; min-width:0;", {progress} }
            if let Some(there) = known.there.clone() {
                div { style: "flex:none; width:330px;", elsewhere_view::SongLine { there, on } }
            }
        }
    }
}

/// The song there, for the views: the same one while `opened` is.
#[derive(Clone)]
pub struct SongThere {
    pub song: Rc<RefCell<Song>>,
    pub shapes: Arc<Shapes>,
    opened: u32,
}

impl SongThere {
    /// Which of the songs opened this is.
    pub fn opened(&self) -> u32 {
        self.opened
    }
}

impl PartialEq for SongThere {
    fn eq(&self, other: &SongThere) -> bool {
        self.opened == other.opened && Rc::ptr_eq(&self.song, &other.song)
    }
}

/// Whether the copy of the song here is kept up with that computer's. One
/// whose Session was started again has a document with nothing in it, and
/// says so before it says which song it has open: the copy isn't to become
/// that.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Keeps {
    #[default]
    Up,
    /// The line went, or came back: not before it says which song it has
    /// open, or until then.
    Waits { until_ms: f64 },
    /// The song isn't open there any more: the copy stays as it was.
    Not,
}

impl Keeps {
    /// The longest that's waited for, once the line is back.
    const SAYS_WITHIN_MS: f64 = 5_000.0;

    /// The line is there again, or has gone.
    #[must_use]
    pub fn line(self, up: bool, now_ms: f64) -> Keeps {
        match self {
            Keeps::Not => Keeps::Not,
            _ => Keeps::Waits {
                until_ms: if up { now_ms + Self::SAYS_WITHIN_MS } else { f64::INFINITY },
            },
        }
    }

    /// It says whether it has a song open, to a page at one of its songs or
    /// not.
    #[must_use]
    pub fn said(is_open: bool, at_a_song: bool) -> Keeps {
        if at_a_song && !is_open { Keeps::Not } else { Keeps::Up }
    }

    #[must_use]
    pub fn is_up(self, now_ms: f64) -> bool {
        match self {
            Keeps::Up => true,
            Keeps::Waits { until_ms } => now_ms > until_ms,
            Keeps::Not => false,
        }
    }
}

/// How the page's part of it is, a signal for each thing drawn.
#[derive(Clone)]
pub struct Away {
    pub known: Signal<Known>,
    /// The song, once all of it is here.
    pub there: Signal<Option<SongThere>>,
    /// Its chart and facts, read again once a change of it has rested.
    pub read: Signal<Option<Rc<SongRead>>>,
    /// Counts the songs that came: the page goes to each.
    pub came: Signal<u32>,
    /// The browser gives no sound until someone presses.
    pub silent: Signal<bool>,
    #[cfg(target_arch = "wasm32")]
    sits: Rc<sitting::Sitting>,
}

/// The page's one, made with it; `account` is where its person may sign in,
/// and the way back.
pub fn use_away(account: Option<(SignIn, String)>) -> Away {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = account;
    let (known, there, read) = (use_signal(Known::default), use_signal(|| None), use_signal(|| None));
    let (came, silent) = (use_signal(|| 0), use_signal(|| false));
    use_hook(|| Away {
        known,
        there,
        read,
        came,
        silent,
        #[cfg(target_arch = "wasm32")]
        sits: sitting::Sitting::here(
            sitting::Signals {
                known,
                there,
                read,
                came,
                silent,
            },
            account,
        ),
    })
}

impl Away {
    /// Do it; `known` says how it went.
    pub fn act(&self, asked: Do) {
        #[cfg(target_arch = "wasm32")]
        self.sits.act(asked);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = asked;
    }

    /// Once a frame.
    pub fn tick(&self, now_ms: f64) {
        #[cfg(target_arch = "wasm32")]
        self.sits.tick(now_ms);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = now_ms;
    }

    /// The set of one song it opens as.
    pub fn order(&self) -> Option<RunningOrder> {
        let known = self.known.peek();
        let there = known.there.as_ref().filter(|there| there.inside)?;
        let title = there.open.clone()?;
        Some(RunningOrder::of_one(setlist::SetlistId(SET.into()), there.name.clone(), title))
    }
}

/// What plays the page: what it always was, or the computer whose song was
/// asked for last.
pub struct Either {
    here: Rc<dyn ShowPlayer>,
    away: Away,
    onto_away: Cell<bool>,
    /// The position said last: the same is said until it's no longer true, so
    /// nothing is drawn again for nothing.
    said: RefCell<ShowPosition>,
}

/// A song's place said is moved once it's this far off, seconds.
const OFF: f64 = 0.015;

impl Either {
    pub fn new(here: Rc<dyn ShowPlayer>, away: Away) -> Either {
        Either {
            here,
            away,
            onto_away: Cell::new(false),
            said: RefCell::default(),
        }
    }

    /// The song that came is what's played from now on, as it plays there.
    pub fn go_there(&self) {
        if self.here.position().playing && !self.here.is_remote() {
            let _ = self.here.act(&ShowAction::Pause);
        }
        self.onto_away.set(true);
    }

    /// Whether it's that computer's song that's played.
    pub fn is_there(&self) -> bool {
        self.there().is_some()
    }

    fn there(&self) -> Option<SongThere> {
        self.onto_away.get().then(|| self.away.there.peek().clone()).flatten()
    }
}

/// `last` while it's still true of a song at `seconds` at `now`, else that.
fn still(last: &ShowPosition, now: f64, seconds: f64, playing: bool) -> ShowPosition {
    let song = Some(SongOf {
        setlist: SET.into(),
        song: 0,
    });
    if last.song == song && last.playing == playing && (last.at(now) - seconds).abs() < OFF {
        return last.clone();
    }
    ShowPosition {
        song,
        seconds,
        stamp: now,
        playing,
        ..ShowPosition::default()
    }
}

impl ShowPlayer for Either {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        use transport::TransportAction as Move;
        if let ShowAction::PlayFrom { song, .. } | ShowAction::Cue { song, .. } = action {
            match is(&song.setlist) {
                true => self.go_there(),
                false => {
                    if let Some(there) = self.there().filter(|there| there.song.borrow().shown().playing) {
                        let _ = there.song.borrow_mut().execute(Move::Stop.into(), 0.0);
                    }
                    self.onto_away.set(false);
                }
            }
        }
        let Some(there) = self.there() else { return self.here.act(action) };
        let seek = |seconds: f64| Move::Seek { seconds };
        let moves = match *action {
            ShowAction::PlayFrom { seconds, .. } => vec![seek(seconds), Move::Play],
            ShowAction::Cue { seconds, .. } | ShowAction::Seek { seconds } => vec![seek(seconds)],
            ShowAction::Play => vec![Move::Play],
            ShowAction::Pause => vec![Move::Stop],
            // The guide is that computer's own, and its song ends itself.
            ShowAction::Guide { .. } | ShowAction::Ended { .. } => Vec::new(),
        };
        let mut song = there.song.borrow_mut();
        for step in moves {
            // One that couldn't be said shows by the line, which is down.
            if song.execute(step.into(), 0.0).is_err() {
                break;
            }
        }
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        let Some(there) = self.there() else { return self.here.position() };
        let now = crate::show::now_ms();
        let (seconds, playing) = {
            let song = there.song.borrow();
            (song.playhead(now), song.shown().playing)
        };
        let next = still(&self.said.borrow(), now, seconds, playing);
        *self.said.borrow_mut() = next.clone();
        next
    }

    fn renumbered(&self, to: usize) {
        if self.there().is_none() {
            self.here.renumbered(to);
        }
    }

    fn is_remote(&self) -> bool {
        self.there().is_some() || self.here.is_remote()
    }
}

/// How the line is, over the song's pages while it's not as it should be. A
/// thumb's pages (`touched`) say that themselves, and have their transport
/// where this stands: there it's under the song's name, and only about the
/// sound.
#[component]
pub fn Notice(known: Signal<Known>, silent: Signal<bool>, touched: ReadSignal<bool>) -> Element {
    let words = use_memo(move || {
        let known = known.read();
        let there = known.there.as_ref().filter(|there| there.inside)?;
        let up = there.line == elsewhere_view::Line::Up && there.rates_differ.is_none() && there.opening.is_none();
        match (up, silent()) {
            (false, _) => (!touched()).then(|| elsewhere_view::line(there)),
            (true, true) => Some("Tap to hear it".to_owned()),
            (true, false) => None,
        }
    });
    // Both ends each time: a window made narrow keeps what it isn't told to let go.
    let at = if touched() {
        "top:calc(68px + env(safe-area-inset-top, 0px)); bottom:auto;"
    } else {
        "top:auto; bottom:calc(152px + env(safe-area-inset-bottom, 0px));"
    };
    rsx! {
        if let Some(words) = words() {
            div {
                "data-away-notice": "",
                role: "status",
                style: "position:absolute; left:50%; transform:translateX(-50%); {at} z-index:30; padding:9px 16px; border-radius:999px; background:#34343c; color:#fff; font:600 13px system-ui, sans-serif; white-space:nowrap; pointer-events:none; box-shadow:0 6px 24px rgba(0,0,0,.45);",
                "{words}"
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod sitting;

#[cfg(test)]
mod together;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_closed_there_stays_here_as_it_was() {
        let gone = Keeps::Up.line(false, 1_000.0);
        assert!(!gone.is_up(1e9), "nothing to keep up with");
        let back = gone.line(true, 2_000.0);
        assert!(!back.is_up(2_100.0), "what it has now may be an empty song");
        assert!(back.is_up(7_100.0), "it never says: as before");
        assert!(Keeps::said(true, true).is_up(2_100.0), "the line alone was gone");
        let closed = Keeps::said(false, true);
        assert!(!closed.is_up(1e9));
        assert_eq!(closed.line(false, 3_000.0).line(true, 4_000.0), Keeps::Not, "and gone once more");
        assert!(Keeps::said(false, false).is_up(0.0), "only looked at");
    }

    #[test]
    fn a_browser_signs_in_on_sessions_own_domain_or_where_the_deploy_says() {
        let issuer = |named, origin| account(named, origin).map(|server| server.issuer);
        assert_eq!(issuer(None, DOMAIN).as_deref(), Some(SERVER));
        assert_eq!(issuer(None, "https://elsewhere.example"), None, "no login is sent back there");
        assert_eq!(issuer(Some(""), DOMAIN), None);
        let own = "http://127.0.0.1:8080";
        assert_eq!(issuer(Some(own), "http://127.0.0.1:9000").as_deref(), Some(own));
    }

    #[test]
    fn a_place_said_stands_until_its_no_longer_true() {
        let first = still(&ShowPosition::default(), 1_000.0, 12.0, true);
        assert_eq!((first.at(1_500.0), first.playing), (12.5, true));
        assert_eq!(still(&first, 1_500.0, 12.51, true), first, "within what nobody sees");
        let moved = still(&first, 1_500.0, 12.4, true);
        assert_eq!((moved.seconds, moved.stamp), (12.4, 1_500.0), "the sound was late");
        assert!(!still(&first, 1_500.0, 12.5, false).playing);
    }
}
