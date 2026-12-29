//! The Session set on a phone or a tablet: `session-touch`'s pages over this
//! window's own session ([`Screen`]), its engine, its history and its
//! recorder.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use effect_chains::BlockId;
use launcher_model::RowKind;
use launcher_model::phone_page::SessionPage;
use launcher_view::InLauncher;
use session_touch::{Page, SetSong, Touch, TouchSession};
use setlist::PerformAction;
use timeline_view_model::Edit;

use crate::screen::Screen;

/// Whether the Session set is a thumb's pages here: the phone app at any
/// size (an iPad too), or a window as narrow as a phone.
pub fn is_touched(width: f64) -> bool {
    cfg!(feature = "phone") || width <= launcher_view::PHONE_WIDTH
}

fn page_of(page: SessionPage) -> Page {
    match page {
        SessionPage::Arrangement => Page::Play,
        SessionPage::Mixer => Page::Mixer,
        SessionPage::Editor => Page::Arrange,
        SessionPage::Fx => Page::Record,
    }
}

#[component]
pub fn TouchedSession(page: SessionPage, width: f64) -> Element {
    let screen: Screen = use_context();
    let launcher: InLauncher = use_context();
    let playhead = use_memo({
        let screen = screen.clone();
        move || f64::from((screen.playhead)())
    });
    let shown = screen.transport;
    let playing = use_memo(move || shown.read().playing);
    let looping = use_memo(move || shown.read().looping);
    let recording = use_memo(move || shown.read().recording);
    let songs = use_memo(move || {
        launcher.order.read().as_ref().map_or_else(Vec::new, |order| {
            let key = |what: &RowKind| match what {
                RowKind::Song { key, .. } => key.clone().unwrap_or_default(),
                _ => String::new(),
            };
            order
                .songs()
                .iter()
                .map(|row| SetSong {
                    title: row.title.clone(),
                    key: key(&row.what),
                })
                .collect()
        })
    });
    let set = screen.set;
    // The song the engine has, else the one the page is on.
    let sets = screen.setlists;
    let song = use_memo(move || {
        let current = set.read().current;
        let order = launcher.order.read();
        // Entries are numbered within their set: another may be shown.
        let order = order
            .as_ref()
            .filter(|order| sets.read().iter().any(|listed| listed.shown && listed.id == order.id));
        let loaded = order
            .as_ref()
            .and_then(|order| order.songs().iter().position(|row| Some(row.entry) == current));
        loaded.unwrap_or(launcher.at.read().song)
    });
    let run = use_callback({
        let screen = screen.clone();
        move |edit: Edit| screen.run(edit)
    });
    let undo = use_callback({
        let screen = screen.clone();
        move |back: bool| {
            screen.run_action(
                if back {
                    project::HistoryAction::Undo
                } else {
                    project::HistoryAction::Redo
                }
                .into(),
            )
        }
    });
    let record = use_callback({
        let screen = screen.clone();
        move |()| screen.toggle_recording()
    });
    let open = use_callback({
        let screen = screen.clone();
        move |n: usize| {
            let entry = launcher
                .order
                .peek()
                .as_ref()
                .and_then(|order| Some((order.id.clone(), order.songs().get(n)?.entry)));
            let (Some((setlist, entry)), Some(hub)) = (entry, screen.platform.hub.clone()) else {
                return;
            };
            if setlist.0 == elsewhere_view::SET {
                return;
            }
            let mut refused = screen.refused;
            let mut hub = hub.borrow_mut();
            // Entries are numbered within their set.
            let action = if hub.sets().shown.as_ref() == Some(&setlist) {
                PerformAction::GoToSong { entry }
            } else if *playing.peek() {
                refused.set(Some("Another setlist is playing: stop it first".to_owned()));
                return;
            } else {
                PerformAction::OpenSetlist {
                    setlist,
                    from: Some(entry),
                }
            };
            if let Err(why) = hub.perform_apart(action, (screen.platform.now_ms)()) {
                refused.set(Some(why.to_string()));
            }
        }
    });
    let held = use_callback({
        let screen = screen.clone();
        move |on: bool| screen.platform.studio.borrow_mut().drag(on)
    });
    // Left for another page with a finger still down: that drag is over.
    use_drop({
        let screen = screen.clone();
        move || screen.platform.studio.borrow_mut().drag(false)
    });
    let now_ms = screen.platform.now_ms;
    let far = crate::machines::use_far();
    // What the recordings look like, from this device's engine: it asks the
    // other computer for a song that's there.
    let store = use_hook(|| screen.peak_store().map(|(peaks, _)| peaks));
    let looks = store.is_some();
    let shaped = use_callback(move |id: media::MediaId| store.as_ref().and_then(|store| media::PeakStore::peaks(&**store, id)));
    let version = screen.peaks;
    let again = use_callback(|()| crate::machines::open_again());
    // What an effect shows of itself, from this device's engine; what it said
    // last while the engine changes its mix.
    let hub = screen.platform.hub.clone();
    let listens = hub.is_some();
    let last = use_hook(|| Rc::new(RefCell::new(None)));
    let of = use_callback(move |id: BlockId| {
        let feeds = hub.as_ref()?.borrow().engine().effect_feeds(id.0);
        let mut last = last.borrow_mut();
        match feeds {
            Ok(feeds) => *last = feeds.map(|feeds| (id, feeds)),
            Err(_) if last.as_ref().is_some_and(|(of, _)| *of != id) => *last = None,
            Err(_) => {}
        }
        last.as_ref().map(|(_, feeds)| feeds.clone())
    });
    let beat = screen.live_beat;
    // "Listen" plays a set by its references: its tracks are one press away.
    let hearing = screen.hearing;
    let by_reference = use_memo(move || hearing().is_reference());
    let hear = use_callback({
        let screen = screen.clone();
        move |by| screen.choose_link_mode(crate::link_mode::Choice::Reference(by))
    });
    use_context_provider(|| Touch {
        project: screen.project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: looping.into(),
        levels: screen.levels.into(),
        songs: songs.into(),
        song: song.into(),
        run,
        held,
        open,
        undo,
        record: Some(record),
        recording: recording.into(),
        far: far.into(),
        heard: Some(session_touch::Heard {
            by_reference: by_reference.into(),
            hear,
        }),
        again,
        shapes: looks.then(|| session_touch::Shapes {
            of: shaped,
            version: version.into(),
        }),
        effects: session_touch::Effects {
            parameters: |processor| {
                let name = processor.strip_prefix("fts:").unwrap_or_default();
                let mut found = signal_view::builtin::for_panel(name).processors;
                found.pop().map(|processor| processor.parameters).unwrap_or_default()
            },
            response: eq_view::registered::response,
        },
        live: listens.then(|| session_touch::Live { of, beat: beat.into() }),
        now_ms,
    });
    rsx! {
        div { "data-home-session": "touch", style: "position:absolute; inset:0;",
            TouchSession {
                page: page_of(page), width, wide: width > launcher_view::PHONE_WIDTH,
                extra: rsx! { crate::machines::Elsewhere { always: true } },
                under: rsx! { crate::machines::Elsewhere { always: false } },
            }
        }
    }
}
