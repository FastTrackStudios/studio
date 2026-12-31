//! A song's recordings on their way to another computer, as values. Nothing
//! here reads a file or a line (`media-link` does).
//!
//! - [`Hash`]: which recording it is, by what's in it. A path says where a
//!   computer keeps it, and is another on each.
//! - [`Ask`] and [`Offered`]: what one end asks and the other says.
//! - [`next`]: which comes first: what the playhead reaches soonest, then
//!   what's on screen, then the rest as the song has it.
//! - [`Takes`]: whole recordings or their small copies (`Media/Proxies`),
//!   and that an export is never made of small ones.
//! - [`make_room`]: what goes when there's no room, and what never does.
#![forbid(unsafe_code)]

use std::{cmp::Ordering, collections::BTreeMap, fmt, ops::Range, str::FromStr};

use media::MediaId;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// What's in a file, as the packs say it: `sha256:<hex>`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hash([u8; 32]);

impl Hash {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Hash {
        let mut hashing = Hashing::default();
        hashing.take(bytes);
        hashing.done()
    }

    /// Without what it begins with: a name for a file.
    #[must_use]
    pub fn hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "sha256:{}", self.hex())
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, to)
    }
}

impl From<Hash> for String {
    fn from(hash: Hash) -> String {
        hash.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("that isn't sha256: and 64 hexadecimal digits")]
pub struct NotAHash;

impl FromStr for Hash {
    type Err = NotAHash;

    fn from_str(text: &str) -> Result<Hash, NotAHash> {
        let digits = text.strip_prefix("sha256:").ok_or(NotAHash)?.as_bytes();
        let digit = |at: usize| char::from(digits[at]).to_digit(16).ok_or(NotAHash);
        if digits.len() != 64 {
            return Err(NotAHash);
        }
        let mut hash = [0; 32];
        for (at, byte) in hash.iter_mut().enumerate() {
            *byte = (digit(at * 2)? << 4 | digit(at * 2 + 1)?) as u8;
        }
        Ok(Hash(hash))
    }
}

impl TryFrom<String> for Hash {
    type Error = NotAHash;

    fn try_from(text: String) -> Result<Hash, NotAHash> {
        text.parse()
    }
}

/// A hash of what comes piece by piece.
#[derive(Clone, Default)]
pub struct Hashing(Sha256);

impl Hashing {
    pub fn take(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    #[must_use]
    pub fn done(self) -> Hash {
        Hash(self.0.finalize().into())
    }
}

/// A file, whatever it's called where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Whole {
    pub hash: Hash,
    /// In bytes.
    pub size: u64,
}

/// A recording of the open song's, as who has it says it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub media: MediaId,
    /// None when it isn't there either.
    pub whole: Option<Whole>,
    /// Its small copy, when it has one.
    pub small: Option<Whole>,
}

/// What one end asks, each on a stream of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// What these are: answered with an [`Offered`] each, in their order.
    About(Vec<MediaId>),
    /// That file from this byte on: answered with the bytes, or none.
    Send { hash: Hash, from: u64 },
}

/// Recordings asked about at once, at most.
pub const MOST_ASKED: usize = 256;

/// Which a device takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Takes {
    /// What was recorded: to work on, and to export.
    #[default]
    Whole,
    /// Small copies: to listen and practise on a phone. One that has no small
    /// copy is left out, never fetched whole behind anyone's back.
    Small,
    /// None: it only steers.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransferError {
    #[error("this device has small copies of {0} of the song's recordings: fetch them whole to export it")]
    SmallOnly(usize),
    #[error("there's no room for it here: {needs} bytes more are needed")]
    NoRoom { needs: u64 },
}

impl Takes {
    #[must_use]
    pub fn of(self, offered: &Offered) -> Option<Whole> {
        match self {
            Takes::Whole => offered.whole,
            Takes::Small => offered.small,
            Takes::Nothing => None,
        }
    }
}

