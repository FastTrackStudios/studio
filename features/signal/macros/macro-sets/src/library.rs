//! The files, read.

use std::collections::BTreeMap;

use eq_regions::Profiles;
use facet::Facet;
use parameters::{Parameter, ParameterId, strip};
use signal::{Block, family, reading};

/// The set of a track whose name says nothing.
pub const GENERAL: &str = "general";
const MASTER: &str = "master";

const PHASES: &str = include_str!("../library/_phases.styx");
const MACROS: &str = include_str!("../library/_macros.styx");
const EFFECTS: &str = include_str!("../library/_effects.styx");
/// Every set that comes with the app, by its file's name.
pub(crate) const FACTORY: [(&str, &str); 18] = [
    ("acoustic-guitar", include_str!("../library/acoustic-guitar.styx")),
    ("backing-vocal", include_str!("../library/backing-vocal.styx")),
    ("bass", include_str!("../library/bass.styx")),
    ("bus", include_str!("../library/bus.styx")),
    ("cymbals", include_str!("../library/cymbals.styx")),
    ("drums", include_str!("../library/drums.styx")),
    ("electric-guitar", include_str!("../library/electric-guitar.styx")),
    ("fx", include_str!("../library/fx.styx")),
    (GENERAL, include_str!("../library/general.styx")),
    ("keys", include_str!("../library/keys.styx")),
    ("kick", include_str!("../library/kick.styx")),
    ("lead-vocal", include_str!("../library/lead-vocal.styx")),
    (MASTER, include_str!("../library/master.styx")),
    ("rooms", include_str!("../library/rooms.styx")),
    ("snare", include_str!("../library/snare.styx")),
    ("strings", include_str!("../library/strings.styx")),
    ("synth", include_str!("../library/synth.styx")),
    ("toms", include_str!("../library/toms.styx")),
];

/// Why a file isn't taken.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BadFile {
    #[error("it can't be read: {why}")]
    Unreadable { why: String },
    #[error("it has no name")]
    NoName,
    #[error("there is no macro called {id}")]
    NoSuchMacro { id: String },
    #[error("two macros are called {id}")]
    Twice { id: String },
    #[error("there is no instrument called {id}")]
    NoSuchProfile { id: String },
    #[error("{id} moves nothing")]
    MovesNothing { id: String },
    #[error("{id} moves {parameter}, which {effect} has not")]
    NoSuchParameter { id: String, effect: String, parameter: String },
    #[error("{id} says {word}, which means nothing here")]
    NoSuchWord { id: String, word: String },
    #[error("{id}: {parameter} needs two values, one for each end")]
    BadEnds { id: String, parameter: String },
}

/// A phase of the mix, as the files write it.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum Phase {
    Rescue,
    Tone,
    Polish,
    Relational,
    Depth,
    Creative,
}

impl From<Phase> for signal::Phase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Rescue => Self::Rescue,
            Phase::Tone => Self::Tone,
            Phase::Polish => Self::Polish,
            Phase::Relational => Self::Relational,
            Phase::Depth => Self::Depth,
            Phase::Creative => Self::Creative,
        }
    }
}

/// What has to hold of an effect, all of it.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct When {
    /// One of these words is in its name.
    #[facet(default)]
    pub called: Vec<String>,
    /// Another track opens it.
    #[facet(default)]
    pub keyed: bool,
    /// It is an EQ that only takes away.
    #[facet(default)]
    pub cuts: bool,
    #[facet(default)]
    pub fits: Vec<Fit>,
}

/// A parameter between two values.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct Fit {
    pub param: String,
    pub low: f64,
    pub high: f64,
}

/// Which phase an effect belongs to.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct PhaseRule {
    pub effect: String,
    pub phase: Phase,
    #[facet(default)]
    pub when: Vec<When>,
}

#[derive(Facet)]
struct WrittenPhases {
    phases: Vec<PhaseRule>,
}

/// The controls of an effect that are reached for first.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct FirstOf {
    pub effect: String,
    pub first: Vec<String>,
}

#[derive(Facet)]
struct WrittenEffects {
    effects: Vec<FirstOf>,
}

