//! The line that says which effects aren't running.

use dioxus::prelude::ReadableExt as _;
use effect_chains::{EffectsAction, Owner};
use project::ProjectAction;
use signal::{Block, BlockKind, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, engine};
use crate::effects_not_running::{NotRunning, row, says};

fn gone(on: &[&str]) -> NotRunning {
    NotRunning {
        name: "Gone".into(),
        why: "not on this computer".into(),
        on: on.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn the_line_counts_the_effects_and_a_row_says_where_each_is() {
    assert_eq!(says(&[]), None);
    assert_eq!(says(&[gone(&["Kick"])]).as_deref(), Some("1 effect isn't running"));
    assert_eq!(
        says(&[gone(&["Kick", "Kick", "Snare"]), gone(&["Bass"])]).as_deref(),
        Some("4 effects aren't running")
    );
    assert_eq!(
        row(&gone(&["Kick", "Kick", "Snare"])),
        "Gone ×3 · Kick, Snare · not on this computer"
    );
    assert_eq!(row(&gone(&["Kick"])), "Gone · Kick · not on this computer");
}

/// Added, the window says so without being asked; bypassed, it's no loss;
/// undone, it's said again.
#[test]
fn a_window_says_which_effects_arent_running_as_they_come_and_go() {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let effects = |action| {
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action,
        })
    };
    let mut block = Block::new(
        "10".to_string(),
        BlockKind::from_processor(
            &plugin_host::PluginId::new(plugin_host::Format::Clap, "com.example.gone"),
            String::new(),
        ),
    );
    block.name = "Gone".into();
    window.does(|screen| {
        screen.run_actions(
            [
                TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Kick"),
                }
                .into(),
                effects(ChainAction::AddBlock {
                    layer: MAIN.into(),
                    block,
                    at: None,
                }),
            ]
            .into_iter()
            .filter_map(crate::studio::named)
            .collect(),
        );
    });
    let mut until = |window: &mut Window, there: bool| {
        for _ in 0..200 {
            room.pump();
            window.tick();
            let (said, drawn) = (
                window.does(|screen| !screen.effects_not_running.peek().is_empty()),
                window.html().contains("data-testid=\"effects-not-running\""),
            );
            if (said, drawn) == (there, there) {
                return;
            }
        }
        panic!(
            "the line never {}: {:?}",
            if there { "came" } else { "went" },
            window.does(|screen| screen.effects_not_running.peek().clone())
        );
    };
    until(&mut window, true);
    assert_eq!(window.does(|screen| screen.effects_not_running.peek()[0].on.clone()), ["Kick"]);
    window.does(|screen| {
        screen.run_actions(
            crate::studio::named(effects(ChainAction::BypassBlock {
                layer: MAIN.into(),
                block: "10".into(),
                bypass: true,
            }))
            .into_iter()
            .collect(),
        );
    });
    until(&mut window, false);
    window.does(|screen| screen.run_named("history.undo"));
    until(&mut window, true);
}
