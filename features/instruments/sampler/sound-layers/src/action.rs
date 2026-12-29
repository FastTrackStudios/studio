//! Everything that can be done to an instrument.

use alloc::{string::String, vec::Vec};

use note_range::{Span, Strength};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Hit, Instrument, Layer, LayerId, LayerSettings, LayersError, Length, MicRoute, OnHits, Part, PartId, Source};

/// One edit. A new part or layer goes to a place in its list, counted from
/// 0; past the end is the end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Rename {
        name: String,
    },
    /// The ids in `part` are ignored: it and its layers get new ones.
    AddPart {
        at: usize,
        part: Part,
    },
    RemovePart {
        part: PartId,
    },
    MovePart {
        part: PartId,
        to: usize,
    },
    /// Sound like `like`, a part of this instrument or another one: its
    /// layers, strength, level and mics, on the keys and at the place in
    /// the stereo picture this one has. A layer that only sounds on hits
    /// this part doesn't have is left out.
    SoundLike {
        part: PartId,
        like: Part,
    },
    SetPart {
        part: PartId,
        change: PartChange,
    },
    AddLayer {
        part: PartId,
        at: usize,
        source: Source,
        #[serde(default)]
        settings: LayerSettings,
    },
    RemoveLayer {
        layer: LayerId,
    },
    /// To place `to` in `part`, the one it's in or another.
    MoveLayer {
        layer: LayerId,
        part: PartId,
        to: usize,
    },
    /// Another recording, every setting kept.
    SwapSource {
        layer: LayerId,
        source: Source,
    },
    SetLayer {
        layer: LayerId,
        change: LayerChange,
    },
}

/// One setting of a part, and what it becomes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartChange {
    Name(String),
    /// The hits it answers. A layer forgets the ones that are gone.
    Hits(Vec<Hit>),
    /// The hit called `from` gets a new name, in the layers too.
    RenameHit {
        from: String,
        to: String,
    },
    LevelDb(f32),
    Pan(f32),
    Muted(bool),
    Soloed(bool),
    Strength(Strength),
    /// The line of one mic, added when it has none.
    Mic(MicRoute),
}

/// One setting of a layer, and what it becomes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LayerChange {
    On(bool),
    Soloed(bool),
    LevelDb(f32),
    Pan(f32),
    TuneSemitones(f32),
    StartMs(f32),
    Length(Option<Length>),
    LowCutHz(Option<f32>),
    HighCutHz(Option<f32>),
    Inverted(bool),
    ShiftMs(f32),
    Strengths(Span),
    Keys(Span),
    Hits(OnHits),
    /// All its settings at once: what lining up or copying a layer sends.
    All(LayerSettings),
}

impl Instrument {
    /// The instrument after `action`; this one is left as it is.
    ///
    /// # Errors
    ///
    /// When it names something that isn't there, or the result isn't an
    /// instrument ([`check`](Instrument::check)).
    pub fn apply(&self, action: &Action) -> Result<Instrument, LayersError> {
        let mut next = self.clone();
        match action {
            Action::Rename { name } => next.name.clone_from(name),
            Action::AddPart { at, part } => {
                let part = next.with_new_ids(part.clone());
                next.parts.insert((*at).min(next.parts.len()), part);
            }
            Action::RemovePart { part } => {
                next.take_part(*part)?;
            }
            Action::MovePart { part, to } => {
                let part = next.take_part(*part)?;
                next.parts.insert((*to).min(next.parts.len()), part);
            }
            Action::SoundLike { part, like } => {
                let like = next.with_new_ids(like.clone());
                next.part_mut(*part)?.sound_like(like);
            }
            Action::SetPart { part, change } => next.part_mut(*part)?.set(change.clone())?,
            Action::AddLayer {
                part,
                at,
                source,
                settings,
            } => {
                let id = LayerId(next.new_id());
                let layers = &mut next.part_mut(*part)?.layers;
                let layer = Layer {
                    id,
                    source: source.clone(),
                    hits: OnHits::Every,
                    settings: *settings,
                };
                layers.insert((*at).min(layers.len()), layer);
            }
            Action::RemoveLayer { layer } => {
                next.take_layer(*layer)?;
            }
            Action::MoveLayer { layer, part, to } => {
                let mut layer = next.take_layer(*layer)?;
                let part = next.part_mut(*part)?;
                layer.keep_hits_of(&part.hits);
                part.layers.insert((*to).min(part.layers.len()), layer);
            }
            Action::SwapSource { layer, source } => next.layer_mut(*layer)?.source.clone_from(source),
            Action::SetLayer { layer, change } => next.layer_mut(*layer)?.set(change.clone()),
        }
        next.check()?;
        Ok(next)
    }

    fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn with_new_ids(&mut self, mut part: Part) -> Part {
        part.id = PartId(self.new_id());
        for layer in &mut part.layers {
            layer.id = LayerId(self.new_id());
        }
        part
    }