/// One macro, as `_macros.styx` has it.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct Recipe {
    pub id: String,
    pub name: String,
    #[facet(default)]
    pub about: String,
    pub effect: String,
    pub phase: Phase,
    pub family: String,
    pub reads: String,
    #[facet(default)]
    pub when: Vec<When>,
    /// Where the knob stands for what is mixed now. Left out: where the first
    /// value lies between its ends.
    #[facet(default)]
    pub rest: Option<f64>,
    /// The effect whose picture explains it, when that isn't the first moved.
    #[facet(default)]
    pub shows: Option<String>,
    pub moves: Vec<Move>,
    #[facet(default)]
    pub adds: Vec<Start>,
}

impl Recipe {
    /// The effect `moved` is a parameter of.
    pub fn effect_of<'a>(&'a self, moved: &'a Move) -> &'a str {
        moved.effect.as_deref().unwrap_or(&self.effect)
    }
}

/// A parameter a macro moves.
#[derive(Facet, Debug, Clone, PartialEq, Default)]
pub(crate) struct Move {
    pub param: String,
    /// Another effect than the macro's own.
    #[facet(default)]
    pub effect: Option<String>,
    #[facet(default)]
    pub when: Vec<When>,
    /// Only on the tracks inside it with one of these words in their name.
    #[facet(default)]
    pub tracks: Vec<String>,
    /// Of an EQ: the band of this region, `param` being a band's (`gain`).
    #[facet(default)]
    pub region: Option<String>,
    /// Of an EQ: the band at this place, when no region is there.
    #[facet(default)]
    pub hz: Option<f64>,
    #[facet(default)]
    pub by: Vec<f64>,
    #[facet(default)]
    pub times: Vec<f64>,
    #[facet(default)]
    pub to: Vec<f64>,
    #[facet(default)]
    pub off: Option<f64>,
}

impl Move {
    /// The values at both ends, for a parameter that is `now`.
    pub fn ends(&self, now: f64) -> [f64; 2] {
        let pair = |ends: &[f64]| <[f64; 2]>::try_from(ends).ok();
        let by = pair(&self.by).map(|ends| ends.map(|end| now + end));
        let times = pair(&self.times).map(|ends| ends.map(|end| now * end));
        let [low, high] = by.or(times).or(pair(&self.to)).unwrap_or([now, now]);
        [self.off.unwrap_or(low), high]
    }

    /// Whether it says both ends, and says them once.
    fn is_whole(&self) -> bool {
        let given = [&self.by, &self.times, &self.to];
        let mut given = given.iter().map(|ends| ends.len()).filter(|count| *count != 0);
        given.next() == Some(2) && given.next().is_none()
    }

    /// Whether it is about one band of an EQ.
    pub fn is_of_a_band(&self) -> bool {
        self.region.is_some() || self.hz.is_some()
    }
}

/// A value an effect is put in with.
#[derive(Facet, Debug, Clone, PartialEq)]
pub(crate) struct Start {
    pub param: String,
    pub value: f64,
}

#[derive(Facet)]
struct WrittenMacros {
    macros: Vec<Recipe>,
}

#[derive(Facet)]
struct WrittenSet {
    name: String,
    #[facet(default)]
    tracks: Vec<String>,
    #[facet(default)]
    profiles: Vec<String>,
    #[facet(default)]
    profile: Option<String>,
    #[facet(default)]
    regions: Vec<String>,
    #[facet(default)]
    own_only: bool,
    macros: Vec<String>,
}

/// The macros of one kind of track.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    /// Its file's name: what a song keeps.
    pub id: String,
    pub name: String,
    /// What a track of it is called.
    pub(crate) tracks: Vec<String>,
    /// The instrument whose regions its EQ has. `None`: the one the track's
    /// name says.
    pub(crate) profile: Option<String>,
    /// Only these regions of it; none given, every one.
    pub(crate) regions: Vec<String>,
    /// Only its own effects: what is on the tracks in it is theirs. A kick's
    /// folder has the effects of its microphones; a whole kit hasn't.
    pub(crate) own_only: bool,
    /// Its macros by id, `low-cut` and `regions` among them.
    pub(crate) macros: Vec<String>,
}

