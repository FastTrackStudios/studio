//! A link that lets whoever has it hear a song's finished mix, or a machine's
//! ([`Hears`]), and nothing else.
//!
//! - Each link has an endpoint of its own ([`Given::home`] is its key), which
//!   answers one protocol: the sound. What it's for is all it can do, and it
//!   names no song, person or machine, nor the key the person's own machines
//!   know this one by.
//! - The link's [`Invitation`] stands after the `#` of an address, so no
//!   server is ever sent it: the endpoint, a secret, and whether a password
//!   is asked for too.
//! - A caller never says the secret or the password: it shows a [`Key::proof`]
//!   made of both, of its own key and of the endpoint's, so it's good for that
//!   one call.
//! - A link ends by itself ([`LASTS`] unless chosen otherwise) or at once,
//!   when its machine forgets it: [`Links`].
#![forbid(unsafe_code)]

use std::{fmt, path::PathBuf, time::Duration};

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

/// How long a link lasts unless chosen otherwise.
pub const LASTS: Duration = Duration::from_secs(24 * 60 * 60);
/// The longest one may.
pub const LASTS_AT_MOST: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The shortest password: one try a second finds any of three digits within
/// the hour.
pub const SHORTEST_PASSWORD: usize = 6;
/// How many may listen by one link at a time.
pub const MOST_LISTENERS: usize = 10;
/// How many links a machine has given out at a time.
pub const MOST_LINKS: usize = 20;

/// What a link holds.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    /// The endpoint's public key.
    pub home: [u8; 32],
    pub secret: Secret,
    pub asks_password: bool,
}

/// Nobody guesses it: 128 bits. Not in [`fmt::Debug`].
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secret(pub [u8; 16]);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl fmt::Debug for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invitation(…)")
    }
}

/// It isn't one of these links, or not all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("this link isn't whole: copy all of it")]
pub struct NotALink;

/// The first byte: this version, without and with a password.
const PLAIN: u8 = 1;
const WITH_PASSWORD: u8 = 2;

impl Invitation {
    /// As it stands after the `#`.
    #[must_use]
    pub fn text(&self) -> String {
        let mut bytes = Vec::with_capacity(49);
        bytes.push(if self.asks_password { WITH_PASSWORD } else { PLAIN });
        bytes.extend(self.home);
        bytes.extend(self.secret.0);
        BASE64_URL_SAFE_NO_PAD.encode(bytes)
    }

    /// The link on the page served at `page`.
    #[must_use]
    pub fn address(&self, page: &str) -> String {
        format!("{page}#{}", self.text())
    }

    /// # Errors
    ///
    /// [`NotALink`].
    pub fn read(text: &str) -> Result<Invitation, NotALink> {
        let text = text.trim().trim_start_matches('#');
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(text).map_err(|_| NotALink)?;
        let bytes = <[u8; 49]>::try_from(bytes).map_err(|_| NotALink)?;
        let asks_password = match bytes[0] {
            PLAIN => false,
            WITH_PASSWORD => true,
            _ => return Err(NotALink),
        };
        Ok(Invitation {
            home: bytes[1..33].try_into().expect("thirty-two of them"),
            secret: Secret(bytes[33..].try_into().expect("sixteen of them")),
            asks_password,
        })
    }

    /// What proves this link is known, `password` as typed (none: "").
    #[must_use]
    pub fn key(&self, password: &str) -> Key {
        Key::of(self.secret, password)
    }
}

/// The secret and the password as one. Not in [`fmt::Debug`].
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key([u8; 32]);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(…)")
    }
}

impl Key {
    fn of(secret: Secret, password: &str) -> Key {
        let mut both = blake3::Hasher::new_derive_key("FastTrackStudios Session 2026 listen link: the secret and the password");
        both.update(&secret.0).update(password.trim().as_bytes());
        Key(*both.finalize().as_bytes())
    }

    /// That the caller whose key is `caller` knows it, to the endpoint `home`
    /// alone.
    #[must_use]
    pub fn proof(&self, caller: &[u8; 32], home: &[u8; 32]) -> [u8; 32] {
        *self.proves(caller, home).as_bytes()
    }

    /// Whether `proof` is [`Self::proof`], in the same time whatever it is.
    #[must_use]
    pub fn is_proved_by(&self, proof: &[u8; 32], caller: &[u8; 32], home: &[u8; 32]) -> bool {
        self.proves(caller, home) == blake3::Hash::from_bytes(*proof)
    }

    fn proves(&self, caller: &[u8; 32], home: &[u8; 32]) -> blake3::Hash {
        blake3::Hasher::new_keyed(&self.0).update(caller).update(home).finalize()
    }
}

