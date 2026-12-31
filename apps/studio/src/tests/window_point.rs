//! `session point` reaches whatever a mouse can use in the window: a window
//! point off the arrangement's lanes and the mixer's strips, or an element
//! named by its attributes (`[data-title-drag=tempo]`), is pressed, moved,
//! let go and double-clicked through the window's own document, as the
//! mouse's events, and answers with the actions the window ran. Drawn by
//! Blitz, as the desktop window is.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use project::{Project as _, ProjectState};
use serde_json::Value;
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use tool::{Button, Held};
use track::{Track, TrackId};

use super::common::{Room, engine, now_ms};
use crate::screen::{Platform, Screen, WindowSize};
use crate::studio::{Source, Studio};

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// Cody, with a song of two tracks.
fn person() -> (Room, Rc<RefCell<Studio>>) {
    let engine = engine();
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    (room, cody)
}

/// The window as the desktop shells it: its title bar and window buttons.
#[derive(Props, Clone)]
struct ShelledProps {
    platform: Platform,
    size: (f64, f64),
}

impl PartialEq for ShelledProps {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
    }
}

#[allow(non_snake_case)]
fn Shelled(props: ShelledProps) -> Element {
    let size = props.size;
    use_context_provider(|| app_shell::ui::ViewportSize(Signal::new(size)));
    rsx! { crate::hosted::Hosted { platform: props.platform.clone(), title: "Session — Cody".to_owned() } }
}

/// Cody's window on `screenset`, drawn by Blitz in the shell, its document
/// handed to its pointer as the desktop window hands over its own.
fn drawn(studio: Rc<RefCell<Studio>>, screenset: &str) -> (headless_window::Headless, Screen) {
    draw_with_hub(studio, screenset, None)
}
pub(crate) fn draw_with_hub(
    studio: Rc<RefCell<Studio>>,
    screenset: &str,
    hub: Option<Rc<RefCell<crate::hub::Hub>>>,
) -> (headless_window::Headless, Screen) {
    draw_with_home(studio, screenset, hub, None)
}

/// As [`draw_with_hub`], with Home's folders: a window that opens songs.
pub(crate) fn draw_with_home(
    studio: Rc<RefCell<Studio>>,
    screenset: &str,
    hub: Option<Rc<RefCell<crate::hub::Hub>>>,
    home: Option<Rc<crate::launcher::Places>>,
) -> (headless_window::Headless, Screen) {
    draw_at(studio, screenset, hub, home, (1600, 900))
}

pub(crate) fn draw_at(
    studio: Rc<RefCell<Studio>>,
    screenset: &str,
    hub: Option<Rc<RefCell<crate::hub::Hub>>>,
    home: Option<Rc<crate::launcher::Places>>,
    size: (u32, u32),
) -> (headless_window::Headless, Screen) {
    let slot = Rc::new(RefCell::new(None));
    let platform = Platform {
        kind: "headless",
        studio,
        hub,
        now_ms,
        next_frame: never,
        screen: slot.clone(),
        screenset: screenset.into(),
        presents: false,
        keeps_time: true,
        themes: None,
        keymaps: None,
        control: None,
        home,
    };
    let vdom = VirtualDom::new_with_props(
        Shelled,
        ShelledProps {
            platform: platform.clone(),
            size: (f64::from(size.0), f64::from(size.1)),
        },
    )
    .with_root_context(platform)
    .with_root_context(WindowSize(size.0, size.1));
    let mut window = headless_window::Headless::new(vdom, size, 0.0);
    window.settle(16.0);
    window.settle_until_quiet(32.0, std::time::Duration::from_millis(50), std::time::Duration::from_millis(500));
    // Painting tells each widget the size layout gave it (the arrangement's lanes).
    let _ = window.pixels();
    window.settle(48.0);
    let screen = slot.borrow().clone().expect("the window made its screen");
    screen.window_pointer.attach(window.document());
    (window, screen)
}

/// A place as `session point` reads it.
pub(crate) fn place(words: &str) -> Target {
    crate::window_pointer::element_target(words).unwrap_or_else(|| Target::parse(words).expect("a place"))
}

fn press(at: &str, clicks: u8) -> PointerInput {
    PointerInput::Press {
        at: place(at),
        held: Held::NONE,
        button: Button::Left,
        clicks,
    }
}

fn move_to((x, y): (f64, f64)) -> PointerInput {
    PointerInput::Move {
        to: Target::Window { x, y },
        held: Held::NONE,
    }
}

fn release() -> PointerInput {
    PointerInput::Release {
        at: None,
        held: Held::NONE,
    }
}

/// One step of a pointing, as the window takes it in on a frame, the frame
/// after drawn.
pub(crate) fn step(window: &mut headless_window::Headless, screen: &Screen, input: PointerInput, at_ms: f64) -> Value {
    let pointed = window.in_runtime(|| screen.from(Source::AgentPointer, || crate::control::point_in(screen, input)));
    window.settle(at_ms);
    pointed.unwrap_or_else(|why| panic!("the step was refused: {why}"))
}

/// A gesture's steps in turn: what each answered, and everything they ran.
fn gesture(window: &mut headless_window::Headless, screen: &Screen, inputs: Vec<PointerInput>) -> (Vec<Value>, String) {
    let steps: Vec<Value> = inputs
        .into_iter()
        .zip(1..)
        .map(|(input, frame)| step(window, screen, input, 16.0 * f64::from(frame) + 100.0))
        .collect();
    let ran = steps
        .iter()
        .flat_map(|step| step["committed"].as_array().cloned().unwrap_or_default())
        .map(|action| action.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    (steps, ran)
}

/// The middle of what `selector` finds.
fn middle(window: &headless_window::Headless, selector: &str) -> (f64, f64) {
    let (x, y) = window.middle(selector).unwrap_or_else(|| {
        let mut drawn: Vec<String> = window
            .tree()
            .elements
            .iter()
            .flat_map(|element| element.attrs.iter().map(|(name, _)| name.clone()))
            .collect();
        drawn.sort();
        drawn.dedup();
        panic!("{selector} is drawn; what is: {drawn:?}")
    });
    (f64::from(x), f64::from(y))
}

#[test]
fn the_title_bars_tempo_is_dragged_up_by_an_agents_pointer() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Session");
    let tempo_now = || cody.borrow().project().tempo.bpm;
    assert_eq!(tempo_now(), 120.0);
    let tempo = middle(&window, "[data-title-drag=tempo]");
    let (steps, ran) = gesture(
        &mut window,
        &screen,
        vec![
            press("[data-title-drag=tempo]", 1),
            move_to((tempo.0, tempo.1 - 15.0)),
            move_to((tempo.0, tempo.1 - 30.0)),
            release(),
        ],
    );
    assert_eq!(steps[0]["on"], "window", "{steps:?}");
    assert_eq!(steps[0]["under"]["data-title-drag"], "tempo", "pressed on the tempo: {steps:?}");
    assert!(ran.contains("set_song_tempo"), "each step up set the song's tempo: {ran}");
    assert!(tempo_now() > 125.0, "some ten steps up: {}", tempo_now());
    super::common::run(&cody, project::HistoryAction::Undo).expect("a step to undo");
    assert_eq!(tempo_now(), 120.0, "the drag is one step");
}

