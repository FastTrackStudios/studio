//! What an instrument's frequencies are called: a kick has its Weight, its
//! Mud, its Knock and its Click, a voice its Honk and its Air. Each
//! instrument is a [`Profile`], a file in `profiles/` anyone can edit or add
//! to; [`Profiles::choose`] finds a track's by its name, and [`Bands`] says
//! which of an EQ's bands is at which [`Region`], and so what it is for.
//!
//! No screen and no files here: whoever has a folder of profiles reads it
//! and gives each to [`Profiles::add`].

#![forbid(unsafe_code)]

mod bands;
mod named;
mod profiles;

use facet::Facet;

pub use self::bands::{BAND_NAME, Band, Bands, PROFILE, ready};
pub use self::named::nearest;
pub use self::profiles::{BadProfile, GENERAL, Profiles};

/// The most regions a profile has: what there is room for on a screen.
pub const MOST_REGIONS: usize = 12;

/// What is usually done to a region.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum Usual {
    /// There is often too much of it.
    Cut,
    /// It often wants a lift.
    Boost,
    /// The sound's own character: more of it or less, by taste.
    Sweet,
    /// Something rings in it: found with a narrow band, then cut.
    Sweep,
}

/// A stretch of the frequencies with a name, in Hz.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Region {
    /// One word. What a song, a macro or an agent calls it by: once shipped
    /// it stays.
    pub name: String,
    pub low: f64,
    pub high: f64,
    pub usual: Usual,
}

impl Region {
    /// Its middle, as heard: as many octaves over its low end as under its
    /// high one.
    #[must_use]
    pub fn middle(&self) -> f64 {
        (self.low * self.high).sqrt()
    }

    /// How wide a bell is that covers it, as an EQ shows it.
    #[must_use]
    pub fn q(&self) -> f64 {
        let ratio = self.high / self.low;
        // (Not needles, nor the whole spectrum: what an ear would dial.)
        (ratio.sqrt() / (ratio - 1.0)).clamp(0.4, 4.0)
    }

    /// Whether `name` is its own, in capitals or not.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name.trim())
    }

    /// How many octaves `hz` is from its middle, if it is in it.
    fn off(&self, hz: f64) -> Option<f64> {
        (self.low..=self.high).contains(&hz).then(|| (hz / self.middle()).log2().abs())
    }
}

/// An instrument, and what its frequencies are called.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Its file's name (`kick`, `lead-vocal`): what a song keeps.
    pub id: String,
    pub name: String,
    /// What a track of it is called, in small letters.
    pub tracks: Vec<String>,
    /// Where a low cut takes nothing of it away, in Hz.
    pub low_cut: Option<f64>,
    /// From low to high; they may overlap.
    pub regions: Vec<Region>,
}

impl Profile {
    /// The region called `name`, in capitals or not.
    #[must_use]
    pub fn region(&self, name: &str) -> Option<&Region> {
        self.regions.iter().find(|region| region.is(name))
    }

    /// The region `hz` is in: where two overlap, the one whose middle is
    /// nearer.
    #[must_use]
    pub fn at(&self, hz: f64) -> Option<&Region> {
        let near = self.regions.iter().filter_map(|region| Some((region.off(hz)?, region)));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, region)| region)
    }
}

#[cfg(test)]
mod tests;
