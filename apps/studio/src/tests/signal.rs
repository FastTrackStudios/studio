//! The Signal screenset, live: the live fixture's guitar track on an
//! offline engine whose inputs hear a riff (made up), its chain built
//! through the window's one `execute`. The meters between the blocks show
//! what the engine's taps hear; the drive's output turned up shows on the
//! meter after it; a chain saved as a preset in one window is listed in
//! another's.

use super::common;

use std::{cell::RefCell, rc::Rc};

use crate::studio::Studio;
use actions::Action;
use common::{Room, Window, engine, run};
use effect_chains::{EffectsAction, Owner};
use project::Project as _;
use signal::{Block, BlockKind, Chain, ChainAction, PresetAction};
use view_fixtures::live::{self, GUITAR};

const RATE: u32 = 48_000;

/// The live fixture on an engine hearing the riff, Cody and Ana in its
/// session; the made-up capture and cabinet in `dir`.
fn live_room(dir: &std::path::Path) -> (Room, Rc<RefCell<Studio>>, Rc<RefCell<Studio>>, Chain) {
    let engine = engine();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    engine
        .project
        .execute_all(live::live().project.building_actions())
        .expect("the live fixture");
    let (capture, cabinet) = (dir.join("clean.nam"), dir.join("2x12.wav"));
    std::fs::write(&capture, live::capture(RATE)).unwrap();
    std::fs::write(&cabinet, live::cabinet(RATE)).unwrap();
    let mut blocks = vec![Block {
        name: "Drive".into(),
        ..Block::new("10", BlockKind::Signal("saturation".into()))
    }];
    blocks.extend(live::amp_and_cab(
        "11",
        "12",
        &capture.display().to_string(),
        &cabinet.display().to_string(),
    ));
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    let ana = room.join(2, "Ana");
    // In one process with the engine, as the app's windows are: its
    // presets and the cue list are served by it.
    for studio in [&cody, &ana] {
        studio.borrow_mut().set_recorder(room.engine.clone());
    }
    room.pump();
    (room, cody, ana, Chain::serial("Guitar", blocks))
}

/// `frames` of the window's life: the engine rendering what's due, each
/// refresh, as a sound card would.
fn play(room: &mut Room, window: &mut Window, frames: usize) {
    let mut rendered = Vec::new();
    for _ in 0..frames {
        rendered.clear();
        room.engine.render_into(800, &mut rendered).unwrap();
        room.pump();
        window.tick();
    }
}

/// The level the meter at `place` shows, dBFS (none: no reading).
fn meter(window: &Window, place: u32) -> Option<f32> {
    let html = window.html();
    let at = html.find(&format!(r#"data-tap-meter="{place}""#))?;
    let rest = &html[at..];
    let db = rest.find("data-db=\"")? + 9;
    rest[db..].split('"').next()?.parse().ok()
}

#[test]
fn the_chain_plays_live_and_its_meters_show_what_the_taps_hear() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, _ana, chain) = live_room(dir.path());
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Signal");
    run(
        &cody,
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::ReplaceChain { chain },
        }),
    )
    .expect("the chain");
    play(&mut room, &mut window, 24);
    let html = window.html();
    assert!(html.contains("Guitar: input 1"), "what's coming in and how late");
    let levels: Vec<Option<f32>> = (0..=3).map(|place| meter(&window, place)).collect();
    assert!(
        levels.iter().all(|db| db.is_some_and(|db| db > -50.0)),
        "the riff, into and out of every block: {levels:?}"
    );
    assert!(html.contains("data-spectrum"), "the output's spectrum");
    let before = meter(&window, 1).unwrap();
    run(
        &cody,
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::SetBlockParameter {
                layer: "Main".into(),
                block: "10".into(),
                parameter: "output".into(),
                value: 9.0,
            },
        }),
    )
    .unwrap();
    play(&mut room, &mut window, 24);
    let after = meter(&window, 1).unwrap();
    assert!(
        after > before + 6.0,
        "the meter after the drive shows its output up: {before} → {after}"
    );
}

