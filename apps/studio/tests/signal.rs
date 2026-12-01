//! The Signal screenset, live: the live fixture's guitar track on an
//! offline engine whose inputs hear a riff (made up), its chain built
//! through the window's one `execute`. The meters between the blocks show
//! what the engine's taps hear; the drive's output turned up shows on the
//! meter after it; a chain saved as a preset in one window is listed in
//! another's.
#![cfg(feature = "showcase")]

mod common;

use std::{cell::RefCell, rc::Rc};

use actions::Action;
use common::{Room, Window, engine, run};
use effect_chains::{EffectsAction, Owner};
use project::Project as _;
use signal::{Block, BlockKind, Chain, ChainAction, PresetAction};
use studio::studio::Studio;
use view_fixtures::live::{self, GUITAR};

const RATE: u32 = 48_000;

/// The live fixture on an engine hearing the riff, Cody and Ana in its
/// session; the made-up capture and cabinet in `dir`.
fn live_room(dir: &std::path::Path) -> (Room, Rc<RefCell<Studio>>, Rc<RefCell<Studio>>, Chain) {
    let engine = engine();
    engine.play_at_inputs(live::guitar(RATE)).expect("offline: its inputs can be fed");
    engine.project.execute_all(live::live().project.building_actions()).expect("the live fixture");
    let (capture, cabinet) = (dir.join("clean.nam"), dir.join("2x12.wav"));
    std::fs::write(&capture, live::capture(RATE)).unwrap();
    std::fs::write(&cabinet, live::cabinet(RATE)).unwrap();
    let mut blocks = vec![Block { name: "Drive".into(), ..Block::new("10", BlockKind::Signal("saturation".into())) }];
    blocks.extend(live::amp_and_cab("11", "12", &capture.display().to_string(), &cabinet.display().to_string()));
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
    run(&cody, Action::Effects(EffectsAction { owner: Owner::Track(GUITAR), action: ChainAction::ReplaceChain { chain } })).expect("the chain");
    play(&mut room, &mut window, 24);
    let html = window.html();
    assert!(html.contains("Guitar: input 1"), "what's coming in and how late");
    let levels: Vec<Option<f32>> = (0..=3).map(|place| meter(&window, place)).collect();
    assert!(levels.iter().all(|db| db.is_some_and(|db| db > -50.0)), "the riff, into and out of every block: {levels:?}");
    assert!(html.contains("data-spectrum"), "the output's spectrum");
    let before = meter(&window, 1).unwrap();
    run(
        &cody,
        Action::Effects(EffectsAction {
            owner: Owner::Track(GUITAR),
            action: ChainAction::SetBlockParameter { layer: "Main".into(), block: "10".into(), parameter: "output".into(), value: 9.0 },
        }),
    )
    .unwrap();
    play(&mut room, &mut window, 24);
    let after = meter(&window, 1).unwrap();
    assert!(after > before + 6.0, "the meter after the drive shows its output up: {before} → {after}");
}

#[test]
fn a_chain_saved_in_one_window_is_listed_in_anothers() {
    let dir = tempfile::tempdir().unwrap();
    let (mut room, cody, ana, chain) = live_room(dir.path());
    let mut cody_window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Signal");
    let mut ana_window = Window::open_on(ana, Some(room.hub.clone()), "Signal");
    run(&cody, Action::Effects(EffectsAction { owner: Owner::Track(GUITAR), action: ChainAction::ReplaceChain { chain } })).unwrap();
    let save = PresetAction::SaveChainPreset { id: signal::PresetId::new("my-tone"), name: "My tone".into(), owner: signal::Owner::Track(GUITAR.0) };
    run(&cody, Action::Presets(save)).expect("the engine keeps it");
    play(&mut room, &mut cody_window, 2);
    play(&mut room, &mut ana_window, 40);
    assert!(ana_window.html().contains(r#"data-preset-named="My tone""#), "listed in Ana's window");
}
