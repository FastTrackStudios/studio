//! How the player has the screen laid out: their choices, kept across
//! starts by the app (`view.json` in Signal's home). The screen only says
//! what changed ([`PrefsHost::on_change`]); the app writes it.

use dioxus::prelude::*;

/// The screen's layout choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPrefs {
    /// The switches cut down to two short rows (under a chart), else full.
    pub switches_collapsed: bool,
    /// The progress bar (the song strip, with its transport) under the top bar.
    pub strip_shown: bool,
    /// The top bar's engine details: the interface, its rate, the round
    /// trip and the xrun count (an xrun is said, red, whatever this is).
    pub details_shown: bool,
    /// The top bar's Program button (patches pressed while following go
    /// into the show).
    pub program_shown: bool,
}

impl Default for ViewPrefs {
    fn default() -> Self {
        Self {
            switches_collapsed: true,
            strip_shown: true,
            details_shown: false,
            program_shown: false,
        }
    }
}

/// Each choice's name in `view.json`, its field, and how it's set.
type Field = (&'static str, fn(&ViewPrefs) -> bool, fn(&mut ViewPrefs, bool));

const FIELDS: [Field; 4] = [
    ("switches_collapsed", |p| p.switches_collapsed, |p, v| p.switches_collapsed = v),
    ("strip_shown", |p| p.strip_shown, |p, v| p.strip_shown = v),
    ("details_shown", |p| p.details_shown, |p, v| p.details_shown = v),
    ("program_shown", |p| p.program_shown, |p, v| p.program_shown = v),
];

impl ViewPrefs {
    /// As the app keeps it.
    #[must_use]
    pub fn to_json(self) -> String {
        let fields: serde_json::Map<String, serde_json::Value> = FIELDS
            .iter()
            .map(|(name, get, _)| ((*name).to_owned(), get(&self).into()))
            .collect();
        serde_json::Value::Object(fields).to_string()
    }

    /// From what the app kept: a choice missing or unreadable is the default.
    #[must_use]
    pub fn from_json(text: &str) -> Self {
        let read = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
        let mut prefs = Self::default();
        for (name, _, set) in FIELDS {
            if let Some(kept) = read.get(name).and_then(serde_json::Value::as_bool) {
                set(&mut prefs, kept);
            }
        }
        prefs
    }
}

/// The app's keeping of the choices: what they are at the start, and where
/// a change goes.
#[derive(Clone, PartialEq)]
pub struct PrefsHost {
    pub now: ViewPrefs,
    pub on_change: Callback<ViewPrefs>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choices_round_trip_and_anything_unread_is_the_default() {
        let normal = ViewPrefs {
            switches_collapsed: false,
            ..ViewPrefs::default()
        };
        assert_eq!(ViewPrefs::from_json(&normal.to_json()), normal);
        let all = ViewPrefs {
            switches_collapsed: false,
            strip_shown: false,
            details_shown: true,
            program_shown: true,
        };
        assert_eq!(ViewPrefs::from_json(&all.to_json()), all);
        assert_eq!(
            ViewPrefs::from_json("{\"strip_shown\": false}"),
            ViewPrefs {
                strip_shown: false,
                ..ViewPrefs::default()
            },
            "one kept, the rest default"
        );
        assert_eq!(ViewPrefs::from_json(""), ViewPrefs::default());
        assert_eq!(ViewPrefs::from_json("{\"other\": 1}"), ViewPrefs::default());
        assert_eq!(ViewPrefs::from_json("{\"switches_collapsed\": \"no\"}"), ViewPrefs::default());
    }
}