/// An EQ's low cut and its regions, among a set's macros.
pub(crate) const SET_LOW_CUT: &str = "low-cut";
pub(crate) const SET_REGIONS: &str = "regions";
/// How much of an effect is heard, among a macro's parameters.
pub(crate) const LEVEL: &str = "level";
/// A track's strip, among the effects, and what of it a macro can move.
pub(crate) const STRIP: &str = "strip";
const STRIP_CONTROLS: [&str; 3] = [strip::VOLUME, strip::PAN, strip::WIDTH];

/// The sets there are, and what they need to be read on a track.
#[derive(Debug, Clone)]
pub struct Sets {
    pub(crate) sets: Vec<Set>,
    pub(crate) recipes: Vec<Recipe>,
    pub(crate) phases: Vec<PhaseRule>,
    firsts: Vec<FirstOf>,
    pub(crate) profiles: Profiles,
    /// Each effect's parameters, described.
    pub(crate) parameters: BTreeMap<String, Vec<Parameter>>,
}

impl Sets {
    /// The ones that come with the app.
    ///
    /// # Panics
    /// Never: a test reads each of them.
    #[must_use]
    pub fn factory() -> Self {
        let phases: WrittenPhases = read(PHASES).expect("the phases read");
        let macros: WrittenMacros = read(MACROS).expect("the macros read");
        let effects: WrittenEffects = read(EFFECTS).expect("the effects read");
        let mut sets = Self {
            sets: Vec::new(),
            firsts: effects.effects,
            recipes: macros.macros,
            phases: phases.phases,
            profiles: Profiles::factory(),
            parameters: effect_schemas::all().into_iter().map(|schema| (schema.effect, schema.parameters)).collect(),
        };
        sets.check_macros().expect("the macros are whole");
        for (id, text) in FACTORY {
            sets.add(id, text).expect("a factory set reads");
        }
        sets
    }

    /// The instruments an EQ's regions are named by. A person's own go in
    /// here as they do for the EQ itself.
    pub fn profiles_mut(&mut self) -> &mut Profiles {
        &mut self.profiles
    }

    /// A person's own set, from its file's name without its ending and its
    /// text: a new one, or in the place of the one with that name.
    ///
    /// # Errors
    /// When the file isn't one; the sets stay as they were.
    pub fn add(&mut self, id: &str, text: &str) -> Result<(), BadFile> {
        let written: WrittenSet = read(text)?;
        if written.name.trim().is_empty() {
            return Err(BadFile::NoName);
        }
        for (n, named) in written.macros.iter().enumerate() {
            let known = named == SET_LOW_CUT || named == SET_REGIONS || self.recipe(named).is_some();
            if !known {
                return Err(BadFile::NoSuchMacro { id: named.clone() });
            }
            if written.macros[..n].contains(named) {
                return Err(BadFile::Twice { id: named.clone() });
            }
        }
        let mut tracks: Vec<String> = written.tracks.iter().map(|name| name.to_lowercase()).collect();
        for id in written.profiles.iter().chain(&written.profile) {
            let profile = self.profiles.find(id).ok_or_else(|| BadFile::NoSuchProfile { id: id.clone() })?;
            if written.profiles.contains(id) {
                tracks.extend(profile.tracks.iter().cloned());
            }
        }
        let set = Set {
            id: id.to_owned(),
            name: written.name,
            tracks,
            profile: written.profile,
            regions: written.regions,
            own_only: written.own_only,
            macros: written.macros,
        };
        match self.sets.iter_mut().find(|known| known.id == id) {
            Some(known) => *known = set,
            None => self.sets.push(set),
        }
        Ok(())
    }