/// Whether a song may be exported here, `small` of its recordings being small
/// copies.
///
/// # Errors
///
/// [`TransferError::SmallOnly`]: it would sound worse, and nobody would know.
pub fn may_export(small: usize) -> Result<(), TransferError> {
    if small == 0 { Ok(()) } else { Err(TransferError::SmallOnly(small)) }
}

/// A recording that isn't here yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Needed {
    pub media: MediaId,
    /// Where the song plays it, in seconds.
    pub plays: Vec<Range<f64>>,
}

/// Where somebody is in the song.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub playhead: f64,
    /// What's on screen, in seconds.
    pub shown: Range<f64>,
}

/// Which of `needed` comes next: the one the playhead is in or reaches
/// soonest among those within [`SOON`], then what's on screen from the left,
/// then the rest in their order.
#[must_use]
pub fn next<'a>(needed: &'a [Needed], place: &Place) -> Option<&'a Needed> {
    needed.iter().min_by(|a, b| urgency(a, place).cmp(&urgency(b, place)))
}

/// How far ahead of the playhead counts as about to play, in seconds.
pub const SOON: f64 = 60.0;

/// Less is sooner.
#[derive(PartialEq)]
struct Urgency(u8, f64);

impl Urgency {
    fn cmp(&self, other: &Urgency) -> Ordering {
        self.0.cmp(&other.0).then(self.1.total_cmp(&other.1))
    }
}

fn urgency(needed: &Needed, place: &Place) -> Urgency {
    let ahead = needed
        .plays
        .iter()
        .filter(|plays| plays.end > place.playhead)
        .map(|plays| (plays.start - place.playhead).max(0.0));
    let ahead = ahead.min_by(f64::total_cmp).filter(|ahead| *ahead <= SOON);
    let shown = needed
        .plays
        .iter()
        .filter(|plays| plays.end > place.shown.start && plays.start < place.shown.end)
        .map(|plays| plays.start)
        .min_by(f64::total_cmp);
    match (ahead, shown) {
        (Some(ahead), _) => Urgency(0, ahead),
        (None, Some(start)) => Urgency(1, start),
        (None, None) => Urgency(2, 0.0),
    }
}

/// A file kept on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub file: Whole,
    /// A small copy, which can be had again.
    pub small: bool,
    /// Of the song that's open.
    pub open: bool,
    pub played_ms: u64,
}

/// Which of `kept` go, so that `more` bytes fit in `budget`: small copies of
/// songs that aren't open, those played longest ago first. A recording whole
/// is never one of them: this may be the only computer that has it.
///
/// # Errors
///
/// [`TransferError::NoRoom`] when that isn't enough: then nothing goes.
pub fn make_room(kept: &[Kept], more: u64, budget: Option<u64>) -> Result<Vec<Whole>, TransferError> {
    let Some(budget) = budget else { return Ok(Vec::new()) };
    let held: BTreeMap<Hash, u64> = kept.iter().map(|kept| (kept.file.hash, kept.file.size)).collect();
    let mut over = held.values().sum::<u64>().saturating_add(more).saturating_sub(budget);
    // One file may be in several songs: kept for one, it stays.
    let stays = |kept: &Kept| !kept.small || kept.open;
    let mut may_go: BTreeMap<Hash, &Kept> = BTreeMap::new();
    for one in kept {
        let last = may_go.entry(one.file.hash).or_insert(one);
        if last.played_ms < one.played_ms {
            *last = one;
        }
    }
    for one in kept.iter().filter(|kept| stays(kept)) {
        may_go.remove(&one.file.hash);
    }
    let mut may_go: Vec<&Kept> = may_go.into_values().collect();
    may_go.sort_by_key(|kept| (kept.played_ms, kept.file.hash));
    let mut goes = Vec::new();
    for one in may_go {
        if over == 0 {
            break;
        }
        over = over.saturating_sub(one.file.size);
        goes.push(one.file);
    }
    if over > 0 {
        Err(TransferError::NoRoom { needs: over })
    } else {
        Ok(goes)
    }
}

#[cfg(test)]
mod tests;
