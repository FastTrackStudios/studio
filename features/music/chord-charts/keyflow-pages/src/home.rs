//! Home on a phone: the charts as a clean list in the family's look (the
//! shell's colours, Session's rows): each chart's title, what it's in
//! (tempo, meter, bars), and its key, a chip in the key's colour round the
//! circle of fifths. A tap opens the chart. Where the entries come from is
//! [`Keyflow::library`]'s; this only draws them.

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;

use crate::actions::{Action, SpaceId};
use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::{Entry, Keyflow};
use crate::supply::Shelf;
use crate::theory::Key;

/// What a chart says of itself, for its row.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// The key it starts in, as the chart names it.
    pub key: Option<String>,
    /// Quarter notes a minute at the start.
    pub tempo: Option<f64>,
    pub meter: (u8, u8),
    pub bars: usize,
}

impl Summary {
    /// `entry` read; none when its text doesn't read.
    #[must_use]
    pub fn of(entry: &Entry) -> Option<Summary> {
        // Listed, not read: nothing is known of it but its name.
        if entry.unread {
            return None;
        }
        let page = entry.opened().page().ok()?;
        Some(Summary {
            key: page.key.clone().filter(|key| !key.trim().is_empty()),
            tempo: page.tempo,
            meter: if page.meter.0 == 0 || page.meter.1 == 0 {
                (4, 4)
            } else {
                page.meter
            },
            bars: page.sections.iter().map(|section| section.bars.len()).sum(),
        })
    }

    /// What the row's second line says: `72 BPM · 4/4 · 32 bars`. The tempo is
    /// in the beats the meter counts, as the page and the transport show it.
    #[must_use]
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(tempo) = self.tempo {
            let beats = if chord_chart::time::Tempo::counts_dotted_quarters(self.meter) {
                tempo / 1.5
            } else {
                tempo
            };
            parts.push(format!("{beats:.0} BPM"));
        }
        parts.push(format!("{}/{}", self.meter.0, self.meter.1));
        parts.push(format!("{} {}", self.bars, if self.bars == 1 { "bar" } else { "bars" }));
        parts.join(" · ")
    }
}

/// What a row of the library says beside the title of `entry`: where it is,
/// as it's found again in the computer's own files; on an iPhone or iPad
/// (`folders` false), where an app's folder has no name a person knows, what
/// it's in, as [`Summary::line`] says it.
#[must_use]
pub fn beside(entry: &Entry, folders: bool) -> String {
    if folders {
        return entry.from.clone();
    }
    Summary::of(entry).map(|summary| summary.line()).unwrap_or_default()
}

/// A key's hue, degrees: round the circle of fifths, as Session's key chips
/// are (C orange, D yellow, Ab blue). None when it isn't a key.
#[must_use]
pub fn key_hue(key: &str) -> Option<u32> {
    let fifths = (u32::from(Key::read(key)?.semitone()) * 7) % 12;
    Some((fifths * 30 + 20) % 360)
}

/// A library with fewer charts than this is looked through, not searched.
const SEARCHED_FROM: usize = 8;

