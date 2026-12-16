//! The desktop's title bar on a laptop's page (setlist-bar's
//! `SetlistTitle`): the set's name and its switcher, its songs as tabs with
//! their sections, the arrows between them, and the songs' navigator down
//! the left while its switch is on. Ignition's page wears it as the
//! desktop's window does, its foot then without the set button
//! (`set_in_title`). The faces the desktop puts beside it (the lights
//! link, DMX, audio, the link mode) are its engine's, so they aren't here.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use launcher_model::{Press, RunningOrder};
use project::ProjectState;
use setlist::{EntryId, PerformAction, SetlistId, SetlistStore as _};
use setlist_bar::model::{Listed, Outline, Set};
use studio_web_assembly::Store;

/// The library's setlists for the switcher, `shown` the one open (the
/// page opens one set at a time).
#[must_use]
pub fn listed(store: &Store, shown: Option<&SetlistId>) -> Vec<Listed> {
    let mut listed: Vec<Listed> = store
        .setlists()
        .setlists()
        .map(|setlist| {
            let here = shown == Some(&setlist.id);
            Listed { id: setlist.id.clone(), name: setlist.name.clone(), open: here, shown: here }
        })
        .collect();
    listed.sort_by_key(|listed| (!listed.open, listed.name.to_lowercase()));
    listed
}

/// The bar's set: `id`'s songs, with `current` the one loaded.
#[must_use]
pub fn set_of(store: &Store, id: &SetlistId, current: Option<EntryId>) -> Option<Set> {
    let resolved = store.resolve(id.clone()).ok()?;
    Some(Set { current, ..Set::of(&resolved, &store.library(), None) })
}

/// Each song's outline (its sections across its tab), read from its session.
#[must_use]
pub fn outlines(store: &Store, order: &RunningOrder) -> BTreeMap<EntryId, Outline> {
    order
        .songs()
        .iter()
        .enumerate()
        .filter_map(|(n, row)| {
            let read = crate::library::read_song(store, order, n)?;
            Some((row.entry, setlist_bar::model::outline(&read.project)?))
        })
        .collect()
}

/// What a press on the bar does on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// A press as the page's own (a song's tab, the arrows).
    Press(Press),
    /// Another setlist, from the switcher.
    Open(SetlistId),
    /// The setlist closed (the switcher's ×): none open.
    Close,
    /// Play (true) or stop the song shown.
    Play(bool),
    Nothing,
}

/// [`Asked`] for what the bar asks the performer. Roll-on and hearing are
/// the desktop engine's: nothing here.
#[must_use]
pub fn asked(action: PerformAction) -> Asked {
    match action {
        PerformAction::GoToSong { entry } => Asked::Press(Press::Song(entry)),
        PerformAction::NextSong => Asked::Press(Press::Step(1)),
        PerformAction::PreviousSong => Asked::Press(Press::Step(-1)),
        PerformAction::OpenSetlist { setlist, .. } => Asked::Open(setlist),
        PerformAction::CloseSetlist => Asked::Close,
        PerformAction::PlaySetlist => Asked::Play(true),
        PerformAction::StopSetlist => Asked::Play(false),
        PerformAction::SetLive { .. } | PerformAction::Hear { .. } => Asked::Nothing,
    }
}

/// The bar across the page's top and its navigator, fed from the page: the
/// setlists, the set with its song loaded, each song's outline, the song
/// shown and where it is.
#[component]
pub fn TitleBar(
    setlists: Vec<Listed>,
    set: Set,
    outlines: BTreeMap<EntryId, Outline>,
    project: ReadSignal<ProjectState>,
    playhead: ReadSignal<f32>,
    width: f64,
    on_ask: EventHandler<Asked>,
    on_seek: Callback<f64>,
) -> Element {
    // setlist-bar takes signals (the desktop's screen holds them): these
    // follow what the page gives.
    let mut setlists_now = use_signal(Vec::new);
    let mut set_now = use_signal(Set::default);
    let mut outlines_now = use_signal(BTreeMap::new);
    let mut project_now = use_signal(ProjectState::default);
    let mut playhead_now = use_signal(|| 0.0_f32);
    let left_at = use_signal(BTreeMap::<EntryId, f64>::new);
    let navigator = use_signal(|| false);
    use_effect(use_reactive!(|(setlists,)| setlists_now.set(setlists)));
    use_effect(use_reactive!(|(set,)| set_now.set(set)));
    use_effect(use_reactive!(|(outlines,)| outlines_now.set(outlines)));
    use_effect(move || project_now.set(project.read().clone()));
    use_effect(move || playhead_now.set(playhead()));
    let on_perform = move |action: PerformAction| on_ask.call(asked(action));
    rsx! {
        div { "data-title-bar": "", style: "flex:none; height:{setlist_bar::HEIGHT}px; display:flex; position:relative;",
            div { style: "flex:1 1 0; min-width:0; height:100%; position:relative;",
                setlist_bar::SetlistTitle {
                    setlists: setlists_now,
                    set: set_now,
                    outlines: outlines_now,
                    project: project_now,
                    playhead: playhead_now,
                    left_at,
                    navigator,
                    width,
                    on_perform,
                }
            }
        }
        if navigator() {
            div { "data-title-navigator": "", style: "position:absolute; left:0; top:{setlist_bar::HEIGHT}px; bottom:0; z-index:20; display:flex;",
                setlist_bar::Navigator {
                    set: set_now,
                    outlines: outlines_now,
                    project: project_now,
                    playhead: playhead_now,
                    left_at,
                    navigator,
                    on_perform,
                    on_seek: move |seconds: f64| on_seek.call(seconds),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_asks_are_the_pages_presses() {
        let entry = EntryId(7);
        assert_eq!(asked(PerformAction::GoToSong { entry }), Asked::Press(Press::Song(entry)));
        assert_eq!(asked(PerformAction::NextSong), Asked::Press(Press::Step(1)));
        assert_eq!(asked(PerformAction::PreviousSong), Asked::Press(Press::Step(-1)));
        let sunday = SetlistId("sunday".into());
        assert_eq!(asked(PerformAction::OpenSetlist { setlist: sunday.clone(), from: None }), Asked::Open(sunday));
        assert_eq!(asked(PerformAction::CloseSetlist), Asked::Close);
        assert_eq!((asked(PerformAction::PlaySetlist), asked(PerformAction::StopSetlist)), (Asked::Play(true), Asked::Play(false)));
        assert_eq!(asked(PerformAction::SetLive { on: true }), Asked::Nothing);
    }
}