/// What a link lets hear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hears {
    /// This song, and silence while another is open.
    Song {
        /// The folder it's in.
        folder: PathBuf,
        /// What it was called as the link was made.
        name: String,
    },
    /// Whatever the machine plays.
    Everything,
}

/// A link this machine has given out, as it keeps it: for its user alone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    pub number: u32,
    /// Whose it is, in its owner's words. Never told to anyone.
    pub label: String,
    /// Never told to them either.
    pub hears: Hears,
    /// The endpoint's secret key.
    pub endpoint: [u8; 32],
    /// And its public one.
    pub home: [u8; 32],
    secret: Secret,
    pub key: Key,
    pub asks_password: bool,
    /// When it ends, in seconds since 1970.
    pub until: u64,
}

impl fmt::Debug for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Given")
            .field("number", &self.number)
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}

impl Given {
    #[must_use]
    pub fn invitation(&self) -> Invitation {
        Invitation {
            home: self.home,
            secret: self.secret,
            asks_password: self.asks_password,
        }
    }

    /// How long it's still good for, at `now` seconds since 1970.
    #[must_use]
    pub fn lasts(&self, now: u64) -> Duration {
        Duration::from_secs(self.until.saturating_sub(now))
    }
}

/// What's asked for when a link is made.
#[derive(Clone, PartialEq, Eq)]
pub struct Wanted {
    pub label: String,
    pub hears: Hears,
    pub password: Option<String>,
    /// [`LASTS`] unless chosen.
    pub lasts: Option<Duration>,
}

/// Its endpoint's two keys and its secret, from whoever has randomness.
#[derive(Clone, Copy)]
pub struct Fresh {
    pub endpoint: [u8; 32],
    pub home: [u8; 32],
    pub secret: [u8; 16],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkRefused {
    #[error("there are {MOST_LINKS} links already: end one first")]
    TooMany,
    #[error("a link lasts from a minute to thirty days")]
    Lasts,
    #[error("a password has at least {SHORTEST_PASSWORD} letters or digits")]
    ShortPassword,
    #[error("that link has ended already")]
    Unknown,
}

/// Every link this machine has given out and hasn't ended.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    given: Vec<Given>,
    last: u32,
}

impl Links {
    pub fn iter(&self) -> impl Iterator<Item = &Given> {
        self.given.iter()
    }

    #[must_use]
    pub fn get(&self, number: u32) -> Option<&Given> {
        self.given.iter().find(|given| given.number == number)
    }

    /// A new link, at `now` seconds since 1970.
    ///
    /// # Errors
    ///
    /// [`LinkRefused`], in words for whoever asked.
    pub fn give(&mut self, wanted: &Wanted, fresh: Fresh, now: u64) -> Result<&Given, LinkRefused> {
        self.tidy(now);
        if self.given.len() >= MOST_LINKS {
            return Err(LinkRefused::TooMany);
        }
        let lasts = wanted.lasts.unwrap_or(LASTS);
        if !(Duration::from_secs(60)..=LASTS_AT_MOST).contains(&lasts) {
            return Err(LinkRefused::Lasts);
        }
        // Nothing typed is no password, not an empty one.
        let password = wanted.password.as_deref().map(str::trim).filter(|typed| !typed.is_empty());
        if password.is_some_and(|typed| typed.chars().count() < SHORTEST_PASSWORD) {
            return Err(LinkRefused::ShortPassword);
        }
        let secret = Secret(fresh.secret);
        self.last += 1;
        self.given.push(Given {
            number: self.last,
            label: wanted.label.trim().chars().filter(|letter| !letter.is_control()).take(60).collect(),
            hears: wanted.hears.clone(),
            endpoint: fresh.endpoint,
            home: fresh.home,
            secret,
            key: Key::of(secret, password.unwrap_or_default()),
            asks_password: password.is_some(),
            until: now + lasts.as_secs(),
        });
        Ok(self.given.last().expect("just put there"))
    }

    /// The link `number` is good no more.
    ///
    /// # Errors
    ///
    /// [`LinkRefused::Unknown`].
    pub fn end(&mut self, number: u32) -> Result<(), LinkRefused> {
        let before = self.given.len();
        self.given.retain(|given| given.number != number);
        if self.given.len() == before {
            Err(LinkRefused::Unknown)
        } else {
            Ok(())
        }
    }

    /// Those whose time is up, taken off. Whether any was.
    pub fn tidy(&mut self, now: u64) -> bool {
        let before = self.given.len();
        self.given.retain(|given| given.until > now);
        self.given.len() != before
    }
}

#[cfg(test)]
mod tests;