    /// Every set, to choose from.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Set> {
        self.sets.iter()
    }

    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Set> {
        self.sets.iter().find(|set| set.id == id)
    }

    /// The set of a track: `chosen` by hand, or the one its name says.
    ///
    /// # Panics
    /// Never: there is always the general one.
    #[must_use]
    pub fn choose<'a>(&self, chosen: Option<&str>, is_master: bool, tracks: impl IntoIterator<Item = &'a str>) -> &Set {
        let master = || is_master.then(|| self.find(MASTER)).flatten();
        let by_name = || {
            let named = eq_regions::nearest(self.sets.iter().map(|set| (set.id.as_str(), set.tracks.as_slice())), tracks);
            named.and_then(|id| self.find(id))
        };
        chosen
            .and_then(|id| self.find(id))
            .or_else(master)
            .or_else(by_name)
            .or_else(|| self.find(GENERAL))
            .expect("the general set is never taken out")
    }

    /// The controls of `effect` reached for first.
    pub(crate) fn first_of(&self, effect: &str) -> &[String] {
        let named = self.firsts.iter().find(|known| known.effect == effect);
        named.map(|known| known.first.as_slice()).unwrap_or_default()
    }

    pub(crate) fn recipe(&self, id: &str) -> Option<&Recipe> {
        self.recipes.iter().find(|recipe| recipe.id == id)
    }

    pub(crate) fn parameter(&self, effect: &str, id: &str) -> Option<(usize, &Parameter)> {
        let all = self.parameters.get(effect)?;
        all.iter().enumerate().find(|(_, parameter)| parameter.id == ParameterId::from(id))
    }

    /// What parameter `id` of `block` is on, in its own unit.
    pub(crate) fn value(&self, block: &Block, id: &str) -> Option<f64> {
        let effect = effect_of(block)?;
        let (at, parameter) = self.parameter(effect, id)?;
        Some(block.held(&self.parameters[effect], at).unwrap_or(parameter.default))
    }

    fn check_macros(&self) -> Result<(), BadFile> {
        for known in &self.firsts {
            if let Some(parameter) = known.first.iter().find(|id| self.parameter(&known.effect, id).is_none()) {
                let (effect, parameter) = (known.effect.clone(), parameter.clone());
                return Err(BadFile::NoSuchParameter { id: effect.clone(), effect, parameter });
            }
        }
        for recipe in &self.recipes {
            let id = recipe.id.clone();
            if self.recipes.iter().filter(|other| other.id == id).count() > 1 {
                return Err(BadFile::Twice { id });
            }
            for (word, known) in [(&recipe.family, &family::ALL[..]), (&recipe.reads, &reading::ALL[..])] {
                if !known.contains(&word.as_str()) {
                    return Err(BadFile::NoSuchWord { id, word: word.clone() });
                }
            }
            if recipe.moves.is_empty() {
                return Err(BadFile::MovesNothing { id });
            }
            for moved in recipe.moves.iter().filter(|moved| !moved.is_whole()) {
                let parameter = moved.param.clone();
                return Err(BadFile::BadEnds { id, parameter });
            }
            let moved = recipe.moves.iter().map(|moved| (recipe.effect_of(moved), moved.is_of_a_band(), &moved.param));
            let moved_when = recipe.moves.iter().flat_map(|moved| fits(&moved.when).map(|param| (recipe.effect_of(moved), false, param)));
            let own = recipe.adds.iter().map(|start| &start.param).chain(fits(&recipe.when));
            let own = own.map(|param| (recipe.effect.as_str(), false, param));
            for (effect, is_of_a_band, parameter) in moved.chain(moved_when).chain(own) {
                let known = match effect {
                    STRIP => STRIP_CONTROLS.contains(&parameter.as_str()),
                    _ if is_of_a_band => self.parameter(effect, &eq::band_id(parameter, 0)).is_some(),
                    _ => parameter == LEVEL || self.parameter(effect, parameter).is_some(),
                };
                if !known {
                    let (effect, parameter) = (effect.to_owned(), parameter.clone());
                    return Err(BadFile::NoSuchParameter { id, effect, parameter });
                }
            }
        }
        Ok(())
    }
}

/// The parameters `cases` ask about.
fn fits(cases: &[When]) -> impl Iterator<Item = &String> {
    cases.iter().flat_map(|when| &when.fits).map(|fit| &fit.param)
}

/// The name of the built-in effect `block` is, if it is one.
pub(crate) fn effect_of(block: &Block) -> Option<&str> {
    match &block.kind {
        signal::BlockKind::Signal(name) => Some(name),
        signal::BlockKind::Plugin(_) => None,
    }
}

fn read<T: Facet<'static>>(text: &str) -> Result<T, BadFile> {
    facet_styx::from_str(text).map_err(|error| BadFile::Unreadable { why: error.to_string() })
}
