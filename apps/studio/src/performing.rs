//! The performer's page over this window's set: what its engine says of the
//! performance, the song and the computer. A dock panel on a computer, and
//! the first page of Live on a phone or a tablet.

use dioxus::prelude::*;
use set_performance_view::model::{Given, Health, Song, shown};
use set_performance_view::press::Ask;
use set_playback::{SetPlayback as _, SetPrepared};
use setlist::SetPerformer as _;

use crate::screen::Screen;

/// What's asked of the engine less often than the song moves: how ready the
/// set is and how the computer is.
const SLOW_MS: f64 = 1_000.0;

#[derive(Default)]
struct Slow {
    at: Option<f64>,
    prepared: SetPrepared,
    health: Health,
}

impl Slow {
    fn read(&mut self, engine: &studio_engine::Engine, now: f64) {
        if self.at.is_some_and(|at| (0.0..SLOW_MS).contains(&(now - at))) {
            return;
        }
        self.at = Some(now);
        self.prepared = engine.set_playback().map(|set| set.prepared()).unwrap_or_default();
        self.health = Health {
            lost: engine.device_status().lost,
            dropouts: engine.dropouts(),
            load: engine.audio_load().map(|load| load.round().max(0.0) as u32),
            minutes_left: engine.recording_seconds_left().map(|seconds| seconds / 60),
        };
    }
}

/// `width` px wide till it's drawn; `on_show` opens the Show page.
#[component]
pub(crate) fn PerformerHere(width: f64, on_show: EventHandler<()>) -> Element {
    let screen: Screen = use_context();
    let watched = screen.clone();
    let mut slow = Slow::default();
    let page = use_memo(move || {
        // The engine is asked again as often as its levels are.
        let _ = watched.live_beat.read();
        let hub = watched.platform.hub.as_ref()?.borrow();
        let engine = hub.engine();
        let performance = engine.performer()?.performance()?;
        // What's opening holds the set till it's in: what was said stays.
        if !hub.opening_in_window() {
            slow.read(engine, (watched.platform.now_ms)());
        }
        let songs: Vec<Song> = watched
            .set
            .read()
            .songs
            .iter()
            .map(|song| Song {
                entry: song.entry,
                title: song.title.clone(),
                here: song.here,
            })
            .collect();
        let transport = watched.transport.read();
        Some(shown(&Given {
            performance: &performance,
            songs: &songs,
            project: &watched.project.read(),
            at: f64::from(*watched.playhead.peek()),
            playing: transport.asked_playing,
            metronome: transport.metronome,
            prepared: &slow.prepared,
            health: &slow.health,
            calls: &engine.session_host().calls(),
        }))
    });
    let now_ms = screen.platform.now_ms;
    let now_ms = use_callback(move |()| now_ms());
    rsx! {
        set_performance_view::PerformerPage {
            shown: page,
            width,
            now_ms,
            on_ask: move |ask| match ask {
                Ask::Perform(action) => screen.perform(action),
                Ask::Call(action) => screen.run_action(action.into()),
                Ask::Show => on_show.call(()),
                Ask::Metronome(on) => screen.run_action(transport::TransportAction::SetMetronome { on }.into()),
            },
        }
    }
}

/// The page as a panel on a computer, the Show page a panel beside it.
#[component]
pub(crate) fn PerformerPanel() -> Element {
    let screen: Screen = use_context();
    rsx! {
        PerformerHere { width: 1100.0, on_show: move |()| screen.run_command(key_bindings::Command::ToggleShow) }
    }
}
