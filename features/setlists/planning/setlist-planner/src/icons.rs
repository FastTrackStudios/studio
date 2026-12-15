//! The hub's icons: one stroke family (24-unit grid, 1.75 stroke, round
//! ends), drawn here so the page carries no icon font.

use dioxus::prelude::*;

/// Which icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    Plus,
    Check,
    Chevron,
    Back,
    Search,
    Play,
    Pause,
    Segue,
    Up,
    Down,
    Remove,
    Link,
    Copy,
    Download,
    Music,
    People,
    Loop,
}

impl IconName {
    /// Its path data.
    fn paths(self) -> &'static [&'static str] {
        match self {
            IconName::Plus => &["M12 5v14", "M5 12h14"],
            IconName::Check => &["M5 12.5l4.5 4.5L19 7.5"],
            IconName::Chevron => &["M9 6l6 6-6 6"],
            IconName::Back => &["M15 6l-6 6 6 6"],
            IconName::Search => &["M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z", "M20 20l-4-4"],
            IconName::Play => &["M8 5.5v13l11-6.5z"],
            IconName::Pause => &["M8 5v14", "M16 5v14"],
            IconName::Segue => &["M4 12h11", "M12 7l5 5-5 5", "M20 5v14"],
            IconName::Up => &["M6 15l6-6 6 6"],
            IconName::Down => &["M6 9l6 6 6-6"],
            IconName::Remove => &["M6 6l12 12", "M18 6L6 18"],
            IconName::Link => &[
                "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1",
                "M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
            ],
            IconName::Copy => &["M9 9h10v10H9z", "M5 15V5h10"],
            IconName::Download => &["M12 4v11", "M7 10l5 5 5-5", "M5 20h14"],
            IconName::Music => &[
                "M9 18V6l10-2v12",
                "M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
                "M19 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
            ],
            IconName::People => &[
                "M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
                "M2 21v-1a6 6 0 0 1 12 0v1",
                "M16 3.5a4 4 0 0 1 0 7.5",
                "M22 21v-1a6 6 0 0 0-4-5.6",
            ],
            IconName::Loop => &[
                "M17 2l3 3-3 3",
                "M4 11V9a4 4 0 0 1 4-4h12",
                "M7 22l-3-3 3-3",
                "M20 13v2a4 4 0 0 1-4 4H4",
            ],
        }
    }
}

/// `name`, sized by the text around it, hidden from screen readers (its
/// button carries the words).
#[component]
pub fn Icon(name: IconName) -> Element {
    rsx! {
        svg {
            class: "fts-ico",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.75",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in name.paths() {
                path { d: "{d}" }
            }
        }
    }
}
