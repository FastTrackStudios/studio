//! The page a musician opens from their link: who it's for and what they
//! play, then each song with its charts (a press opens one, engraved in
//! their key, to read or save as a PDF) and a Play for its reference.

use dioxus::prelude::*;
use setlist_planner::icons::{Icon, IconName};

use crate::mine::{MineChart, MineSong};

/// A chart asked for: song `n`'s chart number `chart`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub n: usize,
    pub chart: usize,
}

#[component]
pub fn MinePage(
    /// Who it's for ("Everyone" on the band's link).
    name: String,
    plays: Vec<String>,
    songs: Vec<MineSong>,
    on_chart: EventHandler<Pick>,
    on_play: EventHandler<usize>,
) -> Element {
    let plays = plays.join(" · ");
    let count = songs.len();
    rsx! {
        section { class: "fts-page", "data-fts-mine": "",
            div { class: "fts-mine-who",
                span { class: "fts-mine-for", "For {name}" }
                if !plays.is_empty() {
                    span { class: "fts-link-parts", "{plays}" }
                }
            }
            if count == 0 {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "No songs on this set yet" }
                    p { "When the set has songs, their charts and references show here." }
                }
            }
            ol { class: "fts-mine",
                for song in songs {
                    li { class: "fts-song", key: "{song.n}", "data-fts-song": "{song.n}",
                        div { class: "fts-song-top",
                            span { class: "fts-num", "{song.n + 1}" }
                            div { class: "fts-song-title",
                                "{song.title}"
                                if let Some(artist) = &song.artist {
                                    span { class: "fts-song-artist", "{artist}" }
                                }
                            }
                            if let Some(key) = &song.key {
                                span { class: "fts-key", title: "The key the band plays it in", "{key}" }
                            }
                            button { class: "fts-btn fts-quiet", "data-fts-play": "{song.n}", title: "Play the reference with its chart",
                                onclick: {
                                    let n = song.n;
                                    move |_| on_play.call(n)
                                },
                                Icon { name: IconName::Play }
                                "Play"
                            }
                        }
                        if song.charts.is_empty() {
                            p { class: "fts-song-none", "No chart for this song yet." }
                        } else {
                            div { class: "fts-charts",
                                for (c, chart) in song.charts.iter().enumerate() {
                                    ChartButton { key: "{c}", chart: chart.clone(), pick: Pick { n: song.n, chart: c }, on_chart }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ChartButton(chart: MineChart, pick: Pick, on_chart: EventHandler<Pick>) -> Element {
    let ready = chart.path.is_some() || chart.session;
    rsx! {
        button { class: "fts-chart", "data-fts-chart": "{chart.label}", disabled: !ready, onclick: move |_| on_chart.call(pick),
            Icon { name: IconName::Music }
            "{chart.label}"
            if let Some(key) = &chart.reads_in {
                span { class: "fts-key", "{key}" }
            }
        }
    }
}
