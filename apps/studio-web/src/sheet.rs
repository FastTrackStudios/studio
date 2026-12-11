//! The page under a song's head on Chart and Lyrics: its engraved chart
//! (notation-view's `EngravedPage`, its pages as SVG in a browser), the
//! bar playing lit and followed, a pressed bar sought; or its lyrics
//! (lyrics-view), the line sung lit. studio-ios's `sheet_page`, following
//! where the song is (`seconds`, negative when it isn't playing).

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::navigation::Tab;

use crate::library::{self, SongRead};

#[component]
pub fn SheetPage(tab: Tab, read: Rc<SongRead>, width: f64, seconds: ReadSignal<f64>, on_seek: Callback<f64>) -> Element {
    #[expect(clippy::cast_possible_truncation, reason = "a page's width in pixels")]
    let width = width as f32;
    let words = |why: &str| {
        rsx! {
            div { "data-home-sheet-none": "", style: "width:{width}px; height:420px; display:flex; align-items:center; justify-content:center; text-align:center; background:#0d0e11; border-radius:8px; color:#9aa0aa; font:14px system-ui, sans-serif; padding:24px; box-sizing:border-box;", "{why}" }
        }
    };
    match tab {
        Tab::Lyrics => match &read.none {
            Some(why) if read.page.sections.is_empty() => words(why),
            _ => rsx! { Lyrics { read: read.clone(), width, seconds } },
        },
        _ => match &read.none {
            Some(why) => words(why),
            None => rsx! {
                div { "data-home-chart": "", style: "width:{width}px; display:flex;",
                    notation_view::EngravedPage {
                        song: read.sheet.title.clone(),
                        text: read.text.clone(),
                        page: read.page.clone(),
                        execute: Callback::new(|_: chart::ChartAction| Err("this page shows the chart; change it in Studio".to_owned())),
                        width: Some(width),
                        playhead: seconds(),
                        onseek: on_seek,
                        reading: true,
                        bleed: true,
                    }
                }
            },
        },
    }
}

/// The song's lyrics, the line sung lit (where it is, read each frame).
#[component]
fn Lyrics(read: Rc<SongRead>, width: f32, seconds: ReadSignal<f64>) -> Element {
    let words = use_memo(use_reactive!(|read| library::lyrics_of(&read.page)));
    rsx! {
        div { "data-home-lyrics": "", "data-at": "{seconds():.2}", style: "position:relative; width:{width}px; height:520px; border-radius:8px; overflow:hidden;",
            lyrics_view::view::LyricsView {
                words: words(),
                at: seconds(),
                start_size: Some((f64::from(width), 520.0)),
                empty: format!("No lyrics in {}'s chart.", read.sheet.title),
            }
        }
    }
}
