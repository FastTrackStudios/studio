//! The Session set on a phone or a tablet: `session-touch`'s pages over the
//! same [`SessionSource`] the desktop's views use, kept from tab to tab. Edits
//! are saved once the hand rests, not at each step of a drag.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::device_mode::DeviceMode;
use launcher_model::navigation::Tab;
use launcher_model::{RowKind, RunningOrder};
use project::ProjectState;
use session_touch::undo::History;
use session_touch::{Page, SetSong, Touch, TouchSession};
use show_position::SongOf;
use timeline_view_model::Edit;
use view_shell::Source;

use crate::session_view::{Keep, Played, SessionSource};
use crate::show::now_ms;

/// An edit is saved this long after the last one, ms.
const REST_MS: f64 = 500.0;
/// The meters are read this often, ms.
const METER_MS: f64 = 45.0;

/// What a thumb's pages need besides the song: the set, and this device.
#[derive(Clone, PartialEq)]
pub struct Touched {
    pub width: f64,
    pub songs: Vec<SetSong>,
    pub on_open: EventHandler<usize>,
    pub mode: DeviceMode,
    pub on_mode: EventHandler<DeviceMode>,
}

/// Past this width there is room for two panes.
const WIDE: f64 = 720.0;

/// Whether the Session set is a thumb's at `width`: a phone's or an
/// upright tablet's, or any tablet a finger points at.
pub fn is_touched(width: f64) -> bool {
    width <= 900.0 || (width <= 1400.0 && crate::browser::touched())
}

/// The set's songs as its list says them.
pub fn set_songs(order: &RunningOrder) -> Vec<SetSong> {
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
}

fn page_of(tab: Tab) -> Page {
    match tab {
        Tab::Mixer => Page::Mixer,
        Tab::Editor => Page::Arrange,
        Tab::SessionFx => Page::Record,
        _ => Page::Play,
    }
}

/// What's edited and not yet saved: the session before it, the session now,
/// and when it was.
type Unsaved = Rc<RefCell<Option<(ProjectState, ProjectState, f64)>>>;

fn save(unsaved: &Unsaved, keep: Option<&Keep>) {
    let taken = unsaved.borrow_mut().take();
    if let (Some((was, project, _)), Some(keep)) = (taken, keep) {
        keep(&was, &project);
    }
}

#[component]
pub fn TouchedSession(tab: Tab, project: ProjectState, song: SongOf, played: Played, touch: Touched) -> Element {
    let unsaved = use_hook(Unsaved::default);
    // The latest props, for what outlives a render (the frames, the save).
    let latest = use_hook(|| Rc::new(RefCell::new(played.clone())));
    *latest.borrow_mut() = played.clone();
    let source = use_hook({
        let unsaved = unsaved.clone();
        let (project, song, played) = (project.clone(), song.clone(), played.clone());
        move || {
            let keep: Keep = Rc::new(move |was: &ProjectState, project: &ProjectState| {
                let mut unsaved = unsaved.borrow_mut();
                let first = unsaved.take().map_or_else(|| was.clone(), |(first, ..)| first);
                *unsaved = Some((first, project.clone(), now_ms()));
            });
            Rc::new(RefCell::new(SessionSource::new(
                project,
                song,
                Played {
                    keep: Some(keep),
                    ..played
                },
            )))
        }
    });
    let history = use_hook(|| Rc::new(RefCell::new(History::default())));
    let mut shown = use_signal(|| project.clone());
    let mut playhead = use_signal(|| source.borrow().playhead(now_ms()));
    let mut playing = use_signal(|| source.borrow().shown().playing);
    let mut looping = use_signal(|| false);
    let mut levels = use_signal(Vec::new);
    let mut songs = use_signal(|| touch.songs.clone());
    let mut open = use_signal(|| song.song);
    if *songs.peek() != touch.songs {
        songs.set(touch.songs.clone());
    }
    if *open.peek() != song.song {
        open.set(song.song);
    }
    // Changed on another device and read again: shown, unless this one has
    // edits still to save (their save says what became of it).
    let handed = use_hook(|| Rc::new(RefCell::new(project.clone())));
    if *handed.borrow() != project {
        *handed.borrow_mut() = project.clone();
        if unsaved.borrow().is_none() && *shown.peek() != project {
            source.borrow_mut().read_again(project.clone());
            *history.borrow_mut() = History::default();
            shown.set(project.clone());
        }
    }
    use_future({
        let (source, unsaved, latest) = (source.clone(), unsaved.clone(), latest.clone());
        move || {
            let (source, unsaved, latest) = (source.clone(), unsaved.clone(), latest.clone());
            async move {
                let metered = Cell::new(0.0);
                loop {
                    crate::browser::next_frame().await;
                    let now = now_ms();
                    source.borrow_mut().tick(now);
                    let (at, on) = (source.borrow().playhead(now), source.borrow().shown());
                    if (*playhead.peek() - at).abs() > 1e-4 {
                        playhead.set(at);
                    }
                    if *playing.peek() != on.playing {
                        playing.set(on.playing);
                    }
                    if *looping.peek() != on.looping {
                        looping.set(on.looping);
                    }
                    if now - metered.get() > METER_MS {
                        metered.set(now);
                        let read = latest.borrow().levels.clone().map(|read| read()).unwrap_or_default();
                        if *levels.peek() != read {
                            levels.set(read);
                        }
                    }
                    let rested = unsaved.borrow().as_ref().is_some_and(|(.., at)| now - at > REST_MS);
                    if rested {
                        let keep = latest.borrow().keep.clone();
                        save(&unsaved, keep.as_ref());
                    }
                }
            }
        }
    });
    // Left with an edit just made: saved now.
    use_drop({
        let (unsaved, latest) = (unsaved.clone(), latest.clone());
        move || save(&unsaved, latest.borrow().keep.as_ref())
    });
    let run = use_callback({
        let (source, history) = (source.clone(), history.clone());
        move |edit: Edit| {
            let before = source.borrow().project().clone();
            let step = match &edit {
                Edit::Project(action) => Some(action.clone()),
                _ => None,
            };
            if source.borrow_mut().execute(edit, now_ms()).is_err() {
                return;
            }
            if let Some(action) = step {
                history.borrow_mut().did(&before, &action);
                shown.set(source.borrow().project().clone());
            }
        }
    });
    let undo = use_callback({
        let (source, history) = (source.clone(), history.clone());
        move |back: bool| {
            let actions = history.borrow_mut().step(back);
            if !actions.is_empty() && source.borrow_mut().execute(Edit::Together(actions), now_ms()).is_ok() {
                shown.set(source.borrow().project().clone());
            }
        }
    });
    let held = use_callback(move |on: bool| history.borrow_mut().hold(on));
    let on_open = touch.on_open;
    let go = use_callback(move |n: usize| on_open.call(n));
    let recording = use_signal(|| false);
    use_context_provider(|| Touch {
        project: shown.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: looping.into(),
        levels: levels.into(),
        songs: songs.into(),
        song: open.into(),
        run,
        held,
        open: go,
        undo,
        // A browser records nothing yet.
        record: None,
        recording: recording.into(),
        now_ms,
    });
    let Touched { width, mode, on_mode, .. } = touch;
    rsx! {
        TouchSession { page: page_of(tab), width, wide: width > WIDE, extra: rsx! { launcher_view::ModeSwitch { mode, on_mode } } }
    }
}
