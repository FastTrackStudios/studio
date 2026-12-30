//! The mixer drawn for a small project built by actions (as the engine's
//! own tests build one), rendered with dioxus-ssr: a strip for every track,
//! and a shut folder hiding what it holds. The strips are one painted
//! widget (`mixer-canvas`), so what's drawn is read from the geometry the
//! mixer publishes. The gestures are pure functions, tested in
//! `mixer-view-model`.

use crate::MixerPanel;
use dioxus::prelude::*;
use mixer::{Input, MixerAction};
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
        MixerAction::SetVolume {
            id: KICK.into(),
            gain: 0.5,
        }
        .into(),
        MixerAction::SetInput {
            id: BASS,
            input: Some(Input::Audio { channel: 2 }),
            port: None,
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
            .apply(&TimelineAction::FoldTrack {
                track: DRUMS,
                folded: true,
            })
            .expect("folds");
        rsx! { MixerPanel { project: project(), timeline, execute: execute(), on_geometry: publish } }
    }
    render(app);
    assert_eq!(strips(), ["Drums", "Bass"], "the kick and the snare are inside the shut folder");
}

#[test]
fn the_masters_mixer_is_its_strip_alone_with_no_tracks() {
    fn app() -> Element {
        rsx! { MixerPanel { project: project(), execute: execute(), height: 800.0, on_geometry: publish, master: true } }
    }
    render(app);
    assert_eq!(strips(), ["MASTER"]);
}

#[test]
fn the_masters_loudness_reads_to_a_tenth_and_silence_as_a_dash() {
    fn app() -> Element {
        let loudness = mixer::Loudness {
            momentary: -13.94,
            short_term: -14.2,
            integrated: -200.0,
            true_peak: -0.4,
        };
        let levels = use_signal(|| {
            vec![(
                mixer::StripId::MASTER,
                mixer::Levels {
                    rms_left: 0.1,
                    hold_left: 0.8,
                    loudness: Some(loudness),
                    ..mixer::Levels::default()
                },
            )]
        });
        let (playhead, playing, length) = (use_signal(|| 0.0_f32), use_signal(|| false), use_signal(|| 60.0));
        let history = use_signal(Default::default);
        rsx! { crate::MasterLoudness { levels, playhead, playing, length, history, reference: Some((true, -4.46)), on_reset: |()| {} } }
    }
    let page = render(app);
    assert!(page.contains("data-meter-scale=\"dBFS\"") && page.contains("-20.0"));
    let reading = |name: &str| {
        let from = page
            .find(&format!("data-reading=\"{name}\""))
            .unwrap_or_else(|| panic!("no {name}: {page}"));
        page[from..].split_once('>').unwrap().1.split_once('<').unwrap().0.to_owned()
    };
    assert_eq!(
        ["integrated", "momentary", "short-term", "true-peak", "matched"].map(reading),
        ["–", "-13.9", "-14.2", "-0.4", "-4.5 dB"]
    );
}

#[test]
fn group_links_and_spill_keep_the_previous_folds() {
    use mixer_view_model::{groups, spill};
    fn song() -> ProjectState {
        let song = project();
        let song = song.apply(&groups::new_group(&song, &[KICK, SNARE]).unwrap().into()).unwrap();
        song.apply(&groups::new_vca(&song, BASS, &[KICK, SNARE]).unwrap().into()).unwrap()
    }
    fn app() -> Element {
        rsx! {crate::components::strip_list::GroupMatrix{project:song(),edit:move |_|{},close:move |_|{}}}
    }
    let page = render(app);
    assert!(page.contains("Volume") && page.contains("Pan") && page.contains("VCA"));
    assert_eq!(page.matches("aria-pressed").count(), 20);
    let song = song();
    let rows = mixer_view_model::strips(&song, None);
    let shown = |scope| {
        spill::shown(&song, &rows, &[DRUMS], scope)
            .0
            .into_iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(None), ["Drums", "Bass"]);
    assert_eq!(shown(Some((BASS, true))), ["Kick", "Snare", "Bass"]);
    assert_eq!(shown(None), ["Drums", "Bass"]);
}