/// A soloed track out of sight silences the song: how many are soloed is said
/// beside the transport, which stays where it is, and a press clears them.
#[test]
fn what_is_soloed_is_said_beside_the_transport_and_cleared_there() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Session");
    let clock = window.find("[data-title-clock]").expect("the transport");
    assert!(window.find("[data-soloed]").is_none(), "nothing is soloed");
    for id in [TrackId(1), TrackId(2)] {
        window.in_runtime(|| screen.run_action(mixer::MixerAction::SetSolo { id, soloed: true }.into()));
    }
    window.settle(100.0);
    let _ = window.pixels();
    let (left, _, wide, _) = window.find("[data-soloed=\"2\"]").expect("both are said");
    let panels = window.find("[data-title-button=editor]").expect("the panels' buttons");
    let back = window.find("[data-title-button=back]").expect("the transport");
    assert!(
        left > panels.0 + panels.2 && left + wide < back.0,
        "between the panels and the transport"
    );
    assert_eq!(window.find("[data-title-clock]"), Some(clock), "which stays where it is");
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("toolbars");
    std::fs::create_dir_all(&out).expect("a folder for the picture");
    headless_window::write_png(&out.join("soloed.png"), &window.pixels()).expect("pictured");
    gesture(&mut window, &screen, vec![press("[data-soloed]", 1), release()]);
    assert!(!cody.borrow().project().mixer.soloing(), "cleared");
    assert!(window.find("[data-soloed]").is_none(), "and gone");
}

/// The title bar's progress button (#1402): a press shows the progress
/// bar and lights the button, a second hides it. The bar renders before
/// the dock is built, and the button kept the dock it rendered with
/// (none), so it did nothing and never lit.
#[test]
fn the_progress_bars_button_shows_and_hides_it() {
    let lit = |window: &headless_window::Headless| window.find("[data-title-button=progress][data-lit=true]").is_some();
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody, "Session");
    assert!(window.find("[data-title-button=mixer]").is_some(), "the panels' buttons are drawn");
    assert!(
        window.find("[data-title-button=fx]").is_none(),
        "the effect chain has none: it's in the View menu"
    );
    let top = |screen: &Screen| screen.dock().expect("the dock is built").space().edges.top.shown;
    assert_ne!(
        window.in_runtime(|| top(&screen)),
        dock_model::dockspace::Shown::Open,
        "hidden to begin with"
    );
    let (steps, _) = gesture(&mut window, &screen, vec![press("[data-title-button=progress]", 1), release()]);
    assert_eq!(steps[0]["under"]["data-title-button"], "progress", "{steps:?}");
    window.settle(400.0);
    assert_eq!(
        window.in_runtime(|| top(&screen)),
        dock_model::dockspace::Shown::Open,
        "the press shows it"
    );
    assert!(lit(&window), "and lights the button");
    gesture(&mut window, &screen, vec![press("[data-title-button=progress]", 1), release()]);
    window.settle(600.0);
    assert_ne!(
        window.in_runtime(|| top(&screen)),
        dock_model::dockspace::Shown::Open,
        "a second press hides it"
    );
    assert!(!lit(&window));
}

/// A value typed over a fader (#878, #853): Alt-double-click opens a field
/// over its readout, its level shown in it; `-6` and Enter set it, one
/// edit; what isn't a level is refused and the field stays.
#[test]
fn a_faders_level_is_typed_over_it() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Edit");
    let alt = Held { alt: true, ..Held::NONE };
    let double = PointerInput::Press {
        at: place("mixer.fader[track=Drums]"),
        held: alt,
        button: Button::Left,
        clicks: 2,
    };
    let (steps, ran) = gesture(&mut window, &screen, vec![double.clone()]);
    assert!(
        ran.contains("type_volume") || window.find("[data-strip-entry]").is_some(),
        "the field opened: {steps:?}"
    );
    window.settle(200.0);
    assert!(window.find("[data-strip-entry=Volume]").is_some(), "a field over the fader");
    let gain = |cody: &Rc<RefCell<Studio>>| cody.borrow().project().mixer.strip(TrackId(1)).gain;
    // Empty, its level shown in it (0.0 dB): what's typed replaces it.
    for key in ["l", "o", "u", "d", "Enter"] {
        window.key(key, 300.0);
    }
    window.settle(400.0);
    assert_eq!(gain(&cody), 1.0, "`loud` isn't a level");
    assert!(window.find("[data-strip-entry=Volume]").is_some(), "the field stays, refused");
    for key in ["Backspace", "Backspace", "Backspace", "Backspace", "-", "6", "Enter"] {
        window.key(key, 500.0);
    }
    window.settle(600.0);
    let db = 20.0 * gain(&cody).log10();
    assert!((db + 6.0).abs() < 0.01, "set to -6 dB: {db}");
    assert!(window.find("[data-strip-entry]").is_none(), "and the field gone");
    // Typed, then something else pressed instead of Enter: it's set too.
    let _ = gesture(&mut window, &screen, vec![double]);
    window.settle(1_000.0);
    for key in ["Backspace", "Backspace", "Backspace", "Backspace", "-", "1", "2"] {
        window.key(key, 1_100.0);
    }
    let _ = gesture(&mut window, &screen, vec![press("[data-title-button=progress]", 1), release()]);
    window.settle(1_400.0);
    let db = 20.0 * gain(&cody).log10();
    assert!((db + 12.0).abs() < 0.01, "set to -12 dB: {db}");
    assert!(window.find("[data-strip-entry]").is_none(), "and the field gone");
}

