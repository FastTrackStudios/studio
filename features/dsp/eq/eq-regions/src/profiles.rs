//! The profiles there are, and which of them a track gets.

use facet::Facet;

use crate::{MOST_REGIONS, Profile, Region};

/// The profile of a track whose name says no instrument.
pub const GENERAL: &str = "general";

/// The ones that come with the EQ, by their file's name.
const FACTORY: [(&str, &str); 18] = [
    ("kick", include_str!("../profiles/kick.styx")),
    ("kick-808", include_str!("../profiles/kick-808.styx")),
    ("kick-edm", include_str!("../profiles/kick-edm.styx")),
    ("snare", include_str!("../profiles/snare.styx")),
    ("toms", include_str!("../profiles/toms.styx")),
    ("cymbals", include_str!("../profiles/cymbals.styx")),
    ("bass", include_str!("../profiles/bass.styx")),
    ("acoustic-guitar", include_str!("../profiles/acoustic-guitar.styx")),
    ("electric-guitar", include_str!("../profiles/electric-guitar.styx")),
    ("piano", include_str!("../profiles/piano.styx")),
    ("strings", include_str!("../profiles/strings.styx")),
    ("brass", include_str!("../profiles/brass.styx")),
    ("pad", include_str!("../profiles/pad.styx")),
    ("synth-lead", include_str!("../profiles/synth-lead.styx")),
    ("lead-vocal", include_str!("../profiles/lead-vocal.styx")),
    ("backing-vocal", include_str!("../profiles/backing-vocal.styx")),
    ("fx", include_str!("../profiles/fx.styx")),
    (GENERAL, include_str!("../profiles/general.styx")),
];

/// Why a profile's file isn't taken.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BadProfile {
    #[error("it can't be read: {why}")]
    Unreadable { why: String },
    #[error("it has no name")]
    NoName,
    #[error("one of its regions has no name")]
    NoRegionName,
    #[error("two of its regions are called {region}")]
    Twice { region: String },
    #[error("{region} goes from {low} to {high} Hz: it has to rise, between 10 and 24000")]
    BadRange { region: String, low: f64, high: f64 },
    #[error("it has {count} regions, and there is room for {MOST_REGIONS}")]
    TooMany { count: usize },
}

/// A profile as its file has it.
#[derive(Facet)]
struct Written {
    name: String,
    #[facet(default)]
    tracks: Vec<String>,
    #[facet(default)]
    low_cut: Option<f64>,
    regions: Vec<Region>,
}

fn read(id: &str, text: &str) -> Result<Profile, BadProfile> {
    let written: Written = facet_styx::from_str(text).map_err(|e| BadProfile::Unreadable { why: e.to_string() })?;
    if written.name.trim().is_empty() {
        return Err(BadProfile::NoName);
    }
    let mut regions = written.regions;
    if regions.len() > MOST_REGIONS {
        return Err(BadProfile::TooMany { count: regions.len() });
    }
    for (i, region) in regions.iter().enumerate() {
        let (name, low, high) = (&region.name, region.low, region.high);
        if name.trim().is_empty() {
            return Err(BadProfile::NoRegionName);
        }
        if regions[..i].iter().any(|other| other.is(name)) {
            return Err(BadProfile::Twice { region: name.clone() });
        }
        if !(10.0 <= low && low < high && high <= 24_000.0) {
            let region = name.clone();
            return Err(BadProfile::BadRange { region, low, high });
        }
    }
    regions.sort_by(|a, b| a.low.total_cmp(&b.low));
    Ok(Profile {
        id: id.to_owned(),
        name: written.name,
        tracks: written.tracks.iter().map(|name| name.to_lowercase()).collect(),
        low_cut: written.low_cut,
        regions,
    })
}

/// The profiles there are.
#[derive(Debug, Clone, PartialEq)]
pub struct Profiles(Vec<Profile>);

impl Profiles {
    /// The ones that come with the EQ.
    ///
    /// # Panics
    /// Never: a test reads each of them.
    #[must_use]
    pub fn factory() -> Self {
        let all = FACTORY.iter().map(|(id, text)| read(id, text));
        Self(all.map(|profile| profile.expect("a factory profile reads")).collect())
    }

    /// A person's own, from its file's name without its ending and its text:
    /// a new one, or in the place of the one with that name.
    ///
    /// # Errors
    /// When the file isn't one; the profiles stay as they were.
    pub fn add(&mut self, id: &str, text: &str) -> Result<(), BadProfile> {
        let profile = read(id, text)?;
        match self.0.iter_mut().find(|known| known.id == id) {
            Some(known) => *known = profile,
            None => self.0.push(profile),
        }
        Ok(())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Profile> {
        self.0.iter()
    }

    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Profile> {
        self.0.iter().find(|profile| profile.id == id)
    }

    /// The profile of an EQ: `saved`, the one kept with it, or else the one
    /// its track's name says. `tracks` is that name, then its folders' from
    /// the inside out (`In` is a kick's in `Kick/Sum/In`). A name of two
    /// letters counts only when none says it in full: `BD 1` is a breakdown
    /// among the vocals, and a bass drum among the drums.
    ///
    /// # Panics
    /// Never: there is always the general one.
    #[must_use]
    pub fn choose<'a>(&self, saved: Option<&str>, tracks: impl IntoIterator<Item = &'a str>) -> &Profile {
        if let Some(saved) = saved.and_then(|id| self.find(id)) {
            return saved;
        }
        let tracks: Vec<Vec<String>> = tracks.into_iter().map(words).collect();
        let by_name = [false, true]
            .into_iter()
            .find_map(|short| tracks.iter().find_map(|track| self.called(track, short)));
        by_name
            .or_else(|| self.find(GENERAL))
            .expect("the general profile is never taken out")
    }

    /// The profile a track called `track` is of, by the name it has the most
    /// of in common: a `sub bass` is a bass, a `bass drum` a kick.
    fn called(&self, track: &[String], short: bool) -> Option<&Profile> {
        let mut best: Option<((usize, usize), &Profile)> = None;
        for profile in &self.0 {
            for name in &profile.tracks {
                let name = words(name);
                let letters = name.iter().map(String::len).sum::<usize>();
                let size = (name.len(), letters);
                if (letters <= 2) == short && best.is_none_or(|(most, _)| size > most) && has(track, &name) {
                    best = Some((size, profile));
                }
            }
        }
        best.map(|(_, profile)| profile)
    }
}

/// A name's words in small letters: `KickIn_2` is `kick`, `in` and `2`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut before: Option<char> = None;
    for c in name.chars() {
        if c.is_alphanumeric() {
            let goes_on = before.is_some_and(|b| b.is_numeric() == c.is_numeric() && !(b.is_lowercase() && c.is_uppercase()));
            if !goes_on {
                words.push(String::new());
            }
            words.last_mut().expect("one was just begun").extend(c.to_lowercase());
        }
        before = c.is_alphanumeric().then_some(c);
    }
    words
}

/// Whether `track` has the words of `name`, one after the other, each as it
/// is or as a plural.
fn has(track: &[String], name: &[String]) -> bool {
    let same = |(is, wanted): (&String, &String)| is == wanted || is.strip_suffix('s') == Some(wanted);
    !name.is_empty() && track.windows(name.len()).any(|part| part.iter().zip(name).all(same))
}
