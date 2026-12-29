//! The views' gestures (pure functions in their view models, each tested
//! there) through the app's wiring: the edit a gesture makes goes to the
//! window's one `execute`, as a named action, and the document, the
//! person's presence or the engine's transport changes.

use super::common;

use common::{Room, Window, engine};
use dioxus::prelude::*;
use item::{Item, ItemId};
use mixer::StripId;
use mixer_view_model::gesture::{Feel, drag_gain, drag_volume, toggle_mute};
use project::{Project, ProjectState};
use timeline_view_model::gesture::{seek, select_item, zoom_by};
use track::{Track, TrackId};
use transport::Transport;

fn opened() -> (Room, Window) {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let window = Window::open(cody, Some(room.hub.clone()));
    (room, window)
}

#[test]
fn a_fader_drag_changes_the_document_and_what_the_engine_plays() {
    let (mut room, mut window) = opened();
    // Grabbed at unity, dragged 30 pixels up.
    let edit = drag_volume(StripId::Track(TrackId(1)), 1.0, 100.0, 70.0, false, Feel::DEFAULT);
    window.does(|screen| screen.run(edit.into()));
    room.pump();
    let wanted = drag_gain(1.0, 100.0, 70.0, false, Feel::DEFAULT);
    assert!(wanted > 1.0, "up raises it");
    let studio = window.screen.studio().clone();
    assert_eq!(
        studio.borrow().project().mixer.strip(TrackId(1)).gain,
        wanted,
        "the document has the fader's gain"
    );
    assert_eq!(
        room.engine.project.state().mixer.strip(TrackId(1)).gain,
        wanted,
        "and the engine plays it"
    );
}

#[test]
fn a_strip_button_is_the_mixer_action_it_shows() {
    let (_room, mut window) = opened();
    let strip = mixer_view_model::strips(&window.screen.studio().borrow().project(), None)
        .into_iter()
        .find(|strip| strip.id == StripId::Track(TrackId(1)))
        .expect("the drums' strip");
    window.does(|screen| screen.run(toggle_mute(&strip).into()));
    assert!(window.screen.studio().borrow().project().mixer.strip(TrackId(1)).muted);
}

#[test]
fn a_click_on_an_item_selects_it_in_this_persons_presence() {
    let (_room, mut window) = opened();
    window.does(|screen| screen.run(select_item(Some(ItemId(10)), false)));
    let studio = window.screen.studio().clone();
    assert_eq!(studio.borrow().timeline().presence.items, [ItemId(10)]);
    assert!(
        studio.borrow().presence().timeline.items.contains(&ItemId(10)),
        "and it's in what others are sent"
    );
}

/// The click is the transport's seek, and the engine takes it.
#[test]
fn a_click_on_the_ruler_is_a_seek_the_engine_accepts() {
    let (_room, mut window) = opened();
    // 80 pixels in at 40 pixels a second.
    window.does(|screen| seek(80.0, 40.0).into_iter().for_each(|edit| screen.run(edit)));
    assert_eq!(window.screen.studio().borrow().timeline().presence.edit_cursor, 2.0);
    assert_eq!(
        window.does(|screen| screen.refused.peek().clone()),
        None,
        "the engine accepted the seek"
    );
}

/// And the playhead goes there, on the next block.
#[test]
fn a_click_on_the_ruler_moves_the_engines_playhead() {
    let (room, mut window) = opened();
    room.engine.render_wav(256).expect("a first block");
    window.does(|screen| seek(80.0, 40.0).into_iter().for_each(|edit| screen.run(edit)));
    // The seek is applied on the next block's first frame, and the
    // transport's state is read back as that block left it.
    room.engine.render_wav(256).expect("a block");
    let state = room.engine.transport.state();
    let at = state.rate.seconds(state.position_at(room.engine.transport.now())).0;
    assert!((at - 2.0).abs() < 1e-6, "the playhead is at 2 s: {at}");
}