/// A fader held goes on past the mixer's edge, up over the lanes, and is
/// written where it's let go of, once.
#[test]
fn a_fader_is_dragged_on_past_the_mixers_edge() {
    use project::Project as _;
    let (mut room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Edit");
    let strip = || cody.borrow().project().mixer.strip(TrackId(1)).gain;
    let half = mixer::MixerAction::SetVolume {
        id: mixer::StripId::Track(TrackId(1)),
        gain: 0.1,
    };
    window.in_runtime(|| screen.run_action(half.into()));
    window.settle(200.0);
    let (steps, _) = gesture(&mut window, &screen, vec![press("mixer.fader[track=Drums]", 1), release()]);
    let at = |n: usize| steps[0]["at"][n].as_f64().expect("where it was pressed") as f32;
    let (x, y) = (at(0), at(1));
    let lanes = middle(&window, "[data-pointer-capture=lanes]");
    window.down((x, y), 1_000.0);
    window.move_to((x, y - 10.0), true, 1_020.0);
    window.settle(1_040.0);
    window.move_to((lanes.0 as f32, lanes.1 as f32), true, 1_060.0);
    window.settle(1_080.0);
    assert!((strip() - 0.1).abs() < 1e-9, "still in the hand: {}", strip());
    window.move_to((lanes.0 as f32, y - 60.0), true, 1_100.0);
    window.up((lanes.0 as f32, y - 60.0), 1_120.0);
    window.settle(1_400.0);
    let there = strip();
    assert!(there > 0.1, "written where it was let go of: {there}");
    room.pump();
    let document = room.engine.project.state();
    assert_eq!(document.mixer.strip(TrackId(1)).gain, there, "in the engine's too");
}

/// Let go of over another window, which never says so: the pointer coming
/// back with no button down holds nothing, and the fader stays where the
/// hand last had it.
#[test]
fn a_fader_let_go_of_elsewhere_isnt_dragged_on() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Edit");
    let level = || cody.borrow().project().mixer.strip(TrackId(1)).gain;
    let half = mixer::MixerAction::SetVolume {
        id: mixer::StripId::Track(TrackId(1)),
        gain: 0.1,
    };
    window.in_runtime(|| screen.run_action(half.into()));
    window.settle(200.0);
    let (steps, _) = gesture(&mut window, &screen, vec![press("mixer.fader[track=Drums]", 1), release()]);
    let at = |n: usize| steps[0]["at"][n].as_f64().expect("where it was pressed") as f32;
    let (x, y) = (at(0), at(1));
    window.down((x, y), 1_000.0);
    window.move_to((x, y - 10.0), true, 1_020.0);
    window.move_to((x, y - 30.0), true, 1_040.0);
    window.settle(1_060.0);
    window.move_to((x, y + 40.0), false, 2_000.0);
    window.settle(2_020.0);
    let there = level();
    assert!(there > 0.1, "written where the hand last had it: {there}");
    window.move_to((x, y - 60.0), false, 2_040.0);
    window.settle(2_060.0);
    assert_eq!(level(), there, "and nothing drags it on");
}

/// A control told that its edit was refused shows what's there again.
#[test]
fn a_refused_edit_is_said_to_the_control_that_asked() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody, "Edit");
    let mut to = |track: u64| {
        let gone = mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(track)),
            gain: 0.5,
        };
        window.in_runtime(|| screen.answered(|screen| screen.run_action(gone.into())))
    };
    assert!(to(9_999).is_err());
    assert_eq!(to(1), Ok(()), "the refusal before it is over");
}

#[test]
fn a_dock_divider_dragged_by_an_agents_pointer_is_one_split_share() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody, "Edit");
    let divider = middle(&window, "[data-dock-divider]");
    let row = window.find("[data-dock-divider][data-axis=row]").is_some();
    let by = |(x, y): (f64, f64), n: f64| if row { (x - n, y) } else { (x, y - n) };
    let (steps, ran) = gesture(
        &mut window,
        &screen,
        vec![
            press("[data-dock-divider]", 1),
            move_to(by(divider, 20.0)),
            move_to(by(divider, 40.0)),
            release(),
        ],
    );
    assert_eq!(steps[0]["on"], "window", "{steps:?}");
    assert!(
        ran.contains("set_split_share"),
        "the divider let go is the dock's action: {ran} {steps:#?}"
    );
}

#[test]
fn a_track_managers_mute_switch_is_clicked_by_an_agents_pointer() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Session");
    window.in_runtime(|| {
        screen.run_action(
            workspace::DockAction::TogglePanelKind {
                kind: key_bindings::command::TRACK_MANAGER.to_owned(),
            }
            .into(),
        )
    });
    window.settle(50.0);
    assert!(window.find("[data-track-manager]").is_some(), "the Track Manager is open");
    let (steps, ran) = gesture(&mut window, &screen, vec![press("[data-switch=mute]", 1), release()]);
    assert_eq!(steps[0]["under"]["data-switch"], "mute", "{steps:?}");
    assert!(!ran.is_empty(), "the switch ran an action: {steps:?}");
    let muted = cody
        .borrow()
        .project()
        .tracks
        .all()
        .iter()
        .any(|track| cody.borrow().project().mixer.strip(track.id).muted);
    assert!(muted, "a track is muted: {ran}");
}

#[test]
fn a_template_dragged_from_the_browser_onto_the_lanes_is_inserted() {
    thread_local! {
        static EDITS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Click")], []);
        rsx! {
            div { style: "position:absolute; left:0; top:0; width:1400px; height:700px; display:flex; flex-direction:column;",
            timeline_view::ArrangementView {
                project: song,
                timeline: timeline::Timeline::default(),
                play_position: play,
                execute: Callback::new(|edit: timeline_view_model::Edit| {
                    EDITS.with(|edits| edits.borrow_mut().push(format!("{edit:?}")));
                    Ok(())
                }),
            }
            }
        }
    }
    let mut window = headless_window::Headless::new(VirtualDom::new(app), (1400, 700), 0.0);
    window.settle(16.0);
    let _ = window.pixels();
    window.settle(32.0);
    let pointer = crate::window_pointer::WindowPointer::default();
    pointer.attach(window.document());
    let lanes = middle(&window, "[data-pointer-capture=lanes]");
    let inputs = [
        press("[data-template=Bass]", 1),
        move_to((lanes.0 - 40.0, lanes.1)),
        move_to(lanes),
        release(),
    ];
    for (input, frame) in inputs.into_iter().zip(1..) {
        let delivered = window.in_runtime(|| pointer.feed(&input, Held::NONE)).expect("delivered");
        if frame == 1 {
            assert_eq!(
                delivered.under,
                [("data-template".to_owned(), "Bass".to_owned())],
                "picked up from the browser"
            );
        }
        window.settle(100.0 + 16.0 * f64::from(frame));
    }
    let edits = EDITS.with(|edits| edits.borrow().clone());
    assert_eq!(
        edits.len(),
        1,
        "let go over the lanes, the template is inserted as one step: {edits:?}"
    );
}

