//! The musician's pages: their set ([`Mine`], `setlist-send`'s page given
//! the library) and one of their charts ([`Sheet`]): its `.kf` read from
//! Drive (through the link, when opened from one), moved to the key they
//! read it in, engraved, and printed to a PDF from the browser.

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess as _};
use setlist::SetlistId;
use setlist_drive::STUDIO;
use setlist_planner::icons::{Icon, IconName};
use setlist_send::mine::MineChart;

use crate::library::Library;

/// Where a chart is on Drive: `path` is relative to the songs' folder.
fn doc_of(path: &song::RelativePath) -> Option<DocPath> {
    DocPath::new(&format!("{STUDIO}/Songs/{}", path.as_str()))
}

/// `source` in `key` (none: as written); as written with why when it can't be moved.
fn in_key(source: String, key: Option<song_key::Key>) -> (String, Option<String>) {
    let Some(key) = key else { return (source, None) };
    match chart_editing::in_key(&source, &setlist_planner::model::key_name(key)) {
        Ok(moved) => (moved, None),
        Err(why) => (source, Some(why.to_string())),
    }
}

/// The chart's text as written: its `.kf` file, or the song's session's
/// chart (song `n` of `setlist`, its session fetched first).
async fn source_of(library: &Library, setlist: &SetlistId, n: usize, chart: &MineChart) -> Result<String, String> {
    if chart.session {
        let order = crate::library::running_order(&library.store, setlist).ok_or("the set isn't in the library")?;
        crate::library::fetch_sessions(library, &order).await;
        let read = crate::library::read_song(&library.store, &order, n).ok_or("the song isn't in the set")?;
        return match read.none {
            Some(why) => Err(why),
            None => Ok(read.text),
        };
    }
    let doc = chart.path.as_ref().and_then(doc_of).ok_or("this song isn't in the library")?;
    let bytes = library.drive.read(&library.org, &doc).await.map_err(|why| why.to_string())?;
    String::from_utf8(bytes).map_err(|_| "the chart isn't text".to_owned())
}

/// One chart (song `n` of `setlist`'s), engraved in the key its reader reads.
#[component]
pub fn Sheet(
    library: Library,
    setlist: SetlistId,
    n: usize,
    song: String,
    chart: MineChart,
    width: f64,
    on_back: EventHandler<()>,
) -> Element {
    let read = use_resource({
        let (library, chart, setlist) = (library.clone(), chart.clone(), setlist.clone());
        move || {
            let (library, chart, setlist) = (library.clone(), chart.clone(), setlist.clone());
            async move {
                source_of(&library, &setlist, n, &chart)
                    .await
                    .map(|source| in_key(source, chart.written))
            }
        }
    });
    let reads_in = chart.reads_in.clone().map(|key| format!("in {key}")).unwrap_or_default();
    #[expect(clippy::cast_possible_truncation, reason = "a page's width in pixels")]
    let width = width.clamp(320.0, 900.0) as f32;
    let body = match &*read.read() {
        None => rsx! { p { class: "fts-sub", "Reading the chart…" } },
        Some(Err(why)) => rsx! { div { class: "fts-empty", p { class: "fts-empty-title", "The chart can't be opened" } p { "{why}" } } },
        Some(Ok((text, unmoved))) => match chart_editing::page_of(text, &tempo_map::TempoMap::default(), &song) {
            Err(why) => rsx! { div { class: "fts-empty", p { class: "fts-empty-title", "The chart doesn't read" } p { "{why}" } } },
            Ok(page) => rsx! {
                if let Some(why) = unmoved {
                    p { class: "fts-sub", "This is the chart in the key it was written in: {why}" }
                }
                div { class: "fts-sheet-page", "data-fts-sheet-page": "",
                    notation_view::EngravedPage {
                        song: song.clone(),
                        text: text.clone(),
                        page,
                        execute: Callback::new(|_: chart::ChartAction| Err("this page shows the chart".to_owned())),
                        width: Some(width),
                        reading: true,
                        quiet: true,
                    }
                }
            },
        },
    };
    rsx! {
        section { class: "fts-page fts-sheet", "data-fts-sheet": "{chart.label}",
            div { class: "fts-sheet-head",
                button { class: "fts-btn fts-quiet", "data-fts-back": "", onclick: move |_| on_back.call(()), Icon { name: IconName::Back } "Set" }
                div { class: "fts-sheet-title", "{song} · {chart.label} " span { class: "fts-key", "{reads_in}" } }
                button { class: "fts-btn", "data-fts-pdf": "", title: "Print it, or save it as a PDF", onclick: move |_| print(), Icon { name: IconName::Download } "PDF" }
            }
            {body}
        }
    }
}

/// The browser's print dialog (save as PDF there); the page's print style
/// leaves only the chart.
fn print() {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        // Ignored: a browser that can't print has no dialog to show.
        let _ = window.print();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_is_found_under_the_songs_folder() {
        let path = song::RelativePath::new("Know Me/Bass.kf").unwrap();
        assert_eq!(doc_of(&path).unwrap().as_str(), "Studio/Songs/Know Me/Bass.kf");
    }

    #[test]
    fn a_chart_is_moved_to_the_key_it_is_read_in() {
        let source = "#D\n\nVS\nD G A D\n";
        let key = song_key::Key {
            root: 4,
            minor: false,
            sharps: true,
        };
        let (moved, why) = in_key(source.to_owned(), Some(key));
        assert!(moved.contains("E A B E") && why.is_none(), "{moved}");
        assert_eq!(in_key(source.to_owned(), None).0, source);
        // One in a flat key is in that key, not C.
        let flat = "bEb 100bpm 4/4\n\nVS\nEb | Ab\n";
        let e_flat = song_key::Key {
            root: 3,
            minor: false,
            sharps: false,
        };
        assert_eq!(in_key(flat.to_owned(), Some(e_flat)).0, flat);
        // Lines with more than chords in them move too, and one with no key stays, with why.
        let (moved, _) = in_key("#D 100bpm 4/4\n\nVS\nD | %\n\"Build\" G A\n".to_owned(), Some(key));
        assert!(moved.contains("E | %") && moved.contains("\"Build\" A B"), "{moved}");
        assert!(in_key("VS\nD G\n".to_owned(), Some(key)).1.is_some());
    }
}
