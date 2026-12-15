//! A set's songs, in order, each opening its chart.

use dioxus::prelude::*;

use crate::home::SetList;
use crate::model::{Library, Open};

/// The setlists page: a set's songs when one is chosen, else every set.
#[component]
pub fn Setlists(
    library: ReadSignal<Library>,
    set: Option<usize>,
    open: Option<Open>,
    on_set: EventHandler<Option<usize>>,
    on_song: EventHandler<Open>,
) -> Element {
    let shown = library();
    let Some((at, chosen)) = set.and_then(|at| shown.sets.get(at).map(|chosen| (at, chosen.clone()))) else {
        return rsx! {
            div { class: "kf-scroll", "data-keyflow-page": "setlists",
                h1 { class: "kf-title", "Setlists" }
                p { class: "kf-lede", "Pick a set to step through its charts." }
                SetList { library, on_set: move |at| on_set.call(Some(at)) }
            }
        };
    };
    rsx! {
        div { class: "kf-scroll", "data-keyflow-page": "set",
            button { class: "kf-quiet", style: "margin-bottom: 14px;", "data-keyflow-back": "", onclick: move |_| on_set.call(None), "‹ Setlists" }
            h1 { class: "kf-title", "{chosen.name}" }
            p { class: "kf-lede", {chosen.when.clone().unwrap_or_else(|| "Its songs, in the order they play.".to_owned())} }
            SongList { songs: chosen.songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>(), set: at, open, on_song }
        }
    }
}

/// A set's songs, numbered, the open one marked.
#[component]
pub fn SongList(songs: Vec<String>, set: usize, open: Option<Open>, on_song: EventHandler<Open>) -> Element {
    rsx! {
        div { class: "kf-list",
            for (song, title) in songs.iter().enumerate() {
                {
                let current = open == Some(Open { set, song });
                rsx! {
                button {
                    key: "{song}",
                    class: "kf-row",
                    "aria-current": "{current}",
                    "data-keyflow-song": "{title}",
                    "data-keyflow-song-at": "{song}",
                    onclick: move |_| on_song.call(Open { set, song }),
                    span { class: "kf-num", "{song + 1}" }
                    div { class: "kf-row-main", span { class: "kf-row-title", "{title}" } }
                }
                }
                }
            }
        }
    }
}