#[test]
fn a_double_press_resets_the_songs_tempo_to_120() {
    let (_room, cody) = person();
    super::common::run(&cody, tempo_map::TempoAction::SetSongTempo { bpm: 96.0 }).unwrap();
    let (mut window, screen) = drawn(cody.clone(), "Session");
    gesture(&mut window, &screen, vec![press("[data-title-drag=tempo]", 2)]);
    assert_eq!(cody.borrow().project().tempo.bpm, 120.0);
}

#[test]
fn another_tempo_press_ends_a_drag_that_lost_its_release() {
    let (_room, cody) = person();
    let (mut window, screen) = drawn(cody.clone(), "Session");
    let tempo = middle(&window, "[data-title-drag=tempo]");
    let down = || press("[data-title-drag=tempo]", 1);
    let up = || move_to((tempo.0, tempo.1 - 15.0));
    gesture(&mut window, &screen, vec![down(), up()]);
    let first = cody.borrow().project().tempo.bpm;
    assert!(first > 120.0);
    gesture(&mut window, &screen, vec![down(), up(), release()]);
    assert!(cody.borrow().project().tempo.bpm > first);
    super::common::run(&cody, project::HistoryAction::Undo).unwrap();
    assert_eq!(cody.borrow().project().tempo.bpm, first);
}

fn settle_layout(window: &mut headless_window::Headless, time: f64) {
    window.settle(time);
    let _ = window.pixels();
    window.settle(time + 16.);
}

fn click_pixel(window: &mut headless_window::Headless, at: (f32, f32), time: f64) {
    window.down(at, time);
    window.up(at, time + 16.);
    window.settle(time + 32.);
}

/// Real window pixels, independently of the arrangement's cached coordinates.
/// The first press after a notice appears must hit even without a mouse move.
#[test]
fn status_keeps_the_first_click_on_the_track_item_ruler_and_mixer() {
    use item::{Item, ItemId};
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [
            Item::new(ItemId(10), TrackId(1), "audio", 1., 2.),
            Item::new(ItemId(11), TrackId(2), "audio", 1., 2.),
        ],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, mut screen) = drawn(cody.clone(), "Edit");
    let top = |w: &headless_window::Headless| w.find("[data-lanes=origin]").unwrap().1;
    let first = top(&window);
    let targets = [
        "tcp:1@mute",
        "t=2,track=1",
        "t=2,track=2",
        "t=4,ruler",
        "t=6,ruler",
        "mixer.mute[track=Bass]",
    ];
    let points = targets.map(|name| {
        let answer = step(&mut window, &screen, PointerInput::Place { at: place(name) }, 90.);
        (answer["at"][0].as_f64().unwrap() as f32, answer["at"][1].as_f64().unwrap() as f32)
    });
    let muted = |id| cody.borrow().project().mixer.strip(TrackId(id)).muted;

    for (n, count) in [0, 1, 2, 3, 2, 1, 0].into_iter().enumerate() {
        let now = 1000. + n as f64 * 1000.;
        if n < 4 {
            window.in_runtime(|| match count {
                1 => screen.effects_not_running.set(vec![crate::effects_not_running::NotRunning {
                    name: "EQ".into(),
                    why: "Missing".into(),
                    on: vec!["Drums".into()],
                }]),
                2 => screen.not_imported.set(std::sync::Arc::new(vec!["Missing automation".into()])),
                3 => screen.told.set(Some("Song saved".into())),
                _ => {}
            });
        } else {
            window.in_runtime(|| match count {
                2 => screen.told.set(None),
                1 => screen.not_imported.set(Default::default()),
                _ => screen.effects_not_running.set(Vec::new()),
            });
        }
        settle_layout(&mut window, now + 60.);
        let here = top(&window);
        assert_eq!(here, first, "notice {n}");
        let at = |i: usize| points[i];
        let actual = step(&mut window, &screen, PointerInput::Place { at: place(targets[0]) }, now + 100.);
        assert!(
            (actual["at"][1].as_f64().unwrap() - f64::from(at(0).1)).abs() < 1.1,
            "{count} banners: {actual} expected {:?}",
            at(0)
        );
        let before = muted(1);
        click_pixel(&mut window, at(0), now + 150.);
        assert_ne!(muted(1), before, "track, {count} banners");
        click_pixel(&mut window, at(1 + n % 2), now + 250.);
        assert_eq!(
            cody.borrow().timeline().presence.items,
            [ItemId(10 + (n % 2) as u64)],
            "item, {count} banners"
        );
        click_pixel(&mut window, at(3 + n % 2), now + 350.);
        let cursor = cody.borrow().timeline().presence.edit_cursor;
        assert!(
            (cursor - (4. + 2. * (n % 2) as f64)).abs() < 0.03,
            "ruler {cursor}, {count} banners"
        );
        let before = muted(2);
        let mixer = step(&mut window, &screen, PointerInput::Place { at: place(targets[5]) }, now + 420.);
        let pixel = (mixer["at"][0].as_f64().unwrap() as f32, mixer["at"][1].as_f64().unwrap() as f32);
        click_pixel(&mut window, pixel, now + 450.);
        assert_ne!(muted(2), before, "mixer, {count} banners");
    }
}

