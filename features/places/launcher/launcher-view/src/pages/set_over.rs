//! A set's page over an app that is its view alone (Ignition): the page
//! every app has, with the show under it left as it is until a song of it
//! is pressed.

use dioxus::prelude::*;
use launcher_model::editing::{self, Shelf};
use launcher_model::{Launcher, Press, RunningOrder};
use setlist::{EntryId, SetlistId};

use super::set::SetView;
use crate::editing::use_editing;

/// Set `id`, as the running order open has it when it's that one, else as
/// the setlists say.
#[component]
pub fn SetOver(
    id: SetlistId,
    home: Signal<Launcher>,
    order: Signal<Option<RunningOrder>>,
    phone: bool,
    on_press: EventHandler<Press>,
    on_close: EventHandler<()>,
) -> Element {
    let Some(editing) = use_editing() else { return VNode::empty() };
    let open = order.read().clone().filter(|open| open.id == id);
    let is_open = open.is_some();
    let shown = open.or_else(|| editing::order(&editing.shelf.read(), &id, &home.read().songs_folder));
    // Listed, and no set read to change yet: it's on its way.
    let reading = shown.is_none() && *editing.shelf.read() == Shelf::default();
    let place = home.read().setlists.iter().position(|card| card.id == id);
    let songs: Vec<EntryId> = shown
        .as_ref()
        .map(|order| order.songs().iter().map(|row| row.entry).collect())
        .unwrap_or_default();
    let press = move |press: Press| match press {
        Press::Song(entry) => {
            // Another set open: this one instead, straight on that song.
            let there = place.filter(|_| !is_open).zip(songs.iter().position(|song| *song == entry));
            on_press.call(there.map_or(press, |(set, song)| Press::SetlistAt { set, song }));
            on_close.call(());
        }
        Press::OpenSet => {
            if let Some(n) = place.filter(|_| !is_open) {
                on_press.call(Press::Setlist(n));
            }
            on_close.call(());
        }
        Press::Back => on_close.call(()),
        _ => {
            on_press.call(press);
            on_close.call(());
        }
    };
    rsx! {
        div { class: "scrim ln-scrim", "data-home-set-over-out": "", onclick: move |_| on_close.call(()) }
        div { class: "ln-setover", "data-home-set-over": "{id.0}", "data-form": if phone { "phone" } else { "desktop" },
            SetView { order: shown, reading, today: home.read().today, phone, listens: false, lighting: false, on_press: press }
        }
    }
}