/// Whether `query` finds a chart called `title`: each of its words is in
/// the title, in any order, whatever the case and the punctuation (`dont
/// stop` finds `Don't Stop Me`). An empty query finds everything.
#[must_use]
pub fn finds(title: &str, query: &str) -> bool {
    let plain = |text: &str| {
        text.chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let title = plain(title);
    plain(query).split_whitespace().all(|word| title.contains(word))
}

/// The library as Home lists it: the snippets, the charts `query` finds,
/// and how many charts there are in all.
#[must_use]
pub fn listed(library: &[Entry], query: &str) -> (Vec<Entry>, Vec<Entry>, usize) {
    let (snippets, mut charts): (Vec<Entry>, Vec<Entry>) = library.iter().cloned().partition(|entry| entry.snippet);
    let all = charts.len();
    charts.retain(|entry| finds(&entry.title, query));
    (snippets, charts, all)
}

/// `charts` as Home lists them: under one heading, or this device's and then
/// the account's ([`Supply::shelf`](crate::supply::Supply::shelf)).
#[must_use]
pub(crate) fn shelved(charts: Vec<Entry>, shelf: Option<&Shelf>) -> (Vec<Entry>, Option<(String, Vec<Entry>)>) {
    match shelf {
        None => (charts, None),
        Some(shelf) => {
            let (theirs, here) = charts.into_iter().partition(|entry| (shelf.holds)(&entry.from));
            (here, Some((shelf.name.clone(), theirs)))
        }
    }
}

/// On the row of a chart of this device, with an account to move it to:
/// asked first, and once more before it goes.
#[component]
pub(crate) fn BringButton(entry: Entry) -> Element {
    let keyflow: Keyflow = use_context();
    let mut asked = use_signal(|| false);
    let shelf = keyflow.supply.read().as_ref().and_then(|supply| supply.shelf.clone());
    let Some(shelf) = shelf.filter(|shelf| !entry.snippet && !(shelf.holds)(&entry.from)) else {
        return rsx! {};
    };
    let touch = if keyflow.phone() {
        "min-height:44px; padding:0 14px; font-size:14px;"
    } else {
        "padding:3px 10px; font-size:12px;"
    };
    let (label, look) = if asked() {
        ("Move it?", format!("border:0; background:{ACCENT}; color:{ON_ACCENT};"))
    } else {
        (
            "To account",
            format!("border:1px solid {RIM}; background:transparent; color:{DIM};"),
        )
    };
    rsx! {
        button {
            "data-action": if asked() { "library.bring" } else { "library.bring-ask" },
            title: "Move this chart to your account, to open it on your other devices",
            style: "flex:none; {touch} font-weight:600; border-radius:999px; cursor:pointer; {look}",
            onclick: move |event| {
                // The row under it opens the chart.
                event.stop_propagation();
                if asked() {
                    asked.set(false);
                    (shelf.bring)(&entry);
                } else {
                    asked.set(true);
                }
            },
            "{label}"
        }
    }
}

/// Home's search over a library of `all` charts, `first` the chart Enter
/// opens. Nothing for a library short enough to look through.
#[component]
pub fn Search(query: Signal<String>, all: usize, first: Option<Entry>) -> Element {
    let keyflow: Keyflow = use_context();
    let mut query = query;
    if all < SEARCHED_FROM {
        return rsx! {};
    }
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() {
        (crate::arrangement::TOUCH, 16)
    } else {
        (32.0, 13)
    };
    rsx! {
        input {
            "data-library-search": "",
            r#type: "search",
            aria_label: "Find a chart",
            placeholder: "Find a chart",
            autocomplete: "off",
            value: "{query}",
            style: "width:100%; height:{height}px; box-sizing:border-box; padding:0 12px; margin:0 0 8px; border-radius:10px; border:1px solid rgba(255,255,255,0.14); background:#1D1E22; color:inherit; font-size:{font}px;",
            oninput: move |event| query.set(event.value()),
            // Its keys are its own, never the window's.
            onkeydown: move |event| {
                event.stop_propagation();
                match event.key().to_string().as_str() {
                    "Escape" => query.set(String::new()),
                    "Enter" => {
                        if let Some(first) = &first {
                            keyflow.open(first);
                        }
                    }
                    _ => {}
                }
            },
        }
    }
}

/// What Home says when a search finds nothing, or there is nothing.
#[must_use]
pub fn nothing(all: usize, query: &str, none: &str) -> String {
    if all == 0 {
        none.to_owned()
    } else {
        format!("No chart is called “{}”", query.trim())
    }
}

/// How Import and Paste look: small buttons beside New chart, or (`touch`)
/// words in a phone's top bar, as high as a thumb.
#[must_use]
pub(crate) fn button_look(touch: bool) -> String {
    let own = if touch {
        "height:44px; padding:0 10px; border:none; background:none; color:var(--as-text); font-size:15px; font-weight:600;".to_owned()
    } else {
        format!(
            "margin-right:8px; padding:4px 10px; border-radius:6px; font-size:12px; border:1px solid {RIM}; background:#1D1E22; color:{INK};"
        )
    };
    format!("display:inline-flex; align-items:center; box-sizing:border-box; cursor:pointer; {own}")
}

/// Home: the charts, then the snippets.
#[component]
pub fn PhoneHome() -> Element {
    let keyflow: Keyflow = use_context();
    let query = use_signal(String::new);
    let (snippets, charts, all) = listed(&keyflow.library.read(), &query.read());
    let empty = nothing(all, &query.read(), "No charts yet: New chart makes one");
    let has_sets = keyflow.supply.read().as_ref().is_some_and(|supply| supply.sets.is_some());
    let first = charts.first().cloned();
    let shelf = keyflow.supply.read().as_ref().and_then(|supply| supply.shelf.clone());
    let (charts, account) = shelved(charts, shelf.as_ref());
    let heading = match account {
        Some(_) => Some("On this device"),
        None => (has_sets || !snippets.is_empty()).then_some("Charts"),
    };
    rsx! {
        div {
            "data-home": "",
            // Files dropped here are Import's, as on a desktop's Home.
            ondragover: move |event: DragEvent| crate::import::over(&event),
            ondrop: move |event: DragEvent| crate::import::dropped(keyflow, &event),
            style: "position:absolute; inset:0; overflow-y:auto; overflow-x:hidden; box-sizing:border-box; padding:0 0 12px; \
                    background:var(--as-bg); color:var(--as-text); -webkit-overflow-scrolling:touch;",
            style { ".kf-home-said {{ position:sticky; top:0; z-index:1; background:var(--as-bg); display:flex; flex-direction:column; gap:8px; padding:8px 12px; }} .kf-home-said:empty {{ display:none; }}" }
            // Said over the list, however far down it is.
            div { class: "kf-home-said", crate::notes::LibraryNotes {} crate::import::ImportReport {} }
            if has_sets {
                button {
                    "data-phone-setlists": "",
                    style: "width:100%; min-height:60px; display:flex; align-items:center; gap:12px; padding:0 16px; box-sizing:border-box; border:0; border-bottom:1px solid var(--as-border); background:none; color:var(--as-text); font-size:17px; font-weight:700; text-align:left; cursor:pointer; touch-action:manipulation;",
                    onclick: move |_| keyflow.run(Action::Space(SpaceId::Setlists)),
                    span { style: "flex:none; display:flex; color:var(--as-muted);", launcher_view::Icon { name: launcher_view::I::Setlist, size: 20 } }
                    span { style: "flex:1 1 0;", "Setlists" }
                    span { style: "flex:none; display:flex; color:var(--as-muted);", launcher_view::Icon { name: launcher_view::I::ChevRight, size: 18 } }
                }
            }
            if all >= SEARCHED_FROM {
                div { style: "padding:8px 12px 0;", Search { query, all, first } }
            }
            // The one list needs no name.
            Group { name: heading.map(str::to_owned), empty: empty.clone(), entries: charts }
            if let Some((name, songs)) = account {
                Group { name, empty, entries: songs }
            }
            if !snippets.is_empty() {
                Group { name: "Snippets".to_owned(), empty: "", entries: snippets }
            }
        }
    }
}

/// A heading, if it has one, and its rows, as wide as the window.
#[component]
fn Group(name: Option<String>, empty: String, entries: Vec<Entry>) -> Element {
    let count = entries.len();
    rsx! {
        if let Some(name) = name {
            div { style: "display:flex; align-items:center; gap:12px; padding:12px 16px 6px; font-size:13px; color:var(--as-muted);",
                span { style: "flex:1 1 0; font-weight:600;", "{name}" }
                span { "{count}" }
            }
        }
        div { style: "border-bottom:1px solid var(--as-border);",
            if entries.is_empty() {
                div { style: "padding:18px 16px; font-size:14px; color:var(--as-muted);", "{empty}" }
            }
            for (n, entry) in entries.into_iter().enumerate() {
                Row { key: "{n}", entry, first: n == 0 }
            }
        }
    }
}

/// One chart or snippet: opened when pressed.
#[component]
fn Row(entry: Entry, first: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let kind = if entry.snippet { "snippet" } else { "chart" };
    let summary = use_memo(use_reactive!(|entry| Summary::of(&entry)));
    let summary = summary.read().clone();
    let line = summary.as_ref().map(Summary::line).unwrap_or_default();
    let key = summary.and_then(|summary| summary.key);
    let rule = if first { "none" } else { "1px solid var(--as-border)" };
    let opens = entry.clone();
    rsx! {
        div {
            "data-library-chart": "{entry.title}",
            "data-library-kind": "{kind}",
            role: "button",
            style: "display:flex; align-items:center; gap:12px; min-height:60px; box-sizing:border-box; padding:8px 16px; border-top:{rule}; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| keyflow.open(&opens),
            div { style: "flex:1 1 0; min-width:0;",
                div { style: "font-size:17px; font-weight:700; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{entry.title}" }
                if !line.is_empty() {
                    div { style: "margin-top:2px; font-size:13px; color:var(--as-muted); white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{line}" }
                }
            }
            BringButton { entry: entry.clone() }
            if let Some(key) = key {
                KeyChip { name: key }
            }
        }
    }
}

/// The key, in its colour.
#[component]
fn KeyChip(name: String) -> Element {
    let style = match key_hue(&name) {
        Some(hue) => format!("background:hsl({hue} 55% 20%); color:hsl({hue} 90% 72%); border:1px solid hsl({hue} 50% 30%);"),
        None => "background:var(--as-raised); color:var(--as-muted); border:1px solid var(--as-border);".to_owned(),
    };
    rsx! {
        span {
            "data-key": "{name}",
            style: "flex:none; min-width:40px; height:30px; box-sizing:border-box; padding:0 8px; border-radius:9px; display:flex; align-items:center; justify-content:center; font-size:14px; font-weight:700; {style}",
            "{crate::theory::shown(&name)}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Entry {
        Entry {
            title: "Steady Ground".into(),
            from: "Steady Ground.kf".into(),
            text: text.into(),
            song: None,
            snippet: false,
            unread: false,
        }
    }

    #[test]
    fn a_row_says_the_key_the_tempo_the_meter_and_the_bars() {
        let text = format!("Steady Ground\n{}", crate::state::new_chart_text());
        let summary = Summary::of(&entry(&text)).expect("a new chart reads");
        assert_eq!(summary.meter, (4, 4));
        assert!(summary.bars > 0, "{summary:?}");
        let line = summary.line();
        assert!(line.contains("4/4") && line.contains("bars"), "{line}");
        assert_eq!(
            Summary {
                key: Some("G".into()),
                tempo: Some(72.0),
                meter: (6, 8),
                bars: 1
            }
            .line(),
            "48 BPM · 6/8 · 1 bar",
            "a dotted quarter a beat, as the page says"
        );
        assert_eq!(
            Summary {
                key: None,
                tempo: None,
                meter: (4, 4),
                bars: 0
            }
            .line(),
            "4/4 · 0 bars"
        );
    }

    #[test]
    fn a_search_finds_a_title_by_its_words_whatever_the_punctuation() {
        use super::{finds, listed, nothing};
        assert!(finds("Don't Stop Me", "dont stop") && finds("Don't Stop Me", "ME don"));
        assert!(!finds("Don't Stop Me", "stop now"));
        assert!(finds("Steady Ground", "  "), "nothing typed finds everything");
        let library: Vec<Entry> = ["Steady Ground", "Harbor Lights", "Steady On"]
            .map(|title| Entry {
                title: title.into(),
                ..entry("")
            })
            .into();
        let snippet = Entry {
            snippet: true,
            ..entry("")
        };
        let (snippets, charts, all) = listed(&[library.as_slice(), &[snippet]].concat(), "steady");
        assert_eq!(
            (
                snippets.len(),
                charts.iter().map(|chart| chart.title.as_str()).collect::<Vec<_>>(),
                all
            ),
            (1, vec!["Steady Ground", "Steady On"], 3)
        );
        assert_eq!(
            (nothing(0, "", "None yet"), nothing(3, " tide ", "None yet")),
            ("None yet".to_owned(), "No chart is called “tide”".to_owned())
        );
    }

    #[test]
    fn a_song_listed_but_not_read_says_only_its_name() {
        let listed = Entry { unread: true, ..entry("") };
        assert_eq!(Summary::of(&listed), None);
    }

    #[test]
    fn a_row_says_where_a_chart_is_only_where_that_is_a_place_to_go_to() {
        let entry = Entry {
            from: "/var/mobile/Containers/Data/Application/79D80116/Documents/Keyflow/Steady Ground.kf".into(),
            ..entry(&format!("Steady Ground\n{}", crate::state::new_chart_text()))
        };
        assert_eq!(beside(&entry, true), entry.from);
        assert_eq!(beside(&entry, false), "120 BPM · 4/4 · 4 bars");
    }

    #[test]
    fn a_key_is_coloured_round_the_circle_of_fifths_as_sessions_chips_are() {
        // Session's chips: C orange-red, D yellow, Ab blue.
        assert_eq!(key_hue("C"), Some(20));
        assert_eq!(key_hue("D"), Some(80));
        assert_eq!(key_hue("Ab"), Some(260));
        assert_eq!(key_hue("G"), Some(50), "a fifth above C");
        assert_eq!(key_hue("F#m"), key_hue("Gbm"), "spelt either way");
        assert_ne!(key_hue("C"), key_hue("G"));
        assert_eq!(key_hue("nonsense"), None);
    }
}
