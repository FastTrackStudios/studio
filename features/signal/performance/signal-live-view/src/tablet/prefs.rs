//! How the player has the screen laid out: their choices, kept across
//! starts by the app (`view.json` in Signal's home). The screen only says
//! what changed ([`PrefsHost::on_change`]); the app writes it.

use dioxus::prelude::*;

/// The screen's layout choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPrefs {
    /// The switches cut down to two short rows (under a chart), else full.
    pub switches_collapsed: bool,
}

impl Default for ViewPrefs {
    fn default() -> Self {
        Self { switches_collapsed: true }
    }
}

impl ViewPrefs {
    /// As the app keeps it.
    #[must_use]
    pub fn to_json(self) -> String {
        serde_json::json!({ "switches_collapsed": self.switches_collapsed }).to_string()
    }

    /// From what the app kept: a choice missing or unreadable is the default.
    #[must_use]
    pub fn from_json(text: &str) -> Self {
        let read = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
        let default = Self::default();
        Self {
            switches_collapsed: read.get("switches_collapsed").and_then(serde_json::Value::as_bool).unwrap_or(default.switches_collapsed),
        }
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
        let normal = ViewPrefs { switches_collapsed: false };
        assert_eq!(ViewPrefs::from_json(&normal.to_json()), normal);
        assert_eq!(ViewPrefs::from_json(""), ViewPrefs::default());
        assert_eq!(ViewPrefs::from_json("{\"other\": 1}"), ViewPrefs::default());
        assert_eq!(ViewPrefs::from_json("{\"switches_collapsed\": \"no\"}"), ViewPrefs::default());
    }
}