#[test]
fn a_drop_from_outside_the_lanes_follows_live_banners() {
    thread_local! {
        static DROPPED: RefCell<Vec<item::Item>> = const { RefCell::new(Vec::new()) };
        static POINTER: timeline_view::AgentPointer = timeline_view::AgentPointer::new();
    }
    fn app() -> Element {
        let play = use_signal(|| 0.0f32);
        let mut lines = use_signal(|| 0usize);
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], []);
        rsx! {
            div { style: "position:absolute; inset:0; display:flex; flex-direction:column;",
                button { "data-add-line":"yes",style:"height:30px;flex:none",onclick:move |_| lines+=1,"Add notice"}
                for number in 0..lines() {
                    crate::listed_line::ListedLine { name:"notice",says: Some(format!("Warning {number}")), rows: vec![format!("Warning {number}")] }
                }
                div {style:"display:flex;flex:1;min-height:0;",
                    timeline_view::ArrangementView {
                        project: song,
                        timeline: timeline::Timeline::default(),
                        play_position: play,
                        pointer: Some(POINTER.with(Clone::clone)),
                        media: vec![("media/Loop.wav".to_owned(), 4.)],
                        execute: Callback::new(|edit: timeline_view_model::Edit| {
                            if let timeline_view_model::Edit::Project(project::ProjectAction::Item(item::ItemAction::AddItem{item}))=edit {
                                DROPPED.with(|d|d.borrow_mut().push(item));
                            }
                            Ok(())
                        }),
                    }
                }
            }
        }
    }
    let mut window = headless_window::Headless::new(VirtualDom::new(app), (1400, 700), 0.0);
    settle_layout(&mut window, 30.);
    let top = |w: &headless_window::Headless| w.find("[data-lanes=origin]").unwrap().1;
    let first = top(&window);
    let (x, y) = window.in_runtime(|| {
        POINTER.with(|p| {
            p.feed(PointerInput::Place {
                at: place("t=2,track=1,down=0.8"),
            })
            .unwrap()
            .at
        })
    });
    for count in 0..=3 {
        let time = 1000. * (count + 1) as f64;
        if count > 0 {
            let add = window.middle("[data-add-line=yes]").unwrap();
            click_pixel(&mut window, add, time);
            settle_layout(&mut window, time + 80.);
        }
        let from = window.middle("[data-media-file=Loop]").unwrap();
        let to = (x as f32, y as f32 + top(&window) - first);
        window.down(from, time + 200.);
        window.settle(time + 216.);
        window.move_to(to, true, time + 240.);
        window.up(to, time + 260.);
        window.settle(time + 280.);
        let item = DROPPED.with(|d| d.borrow_mut().pop()).expect("file dropped on a track");
        assert_eq!(item.track, TrackId(1), "{count} banners");
        assert!((item.position - 2.).abs() < 0.03);
    }
}

/// The desktop's status bar; a phone has none.
#[cfg(not(feature = "phone"))]
#[test]
fn status_keeps_notices_reachable_and_opens_once_for_a_write_fault() {
    let (_room, person) = person();
    let (mut window, mut screen) = drawn(person, "Edit");
    let origin = window.find("[data-lanes=origin]").unwrap();
    window.in_runtime(|| {
        screen.missing_media.set(Some(media_finding::Finding {
            missing: vec!["Bass.wav".into()],
            found: vec![],
        }));
        screen.refused.set(Some("Export refused".into()));
        screen.effects_not_running.set(vec![crate::effects_not_running::NotRunning {
            name: "EQ".into(),
            why: "Offline".into(),
            on: vec!["Bass".into()],
        }]);
    });
    settle_layout(&mut window, 100.);
    let opened = |w: &mut headless_window::Headless| w.in_runtime(|| *screen.status.open.peek());
    assert!(!opened(&mut window));
    window.key("F8", 200.);
    settle_layout(&mut window, 250.);
    assert!(opened(&mut window));
    for (n, name) in ["refused", "effects-not-running-close"].iter().enumerate() {
        let at = window.middle(&format!("[data-testid={name}]")).unwrap();
        click_pixel(&mut window, at, 300. + n as f64 * 100.);
        settle_layout(&mut window, 360. + n as f64 * 100.);
    }
    assert!(!opened(&mut window));
    window.in_runtime(|| {
        let status = crate::status::describe(&screen);
        assert!(status["refused"].is_null());
        assert_eq!(status["notices"]["other"], serde_json::json!(["1 file missing", "1 effect off"]));
        let mut fault = screen.unwritten;
        fault.set(Some("Drive gone".into()));
    });
    settle_layout(&mut window, 600.);
    assert!(!opened(&mut window), "said in the bar alone");
    window.key("F8", 640.);
    settle_layout(&mut window, 660.);
    assert!(opened(&mut window));
    window.key("Escape", 700.);
    settle_layout(&mut window, 740.);
    assert!(!opened(&mut window));
    window.in_runtime(|| {
        let mut told = screen.told;
        told.set(Some("Song saved".into()));
    });
    settle_layout(&mut window, 800.);
    assert!(!opened(&mut window));
    assert_eq!(window.find("[data-lanes=origin]").unwrap(), origin);
}

/// The status list opens over what was pressed for it, inside the window,
/// and says which effects are off without another press.
#[cfg(not(feature = "phone"))]
#[test]
fn the_status_list_opens_where_it_was_pressed_and_names_what_is_off() {
    let (_room, person) = person();
    let (mut window, mut screen) = drawn(person, "Edit");
    window.in_runtime(|| {
        screen.effects_not_running.set(vec![crate::effects_not_running::NotRunning {
            name: "EQ".into(),
            why: "not on this computer".into(),
            on: vec!["Bass".into()],
        }]);
    });
    settle_layout(&mut window, 100.);
    let bar = window.find("[data-testid=status-bar]").unwrap();
    let wide = bar.2;
    let presses = [(wide * 0.5, wide * 0.5 - 280.), (20., 0.), (wide - 300., wide - 580.)];
    for (n, (x, left)) in presses.into_iter().enumerate() {
        let (now, at) = (200. + n as f64 * 400., (x, bar.1 + 11.));
        click_pixel(&mut window, at, now);
        settle_layout(&mut window, now + 100.);
        let list = window.find("[data-testid=status-list]").expect("open");
        assert!((list.0 - left).abs() < 1.5, "pressed at {x}: {list:?}");
        assert!(window.find("[data-listed=effects-not-running]").is_some(), "named");
        click_pixel(&mut window, at, now + 200.);
        settle_layout(&mut window, now + 300.);
        assert!(!window.in_runtime(|| *screen.status.open.peek()));
    }
}

