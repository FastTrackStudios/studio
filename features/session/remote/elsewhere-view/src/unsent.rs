//! What was changed here and hasn't got there, as a page keeps it: the line
//! may still be down when the page is loaded again.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

/// Longer ones aren't kept: a browser keeps some five million characters for
/// all of a site.
const MOST_BYTES: usize = 1_500_000;

/// The changes of one copy that nobody is known to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsent {
    /// The document they were made in; its number is new each time the song
    /// is opened there.
    pub document: Option<u64>,
    /// How many steps they were.
    pub steps: u32,
    pub update: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    /// In letters: a number this long isn't one every reader keeps whole.
    document: Option<String>,
    steps: u32,
    update: String,
}

impl Unsent {
    /// To be kept; none when it's too long for it.
    #[must_use]
    pub fn to_text(&self) -> Option<String> {
        let kept = (self.update.len() <= MOST_BYTES).then(|| Kept {
            document: self.document.map(|document| document.to_string()),
            steps: self.steps,
            update: STANDARD.encode(&self.update),
        })?;
        serde_json::to_string(&kept).ok()
    }

    /// As it was kept; none when it isn't that.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Unsent> {
        let kept: Kept = serde_json::from_str(text).ok()?;
        Some(Unsent {
            document: kept.document.map(|document| document.parse()).transpose().ok()?,
            steps: kept.steps,
            update: STANDARD.decode(kept.update).ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_read_as_it_was() {
        let unsent = Unsent {
            document: Some(u64::MAX - 1),
            steps: 3,
            update: (0..=255).collect(),
        };
        let text = unsent.to_text().unwrap();
        assert_eq!(Unsent::from_text(&text), Some(unsent.clone()));
        assert_eq!(Unsent::from_text(&text[1..]), None);
        let long = Unsent {
            update: vec![0; MOST_BYTES + 1],
            ..unsent
        };
        assert_eq!(long.to_text(), None);
    }
}
