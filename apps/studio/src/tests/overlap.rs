//! A second writer must not take the pointer or the view away from this window.
use super::common::{Room, Window, engine, run};
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemAction, ItemId};
use project::{HistoryAction, Project as _, ProjectState};
use timeline::{Pick, TimelineAction};
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use tool::{Button, Held};
use track::{Track, TrackAction, TrackId};

const TRACK: TrackId = TrackId(1);
const ITEM: ItemId = ItemId(10);

#[test]
fn another_writer_during_a_drag() {
    for count in [2, 5] {
        for fader in [false, true] {
            for delete in [false, true] {
                overlap(count, fader, delete);
            }
        }
    }
}

fn overlap(count: u64, fader: bool, delete: bool) {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TRACK, "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ITEM, TRACK, "audio", 1.0, 2.0)],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let mut room = Room::new(engine, 0);
    let people: Vec<_> = (1..=count).map(|id| room.join(id, &format!("Editor {id}"))).collect();
    room.pump();
    let local = &people[0];
    let other = &people[1];
    let mut window = Window::open_sized(local.clone(), Some(room.hub.clone()), "Edit", Some((1600, 900)));
    for action in [
        TimelineAction::SetZoom { zoom: 100.0 },
        TimelineAction::ScrollTo { at: 0.5 },
        TimelineAction::SelectItems {
            items: vec![ITEM],
            how: Pick::Only,
        },
    ] {
        run(local, action).unwrap();
    }
    window.does(|screen| screen.redraw());
    window.settle();
    let view = local.borrow().timeline().view.clone();
    let held = Held::NONE;
    let at = Target::parse(if fader { "mixer.fader[track=Drums]" } else { "item:10" }).unwrap();
    let press = window
        .does(|s| {
            crate::control::point_in(
                s,
                PointerInput::Press {
                    at,
                    held,
                    button: Button::Left,
                    clicks: 1,
                },
            )
        })
        .unwrap();
    let x = press["at"][0].as_f64().unwrap();
    let y = press["at"][1].as_f64().unwrap();
    let to = if fader {
        Target::parse(&format!("{x},{}", y + 20.0))
    } else {
        Target::parse("t=4,track=1")
    }
    .unwrap();
    window
        .does(|s| crate::control::point_in(s, PointerInput::Move { to: to.clone(), held }))
        .unwrap();
    for (index, peer) in people.iter().enumerate().skip(1) {
        run(
            peer,
            TrackAction::RenameTrack {
                id: TRACK,
                name: format!("Kit {index}"),
            },
        )
        .unwrap();
    }
    run(
        other,
        ItemAction::MoveItem {
            id: ITEM,
            track: TRACK,
            position: 1.25,
        },
    )
    .unwrap();
    run(
        other,
        ItemAction::TrimItem {
            id: ITEM,
            start: 1.25,
            end: 2.75,
        },
    )
    .unwrap();
    run(other, TrackAction::RemoveTrack { id: TrackId(2) }).unwrap();
    room.pump();
    window.does(|screen| screen.redraw());
    window.settle();
    assert_eq!(local.borrow().timeline().view, view);
    assert_eq!(local.borrow().timeline().presence.items, [ITEM]);
    let before = local.borrow().project();
    if delete {
        if fader {
            run(other, TrackAction::RemoveTrack { id: TRACK }).unwrap();
        } else {
            run(other, ItemAction::RemoveItem { id: ITEM }).unwrap();
        }
        room.pump();
        window.does(|screen| screen.redraw());
        window.settle();
        let message = window.does(|s| s.refused.peek().clone());
        assert_eq!(
            message.as_deref(),
            Some(if fader { "The track was removed." } else { "The item was removed." })
        );
    }
    let released = window.does(|s| crate::control::point_in(s, PointerInput::Release { at: Some(to), held }));
    if !delete {
        released.unwrap();
        let after = local.borrow().project();
        if fader {
            assert!(after.mixer.strip(TRACK).gain < 1.0);
        } else {
            assert!(after.items.get(ITEM).unwrap().position > 2.0);
        }
        assert_eq!(after.items.get(ITEM).unwrap().length, 1.5);
        room.pump();
        for peer in &people {
            assert_eq!(peer.borrow().project(), after);
        }
        run(local, HistoryAction::Undo).unwrap();
        assert_eq!(local.borrow().project(), before);
    }
    room.pump();
    for peer in &people {
        assert_eq!(peer.borrow().project(), room.engine.project.state());
    }
}
