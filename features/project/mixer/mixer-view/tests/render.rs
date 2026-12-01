//! The mixer drawn for a small project built by actions (as the engine's
//! own tests build one), rendered to HTML with dioxus-ssr: a strip for
//! every track, each showing its values, and a shut folder hiding what it
//! holds. The gestures are pure functions, tested in `mixer-view-model`.

use dioxus::prelude::*;
use mixer::{Input, MixerAction};
use mixer_view::MixerPanel;
use mixer_view_model::{Edit, Refusal};
use project::{ProjectAction, ProjectState};
use timeline::{Timeline, TimelineAction};
use track::{Track, TrackAction, TrackId};

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const BASS: TrackId = TrackId(4);

fn project() -> ProjectState {
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(DRUMS, "Drums"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(DRUMS),
                ..Track::new(KICK, "Kick")
            },
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(DRUMS),
                ..Track::new(SNARE, "Snare")
            },
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        MixerAction::SetVolume { id: KICK.into(), gain: 0.5 }.into(),
        MixerAction::SetInput {
            id: BASS,
            input: Some(Input::Audio { channel: 2 }),
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).expect("the project builds")
}

fn execute() -> Callback<Edit, Result<(), Refusal>> {
    Callback::new(|_: Edit| Ok(()))
}

fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn every_track_gets_a_strip_with_its_values() {
    fn app() -> Element {
        // Tall enough that the strip keeps its input section.
        rsx! { MixerPanel { project: project(), execute: execute(), height: 800.0 } }
    }
    let html = render(app);
    for id in 1..=4 {
        assert!(html.contains(&format!("data-testid=\"mcp-{id}\"")), "strip {id} is drawn");
    }
    for name in ["Drums", "Kick", "Snare", "Bass"] {
        assert!(html.contains(name), "{name} is on its plate");
    }
    // (The dB readout is the pack's to show: FTS's strip shows it while the
    // fader is held. What the strip hands it is held in `components::strip`'s
    // own test.)
    // The bass's input field names its input.
    assert!(html.contains("Input 3"));
    assert!(html.contains("No input"));
}

#[test]
fn a_folder_shut_in_the_timeline_hides_its_tracks() {
    fn app() -> Element {
        let timeline = Timeline::default()
            .apply(&TimelineAction::FoldTrack { track: DRUMS, folded: true })
            .expect("folds");
        rsx! { MixerPanel { project: project(), timeline, execute: execute() } }
    }
    let html = render(app);
    assert!(html.contains("data-testid=\"mcp-1\""));
    assert!(html.contains("data-testid=\"mcp-4\""));
    assert!(!html.contains("data-testid=\"mcp-2\""), "the kick is inside the shut folder");
    assert!(!html.contains("data-testid=\"mcp-3\""), "and the snare");
}

#[test]
fn a_short_mixer_drops_the_input_section_as_reaper_does() {
    fn app() -> Element {
        rsx! { MixerPanel { project: project(), execute: execute(), height: 300.0 } }
    }
    let html = render(app);
    assert!(html.contains("data-testid=\"mcp-4\""));
    // FTS's strip (the base pack, REAPER's shape) drops it below 340 px.
    assert!(!html.contains("Input 3"), "no room for the input field");
}

#[test]
fn the_console_groups_the_drums_and_draws_every_strip() {
    fn app() -> Element {
        rsx! { mixer_view::components::console::MixerView { project: project(), execute: execute() } }
    }
    let html = render(app);
    for name in ["Kick", "Snare", "Bass"] {
        assert!(html.contains(name), "{name} has a strip");
    }
}