#[test]
fn a_chain_saved_in_one_window_is_listed_in_anothers() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, ana, chain) = live_room(dir.path());
    let mut cody_window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Signal");
    let mut ana_window = Window::open_on(ana, Some(room.hub.clone()), "Signal");
    run(
        &cody,
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::ReplaceChain { chain },
        }),
    )
    .unwrap();
    let save = PresetAction::SaveChainPreset {
        id: signal::PresetId::new("my-tone"),
        name: "My tone".into(),
        owner: signal::Owner::Track(GUITAR.0),
    };
    run(&cody, Action::Presets(save)).expect("the engine keeps it");
    play(&mut room, &mut cody_window, 2);
    play(&mut room, &mut ana_window, 40);
    assert!(
        ana_window.html().contains(r#"data-preset-named="My tone""#),
        "listed in Ana's window"
    );
}

/// A preset loaded over a chain is this person's step: undo puts back what
/// was there.
#[test]
fn a_preset_loaded_is_undone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, _ana, chain) = live_room(dir.path());
    let replace = |chain| {
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::ReplaceChain { chain },
        })
    };
    let there = || cody.borrow().project().effects.chain(Owner::Track(GUITAR)).cloned();
    run(&cody, replace(chain)).expect("the chain");
    room.pump();
    let id = signal::PresetId::new("my-tone");
    let owner = signal::Owner::Track(GUITAR.0);
    let save = PresetAction::SaveChainPreset {
        id: id.clone(),
        name: "My tone".into(),
        owner,
    };
    run(&cody, Action::Presets(save)).expect("the engine keeps it");
    run(&cody, replace(Chain::serial("Guitar", Vec::new()))).expect("emptied");
    let empty = there();
    run(&cody, Action::Presets(PresetAction::LoadChainPreset { id, owner })).expect("loads");
    assert_eq!(there().map(|chain| chain.lanes[0].blocks.len()), Some(3), "here at once");
    run(&cody, project::HistoryAction::Undo).expect("a step to undo");
    assert_eq!(there(), empty);
}

/// Two windows on the same chain as it's built block by block (each
/// opening and closing the engine's taps as their copy changes): both keep
/// their meters, every block heard once it's in.
#[test]
fn two_windows_on_one_chain_keep_their_meters_as_it_grows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, ana, _chain) = live_room(dir.path());
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Signal");
    let mut other = Window::open_on(ana, Some(room.hub.clone()), "Signal");
    let frames = |room: &mut Room, window: &mut Window, other: &mut Window, n: usize| {
        for _ in 0..n {
            let mut rendered = Vec::new();
            room.engine.render_into(4_800, &mut rendered).unwrap();
            room.pump();
            window.tick();
            other.tick();
        }
    };
    for (n, processor) in ["saturation", "delay", "reverb"].into_iter().enumerate() {
        let block = Block::new((n + 1).to_string(), BlockKind::Signal(processor.into()));
        run(
            &cody,
            Action::Effects(EffectsAction {
                owner: Owner::Track(GUITAR),
                action: ChainAction::AddBlock {
                    layer: "Main".into(),
                    block,
                    at: None,
                },
            }),
        )
        .expect("added");
        frames(&mut room, &mut window, &mut other, 8);
        for shown in [&window, &other] {
            let levels: Vec<Option<f32>> = (0..=n as u32 + 1).map(|place| meter(shown, place)).collect();
            assert!(
                levels.iter().all(|db| db.is_some_and(|db| db > -50.0)),
                "{processor} in: every meter reads the riff in both windows: {levels:?}"
            );
        }
    }
}

