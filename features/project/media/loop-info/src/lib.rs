//! What a loop or a one-shot says of itself, and how it's played to fit a
//! song: its tempo and key from its name (`Pluck 120bpm Am.wav`) or its
//! `acid` chunk, then the rate and the transposition that put it at the
//! song's own ([`LoopInfo::fit`]), and its samples played so ([`play`]).
#![forbid(unsafe_code)]

use song_key::Key;
use stretch_dsp::pv::{Config, Source, Stretcher, semitones};

/// A loop's own tempo and key, where it says them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoopInfo {
    pub bpm: Option<f64>,
    pub key: Option<Key>,
    /// It says it's one sound, whatever its tempo: never stretched.
    pub one_shot: bool,
}

/// How a loop is played to fit a song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Its own time to the song's: 2 plays it in half its length.
    pub rate: f64,
    pub semitones: i32,
}

impl Fit {
    pub const AS_IT_IS: Fit = Fit { rate: 1.0, semitones: 0 };
}

/// The tempos a name's number may be.
const TEMPOS: core::ops::RangeInclusive<f64> = 40.0..=260.0;

impl LoopInfo {
    /// What a file called `name` (its extension on or off) says, `seconds`
    /// long. A number alone is a tempo only where the file is whole bars of
    /// four at it: `Break 96` is, a `Kick 101` isn't.
    #[must_use]
    pub fn of_name(name: &str, seconds: f64) -> LoopInfo {
        let stem = name
            .rsplit_once('.')
            .filter(|(_, end)| end.len() <= 4)
            .map_or(name, |(stem, _)| stem);
        let words: Vec<&str> = stem
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '#' | '♯' | '♭' | '.')))
            .filter(|word| !word.is_empty())
            .collect();
        let number = |word: &str| word.parse::<f64>().ok().filter(|bpm| TEMPOS.contains(bpm));
        let said = |at: usize| {
            let word = words[at].to_ascii_lowercase();
            if word == "bpm" {
                let beside = |at: Option<usize>| at.and_then(|at| words.get(at)).and_then(|word| number(word));
                return beside(at.checked_sub(1)).or(beside(Some(at + 1)));
            }
            word.strip_suffix("bpm").or_else(|| word.strip_prefix("bpm")).and_then(number)
        };
        let whole_bars = |bpm: &f64| {
            let bars = seconds * bpm / 240.0;
            bars > 0.99 && (bars - bars.round()).abs() < 0.01
        };
        let bpm = (0..words.len())
            .find_map(said)
            .or_else(|| words.iter().filter_map(|word| number(word)).find(whole_bars));
        let mut keys = (0..words.len()).filter_map(|at| key_of(&words, at, bpm.is_some()));
        LoopInfo {
            bpm,
            key: keys.next_back(),
            one_shot: words
                .iter()
                .any(|word| ["oneshot", "shot"].contains(&word.to_ascii_lowercase().as_str())),
        }
    }

    /// What a WAVE file's `acid` chunk says (its 24 bytes): no tempo from
    /// one that has none, no key's mode (it has a root only).
    #[must_use]
    pub fn of_acid(chunk: &[u8]) -> Option<LoopInfo> {
        let four = |at: usize| Some(<[u8; 4]>::try_from(chunk.get(at..at + 4)?).expect("four bytes"));
        let flags = u32::from_le_bytes(four(0)?);
        let root = u16::from_le_bytes([chunk[4], *chunk.get(5)?]);
        let bpm = f64::from(f32::from_le_bytes(four(20)?));
        Some(LoopInfo {
            bpm: Some(bpm).filter(|bpm| TEMPOS.contains(bpm)),
            key: (flags & 2 != 0).then(|| Key::major((root % 12) as u8)),
            one_shot: flags & 1 != 0,
        })
    }

    /// What this doesn't say, from `other`.
    #[must_use]
    pub fn or(self, other: LoopInfo) -> LoopInfo {
        LoopInfo {
            bpm: self.bpm.or(other.bpm),
            key: self.key.or(other.key),
            one_shot: self.one_shot || other.one_shot,
        }
    }

    /// How it's played at `bpm` in `key`: a tempo far from the song's is
    /// taken as its half or its double, and a key goes the shorter way, a
    /// minor one to its relative major's.
    #[must_use]
    pub fn fit(&self, bpm: f64, key: Option<Key>) -> Fit {
        let rate = match self.bpm.filter(|_| !self.one_shot) {
            Some(own) if bpm > 0.0 => {
                let mut rate = bpm / own;
                while rate > core::f64::consts::SQRT_2 {
                    rate /= 2.0;
                }
                while rate < core::f64::consts::FRAC_1_SQRT_2 {
                    rate *= 2.0;
                }
                rate
            }
            _ => 1.0,
        };
        let major = |key: Key| i32::from(key.root) + if key.minor { 3 } else { 0 };
        let semitones = match (self.key, key) {
            (Some(own), Some(song)) => (major(song) - major(own) + 5).rem_euclid(12) - 5,
            _ => 0,
        };
        Fit { rate, semitones }
    }
}

/// The key the words say at `at` (`Am`, `F#min`, `Bb major`, `Cmaj`); a
/// root alone is one only beside a tempo (`Bass 120 E`), where it can't be
/// a word.
fn key_of(words: &[&str], at: usize, with_tempo: bool) -> Option<Key> {
    let word = words[at];
    let end = word
        .char_indices()
        .nth(1)
        .map(|(second, sign)| {
            if matches!(sign, '#' | '♯' | '♭' | 'b') {
                second + sign.len_utf8()
            } else {
                second
            }
        })
        .unwrap_or(word.len());
    if !word.starts_with(|c: char| matches!(c, 'A'..='G')) {
        return None;
    }
    let (root, sharps) = Key::parse_root(&word[..end])?;
    let mode = |said: &str| match said {
        "m" | "min" | "minor" | "Min" | "Minor" => Some(true),
        "maj" | "major" | "Maj" | "Major" | "M" => Some(false),
        _ => None,
    };
    let minor = match &word[end..] {
        "" => match words.get(at + 1).and_then(|next| mode(next)) {
            Some(minor) => minor,
            None if with_tempo => false,
            None => return None,
        },
        said => mode(said)?,
    };
    Some(Key { root, minor, sharps })
}

/// `samples` played as `fit` says, at most `most` frames.
#[must_use]
pub fn play(samples: &[[f32; 2]], rate: f64, fit: Fit, most: usize) -> Vec<[f32; 2]> {
    if fit == Fit::AS_IT_IS {
        return samples[..samples.len().min(most)].to_vec();
    }
    let frames = ((samples.len() as f64 / fit.rate).round() as usize).min(most);
    let transpose = semitones(fit.semitones as f32);
    let mut stretcher = Stretcher::new(Config::for_sample_rate(rate));
    let mut source = Samples(samples);
    stretcher.seek(0.0, fit.rate, transpose, &mut source);
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    stretcher.render(&mut left, &mut right, fit.rate, transpose, &mut source);
    left.into_iter().zip(right).map(|(left, right)| [left, right]).collect()
}

struct Samples<'a>(&'a [[f32; 2]]);

impl Source for Samples<'_> {
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]) {
        for (at, (left, right)) in left.iter_mut().zip(right).enumerate() {
            let frame = usize::try_from(start + at as i64).ok().and_then(|at| self.0.get(at));
            [*left, *right] = frame.copied().unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests;
