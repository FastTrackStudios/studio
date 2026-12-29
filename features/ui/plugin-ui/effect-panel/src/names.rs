//! What is what on an equaliser's face: its instrument's regions, a word to
//! each, and what each band is called ([`effect_face::named`]). The regions
//! and the rule are `eq-regions`'; here they are put on the face, and what a
//! hand does to one becomes the block's [`Change`]s.

use std::collections::BTreeMap;
use std::sync::Arc;

use effect_face::Held;
use effect_face::named::{self, Of};
use eq_regions::{BAND_NAME, Band, Bands, PROFILE, Profile, Profiles, Usual};

use crate::view::Change;

/// What the instrument's place says while no regions are shown.
const HIDDEN: &str = "Hidden";

/// What an equaliser's names come from.
#[derive(Debug, Clone, PartialEq)]
pub struct Names {
    /// The words its block keeps.
    pub words: BTreeMap<String, String>,
    /// What its track is called, then the folders it is in, from the inside
    /// out.
    pub tracks: Vec<String>,
    pub profiles: Arc<Profiles>,
    /// Whether the regions are shown.
    pub shown: bool,
}

impl Names {
    /// The instrument on its track: the one chosen by hand, or else the one
    /// the track's name says.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        let chosen = self.words.get(PROFILE).map(String::as_str);
        self.profiles.choose(chosen, self.tracks.iter().map(String::as_str))
    }
}

/// The folder of this person's own profiles in Studio's data folder: a file
/// there is another instrument, or stands for the one that comes with the
/// equaliser under its name.
pub const FOLDER: &str = "EQ Profiles";

/// The instruments there are: the ones that come with the equaliser, then
/// this person's own. A file that isn't one is said in the log and left out.
#[must_use]
pub fn profiles() -> Profiles {
    let mut all = Profiles::factory();
    for (name, text) in face_library::own_files(FOLDER, "styx") {
        if let Err(why) = all.add(&name, &text) {
            tracing::warn!(target: "faces", profile = %name, %why, "an EQ profile isn't taken");
        }
    }
    all
}

/// [`Names`] on a face.
#[derive(Debug)]
pub(crate) struct Named {
    names: Names,
    profile: Profile,
    /// What each address was last given: only what changed is given again.
    numbers: BTreeMap<String, f64>,
    texts: BTreeMap<String, String>,
}

impl Named {
    pub(crate) fn new(names: Names) -> Self {
        let profile = names.profile().clone();
        Self {
            names,
            profile,
            numbers: BTreeMap::new(),
            texts: BTreeMap::new(),
        }
    }

    /// `names` from now on; whether that is another thing to show.
    pub(crate) fn set(&mut self, names: Names) -> bool {
        if self.names == names {
            return false;
        }
        self.profile = names.profile().clone();
        self.names = names;
        true
    }

    fn bands<'a>(&'a self, held: &'a Held) -> Bands<'a> {
        Bands {
            values: held,
            texts: &self.names.words,
            profile: &self.profile,
        }
    }

    /// What changed on the face with the block at `held`: its numbers, and
    /// its texts.
    pub(crate) fn news(&mut self, held: &Held) -> (Vec<(String, f64)>, Vec<(String, String)>) {
        let (numbers, texts) = (self.numbers_at(held), self.texts_at(held));
        let numbers = numbers
            .into_iter()
            .filter(|(at, is)| self.numbers.insert(at.clone(), *is) != Some(*is));
        let numbers = numbers.collect();
        let texts = texts
            .into_iter()
            .filter(|(at, is)| self.texts.insert(at.clone(), is.clone()).as_ref() != Some(is));
        (numbers, texts.collect())
    }

    fn numbers_at(&self, held: &Held) -> Vec<(String, f64)> {
        let is = |on: bool| if on { 1.0 } else { 0.0 };
        let bands = self.bands(held);
        let chosen = self.names.words.get(PROFILE);
        let chosen = chosen.and_then(|id| self.names.profiles.iter().position(|profile| profile.id == *id));
        let mut out = vec![
            (named::SHOWN.to_owned(), is(self.names.shown)),
            (named::CHOSEN.to_owned(), chosen.map_or(0.0, |at| (at + 1) as f64)),
            (
                named::PROFILE_COUNT.to_owned(),
                self.names.profiles.iter().len().min(named::PROFILES) as f64,
            ),
        ];
        for n in 0..named::REGIONS {
            let at = |of| named::region(&(n + 1).to_string(), of);
            let region = self.profile.regions.get(n).filter(|_| self.names.shown);
            out.push((at(Of::There), is(region.is_some())));
            let Some(region) = region else { continue };
            let amount = match bands.of(region) {
                Some(Band::Existing(band)) => held.get(&eq::band_id(eq::id::BAND_GAIN, band)).copied(),
                Some(Band::Free(_)) | None => None,
            };
            let usual = match region.usual {
                Usual::Boost => named::USUAL_BOOST,
                Usual::Cut | Usual::Sweep => named::USUAL_CUT,
                Usual::Sweet => 0.0,
            };
            out.extend([
                (at(Of::Low), region.low),
                (at(Of::High), region.high),
                (at(Of::Middle), region.middle()),
                (at(Of::Amount), amount.unwrap_or(0.0)),
                (at(Of::Used), is(amount.is_some())),
                (at(Of::Usual), usual),
            ]);
        }
        out
    }