/// The bar's readings stay where they are when a track is armed (the
/// drive's time left), a notice comes, or a number gets longer.
#[cfg(not(feature = "phone"))]
#[test]
fn the_status_bars_readings_stay_put() {
    let (_room, person) = person();
    let (mut window, screen) = drawn(person, "Edit");
    window.in_runtime(|| screen.status.show_device(9, 2, None));
    settle_layout(&mut window, 100.);
    let at = |window: &mut headless_window::Headless| window.find("[data-testid=status-readings]").expect("the readings");
    let before = at(&mut window);
    window.in_runtime(|| {
        screen.status.show_device(100, 139, Some(2 * 3600));
        let mut told = screen.told;
        told.set(Some("Song saved".into()));
    });
    settle_layout(&mut window, 200.);
    assert_eq!(at(&mut window), before);
}

#[cfg(feature = "phone")]
#[test]
fn a_phone_shows_no_status_bar_until_something_is_refused() {
    let (_room, person) = person();
    let (mut window, mut screen) = drawn(person, "Edit");
    settle_layout(&mut window, 100.);
    assert!(window.find("[data-testid=status-bar]").is_none());
    window.in_runtime(|| screen.refused.set(Some("Stop recording first".into())));
    settle_layout(&mut window, 200.);
    let said = window.middle("[data-testid=refused]").expect("said, not only not done");
    click_pixel(&mut window, said, 300.);
    settle_layout(&mut window, 400.);
    assert!(window.find("[data-testid=status-bar]").is_none(), "read, and gone");
}

#[test]
fn track_and_ruler_menus_accept_pointer_edits_and_undo() {
    use marker::{MarkId, MarkerAction, Region};
    let (_room, studio) = person();
    let id = MarkId(1);
    super::common::run(
        &studio,
        MarkerAction::AddRegion {
            region: Region::new(id, 1., 4., "Verse"),
        },
    )
    .unwrap();
    let (mut window, screen) = drawn(studio.clone(), "Edit");
    let right = |name: &str| PointerInput::Press {
        at: place(name),
        held: Held::NONE,
        button: Button::Right,
        clicks: 1,
    };
    let click = |w: &mut headless_window::Headless, selector: &str, time| {
        let at = w.middle(selector).unwrap_or_else(|| panic!("missing {selector}"));
        click_pixel(w, at, time);
    };
    gesture(&mut window, &screen, vec![right("tcp:1@name"), release()]);
    click(&mut window, "[data-track-command=command.duplicate_tracks]", 240.);
    assert_eq!(studio.borrow().project().tracks.all().len(), 3);
    super::common::run(&studio, project::HistoryAction::Undo).unwrap();
    window.in_runtime(|| screen.redraw());
    window.settle(700.);
    assert_eq!(studio.borrow().project().tracks.all().len(), 2);
    gesture(&mut window, &screen, vec![right("region:1"), release()]);
    click(&mut window, "[data-mark-colour=d66666]", 440.);
    let region = || studio.borrow().project().marks.region(id).cloned();
    assert_eq!(region().unwrap().color, Some(0xd66666));
    gesture(&mut window, &screen, vec![right("region:1"), release()]);
    click(&mut window, "[data-mark-delete=yes]", 640.);
    assert_eq!(region(), None);
    super::common::run(&studio, project::HistoryAction::Undo).unwrap();
    window.in_runtime(|| screen.redraw());
    window.settle(700.);
    assert_eq!(region().unwrap().color, Some(0xd66666));
    gesture(&mut window, &screen, vec![press("region:1", 2), release()]);
    click(&mut window, "[data-mark-name=yes]", 820.);
    window.press(if cfg!(target_os = "macos") { "Cmd+a" } else { "Ctrl+a" }, 870.);
    for key in ["h", "o", "o", "k", "Enter"] {
        window.key(key, 900.)
    }
    window.settle(950.);
    assert_eq!(region().unwrap().name, "hook");
}

/// A copy of a track isn't a new one: its input is heard as the track's it's
/// a copy of, the selection stays, and no name field takes the keys.
#[test]
fn promote_a_take_from_the_track_menu_and_undo() {
    use super::common::run;
    use comping::{Choice, CompingAction, Lane, LaneId};
    use item::{ItemAction, ItemId};
    use project::lanes::{LaneAction, Owner};
    let (_room, studio) = person();
    let track = TrackId(1);
    let owner = Owner::Track(track);
    for n in [1, 2] {
        run(
            &studio,
            LaneAction {
                owner,
                action: CompingAction::AddLane {
                    lane: Lane::new(LaneId(n), format!("Take {n}")),
                    at: None,
                },
            },
        )
        .unwrap();
        let mut item = audio_item::AudioItem::new("mic.wav").item(ItemId(n), track, 1., 4.);
        item.lane = Some(LaneId(n));
        run(&studio, ItemAction::AddItem { item }).unwrap();
    }
    let before = studio.borrow().project().comping(owner);
    let (mut window, screen) = drawn(studio.clone(), "Edit");
    gesture(
        &mut window,
        &screen,
        vec![
            PointerInput::Press {
                at: place("tcp:1@name"),
                held: Held::NONE,
                button: Button::Right,
                clicks: 1,
            },
            release(),
        ],
    );
    let choose = window.middle("[data-track-tool=promote]").expect("promote into comp");
    click_pixel(&mut window, choose, 240.);
    std::fs::create_dir_all(super::target_tmpdir()).unwrap();
    let at = window.middle("[data-promote=2]").expect("the second take");
    headless_window::write_png(&std::path::Path::new(super::target_tmpdir()).join("promote.png"), &window.pixels()).unwrap();
    click_pixel(&mut window, at, 540.);
    let result = studio.borrow().project().comping(owner);
    let Some(Choice::Comp(id)) = result.choice() else {
        panic!("the comp plays")
    };
    let areas = &result.comp(id).unwrap().areas;
    assert_eq!(areas.len(), 1);
    assert_eq!((areas[0].lane, areas[0].start, areas[0].end), (LaneId(2), 1., 5.));
    run(&studio, project::HistoryAction::Undo).unwrap();
    assert_eq!(studio.borrow().project().comping(owner), before);
}

