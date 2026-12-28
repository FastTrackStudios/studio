//! A song on another of the person's computers, in this page
//! (`docs/devices-and-modes.md`, "The engine on another computer"): it opens
//! like a set of one song ([`SET`]), so Chart, Lyrics, Mixer, the arrangement
//! and the transport are the ones every song has. Its copy and its line are
//! `elsewhere-view`'s and `studio-web-assembly`'s; this has them take turns
//! with the page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use elsewhere_view::{Do, Known, Shapes, Song};
use launcher_model::{Row, RowKind, RunningOrder};
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition, SongOf};
use view_shell::Source as _;

use crate::library::SongRead;

/// The set a song elsewhere is in: a word that says nothing about it, for the
/// address bar has it.
pub const SET: &str = "another-computer";

/// Whether `set` is the one on another computer.
pub fn is(set: &str) -> bool {
    set == SET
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

/// The page's one, made with it.
pub fn use_away() -> Away {
    let (known, there, read) = (use_signal(Known::default), use_signal(|| None), use_signal(|| None));
    let (came, silent) = (use_signal(|| 0), use_signal(|| false));
    use_hook(|| Away {
        known,
        there,
        read,
        came,
        silent,
        #[cfg(target_arch = "wasm32")]
        sits: sitting::Sitting::here(sitting::Signals {
            known,
            there,
            read,
            came,
            silent,
        }),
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
        Some(RunningOrder {
            id: setlist::SetlistId(SET.into()),
            name: there.name.clone(),
            rows: vec![Row {
                entry: setlist::EntryId(0),
                what: RowKind::Song {
                    number: 1,
                    artist: None,
                    key: None,
                    tempo: None,
                    // Not said: the set doesn't end it, that computer does.
                    length: None,
                    folder: None,
                },
                title,
                notes: String::new(),
                segue: false,
                art: None,
            }],
            detail: String::new(),
            venue: String::new(),
            notes: String::new(),
            cued: false,
            facts: launcher_model::SetFacts::default(),
            teams: Vec::new(),
            lights: Vec::new(),
            rigs: Vec::new(),
        })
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

/// How the line is, over the song's pages while it's not as it should be.
#[component]
pub fn Notice(known: Signal<Known>, silent: Signal<bool>) -> Element {
    let words = use_memo(move || {
        let known = known.read();
        let there = known.there.as_ref().filter(|there| there.inside)?;
        let up = there.line == elsewhere_view::Line::Up && there.rates_differ.is_none() && there.opening.is_none();
        match (up, silent()) {
            (false, _) => Some(elsewhere_view::line(there)),
            (true, true) => Some("Tap to hear it".to_owned()),
            (true, false) => None,
        }
    });
    rsx! {
        if let Some(words) = words() {
            div {
                "data-away-notice": "",
                role: "status",
                style: "position:absolute; left:50%; transform:translateX(-50%); bottom:calc(152px + env(safe-area-inset-bottom, 0px)); z-index:30; padding:9px 16px; border-radius:999px; background:#34343c; color:#fff; font:600 13px system-ui, sans-serif; white-space:nowrap; pointer-events:none; box-shadow:0 6px 24px rgba(0,0,0,.45);",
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
    fn a_place_said_stands_until_its_no_longer_true() {
        let first = still(&ShowPosition::default(), 1_000.0, 12.0, true);
        assert_eq!((first.at(1_500.0), first.playing), (12.5, true));
        assert_eq!(still(&first, 1_500.0, 12.51, true), first, "within what nobody sees");
        let moved = still(&first, 1_500.0, 12.4, true);
        assert_eq!((moved.seconds, moved.stamp), (12.4, 1_500.0), "the sound was late");
        assert!(!still(&first, 1_500.0, 12.5, false).playing);
    }
}
