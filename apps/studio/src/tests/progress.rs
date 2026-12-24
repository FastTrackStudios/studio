//! Playing re-renders the progress bar's moving leaves and nothing else
//! (the guide's `observability/screens.md`, in the pattern of
//! `rerenders.rs`): the window on the Session screenset, a second of a
//! song played offline a frame at a time, every part of the window
//! counting its renders.

use super::common;

use common::{Room, Window, engine};
use marker::{MarkId, MarkerAction, Region};
use project::{Project, ProjectAction};
use transport::{Transport, TransportAction};

/// A second at 60 frames a second.
const FRAMES: u32 = 60;
/// The engine's frames in one window frame, at its 48 kHz.
const ENGINE_FRAMES_A_FRAME: u64 = 800;

/// Intro 0–0.25 s, Verse 0.25–8.25 s, Chorus 8.25–16.25 s, each coloured.
fn sections() -> Vec<ProjectAction> {
    [
        (1, 0.0, 0.25, "Intro", 0xcc3333),
        (2, 0.25, 8.25, "Verse", 0x33cc33),
        (3, 8.25, 16.25, "Chorus", 0x3366cc),
    ]
    .map(|(id, start, end, name, colour)| {
        ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region {
                color: Some(colour),
                ..Region::new(MarkId(id), start, end, name)
            },
        })
    })
    .to_vec()
}

fn counts(window: &Window) -> Vec<(&'static str, u32)> {
    window.screen.renders.all()
}

fn rendered(before: &[(&'static str, u32)], after: &[(&'static str, u32)]) -> Vec<(&'static str, u32)> {
    before
        .iter()
        .zip(after)
        .map(|((name, then), (_, now))| (*name, now - then))
        .collect()
}

#[test]
fn playing_a_second_re_renders_the_progress_bars_leaves_and_nothing_else() {
    let engine = engine();
    engine.project.execute_all(sections()).expect("the sections are added");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, Some(room.hub.clone()), "Session");
    // The progress bar shown (hidden by default), as its button does.
    window.does(|screen| {
        let dock = screen.dock().expect("the dock is built");
        dock.edit(|space| space.set_shown(dock_model::dockspace::Side::Top, dock_model::dockspace::Shown::Open));
    });
    for _ in 0..4 {
        window.tick();
    }
    assert!(
        window.html().contains("Verse"),
        "the Session screenset shows the progress bar once it's shown"
    );
    // Play, and let a block take it and the window show it.
    room.engine.render_wav(256).expect("a first block");
    window.does(|screen| screen.run_action(TransportAction::Play.into()));
    room.engine.render_wav(256).expect("a block");
    window.tick();
    assert!(room.engine.transport.state().playing, "the engine plays");
    let before = counts(&window);

    for _ in 0..FRAMES {
        room.engine.render_wav(ENGINE_FRAMES_A_FRAME).expect("a frame's blocks");
        window.tick();
    }

    let after = rendered(&before, &counts(&window));
    eprintln!("over {FRAMES} frames of playing, Intro into Verse: {after:?}");
    for (part, renders) in &after {
        // The window's progress bar is the song bar alone for now (its
        // section line and section bar hidden: `progress-view`'s own tests
        // hold their renders), so only its fill moves.
        match *part {
            "progress fill" => assert_eq!(*renders, FRAMES, "{part} draws once a frame"),
            other => assert_eq!(*renders, 0, "{other} re-rendered {renders} times while only the playhead moved"),
        }
    }
}