    fn texts_at(&self, held: &Held) -> Vec<(String, String)> {
        let bands = self.bands(held);
        let instrument = if self.names.shown { &self.profile.name } else { HIDDEN };
        let mut out = vec![(named::INSTRUMENT.to_owned(), instrument.to_owned())];
        for (n, profile) in self.names.profiles.iter().take(named::PROFILES).enumerate() {
            out.push((named::profile(&(n + 1).to_string()), profile.name.clone()));
        }
        for (n, region) in self.profile.regions.iter().enumerate() {
            out.push((named::region(&(n + 1).to_string(), Of::Name), region.name.clone()));
        }
        for band in 0..eq::BANDS {
            let name = bands.name(band).filter(|_| bands.is_used(band));
            out.push((named::band(&(band + 1).to_string()), name.unwrap_or_default().to_owned()));
        }
        out
    }

    /// What `address`, moved to `value`, does to a block at `held`; `None`
    /// when it's none of these.
    pub(crate) fn moved(&mut self, address: &str, value: f64, held: &Held) -> Option<Vec<Change>> {
        let changes = if address == named::SHOWN {
            let shown = value > 0.5;
            (shown != self.names.shown).then_some(Change::Regions(shown)).into_iter().collect()
        } else if address == named::CHOSEN {
            self.chosen(value.round().max(0.0) as usize).into_iter().collect()
        } else {
            self.amount(named::amount_of(address)? - 1, value, held)
        };
        // The face has it where the hand took it: said again, whatever that
        // comes to.
        self.numbers.remove(address);
        Some(changes)
    }

    /// Instrument `n` of the menu chosen, from 1, or with 0 the one the
    /// track's name says; `None` where it is that one, or there is no such.
    fn chosen(&self, n: usize) -> Option<Change> {
        let id = match n.checked_sub(1) {
            Some(nth) => Some(self.names.profiles.iter().nth(nth)?.id.clone()),
            None => None,
        };
        (self.names.words.get(PROFILE) != id.as_ref()).then(|| Change::Word {
            key: PROFILE.to_owned(),
            text: id,
        })
    }

    /// The band that is, or that would be made, the one of the region whose
    /// amount `address` is.
    pub(crate) fn band_of(&self, address: &str, held: &Held) -> Option<Band> {
        let region = self.profile.regions.get(named::amount_of(address)? - 1)?;
        self.bands(held).of(region)
    }

    /// Region `n` turned to `gain`: its band is, or one that is free is made
    /// it. Nothing where every band is in use.
    fn amount(&self, n: usize, gain: f64, held: &Held) -> Vec<Change> {
        let Some(region) = self.profile.regions.get(n) else {
            return Vec::new();
        };
        let bands = self.bands(held);
        let now = match bands.of(region) {
            Some(Band::Existing(band)) => held.get(&eq::band_id(eq::id::BAND_GAIN, band)).copied(),
            Some(Band::Free(_)) | None => None,
        };
        // Pressed and not moved: that makes no band, and no step to undo.
        if (gain - now.unwrap_or(0.0)).abs() < 1e-6 {
            return Vec::new();
        }
        let values = bands.turned(region, gain);
        values.into_iter().map(|(id, value)| Change::Parameter { id, value }).collect()
    }

    /// `text` typed on `address`; `None` when it's none of these. An empty
    /// one gives the band the name of its region again.
    pub(crate) fn typed(&mut self, address: &str, text: &str, held: &Held) -> Option<Vec<Change>> {
        let band = named::band_of(address)? - 1;
        self.texts.remove(address);
        let text = text.trim();
        if self.bands(held).name(band).unwrap_or_default() == text {
            return Some(Vec::new());
        }
        Some(vec![Change::Word {
            key: eq::band_id(BAND_NAME, band),
            text: (!text.is_empty()).then(|| text.to_owned()),
        }])
    }

    /// What `change` does to the names, before the block is shown again.
    pub(crate) fn heard(&mut self, change: &Change) {
        match change {
            Change::Word { key, text: Some(text) } => {
                self.names.words.insert(key.clone(), text.clone());
            }
            Change::Word { key, text: None } => {
                self.names.words.remove(key);
            }
            Change::Regions(shown) => self.names.shown = *shown,
            _ => return,
        }
        self.profile = self.names.profile().clone();
    }
}
