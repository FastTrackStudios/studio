//! The instrument, its parts and their layers.

use alloc::{string::String, vec::Vec};

use note_range::{Span, Strength, TOP};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{LayersError, Setting};

/// The most parts an instrument has.
pub const MAX_PARTS: usize = 64;
/// The most layers an instrument has, all parts together.
pub const MAX_LAYERS: usize = 128;
/// The stereo outputs a mic can go to, the first one the main one.
pub const OUTPUTS: u8 = 16;

/// A part's name for good: it keeps it when it moves or is renamed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PartId(pub u32);

/// A layer's name for good, one of a kind in its instrument.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LayerId(pub u32);

/// A drum kit, or a keyboard instrument.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Instrument {
    pub name: String,
    pub parts: Vec<Part>,
    /// The id the next part or layer gets.
    pub next_id: u32,
}

/// One drum of a kit, or a keyboard's one part under all its keys.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Part {
    pub id: PartId,
    pub name: String,
    /// What it answers: the head, the rim; or one stretch of keys.
    pub hits: Vec<Hit>,
    pub level_db: f32,
    /// −1 left, 1 right.
    pub pan: f32,
    pub muted: bool,
    pub soloed: bool,
    pub strength: Strength,
    pub layers: Vec<Layer>,
    /// Where its mics go. A mic without a line here goes to the main output
    /// as it was recorded.
    pub mics: Vec<MicRoute>,
}

/// One way of playing a part: the keys that play it, and what it cuts off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hit {
    /// One of a kind in its part.
    pub name: String,
    /// The first and the last key that play it.
    pub low_key: u8,
    pub high_key: u8,
    #[serde(default)]
    pub cut: Cut,
}

/// What a hit does to what its part is still sounding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// It rings on under the new hit.
    #[default]
    Nothing,
    /// It is cut, and the new hit sounds: a hi-hat.
    Ringing,
    /// It is cut and nothing new sounds: a hand on a cymbal.
    RingingOnly,
}

/// Where one mic of a part goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MicRoute {
    /// The mic's name, as the recordings name it.
    pub mic: String,
    pub level_db: f32,
    pub on: bool,
    /// The output it goes to: 0 is the main one.
    pub output: u8,
}

/// One sound of a part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Layer {
    pub id: LayerId,
    pub source: Source,
    pub hits: OnHits,
    pub settings: LayerSettings,
}

/// Which of its part's hits a layer sounds on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnHits {
    #[default]
    Every,
    /// These, by name.
    Only(Vec<String>),
}

impl OnHits {
    /// Whether it sounds on the hit called `name`.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        match self {
            OnHits::Every => true,
            OnHits::Only(names) => names.iter().any(|one| one == name),
        }
    }

    fn named(&self) -> &[String] {
        match self {
            OnHits::Every => &[],
            OnHits::Only(names) => names,
        }
    }
}

/// Which recording a layer plays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Source {
    /// The sound pack, as the library names it.
    pub pack: String,
    /// The one articulation to play; `None`: as the pack chooses.
    pub articulation: Option<String>,
    /// The key to play in the pack; `None`: the key that was struck, which
    /// is what a keyboard wants.
    pub key: Option<u8>,
    /// What to play instead on single hits, by the hit's name: a pack with
    /// the rim on a key of its own.
    pub on_hits: Vec<HitSound>,
}

/// What a source plays on one hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HitSound {
    pub hit: String,
    #[serde(default)]
    pub articulation: Option<String>,
    #[serde(default)]
    pub key: Option<u8>,
}

/// A layer's own settings, whatever recording it plays.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LayerSettings {
    pub on: bool,
    pub soloed: bool,
    pub level_db: f32,
    /// −1 left, 1 right.
    pub pan: f32,
    pub tune_semitones: f32,
    /// How much of the recording's beginning is left out.
    pub start_ms: f32,
    /// `None`: as long as it was recorded.
    pub length: Option<Length>,
    pub low_cut_hz: Option<f32>,
    pub high_cut_hz: Option<f32>,
    /// Turned upside down.
    pub inverted: bool,
    /// Later than the strike, or earlier when below 0, against the other
    /// layers.
    pub shift_ms: f32,
    /// The strengths it answers.
    pub strengths: Span,
    /// The keys it answers.
    pub keys: Span,
}

impl Default for LayerSettings {
    /// On, everything as recorded.
    fn default() -> LayerSettings {
        LayerSettings {
            on: true,
            soloed: false,
            level_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            start_ms: 0.0,
            length: None,
            low_cut_hz: None,
            high_cut_hz: None,
            inverted: false,
            shift_ms: 0.0,
            strengths: Span::ALL,
            keys: Span::ALL,
        }
    }
}

/// How long a layer sounds: in full for `full_ms`, then away over `fade_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Length {
    pub full_ms: f32,
    pub fade_ms: f32,
}