#[test]
fn a_track_duplicated_from_its_menu_is_only_a_copy() {
    let (room, studio) = person();
    // New tracks are heard as the settings say.
    crate::settings::serve(&room.engine, &serde_json::json!({"recording": {"monitor": 1}})).unwrap();
    let (mut window, screen) = draw_with_hub(studio.clone(), "Edit", Some(room.hub.clone()));
    let picked = || studio.borrow().timeline().presence.tracks.clone();
    let heard = |id| studio.borrow().project().mixer.strip(TrackId(id)).monitoring;
    let right = PointerInput::Press {
        at: place("tcp:1@name"),
        held: Held::NONE,
        button: Button::Right,
        clicks: 1,
    };
    gesture(&mut window, &screen, vec![right, release()]);
    let before = picked();
    let duplicate = window
        .middle("[data-track-command=command.duplicate_tracks]")
        .expect("the track's menu is open");
    click_pixel(&mut window, duplicate, 240.);
    settle_layout(&mut window, 300.);
    assert_eq!(studio.borrow().project().tracks.all().len(), 3, "copied");
    assert_eq!(heard(3), mixer::Monitoring::Off);
    assert_eq!(picked(), before);
    assert!(window.find("[data-track-rename]").is_none());
    // A new one is heard as set, selected, and its name ready to type.
    window.in_runtime(|| screen.run_named("command.insert_track"));
    settle_layout(&mut window, 400.);
    assert_eq!(heard(4), mixer::Monitoring::Auto);
    assert_eq!(picked(), [TrackId(4)]);
    assert!(window.find("[data-track-rename=4]").is_some());
}

/// The track panel's empty space pressed twice makes a new track as the key
/// does: selected, its name ready to type.
#[test]
fn a_double_press_under_the_last_track_makes_one_and_opens_its_name() {
    let (_room, studio) = person();
    let (mut window, screen) = drawn(studio.clone(), "Edit");
    gesture(&mut window, &screen, vec![press("tcp-empty", 2)]);
    settle_layout(&mut window, 200.);
    assert_eq!(studio.borrow().project().tracks.all().len(), 3);
    assert_eq!(studio.borrow().timeline().presence.tracks, [TrackId(3)]);
    assert!(window.find("[data-track-rename=3]").is_some());
}

/// A right click on a clip opens its menu there, each row with its key:
/// what it does is done where the click was, and the edit cursor stays.
#[cfg(not(feature = "phone"))]
#[test]
fn a_right_click_on_a_clip_or_an_empty_lane_opens_a_menu_that_works_where_it_was() {
    use item::{Item, ItemId};
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1., 2.)],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    super::common::run(&cody, timeline::TimelineAction::SetSnap { on: false }).unwrap();
    super::common::run(&cody, timeline::TimelineAction::SetEditCursor { at: 1.25 }).unwrap();
    let (mut window, screen) = drawn(cody.clone(), "Edit");
    let right = |name: &str| PointerInput::Press {
        at: place(name),
        held: Held::NONE,
        button: Button::Right,
        clicks: 1,
    };
    let pick = |w: &mut headless_window::Headless, command: &str, time| {
        let selector = format!("[data-clip-command={command}]");
        let at = w.middle(&selector).unwrap_or_else(|| panic!("missing {selector}"));
        click_pixel(w, at, time);
    };
    let clips = || {
        let studio = cody.borrow();
        let project = studio.project();
        let mut clips: Vec<(u64, f64, bool)> = project.items.all().iter().map(|i| (i.track.0, i.position, i.muted)).collect();
        clips.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
        clips
    };

    gesture(&mut window, &screen, vec![right("t=2,track=1"), release()]);
    assert_eq!(cody.borrow().timeline().presence.items, [ItemId(10)], "selected by it");
    let shown = window.tree();
    let rows = shown.elements.iter().filter(|e| e.attr("data-clip-command").is_some());
    let cut: Vec<_> = rows.filter(|e| e.shown != e.rect).collect();
    assert!(cut.is_empty(), "whole, inside the arrangement: {cut:?}");
    let key = |command| {
        let mut keys = shown.elements.iter();
        let key = keys.find(|e| e.attr("data-clip-key") == Some(command));
        key.map(|e| e.text.clone()).unwrap_or_default()
    };
    assert_eq!(
        (key("command.split_at_cursor").as_str(), key("command.duplicate_items").as_str()),
        ("S", "Ctrl+D")
    );
    pick(&mut window, "command.split_at_cursor", 240.);
    assert_eq!(clips(), [(1, 1., false), (1, 2., false)]);
    assert!(window.find("[data-clip-menu=heading]").is_none(), "picked: shut");
    assert_eq!(cody.borrow().timeline().presence.edit_cursor, 1.25);
    super::common::run(&cody, project::HistoryAction::Undo).unwrap();
    window.in_runtime(|| screen.redraw());
    window.settle(300.);
    assert_eq!(clips(), [(1, 1., false)], "one step");

    gesture(&mut window, &screen, vec![right("t=2,track=1"), release()]);
    let at = window.middle("[data-clip-colour=d66666]").expect("its colours");
    click_pixel(&mut window, at, 440.);
    assert_eq!(cody.borrow().project().items.get(ItemId(10)).unwrap().color, Some(0xd66666));
    gesture(&mut window, &screen, vec![right("t=2,track=1"), release()]);
    pick(&mut window, "command.mute_selected_items", 540.);
    assert_eq!(clips(), [(1, 1., true)]);
    gesture(&mut window, &screen, vec![right("t=2,track=1"), release()]);
    pick(&mut window, "command.cut_items", 640.);
    assert_eq!(clips(), []);

    gesture(&mut window, &screen, vec![right("t=4,track=2"), release()]);
    pick(&mut window, "command.paste_items", 740.);
    // What isn't an edit of the song is run on the frames after.
    window.in_runtime(|| (0..4).for_each(|_| screen.tick()));
    assert_eq!(clips(), [(2, 4., true)], "on the lane clicked, where it was");
    let presence = cody.borrow().timeline().presence.clone();
    assert_eq!(presence.edit_cursor, 1.25);
    assert_eq!(presence.items.len(), 1, "what was put down is selected");
}

