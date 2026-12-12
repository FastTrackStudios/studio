//! What the import couldn't carry over: every old thing with no
//! equivalent in the new Signal, where it was, and what was done instead.
//! Nothing is dropped without a line here.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

/// One thing with no equivalent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Unmapped {
    /// Where it was: `profile Worship · patch Clean`, `song WASHED`.
    pub place: String,
    /// What it was: `edit set "VERB 2" low_cut = 184`.
    pub what: String,
    /// Why it has no equivalent, and what the import did.
    pub why: String,
}

/// Everything with no equivalent, in the order it was found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub unmapped: Vec<Unmapped>,
}

impl Report {
    pub fn add(&mut self, place: impl Into<String>, what: impl Into<String>, why: impl Into<String>) {
        let entry = Unmapped {
            place: place.into(),
            what: what.into(),
            why: why.into(),
        };
        if !self.unmapped.contains(&entry) {
            self.unmapped.push(entry);
        }
    }

    /// Whether `what` (any part of it) was reported anywhere.
    #[must_use]
    pub fn mentions(&self, what: &str) -> bool {
        self.unmapped.iter().any(|u| u.what.contains(what) || u.place.contains(what))
    }

    /// The report as text: one heading per kind of loss, the places under it.
    #[must_use]
    pub fn text(&self) -> String {
        let mut by: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
        for u in &self.unmapped {
            by.entry((u.why.as_str(), u.what.as_str())).or_default().push(u.place.as_str());
        }
        let mut out = format!("# Old Signal import: what has no equivalent ({} items)\n", self.unmapped.len());
        let mut last_why = "";
        for ((why, what), places) in by {
            if why != last_why {
                let _ = write!(out, "\n## {why}\n\n");
                last_why = why;
            }
            let _ = writeln!(out, "- {what} — {}", places.join("; "));
        }
        out
    }
}
