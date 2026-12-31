//! The Takes page over this window's song: its passes, its armed inputs and
//! what the engine says of them and of the recording disk. A dock panel on a
//! computer, and Record's Takes page on a phone or a tablet.

use dioxus::prelude::*;
use mixer::StripId;
use recording::Recorder;
use recording_view::TakesPage;
use recording_view::model::{Late, Machine, shown};
use recording_view::press::Ask;
use timeline_view_model::Edit;

use crate::screen::Screen;

/// How often the inputs' lateness and the disk are asked for, ms.
const SLOW_MS: f64 = 1_000.0;

/// What the engine says of itself now.
fn machine(engine: &studio_engine::Engine, project: &project::ProjectState) -> Machine {
    let status = engine.device_status();
    let settings = engine.device_settings().recording;
    let device = status.latency.input_frames + status.latency.output_frames;
    let late = |track| {
        let rate = status.config?.rate.hz();
        Some(Late {
            track,
            ms: f64::from(device.saturating_add(engine.monitored_late(track))) * 1_000.0 / f64::from(rate),
            why: engine.monitor_route(track).reason,
        })
    };
    Machine {
        late: mixer_view_model::strips(project, None)
            .into_iter()
            .filter(|strip| !strip.is_folder && strip.armed)
            .filter_map(|strip| match strip.id {
                StripId::Track(track) => late(track),
                StripId::Master(_) => None,
            })
            .collect(),
        budget_ms: settings.monitor_ms,
        seconds_left: engine.recording_seconds_left(),
        low_seconds: u64::from(settings.warn_minutes) * 60,
        depth: match (settings.pcm16, settings.pcm24) {
            (true, _) => "16-bit",
            (false, true) => "24-bit",
            (false, false) => "32-bit",
        },
    }
}

/// `width` px wide till it's drawn.
#[component]
pub(crate) fn TakesHere(width: f64) -> Element {
    let screen: Screen = use_context();
    let watched = screen.clone();
    let project = screen.project;
    let mut slow = (None::<f64>, Machine::default());
    let mut recorder = Recorder::Idle;
    let page = use_memo(move || {
        // The engine is asked again as often as its levels are.
        let _ = watched.live_beat.read();
        let project = watched.project.read();
        if let Some(hub) = watched.platform.hub.as_ref() {
            let hub = hub.borrow();
            // What's opening holds the song till it's in: what was said stays.
            if !hub.opening_in_window() {
                let engine = hub.engine();
                recorder = engine.recorder_state();
                let now = (watched.platform.now_ms)();
                if slow.0.is_none_or(|at| !(0.0..SLOW_MS).contains(&(now - at))) {
                    slow = (Some(now), machine(engine, &project));
                }
            }
        }
        shown(&project, &recorder, &slow.1)
    });
    rsx! {
        TakesPage {
            project,
            shown: page,
            width,
            on_ask: move |ask| match ask {
                Ask::Edit(actions) => screen.run(Edit::Together(actions)),
                Ask::Hear { lanes, from } => {
                    screen.run(Edit::Together(lanes));
                    screen.run_actions(vec![
                        transport::TransportAction::Seek { seconds: from }.into(),
                        transport::TransportAction::Play.into(),
                    ]);
                }
                Ask::Record => screen.toggle_recording(),
                Ask::Restart => {
                    screen.run_action(recording::RecorderAction::RestartRecording.into());
                    screen.follow_transport();
                }
            },
        }
    }
}
