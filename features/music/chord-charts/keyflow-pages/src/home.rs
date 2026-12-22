//! Home on a phone: the charts as a clean list in the family's look (the
//! shell's colours, Session's rows): each chart's title, what it's in
//! (tempo, meter, bars), and its key, a chip in the key's colour round the
//! circle of fifths. A tap opens the chart. Where the entries come from is
//! [`Keyflow::library`]'s; this only draws them.

use dioxus::prelude::*;

use crate::state::{Entry, Keyflow};
use crate::theory::Key;

/// What a chart says of itself, for its row.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// The key it starts in, as the chart names it.
    pub key: Option<String>,
    /// Beats a minute at the start.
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

    /// What the row's second line says: `72 BPM · 4/4 · 32 bars`.
    #[must_use]
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(tempo) = self.tempo {
            parts.push(format!("{tempo:.0} BPM"));
        }
        parts.push(format!("{}/{}", self.meter.0, self.meter.1));
        parts.push(format!("{} {}", self.bars, if self.bars == 1 { "bar" } else { "bars" }));
        parts.join(" · ")
    }
}

/// A key's hue, degrees: round the circle of fifths, as Session's key chips
/// are (C orange, D yellow, Ab blue). None when it isn't a key.
#[must_use]
pub fn key_hue(key: &str) -> Option<u32> {
    let fifths = (u32::from(Key::read(key)?.semitone()) * 7) % 12;
    Some((fifths * 30 + 20) % 360)
}

/// Home: the charts, then the snippets.
#[component]
pub fn PhoneHome() -> Element {
    let keyflow: Keyflow = use_context();
    let (snippets, charts): (Vec<Entry>, Vec<Entry>) = keyflow.library.read().iter().cloned().partition(|entry| entry.snippet);
    rsx! {
        div {
            "data-home": "",
            // Files dropped here are Import's, as on a desktop's Home.
            ondragover: move |event: DragEvent| crate::import::over(&event),
            ondrop: move |event: DragEvent| crate::import::dropped(keyflow, &event),
            style: "position:absolute; inset:0; overflow-y:auto; overflow-x:hidden; box-sizing:border-box; padding:6px max(16px, env(safe-area-inset-right)) 18px max(16px, env(safe-area-inset-left)); \
                    background:var(--as-bg); color:var(--as-text); -webkit-overflow-scrolling:touch;",
            div { style: "display:flex; flex-direction:column; gap:10px; margin-top:8px;", crate::notes::LibraryNotes {} crate::import::ImportReport {} }
            Group { name: "Charts", empty: "No charts yet: New chart makes one", entries: charts, crate::import::ImportButton { touch: true } }
            if !snippets.is_empty() {
                Group { name: "Snippets", empty: "", entries: snippets }
            }
        }
    }
}

/// A heading and its rows in one rounded card.
#[component]
fn Group(name: &'static str, empty: &'static str, entries: Vec<Entry>, children: Element) -> Element {
    let count = entries.len();
    rsx! {
        div { style: "display:flex; align-items:center; gap:12px; margin:14px 4px 8px; font-size:13px; color:var(--as-muted);",
            span { style: "flex:1 1 0; font-weight:600;", "{name}" }
            span { "{count}" }
            {children}
        }
        div { style: "border-radius:16px; background:var(--as-surface); border:1px solid var(--as-border); overflow:hidden;",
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
            style: "display:flex; align-items:center; gap:12px; min-height:64px; box-sizing:border-box; padding:10px 16px; border-top:{rule}; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| keyflow.open(&opens),
            div { style: "flex:1 1 0; min-width:0;",
                div { style: "font-size:17px; font-weight:700; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{entry.title}" }
                if !line.is_empty() {
                    div { style: "margin-top:2px; font-size:13px; color:var(--as-muted); white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{line}" }
                }
            }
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
        let text = crate::state::new_chart_text("Steady Ground");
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
            "72 BPM · 6/8 · 1 bar"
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
    fn a_song_listed_but_not_read_says_only_its_name() {
        let listed = Entry { unread: true, ..entry("") };
        assert_eq!(Summary::of(&listed), None);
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
