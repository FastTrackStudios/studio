//! The mixer drawn for a small project built by actions (as the engine's
//! own tests build one), rendered with dioxus-ssr: a strip for every track,
//! and a shut folder hiding what it holds. The strips are one painted
//! widget (`mixer-canvas`), so what's drawn is read from the geometry the
//! mixer publishes. The gestures are pure functions, tested in
//! `mixer-view-model`.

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

thread_local! {
    static PUBLISHED: std::cell::RefCell<Option<std::sync::Arc<tool::Geometry>>> = const { std::cell::RefCell::new(None) };
}

fn publish(geometry: std::sync::Arc<tool::Geometry>) {
    PUBLISHED.with(|published| *published.borrow_mut() = Some(geometry));
}

/// The names of the strips the last render published, left to right.
fn strips() -> Vec<String> {
    PUBLISHED.with(|published| {
        let geometry = published.borrow().clone().expect("the mixer published what it draws");
        geometry
            .of_kind("strip")
            .filter_map(|strip| strip.fields.iter().find(|(name, _)| name == "name").map(|(_, value)| value.clone()))
            .filter_map(|value| match value {
                tool::Value::Text(text) => Some(text.to_string()),
                _ => None,
            })
            .collect()
    })
}

#[test]
fn every_track_gets_a_strip_with_its_values() {
    fn app() -> Element {
        // Tall enough that the strip keeps its input section.
        rsx! { MixerPanel { project: project(), execute: execute(), height: 800.0, on_geometry: publish } }
    }
    render(app);
    assert_eq!(strips(), ["Drums", "Kick", "Snare", "Bass"], "a strip for every track, in order");
    // (The dB readout is the pack's to show: FTS's strip shows it while the
    // fader is held. What the strip hands it is held in `components::strip`'s
    // own test.)
    // (What the strip says, its input named or dropped on a short strip, is
    // painted by Frame into the window's scene, which SSR doesn't render:
    // held in `components::strip`'s own tests.)
}

#[test]
fn a_folder_shut_in_the_timeline_hides_its_tracks() {
    fn app() -> Element {
        let timeline = Timeline::default()
            .apply(&TimelineAction::FoldTrack { track: DRUMS, folded: true })
            .expect("folds");
        rsx! { MixerPanel { project: project(), timeline, execute: execute(), on_geometry: publish } }
    }
    render(app);
    assert_eq!(strips(), ["Drums", "Bass"], "the kick and the snare are inside the shut folder");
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
