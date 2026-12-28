//! The code that pairs two machines: made by the one the songs are on, typed
//! at the other, good once and for [`LASTS`].
//!
//! It's said out loud or read off a screen, so it has twelve characters, none
//! easily taken for another. Sixty bits are enough: a guess has to be made
//! against the machine itself, which takes [`MOST_TRIES`].
//!
//! Both work out from it where they meet: [`Code::meeting_key`] is the key of
//! an endpoint home opens for as long as the code is good. Whoever answers
//! there knows the code, and whoever calls shows [`Code::proof`], which names
//! both ends of that one call, so it's no use to anyone who overhears it.

use std::{fmt, time::Duration};

/// How long a code is good for.
pub const LASTS: Duration = Duration::from_secs(10 * 60);
/// Wrong proofs before home stops listening.
pub const MOST_TRIES: usize = 5;

/// Crockford's: no I, L, O or U.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 12;

/// Not in [`fmt::Debug`]: it's a secret while it's good.
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; LENGTH]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    #[error("a code has {LENGTH} letters and digits, this has {0}")]
    Length(usize),
    #[error("{0:?} isn't in any code")]
    Letter(char),
}

impl Code {
    /// The code from eight bytes nobody can guess.
    #[must_use]
    pub fn from_random(bytes: [u8; 8]) -> Code {
        let bits = u64::from_le_bytes(bytes);
        Code(std::array::from_fn(|n| LETTERS[(bits >> (5 * n)) as usize & 31]))
    }

    /// As typed: either case, spaces and dashes wherever they are.
    ///
    /// # Errors
    ///
    /// [`CodeError`], in words for whoever typed it.
    pub fn typed(text: &str) -> Result<Code, CodeError> {
        let letter = |typed: char| {
            let meant = match typed.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            LETTERS
                .iter()
                .copied()
                .find(|letter| char::from(*letter) == meant)
                .ok_or(CodeError::Letter(typed))
        };
        let letters = text
            .chars()
            .filter(|typed| !typed.is_whitespace() && *typed != '-')
            .map(letter)
            .collect::<Result<Vec<u8>, _>>()?;
        <[u8; LENGTH]>::try_from(letters)
            .map(Code)
            .map_err(|letters| CodeError::Length(letters.len()))
    }

    fn derived(&self, what: &str) -> [u8; 32] {
        blake3::derive_key(what, &self.0)
    }

    /// The secret key of the endpoint home answers at while it's good.
    #[must_use]
    pub fn meeting_key(&self) -> [u8; 32] {
        self.derived("FastTrackStudios Session 2026 pairing: where two machines meet")
    }

    /// That the machine whose key is `caller` knows the code, to the endpoint
    /// `meeting` alone.
    #[must_use]
    pub fn proof(&self, caller: &[u8; 32], meeting: &[u8; 32]) -> [u8; 32] {
        let key = self.derived("FastTrackStudios Session 2026 pairing: the caller knows the code");
        *blake3::Hasher::new_keyed(&key).update(caller).update(meeting).finalize().as_bytes()
    }

    /// Whether `proof` is [`Self::proof`], in the same time whatever it is.
    #[must_use]
    pub fn proves(&self, proof: &[u8; 32], caller: &[u8; 32], meeting: &[u8; 32]) -> bool {
        blake3::Hash::from_bytes(*proof) == blake3::Hash::from_bytes(self.proof(caller, meeting))
    }
}

/// As it's shown: in fours.
impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, letter) in self.0.iter().enumerate() {
            if n > 0 && n % 4 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{}", char::from(*letter))?;
        }
        Ok(())
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(…)")
    }
}
