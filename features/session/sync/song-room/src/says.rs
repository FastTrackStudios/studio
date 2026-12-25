//! What rooms say to each other beside the host's frames.

use serde::{Deserialize, Serialize};
use sync::Version;

const FRAME: u8 = 0;
const SAYS: u8 = 1;
const ASK: u8 = 2;
const WHOLE: u8 = 3;

/// Where one copy is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Says {
    /// Its history, that history's names before, each with the version of the
    /// file that ended it, and when it began.
    pub tag: u64,
    pub was: Vec<(u64, u64)>,
    pub begun: f64,
    /// The last version of the file it's known to hold whole, and all of them.
    pub base: u64,
    pub known: Vec<u64>,
    /// What the file was last known to be. None: from a build that doesn't say.
    #[serde(default)]
    pub filed: Option<u64>,
    /// What it has.
    pub version: Version,
    /// What of that the file has: what was last written to it. None: from a
    /// build that doesn't say.
    #[serde(default)]
    pub wrote: Option<Version>,
    /// Whether its device may change the song, and whether it writes the file.
    pub edits: bool,
    pub keeps: bool,
    /// The histories its copy was of before, whose changes it did again on this one.
    #[serde(default)]
    pub took: Vec<u64>,
}

impl Says {
    /// What of it is taken from someone let in by a link: which history their
    /// copy is and what it has.
    pub fn of_a_guest(self) -> Says {
        Says {
            was: Vec::new(),
            begun: f64::INFINITY,
            known: Vec::new(),
            edits: false,
            keeps: false,
            took: Vec::new(),
            wrote: None,
            ..self
        }
    }
}

/// One message in a room.
pub enum Word<'a> {
    /// The host's.
    Frame(&'a [u8]),
    Says(Says),
    /// The whole of a history, please.
    Ask(u64),
    /// The whole of it.
    Whole(u64, &'a [u8]),
}

impl<'a> Word<'a> {
    pub fn write(&self) -> Vec<u8> {
        match self {
            Word::Frame(frame) => [&[FRAME], *frame].concat(),
            Word::Says(says) => [&[SAYS][..], &serde_json::to_vec(says).expect("plain data")].concat(),
            Word::Ask(tag) => [&[ASK][..], &tag.to_le_bytes()].concat(),
            Word::Whole(tag, whole) => [&[WHOLE][..], &tag.to_le_bytes(), whole].concat(),
        }
    }

    /// None: not one this build knows.
    pub fn read(bytes: &'a [u8]) -> Option<Word<'a>> {
        let (kind, rest) = bytes.split_first()?;
        let tagged = || rest.split_first_chunk::<8>().map(|(tag, rest)| (u64::from_le_bytes(*tag), rest));
        match *kind {
            FRAME => Some(Word::Frame(rest)),
            SAYS => serde_json::from_slice(rest).ok().map(Word::Says),
            ASK => tagged().map(|(tag, _)| Word::Ask(tag)),
            WHOLE => tagged().map(|(tag, whole)| Word::Whole(tag, whole)),
            _ => None,
        }
    }
}
