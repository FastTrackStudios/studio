//! The song's clips beside the arrangement ([`clip_grid_view`]): the song's
//! grid and what the engine plays from it, and what a press asks for run as
//! this window's person.

use actions::Action;
use clip_grid_view::{Ask, Wish};
use dioxus::prelude::*;

use crate::screen::Screen;

/// What `wish` is with the song and the selection as they are.
///
/// # Errors
/// Why there's nothing to do.
fn granted(screen: &Screen, wish: Wish) -> Result<Ask, &'static str> {
    let project = screen.project.peek();
    match wish {
        Wish::AddScene => Ok(clip_grid_view::add_scene(&project)),
        Wish::SceneFromHere => {
            let at = f64::from(*screen.playhead.peek());
            clip_grid_view::scene_from(&project, at).ok_or("nothing plays at the playhead to make a scene of")
        }
        Wish::Fill(track, scene) => {
            let grid = clip_grid_view::shown(&project, &clip_grid::ClipsNow::default());
            let slot = grid.slot(track, scene).ok_or("that slot is gone")?;
            let picked = &screen.timeline.peek().presence.items;
            clip_grid_view::fill(&project, slot, picked).ok_or("select an item of that track first")
        }
    }
}

/// `ask` run: an edit is one step.
fn run(screen: &Screen, ask: Ask) {
    match ask {
        Ask::Edit(actions) => screen.run_actions(actions.into_iter().map(Action::from).collect()),
        Ask::Launch(action) => screen.run_action(action.into()),
    }
}

/// `wish` run, or said why not.
pub(crate) fn grant(screen: &Screen, wish: Wish) {
    match granted(screen, wish) {
        Ok(ask) => run(screen, ask),
        Err(why) => {
            let mut told = screen.told;
            told.set(Some(why.to_owned()));
        }
    }
}

/// A leaf: what plays is asked for as often as the levels are, and only the
/// grid is drawn again.
#[component]
pub(crate) fn ClipsHere() -> Element {
    let screen: Screen = use_context();
    let watched = screen.clone();
    let shown = use_memo(move || {
        let _ = watched.live_beat.read();
        // A window joined to a session elsewhere has the grid, not what plays.
        let hub = watched.platform.hub.as_ref();
        let now = hub.map(|hub| hub.borrow().engine().clips_now()).unwrap_or_default();
        clip_grid_view::shown(&watched.project.read(), &now)
    });
    let asking = screen.clone();
    rsx! {
        clip_grid_view::ClipGridView { shown, onask: move |ask| run(&asking, ask), onwish: move |wish| grant(&screen, wish) }
    }
}