#[test]
fn zooming_is_this_windows_view_only() {
    let (_room, mut window) = opened();
    let view = window.screen.studio().borrow().timeline().view.clone();
    window.does(|screen| screen.run(zoom_by(&view, 1.25)));
    let studio = window.screen.studio().clone();
    assert_eq!(studio.borrow().timeline().view.zoom, view.zoom * 1.25);
    assert_eq!(
        studio.borrow().presence().timeline,
        studio.borrow().timeline().presence,
        "zoom isn't presence"
    );
}

/// An offline engine whose inputs hear its output 400 frames late (no
/// sound card), a session in `folder`, the metronome off.
fn recording_engine(folder: &std::path::Path) -> std::sync::Arc<studio_engine::Engine> {
    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        loopback: Some(audio_device::Latency {
            input_frames: 100,
            output_frames: 300,
        }),
        ..studio_engine::Config::default()
    })
    .expect("an offline engine");
    engine.new_session(folder).expect("a session");
    engine
        .transport
        .execute(transport::TransportAction::SetMetronome { on: false })
        .unwrap();
    std::sync::Arc::new(engine)
}

/// The record button, with one track armed from its strip: a take appears
/// on that track in this person's project, and in a second person's.
#[test]
fn the_record_button_records_the_armed_track_and_both_people_get_the_take() {
    let folder = tempfile::tempdir().unwrap();
    let engine = recording_engine(folder.path());
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Vox"), Track::new(TrackId(2), "Gtr")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine.clone(), 0);
    let cody = room.join(1, "Cody");
    let carter = room.join(2, "Carter");
    cody.borrow_mut().set_recorder(engine.clone());
    room.pump();
    // The Session screenset: the arrangement (its mixer closed; the strip's
    // gesture runs on the project all the same).
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Session");
    // The input, then the strip's arm button (the mixer's gesture).
    window.does(|screen| {
        screen.run_action(actions::Action::from(mixer::MixerAction::SetInput {
            id: TrackId(1),
            input: Some(mixer::Input::Audio { channel: 0 }),
            port: None,
        }))
    });
    let strip = mixer_view_model::strips(&cody.borrow().project(), None)
        .into_iter()
        .find(|strip| strip.id == StripId::Track(TrackId(1)))
        .expect("the vocal's strip");
    window.does(|screen| screen.run(mixer_view_model::gesture::toggle_arm(&strip).expect("a track arms").into()));
    room.pump();
    window.tick();
    let shown = window.does(|screen| *screen.transport.peek());
    assert_eq!((shown.armed, shown.recording), (1, false), "the bar says one armed");
    // (The transport's big buttons are hidden for now: their state is the
    // window's `transport`, checked here.)

    window.does(|screen| screen.toggle_recording());
    assert!(
        window.does(|screen| screen.transport.peek().recording),
        "the bar shows it recording"
    );
    engine.render_wav(12_000).expect("a quarter second");
    window.does(|screen| screen.toggle_recording());
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None, "nothing refused");
    // The engine's step goes out as the hub announces it (each frame does).
    room.hub.borrow_mut().announce();
    room.pump();
    window.tick();
    assert!(!window.does(|screen| screen.transport.peek().recording));

    for (who, studio) in [("Cody", &cody), ("Carter", &carter)] {
        let project = studio.borrow().project();
        let takes: Vec<&Item> = project.items.on(TrackId(1)).collect();
        assert_eq!(takes.len(), 1, "{who} has the take on the armed track");
        assert_eq!(takes[0].kind, "audio");
        assert_eq!(project.items.on(TrackId(2)).count(), 0, "{who}: nothing on the unarmed one");
    }
}

/// The transport bar's Arm: the selected tracks armed, then disarmed.
#[test]
fn the_bars_arm_button_arms_the_selected_tracks() {
    let (mut room, mut window) = opened();
    window.does(|screen| {
        screen.run_action(actions::Action::from(timeline::TimelineAction::SelectTracks {
            tracks: vec![TrackId(1)],
            how: timeline::Pick::Only,
        }))
    });
    window.does(|screen| screen.toggle_arm_selected());
    room.pump();
    assert!(window.screen.studio().borrow().project().mixer.strip(TrackId(1)).armed);
    assert!(room.engine.project.state().mixer.strip(TrackId(1)).armed, "and the engine's");
    window.does(|screen| screen.toggle_arm_selected());
    assert!(!window.screen.studio().borrow().project().mixer.strip(TrackId(1)).armed);
}

