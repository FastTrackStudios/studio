//! The views' gestures (pure functions in their view models, each tested
//! there) through the app's wiring: the edit a gesture makes goes to the
//! window's one `execute`, as a named action, and the document, the
//! person's presence or the engine's transport changes.

mod common;

use dioxus::prelude::*;
use common::{Room, Window, engine};
use item::{Item, ItemId};
use mixer::StripId;
use mixer_view_model::gesture::{Feel, drag_gain, drag_volume, toggle_mute};
use project::{Project, ProjectState};
use timeline_view_model::gesture::{seek, select_item, zoom_by};
use track::{Track, TrackId};
use transport::Transport;

fn opened() -> (Room, Window) {
    let engine = engine();
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)]);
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
    assert_eq!(studio.borrow().project().mixer.strip(TrackId(1)).gain, wanted, "the document has the fader's gain");
    assert_eq!(room.engine.project.state().mixer.strip(TrackId(1)).gain, wanted, "and the engine plays it");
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
    assert!(studio.borrow().presence().timeline.items.contains(&ItemId(10)), "and it's in what others are sent");
}

/// The click is the transport's seek, and the engine takes it.
#[test]
fn a_click_on_the_ruler_is_a_seek_the_engine_accepts() {
    let (_room, mut window) = opened();
    // 80 pixels in at 40 pixels a second.
    assert_eq!(seek(80.0, 40.0), timeline_view_model::Edit::Transport(transport::TransportAction::Seek { seconds: 2.0 }));
    window.does(|screen| screen.run(seek(80.0, 40.0)));
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None, "the engine accepted the seek");
}

/// And the playhead goes there.
#[test]
#[ignore = "engine: about 1 run in 8 a seek the offline engine accepted never applies, even after 16 blocks \
            (not refused; offline renders on the caller's thread; with a block before it, still 1 in 8 under \
            the whole suite). studio-engine / graph-engine, reported"]
fn a_click_on_the_ruler_moves_the_engines_playhead() {
    let (room, mut window) = opened();
    room.engine.render_wav(256).expect("a first block");
    window.does(|screen| screen.run(seek(80.0, 40.0)));
    // The transport's state is read back from the real-time side, a block
    // or so behind: wait on it, a block at a time, for at most 16.
    let mut at = f64::NAN;
    for _ in 0..16 {
        room.engine.render_wav(256).expect("a block");
        let state = room.engine.transport.state();
        at = state.rate.seconds(state.position_at(room.engine.transport.now())).0;
        if (at - 2.0).abs() < 1e-6 {
            break;
        }
    }
    assert!((at - 2.0).abs() < 1e-6, "the playhead is at 2 s: {at}");
}

#[test]
fn zooming_is_this_windows_view_only() {
    let (_room, mut window) = opened();
    let view = window.screen.studio().borrow().timeline().view.clone();
    window.does(|screen| screen.run(zoom_by(&view, 1.25)));
    let studio = window.screen.studio().clone();
    assert_eq!(studio.borrow().timeline().view.zoom, view.zoom * 1.25);
    assert_eq!(studio.borrow().presence().timeline, studio.borrow().timeline().presence, "zoom isn't presence");
}