/// The FX button of a track in the arrangement opens an effect of the track
/// as its slot in the mixer does: its first that plays, in its own window.
/// The chain is a press away, and is what opens where there's no effect.
#[test]
fn fx_in_the_arrangement_opens_the_first_effect_and_the_chain_stays_near() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, _ana, mut chain) = live_room(dir.path());
    let first = Block {
        unloaded: true,
        ..Block::new("9", BlockKind::Signal("eq".into()))
    };
    chain.lanes[0].blocks.insert(0, first);
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Session");
    let effects = |window: &mut Window| -> Vec<String> {
        window.does(|screen| {
            let dock = screen.dock().expect("its dock");
            let open: Vec<String> = dock.space().of_kind("effect").map(|panel| panel.state.clone()).collect();
            open
        })
    };
    let chain_shown = |window: &mut Window| window.does(|screen| screen.dock().is_some_and(|dock| dock.shows("fx-row")));
    let press = |window: &mut Window| {
        window.does(|screen| screen.open_editor(timeline_view_model::tools::Opens::Effects(GUITAR)));
        window.settle();
    };
    if chain_shown(&mut window) {
        window.does(|screen| screen.toggle_panel("fx-row")).expect("it hides");
        window.settle();
    }
    press(&mut window);
    assert!(
        effects(&mut window).is_empty() && chain_shown(&mut window),
        "none to open: the chain, to add one"
    );
    window.does(|screen| screen.toggle_panel("fx-row")).expect("it hides");

    run(
        &cody,
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::ReplaceChain { chain },
        }),
    )
    .expect("the chain");
    play(&mut room, &mut window, 4);
    press(&mut window);
    assert_eq!(effects(&mut window), ["10"], "past the one that's offline");
    assert!(!chain_shown(&mut window));
    assert!(window.html().contains("data-effect-chain"), "the chain is a press away");
    // Pressed again it's the same window, not another.
    press(&mut window);
    assert_eq!(effects(&mut window), ["10"]);
}

/// An effect's window clips what it holds, and its list of sources lies over
/// it: the wheel brings the later ones, each is picked with the mouse, and a
/// press beside the list closes it.
#[test]
fn an_effects_key_is_picked_from_its_list_with_the_mouse() {
    use super::toolbars::drawn::click;
    use track::{Track, TrackId};

    let tracks = (1..=40).map(|n| Track::new(TrackId(n), format!("Input-{n}")));
    let song = project::ProjectState::from_parts(tracks, []);
    let (_room, person, mut window, screen) = super::strip_lists::shown_over(song, (1600, 1000), "Edit");
    let comp = Block::new("50", BlockKind::Signal("comp".into()));
    run(
        &person,
        Action::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::ReplaceChain {
                chain: Chain::serial("Input-1", vec![comp]),
            },
        }),
    )
    .expect("the compressor");
    window.in_runtime(|| screen.tick());
    window.settle(100.0);
    window.in_runtime(|| screen.open_editor(timeline_view_model::tools::Opens::Effects(TrackId(1))));
    window.settle(150.0);
    let _ = window.pixels();
    let key = || mixer_view_model::key_title(&person.borrow().project(), 50);
    assert_eq!(key().as_deref(), Some("Key from"), "nothing keys it yet");

    click(&mut window, "[data-key-from]", 200.0);
    let button = window.find("[data-key-from]").expect("the button");
    let list = window.find("[data-key-list]").expect("the list is open");
    assert!(
        (list.0 - button.0).abs() < 2.0 && (list.1 - button.1 - 30.0).abs() < 2.0,
        "under its button: {list:?}, {button:?}"
    );
    let row = |window: &headless_window::Headless, name: &str| {
        window
            .middle(&format!("[data-key-row=\"{name}\"]"))
            .unwrap_or_else(|| panic!("{name} is listed"))
    };
    let first = row(&window, "Input-5");
    window.wheel(first, 3.0, 300.0);
    window.settle(320.0);
    let _ = window.pixels();
    let turned = row(&window, "Input-5");
    assert!(turned.1 < first.1 - 20.0, "the wheel moves the list: {first:?}, {turned:?}");

    // A row that is in sight now.
    let seen = (2..=40)
        .map(|n| format!("Input-{n}"))
        .find(|name| row(&window, name).1 > list.1 + 90.0)
        .expect("a row in sight");
    click(&mut window, &format!("[data-key-row=\"{seen}\"]"), 400.0);
    window.in_runtime(|| screen.tick());
    window.settle(500.0);
    assert_eq!(key(), Some(format!("Key from: {seen}")));
    assert!(window.find("[data-key-list]").is_none(), "picked: the list is gone");

    // Open again, a press beside it closes it and changes nothing.
    click(&mut window, "[data-key-from]", 600.0);
    let list = window.find("[data-key-list]").expect("open again");
    let beside = (list.0 + list.2 + 60.0, list.1 + 60.0);
    window.down(beside, 700.0);
    window.up(beside, 710.0);
    window.settle(720.0);
    assert!(window.find("[data-key-list]").is_none(), "a press beside it closes it");
    assert_eq!(key(), Some(format!("Key from: {seen}")));
}