/// A computer with these MIDI ports and no recorder.
struct Ports(mixer::ListedPorts);

impl crate::studio::Recording for Ports {
    fn work_out(
        &self,
        _: project::ProjectState,
        _: &actions::Action,
        _: &studio_engine::Stop,
    ) -> Result<studio_engine::WorkedOut, actions::Refusal> {
        unreachable!("nothing is worked out here")
    }
    fn read_edit(&self, _: project::ProjectState, _: &actions::Action) -> Result<serde_json::Value, actions::Refusal> {
        unreachable!("nothing is read here")
    }
    fn start(&self, _: recording::RecordMode, _: session::Author, _: bool) -> Result<f64, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn over(&self, _: session::Author) -> bool {
        false
    }
    fn finish(
        &self,
        _: (project::ProjectState, Option<u64>),
        _: session::Author,
        _: &mut dyn FnMut(Vec<project::ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn recording(&self) -> bool {
        false
    }
    fn serve(&self, _: actions::Request) -> Result<Option<serde_json::Value>, actions::Refusal> {
        Ok(None)
    }
    fn input_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn input_devices(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
    fn midi_ports(&self, _: bool) -> Option<mixer::ListedPorts> {
        Some(self.0.clone())
    }
}

/// The Keys track's row, drawn as elements over what the window knows of
/// the MIDI ports (the arrangement paints the same row on its canvas).
#[component]
fn KeysRow() -> Element {
    let screen = use_hook(|| crate::screen::Screen::of(&consume_context()));
    crate::screen::use_input_sources(&screen);
    let project = screen.studio().borrow().project().clone();
    rsx! { timeline_view::TrackPanel { project, execute: |_| Ok(()) } }
}

/// A track's row names its keyboard, and says so when it isn't on this
/// computer (#1633); one picked by its number alone (an agent's
/// `mixer.set_input`) is kept as the keyboard listed there.
#[test]
fn a_track_s_row_says_its_keyboard_is_missing() {
    let port = |name: &str| mixer::MidiPort::new(format!("in:{name}"), name);
    let numbered = |port| mixer::MixerAction::SetInput {
        id: TrackId(1),
        input: Some(mixer::Input::Midi {
            device: Some(0),
            channel: None,
        }),
        port,
    };
    let joined = |listed: &[&str]| {
        let engine = engine();
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        engine.project.execute_all(song.building_actions()).expect("the song builds");
        engine
            .project
            .execute(numbered(Some(port("Keystation"))).into())
            .expect("its input");
        // An armed row shows its input.
        engine
            .project
            .execute(
                mixer::MixerAction::SetRecordArm {
                    id: TrackId(1),
                    armed: true,
                }
                .into(),
            )
            .expect("arms");
        let mut room = Room::new(engine, 0);
        let cody = room.join(1, "Cody");
        let inputs = listed.iter().map(|name| port(name)).collect();
        cody.borrow_mut().set_recorder(std::sync::Arc::new(Ports(mixer::ListedPorts {
            inputs,
            outputs: Vec::new(),
        })));
        room.pump();
        (room, cody)
    };
    let row = |listed: &[&str]| {
        let (room, cody) = joined(listed);
        let mut dom = VirtualDom::new(KeysRow).with_root_context(common::platform(cody, Some(room.hub.clone()), "Session"));
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    };
    let there = row(&["Launchpad", "Keystation"]);
    assert!(
        there.contains("title=\"Keystation\""),
        "named, though another is listed first: {there}"
    );
    let gone = row(&["Launchpad"]);
    assert!(gone.contains("title=\"Missing: Keystation\""), "said on its row: {gone}");

    let (room, cody) = joined(&["Launchpad"]);
    let mut window = Window::open_on(cody, Some(room.hub.clone()), "Session");
    window.does(|screen| screen.run_action(numbered(None).into()));
    let kept = window.screen.studio().borrow().project().mixer.ports(TrackId(1)).input.clone();
    assert_eq!(kept, Some(port("Launchpad")));
}