    fn part_mut(&mut self, id: PartId) -> Result<&mut Part, LayersError> {
        self.parts
            .iter_mut()
            .find(|part| part.id == id)
            .ok_or(LayersError::NoSuchPart { id })
    }

    fn layer_mut(&mut self, id: LayerId) -> Result<&mut Layer, LayersError> {
        self.parts
            .iter_mut()
            .flat_map(|part| &mut part.layers)
            .find(|layer| layer.id == id)
            .ok_or(LayersError::NoSuchLayer { id })
    }

    fn take_part(&mut self, id: PartId) -> Result<Part, LayersError> {
        let at = self.parts.iter().position(|part| part.id == id);
        at.map(|at| self.parts.remove(at)).ok_or(LayersError::NoSuchPart { id })
    }

    fn take_layer(&mut self, id: LayerId) -> Result<Layer, LayersError> {
        self.parts
            .iter_mut()
            .find_map(|part| {
                let at = part.layers.iter().position(|layer| layer.id == id)?;
                Some(part.layers.remove(at))
            })
            .ok_or(LayersError::NoSuchLayer { id })
    }
}

impl Part {
    fn set(&mut self, change: PartChange) -> Result<(), LayersError> {
        match change {
            PartChange::Name(name) => self.name = name,
            PartChange::Hits(hits) => {
                self.hits = hits;
                for layer in &mut self.layers {
                    layer.keep_hits_of(&self.hits);
                }
            }
            PartChange::RenameHit { from, to } => self.rename_hit(&from, &to)?,
            PartChange::LevelDb(level) => self.level_db = level,
            PartChange::Pan(pan) => self.pan = pan,
            PartChange::Muted(muted) => self.muted = muted,
            PartChange::Soloed(soloed) => self.soloed = soloed,
            PartChange::Strength(strength) => self.strength = strength,
            PartChange::Mic(route) => match self.mics.iter_mut().find(|line| line.mic == route.mic) {
                Some(line) => *line = route,
                None => self.mics.push(route),
            },
        }
        Ok(())
    }

    fn rename_hit(&mut self, from: &str, to: &str) -> Result<(), LayersError> {
        let hit = self
            .hits
            .iter_mut()
            .find(|hit| hit.name == from)
            .ok_or_else(|| LayersError::NoSuchHit {
                part: self.id,
                name: from.into(),
            })?;
        hit.name = to.into();
        let in_layers = self.layers.iter_mut().flat_map(|layer| {
            let only = match &mut layer.hits {
                OnHits::Every => None,
                OnHits::Only(names) => Some(names),
            };
            let on_hits = layer.source.on_hits.iter_mut().map(|on| &mut on.hit);
            only.into_iter().flatten().chain(on_hits)
        });
        in_layers.filter(|name| *name == from).for_each(|name| *name = to.into());
        Ok(())
    }

    fn sound_like(&mut self, like: Part) {
        self.level_db = like.level_db;
        self.strength = like.strength;
        self.mics = like.mics;
        self.layers = like.layers;
        let hits = &self.hits;
        self.layers.retain_mut(|layer| {
            layer.keep_hits_of(hits);
            hits.iter().any(|hit| layer.hits.has(&hit.name))
        });
    }
}

impl Layer {
    /// Forget the hits that aren't among `hits`.
    fn keep_hits_of(&mut self, hits: &[Hit]) {
        let there = |name: &str| hits.iter().any(|hit| hit.name == name);
        if let OnHits::Only(names) = &mut self.hits {
            names.retain(|name| there(name));
        }
        self.source.on_hits.retain(|on| there(&on.hit));
    }

    fn set(&mut self, change: LayerChange) {
        let settings = &mut self.settings;
        match change {
            LayerChange::On(on) => settings.on = on,
            LayerChange::Soloed(soloed) => settings.soloed = soloed,
            LayerChange::LevelDb(level) => settings.level_db = level,
            LayerChange::Pan(pan) => settings.pan = pan,
            LayerChange::TuneSemitones(tune) => settings.tune_semitones = tune,
            LayerChange::StartMs(start) => settings.start_ms = start,
            LayerChange::Length(length) => settings.length = length,
            LayerChange::LowCutHz(hz) => settings.low_cut_hz = hz,
            LayerChange::HighCutHz(hz) => settings.high_cut_hz = hz,
            LayerChange::Inverted(inverted) => settings.inverted = inverted,
            LayerChange::ShiftMs(shift) => settings.shift_ms = shift,
            LayerChange::Strengths(span) => settings.strengths = span,
            LayerChange::Keys(span) => settings.keys = span,
            LayerChange::Hits(hits) => self.hits = hits,
            LayerChange::All(all) => *settings = all,
        }
    }
}