#[test]
fn monitor_panel_changes_the_device_and_song_through_the_window() {
    let (room, studio) = person();
    let (mut window, screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    for name in ["open", "Mono", "Dim", "Pfl"] {
        let at = format!("[data-monitor={name}]");
        gesture(&mut window, &screen, vec![press(&at, 1), release()]);
    }
    let m = room.hub.borrow().engine().device_settings().output.monitor;
    assert!(m.dim);
    assert_eq!(m.mode, audio_device::ListenMode::Mono);
    assert_eq!(studio.borrow().project().mixer.solo_mode, mixer::SoloMode::Pfl);
    if let Some(path) = std::env::var_os("MONITOR_PNG") {
        let picture = window.pixels();
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), picture.width, picture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&picture.rgba).unwrap();
    }
}

#[test]
fn spill_mixer_only_filters_the_mixer_and_returns_to_the_same_folds() {
    use super::common::{Room, engine};
    use project::Project as _;
    use track::{Track, TrackId};
    let engine = engine();
    let song = project::ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            Track {
                parent: Some(TrackId(1)),
                ..Track::new(TrackId(2), "Kick")
            },
            Track::new(TrackId(3), "Bass"),
        ],
        [],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Mix");
    room.pump();
    let (mut window, screen) = draw_with_hub(studio.clone(), "Edit", Some(room.hub.clone()));
    let before = studio.borrow().project().clone();
    window.in_runtime(|| {
        screen.run_action(
            mixer::MixerViewAction::ShowOnly {
                track: Some(TrackId(1)),
                vca: false,
            }
            .into(),
        )
    });
    window.settle(80.);
    assert!(window.find("[data-show-all=mixer]").is_some());
    let point = |track: &str| PointerInput::Press {
        at: place(&format!("mixer.fader[track={track}]")),
        held: Held::NONE,
        button: Button::Left,
        clicks: 1,
    };
    assert!(window.in_runtime(|| crate::control::point_in(&screen, point("Bass"))).is_err());
    if let Some(path) = std::env::var_os("SPILL_PNG") {
        let p = window.pixels();
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), p.width, p.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
    }
    gesture(&mut window, &screen, vec![press("[data-show-all=mixer]", 1), release()]);
    assert!(window.find("[data-show-all=mixer]").is_none());
    assert_eq!(studio.borrow().project().tracks, before.tracks);
    assert!(window.in_runtime(|| crate::control::point_in(&screen, point("Bass"))).is_ok());
}

#[test]
fn a_remote_rename_keeps_the_editor_and_caret_until_the_track_disappears() {
    use super::common::run;
    use blitz_traits::events::BlitzImeEvent as Ime;
    use track::TrackAction;
    for count in [2, 5] {
        let (mut room, local) = person();
        let others: Vec<_> = (2..=count).map(|id| room.join(id, &format!("Editor {id}"))).collect();
        room.pump();
        let (mut window, screen) = drawn(local.clone(), "Edit");
        let id = TrackId(1);
        let start = |window: &mut headless_window::Headless| {
            let _ = gesture(window, &screen, vec![press("tcp:1@name", 2)]);
            window.settle(200.0);
            assert!(window.find("[data-track-rename]").is_some());
        };
        start(&mut window);
        for key in ["K", "t", "ArrowLeft"] {
            window.key(key, 300.0);
        }
        window.ime(Ime::Enabled, 320.0);
        window.ime(Ime::Preedit("い".into(), Some((3, 3))), 340.0);
        for (i, other) in others.iter().enumerate() {
            run(
                other,
                TrackAction::RenameTrack {
                    id,
                    name: format!("Remote {i}"),
                },
            )
            .unwrap();
        }
        room.pump();
        window.in_runtime(|| screen.tick());
        window.settle(400.0);
        let before = local.borrow().project();
        window.ime(Ime::Preedit(String::new(), None), 460.0);
        window.ime(Ime::Commit("い".into()), 480.0);
        window.key("Enter", 500.0);
        window.settle(600.0);
        room.pump();
        assert_eq!(local.borrow().project().tracks.get(id).unwrap().name, "Kいt");
        for peer in &others {
            assert_eq!(peer.borrow().project(), local.borrow().project());
        }
        run(&local, project::HistoryAction::Undo).unwrap();
        room.pump();
        assert_eq!(local.borrow().project(), before);
        start(&mut window);
        run(&others[0], TrackAction::RemoveTrack { id }).unwrap();
        room.pump();
        window.in_runtime(|| screen.tick());
        window.settle(900.0);
        assert!(window.find("[data-track-rename]").is_none());
        assert_eq!(
            window.in_runtime(|| screen.refused.peek().clone()).as_deref(),
            Some("The track was removed.")
        );
        for peer in &others {
            assert_eq!(peer.borrow().project(), local.borrow().project());
        }
    }
}

#[test]
fn a_cue_is_a_named_mix_outside_the_master() {
    let (room, studio) = person();
    let (mut window, screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    let hit = |window: &mut headless_window::Headless, name: &str| {
        let at = format!("[data-monitor={name}]");
        gesture(window, &screen, vec![press(&at, 1), release()]);
    };
    hit(&mut window, "open");
    hit(&mut window, "new-cue");
    let cue = TrackId(3);
    let song = studio.borrow().project().clone();
    assert_eq!(song.tracks.get(cue).unwrap().name, "Cue 1");
    assert!(!song.routing.parent_send(cue));
    assert_eq!(song.routing.sends().len(), 2);
    hit(&mut window, "cue-3");
    assert_eq!(studio.borrow().project().mixer.solo_mode, mixer::SoloMode::Afl);
    assert!(studio.borrow().project().mixer.strip(cue).soloed);
    if let Some(path) = std::env::var_os("CUE_PNG") {
        let picture = window.pixels();
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), picture.width, picture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&picture.rgba).unwrap();
    }
    hit(&mut window, "master");
    assert!(!studio.borrow().project().mixer.soloing());
    hit(&mut window, "faders-3");
    assert_eq!(window.in_runtime(|| *screen.send_faders.peek()), Some(cue));
    hit(&mut window, "open");
    hit(&mut window, "export-3");
    window.in_runtime(|| {
        let sheet = screen.render_sheet.peek();
        assert_eq!(sheet.stems.as_deref(), Some([cue].as_slice()));
        let source = crate::render_window::again(&screen, &sheet).request(&[cue]).source;
        assert_eq!(source, render::Source::Alone { tracks: [cue].into() });
        assert_eq!(
            crate::render_window::again(&screen, &sheet.opened()).request(&[cue]).source,
            render::Source::Master
        );
    });
}
