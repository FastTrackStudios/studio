//! Which of an EQ's bands is at which region.

use std::collections::BTreeMap;

use eq::id;

use crate::{Profile, Region};

/// What a band is called by hand, among the words an EQ's block keeps:
/// numbered as its values are (`name_3`, by [`eq::band_id`]).
pub const BAND_NAME: &str = "name";
/// The profile chosen by hand, there too: its id.
pub const PROFILE: &str = "profile";

/// The shapes that are at one place: a bell, a notch, the band passes, the
/// band shelf. The others reach past any region: a shelf, a cut, a tilt.
const AT_ONE_PLACE: [usize; 5] = [0, 5, 6, 10, 12];
/// Those of them, and the shelves, that turn something up or down.
const WITH_GAIN: [usize; 5] = [0, 1, 2, 10, 11];
const BELL: usize = 0;

/// The band of a region, from 0 as [`eq::band_id`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    /// It is there.
    Existing(usize),
    /// None is: this one is not in use, and [`ready`] makes it the region's.
    Free(usize),
}

/// An EQ as its block keeps it, seen through a profile.
#[derive(Debug, Clone, Copy)]
pub struct Bands<'a> {
    /// Its values by parameter, in the parameters' own units. One left out
    /// is as a new EQ has it.
    pub values: &'a BTreeMap<String, f64>,
    /// Its words: what bands are called by hand ([`BAND_NAME`]).
    pub texts: &'a BTreeMap<String, String>,
    pub profile: &'a Profile,
}

impl<'a> Bands<'a> {
    /// Parameter `id` of `band`.
    fn value(&self, id: &str, band: usize) -> f64 {
        let (on, shape, hz, _) = eq::band_default(band);
        let held = self.values.get(&eq::band_id(id, band)).copied();
        held.unwrap_or_else(|| match id {
            id::BAND_ON => f64::from(u8::from(on)),
            id::BAND_SHAPE => shape as f64,
            id::BAND_FREQ => hz,
            _ => 0.0,
        })
    }

    /// Whether `band` is there: on the graph, heard or not.
    #[must_use]
    pub fn is_used(&self, band: usize) -> bool {
        self.value(id::BAND_ON, band) > 0.5
    }

    fn is_one_of(&self, shapes: &[usize], band: usize) -> bool {
        shapes.contains(&(self.value(id::BAND_SHAPE, band).round().max(0.0) as usize))
    }

    /// What `band` was called by hand.
    fn given(&self, band: usize) -> Option<&'a str> {
        let name = self.texts.get(&eq::band_id(BAND_NAME, band))?.trim();
        (!name.is_empty()).then_some(name)
    }

    /// The region `band` is in, while it is in use and at one place.
    #[must_use]
    pub fn region(&self, band: usize) -> Option<&'a Region> {
        let there = self.is_used(band) && self.is_one_of(&AT_ONE_PLACE, band);
        there.then(|| self.profile.at(self.value(id::BAND_FREQ, band)))?
    }

    /// What `band` is called: by hand, or else as the region it is in. A
    /// band moved into another region is called as that one; a name given by
    /// hand stays.
    #[must_use]
    pub fn name(&self, band: usize) -> Option<&'a str> {
        self.given(band).or_else(|| self.region(band).map(|region| region.name.as_str()))
    }

    /// `region` turned to `gain` dB: the values that change, all of them one
    /// edit. The gain of its band; with none, a free one is made its band
    /// first ([`ready`]). Nothing where every band is in use.
    #[must_use]
    pub fn turned(&self, region: &Region, gain: f64) -> Vec<(String, f64)> {
        let (band, mut values) = match self.of(region) {
            Some(Band::Existing(band)) => (band, Vec::new()),
            Some(Band::Free(band)) => (band, ready(region, band)),
            None => return Vec::new(),
        };
        let id = eq::band_id(id::BAND_GAIN, band);
        values.retain(|(parameter, _)| *parameter != id);
        values.push((id, gain));
        values
    }

    /// Each band in use in words, from the first: "Mud -3 dB at 280 Hz", and
    /// "Low Cut at 30 Hz" where one has no name and no gain.
    #[must_use]
    pub fn in_words(&self) -> Vec<String> {
        let words = |band| {
            let shape = self.value(id::BAND_SHAPE, band).round().max(0.0) as usize;
            let called = self.name(band).or_else(|| eq::SHAPES.get(shape).copied()).unwrap_or("Band");
            let gain = self.is_one_of(&WITH_GAIN, band).then(|| self.value(id::BAND_GAIN, band));
            let gain = gain.map(|gain| format!(" {}{} dB", if gain > 0.0 { "+" } else { "" }, short(gain)));
            let off = if self.value(id::BAND_BYPASS, band) > 0.5 { ", off" } else { "" };
            let hz = hertz(self.value(id::BAND_FREQ, band));
            format!("{called}{} at {hz}{off}", gain.unwrap_or_default())
        };
        (0..eq::BANDS).filter(|band| self.is_used(*band)).map(words).collect()
    }

    /// The band that turns `region` up and down. With several, the one
    /// called so by hand, or else the one that does the most. `None` when
    /// there is none and every band is in use.
    #[must_use]
    pub fn of(&self, region: &Region) -> Option<Band> {
        let own = (0..eq::BANDS).filter_map(|band| {
            if !self.is_used(band) || !self.is_one_of(&WITH_GAIN, band) {
                return None;
            }
            let called = self.given(band).and_then(|name| self.profile.region(name));
            let is_called_so = called.is_some_and(|called| called == region);
            let is_in_it = called.is_none() && self.region(band) == Some(region);
            (is_called_so || is_in_it).then(|| (is_called_so, self.value(id::BAND_GAIN, band).abs(), band))
        });
        // The first of equals.
        let most = own.reduce(|most, next| {
            let more = next.0.cmp(&most.0).then(next.1.total_cmp(&most.1));
            if more.is_gt() { next } else { most }
        });
        let free = || (0..eq::BANDS).find(|band| !self.is_used(*band)).map(Band::Free);
        most.map(|(_, _, band)| Band::Existing(band)).or_else(free)
    }
}

/// To a tenth, and no more than it needs.
fn short(value: f64) -> String {
    let tenths = (value * 10.0).round() / 10.0;
    // (Never "-0".)
    format!("{}", tenths + 0.0)
}

/// "280 Hz", "3.2 kHz".
fn hertz(hz: f64) -> String {
    if hz < 1000.0 {
        format!("{} Hz", hz.round())
    } else {
        format!("{} kHz", short(hz / 1000.0))
    }
}

/// What makes a free `band` the one of `region`: a bell over it that does
/// nothing yet. Values by parameter, as an edit of the block takes them.
#[must_use]
pub fn ready(region: &Region, band: usize) -> Vec<(String, f64)> {
    let hundredths = |q: f64| (q * 100.0).round() / 100.0;
    [
        (id::BAND_ON, 1.0),
        (id::BAND_SHAPE, BELL as f64),
        (id::BAND_FREQ, region.middle().round()),
        (id::BAND_GAIN, 0.0),
        (id::BAND_Q, hundredths(region.q()) * eq::Q_SCALE),
        // What a band taken away may have left behind.
        (id::BAND_SLOPE, 2.0),
        (id::BAND_PLACEMENT, 0.0),
        (id::BAND_DYN_RANGE, 0.0),
        (id::BAND_BYPASS, 0.0),
    ]
    .map(|(id, value)| (eq::band_id(id, band), value))
    .to_vec()
}