impl Instrument {
    #[must_use]
    pub fn part(&self, id: PartId) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == id)
    }

    /// Layer `id`, and the part it's in.
    #[must_use]
    pub fn layer(&self, id: LayerId) -> Option<(&Part, &Layer)> {
        self.parts
            .iter()
            .find_map(|part| part.layers.iter().find(|layer| layer.id == id).map(|layer| (part, layer)))
    }

    /// Whether `part` is heard: not muted, and soloed if any part is.
    #[must_use]
    pub fn heard(&self, part: &Part) -> bool {
        !part.muted && (part.soloed || !self.parts.iter().any(|part| part.soloed))
    }

    /// Whether everything in it is what an instrument can be. Every edit
    /// ends with it, and so does opening a saved one.
    ///
    /// # Errors
    ///
    /// The first thing that isn't.
    pub fn check(&self) -> Result<(), LayersError> {
        if self.parts.len() > MAX_PARTS {
            return Err(LayersError::TooManyParts { most: MAX_PARTS });
        }
        if self.parts.iter().map(|part| part.layers.len()).sum::<usize>() > MAX_LAYERS {
            return Err(LayersError::TooManyLayers { most: MAX_LAYERS });
        }
        let mut ids: Vec<u32> = self
            .parts
            .iter()
            .flat_map(|part| core::iter::once(part.id.0).chain(part.layers.iter().map(|layer| layer.id.0)))
            .collect();
        ids.sort_unstable();
        if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(LayersError::IdTwice { id: pair[0] });
        }
        if let Some(&id) = ids.last().filter(|id| **id >= self.next_id) {
            return Err(LayersError::IdNotGiven { id });
        }
        self.parts.iter().try_for_each(Part::check)
    }
}

impl Part {
    /// The hit called `name`.
    #[must_use]
    pub fn hit(&self, name: &str) -> Option<&Hit> {
        self.hits.iter().find(|hit| hit.name == name)
    }

    /// Whether `layer`, one of its own, sounds: on, and soloed if any of
    /// the part's layers is.
    #[must_use]
    pub fn sounds(&self, layer: &Layer) -> bool {
        layer.settings.on && (layer.settings.soloed || !self.layers.iter().any(|layer| layer.settings.soloed))
    }

    fn check(&self) -> Result<(), LayersError> {
        Setting::Level.check(self.level_db)?;
        Setting::Pan.check(self.pan)?;
        Setting::Bend.check(self.strength.bend)?;
        let Strength { softest, hardest, .. } = self.strength;
        if softest == 0 || softest > hardest || hardest > TOP {
            return Err(LayersError::StrengthOrder { softest, hardest });
        }
        if self.hits.is_empty() {
            return Err(LayersError::NoHits { part: self.id });
        }
        for (at, hit) in self.hits.iter().enumerate() {
            if hit.low_key > hit.high_key || hit.high_key > TOP {
                return Err(LayersError::KeyOrder {
                    low: hit.low_key,
                    high: hit.high_key,
                });
            }
            if self.hits[..at].iter().any(|other| other.name == hit.name) {
                return Err(LayersError::HitTwice { name: hit.name.clone() });
            }
        }
        for route in &self.mics {
            Setting::Level.check(route.level_db)?;
            if route.output >= OUTPUTS {
                return Err(LayersError::NoSuchOutput { output: route.output });
            }
        }
        self.layers.iter().try_for_each(|layer| layer.check(self))
    }
}

impl Layer {
    fn check(&self, part: &Part) -> Result<(), LayersError> {
        let keys = core::iter::once(self.source.key).chain(self.source.on_hits.iter().map(|on| on.key));
        if let Some(key) = keys.flatten().find(|key| *key > TOP) {
            return Err(LayersError::KeyOrder { low: key, high: TOP });
        }
        if self.source.pack.is_empty() {
            return Err(LayersError::NoPack { layer: self.id });
        }
        let named = self.hits.named().iter().chain(self.source.on_hits.iter().map(|on| &on.hit));
        if let Some(name) = { named }.find(|name| part.hit(name).is_none()) {
            return Err(LayersError::NoSuchHit {
                part: part.id,
                name: name.clone(),
            });
        }
        self.settings.check()
    }
}

impl LayerSettings {
    fn check(&self) -> Result<(), LayersError> {
        Setting::Level.check(self.level_db)?;
        Setting::Pan.check(self.pan)?;
        Setting::Tune.check(self.tune_semitones)?;
        Setting::Start.check(self.start_ms)?;
        Setting::Shift.check(self.shift_ms)?;
        if let Some(Length { full_ms, fade_ms }) = self.length {
            Setting::Length.check(full_ms)?;
            Setting::Fade.check(fade_ms)?;
        }
        for hz in [self.low_cut_hz, self.high_cut_hz].into_iter().flatten() {
            Setting::Cut.check(hz)?;
        }
        match [self.strengths, self.keys].into_iter().find(|span| !span.in_order()) {
            Some(span) => Err(LayersError::SpanOrder { span }),
            None => Ok(()),
        }
    }
}
