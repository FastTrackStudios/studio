//! How the document is laid out, as a number it carries, for an app that
//! meets a song a newer one has written.
//!
//! `format` holds three: `written`, the newest layout that has written in it;
//! `writes_from`, the oldest that may still edit it; `reads_from`, the oldest
//! that may read it. None of them there is a document from before (1).
//!
//! - **A layout that adds** (a new map, a new field, a value kept by parts
//!   beside its whole) is a new [`SCHEMA`] and nothing more. Older apps go on
//!   editing: they write single fields, and leave what they don't know as it
//!   is.
//! - **One that moves something, or gives it another meaning**, says so in
//!   `writes_from` as it is written, or in `reads_from`. An app older than
//!   `writes_from` shows and plays the song, takes in what the others do and
//!   refuses every edit; one older than `reads_from` doesn't open it.
//!
//! Neither has been needed yet. A change of the layout adds its row here and
//! a song written before it to `tests/schema.rs`:
//!
//! | | |
//! |---|---|
//! | 1 | as it was before it had a number |
//! | 2 | lanes, comps, stretch markers, group members and the tempo map by their parts (`parts`), each also whole |

use super::*;

/// The layout this build writes.
pub const SCHEMA: i64 = 2;

const FORMAT: &str = "format";
const WRITTEN: &str = "written";
const WRITES_FROM: &str = "writes_from";
const READS_FROM: &str = "reads_from";

/// What a song kept in a newer layout than this build's takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Newer {
    /// The layout an app has to know to edit it.
    pub needs: i64,
    /// Whether it can still be read.
    pub is_readable: bool,
}

fn number(doc: &LoroDoc, name: &str) -> i64 {
    match doc.get_map(FORMAT).get(name).map(|value| value.get_deep_value()) {
        Some(LoroValue::I64(number)) => number,
        _ => 1,
    }
}

/// Say that this build has written here.
pub(super) fn stamp(doc: &LoroDoc) -> LoroResult<()> {
    if number(doc, WRITTEN) < SCHEMA {
        doc.get_map(FORMAT).insert(WRITTEN, SCHEMA)?;
    }
    Ok(())
}

impl LoroProject {
    /// What the document takes when it's kept in a newer layout than this
    /// build may edit. It's shown and played, and every edit is refused.
    #[must_use]
    pub fn newer(&self) -> Option<Newer> {
        let (writes, reads) = (number(&self.doc, WRITES_FROM), number(&self.doc, READS_FROM));
        (writes.max(reads) > SCHEMA).then(|| Newer {
            needs: writes.max(reads),
            is_readable: reads <= SCHEMA,
        })
    }

    /// Say that from now on editing the document takes the layout
    /// `writes_from`, and reading it `reads_from`: for a layout that isn't
    /// only added to, written together with what it moves. Never lowered.
    pub fn require(&mut self, writes_from: i64, reads_from: i64) {
        for (name, needs) in [(WRITES_FROM, writes_from), (READS_FROM, reads_from)] {
            if number(&self.doc, name) < needs {
                let format = self.doc.get_map(FORMAT);
                format.insert(name, needs).expect("a number in our own document");
            }
        }
        self.doc.set_next_commit_origin(UNSTEPPED);
        self.doc.commit();
    }

    /// The newest layout that has written in the document.
    #[must_use]
    pub fn written_in(&self) -> i64 {
        number(&self.doc, WRITTEN)
    }
}

#[cfg(test)]
#[path = "tests/schema.rs"]
mod tests;
