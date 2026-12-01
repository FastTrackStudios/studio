//! Lighting items, cooked: what each clip contributes at every DMX frame
//! (`lighting_item::LightingItem::contributions`, the one function the
//! view and the player both call) turned into fixture values and encoded.
//!
//! A contribution's content becomes values through the cue engine: a cue
//! of the show's lists is taken at the clip's start and played for as long
//! as the clip has been playing (its own fades run); a look and a catalogue
//! effect (with its parameters and loop length) are a cue of that one
//! recipe. The lane's target, where set, is who it plays on: a cue's
//! values on other fixtures are dropped, an effect is aimed at it. Then
//! the clip's level (intensity × its fades × the item's) scales its
//! dimmers, and its blend says how it meets what's under it (later
//! contributions are on top: by priority, then lanes top to bottom): `Ltp`
//! takes over what it sets, `Htp` keeps the higher of the two, `Add` adds.
//! What's set by nobody rests at its default.
//!
//! A `Preset` clip puts a palette entry on its target (every patched
//! fixture when the lane names none): a colour (`Color` of the named colour
//! or split), a position (`FocusPoint` of the named focus point), or a beam
//! (the beam preset's attribute values, from the show's library).

use std::collections::{BTreeMap, HashMap, HashSet};

use dmx_encode::{OutputFrame, Universes, encode};
use fixture::{Attribute, ChanId};
use item::{Item, ItemId};
use light_colour::color::Intent;
use light_colour::Ref;
use light_show::recipe::RecipeApply;
use light_show::{Cue, CuePlayer, CueValue, Recipe, RecipeRef, Show, SpeedMasters};
use lighting_item::{Blend, ClipContent, Contribution, LightingItem, PresetKind};
use tempo_map::TempoMap;
use time::{SampleRate, Samples, Seconds};

use crate::list::shows;
use crate::schedule::{Builder, Schedule};
use crate::stage::{Stage, default_speeds};

/// The show's cue lists, read for the cue engine, by list id.
pub type Lists = BTreeMap<show::CueListId, Vec<(show::CueId, Cue)>>;

/// The show's lists as the cue engine reads them; a list that doesn't
/// read is left out (its cues contribute nothing).
#[must_use]
pub fn lists(show: &[show::CueList]) -> Lists {
    show.iter()
        .filter_map(|list| {
            let cues = list
                .cues
                .iter()
                .map(|cue| light_show::contract::from_contract(cue).map(|read| (cue.id, read)))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            Some((list.id, cues))
        })
        .collect()
}

/// What one contribution sets, before its level and blend.
fn content(
    contribution: &Contribution,
    lists: &Lists,
    show: &Show<'_>,
    beams: &BTreeMap<String, light_show::library::Beam>,
    elapsed: f32,
    clock: f32,
) -> Option<(HashMap<(ChanId, Attribute), f32>, HashMap<ChanId, Intent>)> {
    let target = contribution.target.as_ref().map(lighting_item::Target::selection);
    let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = match &contribution.content {
        ClipContent::Cue { list, cue } => lists.get(list)?.iter().find(|(id, _)| id == cue)?.1.clone(),
        ClipContent::Look { look } => Cue {
            recipes: vec![RecipeRef::Look { look: look.clone() }],
            ..Cue::default()
        },
        ClipContent::Effect { effect, bars, params } => Cue {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            recipes: vec![RecipeRef::Named {
                effect: effect.clone(),
                name: None,
                note: None,
                cue_timing: None,
                target: target.clone(),
                bars: bars.map(|b| b as f32),
                tricks: None,
                params: params.iter().map(|(k, v)| (k.clone(), *v as f32)).collect(),
                filter: None,
                speed: None,
            }],
            ..Cue::default()
        },
        ClipContent::Preset { kind, name } => {
            let on = target.clone().unwrap_or_else(everyone);
            match kind {
                PresetKind::Colour if show.palettes.splits.iter().any(|split| &split.name == name) => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::Split(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Colour => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::Color(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Position => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::FocusPoint(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Beam => {
                    let beam = beams.get(name)?;
                    let chans = light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles);
                    Cue {
                        values: chans
                            .into_iter()
                            .flat_map(|chan| beam.values.iter().map(move |(attr, value)| CueValue { chan, attr: attr.clone(), value: *value }))
                            .collect(),
                        ..Cue::default()
                    }
                }
            }
        }
        ClipContent::Item { .. } => return None,
    };
    let mut player = CuePlayer::new(vec![cue]);
    player.go(show);
    player.tick(elapsed);
    player.set_clock(clock);
    let mut values = player.output(show);
    let mut intents = player.output_intents(show);
    if let Some(selection) = &target {
        let on: HashSet<ChanId> = light_patch::selection::resolve_with(selection, show.groups, show.rig, show.roles).into_iter().collect();
        values.retain(|(chan, _), _| on.contains(chan));
        intents.retain(|chan, _| on.contains(chan));
    }
    Some((values, intents))
}

/// Everything `contributions` set, stacked in order, over `defaults`.
#[must_use]
#[expect(clippy::too_many_arguments, reason = "what a frame's contributions are cooked against")]
pub fn values_of(
    contributions: &[Contribution],
    lists: &Lists,
    show: &Show<'_>,
    beams: &BTreeMap<String, light_show::library::Beam>,
    seconds_per_beat: f64,
    clock: f32,
    defaults: &HashMap<(ChanId, Attribute), f32>,
) -> (HashMap<(ChanId, Attribute), f32>, HashMap<ChanId, Intent>) {
    let mut out: HashMap<(ChanId, Attribute), f32> = HashMap::new();
    let mut intents: HashMap<ChanId, Intent> = HashMap::new();
    // The priority each dimmer was set at: within one, the higher wins.
    let mut dimmed: HashMap<ChanId, u8> = HashMap::new();
    for contribution in contributions {
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let elapsed = (contribution.at * seconds_per_beat) as f32;
        let Some((values, own)) = content(contribution, lists, show, beams, elapsed, clock) else { continue };
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let level = contribution.level as f32;
        for (key, value) in values {
            let value = if key.1 == Attribute::Dimmer { value * level } else { value };
            match contribution.blend {
                // The latest takes over what it sets; a dimmer is the
                // higher within one priority (`lighting_item::Blend::Ltp`).
                Blend::Ltp if key.1 == Attribute::Dimmer && dimmed.get(&key.0) == Some(&contribution.priority) => {
                    let slot = out.entry(key).or_insert(value);
                    *slot = slot.max(value);
                }
                Blend::Ltp => {
                    if key.1 == Attribute::Dimmer {
                        dimmed.insert(key.0, contribution.priority);
                    }
                    out.insert(key, value);
                }
                Blend::Htp => {
                    let slot = out.entry(key).or_insert(value);
                    *slot = slot.max(value);
                }
                Blend::Add => *out.entry(key).or_insert(0.0) += value,
            }
        }
        if contribution.blend == Blend::Ltp {
            intents.extend(own);
        }
    }
    for (key, value) in defaults {
        out.entry(key.clone()).or_insert(*value);
    }
    (out, intents)
}

/// What a track's lighting items play against.
#[derive(Clone, Copy)]
pub struct ItemsCook<'a> {
    pub stage: &'a Stage,
    pub lists: &'a Lists,
    pub tempo: &'a TempoMap,
    pub rate: SampleRate,
    pub hz: u32,
}

/// One DMX frame's bytes for `items` (each with its own fields read), at
/// frame `k`.
#[must_use]
pub fn frame(cook: ItemsCook<'_>, items: &[(&Item, LightingItem)], k: u64, speeds: &mut SpeedMasters) -> Universes {
    let ItemsCook { stage, lists, tempo, rate, hz } = cook;
    let at = rate.seconds(Samples(i64::try_from(shows(k, rate, hz)).unwrap_or(i64::MAX)));
    let bpm = tempo.tempo_at(at);
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    speeds.insert("Song".to_string(), bpm as f32);
    let show = stage.show(speeds);
    let nested = |id: ItemId| items.iter().find(|(item, _)| item.id == id).map(|(_, read)| read.clone());
    let mut contributions: Vec<Contribution> = items
        .iter()
        .flat_map(|(item, read)| read.contributions(item, at, tempo, &nested))
        .collect();
    // Several items at once (overlapping on the track): by priority, the
    // later item on top within one.
    contributions.sort_by_key(|c| c.priority);
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let (values, intents) = values_of(&contributions, lists, &show, &stage.beams, 60.0 / bpm.max(1.0), at.0 as f32, &stage.defaults);
    let mut universes = Universes::new();
    universes.set_channels(encode(
        &stage.table,
        &OutputFrame {
            values: &values,
            intents: &intents,
            parked_dmx: &BTreeMap::new(),
        },
    ));
    universes
}

/// A track's lighting items, cooked from the start of the timeline to the
/// end of the last one (and one frame past, at rest).
#[must_use]
pub fn cook_items(cook: ItemsCook<'_>, items: &[&Item]) -> Schedule {
    let read: Vec<(&Item, LightingItem)> = items
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .filter_map(|item| LightingItem::from_data(&item.data).map(|read| (*item, read)))
        .collect();
    let end = read.iter().map(|(item, _)| item.end()).fold(0.0, f64::max);
    let until = crate::list::frames_for(end, cook.rate, cook.hz) + 1;
    let mut builder = Builder::new(&cook.stage.table.universes(), 0, cook.rate.hz(), cook.hz);
    let mut speeds = default_speeds();
    for k in 0..until {
        builder.push(&frame(cook, &read, k, &mut speeds));
    }
    builder.finish()
}

/// The time a contribution's content has been playing at `at`, for a
/// clip at `clip_beats` content beats in, through the tempo there.
#[must_use]
pub fn elapsed(tempo: &TempoMap, at: Seconds, beats: f64) -> f64 {
    beats * 60.0 / tempo.tempo_at(at).max(1.0)
}

/// A track's lighting items, owned, for the cook thread.
pub struct ItemsSource {
    pub stage: std::sync::Arc<Stage>,
    pub lists: std::sync::Arc<Lists>,
    pub items: Vec<Item>,
    pub tempo: TempoMap,
    pub rate: SampleRate,
    pub hz: u32,
}

impl crate::cooker::Source for ItemsSource {
    fn rate(&self) -> SampleRate {
        self.rate
    }
    fn hz(&self) -> u32 {
        self.hz
    }
    fn universes(&self) -> Vec<u16> {
        self.stage.table.universes()
    }
    /// To the end of the last item, and one frame past it, at rest.
    fn frames(&self) -> u64 {
        let end = self.items.iter().map(Item::end).fold(0.0, f64::max);
        crate::list::frames_for(end, self.rate, self.hz) + 1
    }
    fn stateless(&self) -> bool {
        true
    }
    fn play(&self) -> crate::cooker::Play<'_> {
        let read: Vec<(&Item, LightingItem)> = self
            .items
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .filter_map(|item| LightingItem::from_data(&item.data).map(|read| (item, read)))
            .collect();
        let mut speeds = default_speeds();
        Box::new(move |k, encode| {
            encode.then(|| {
                let cook = ItemsCook {
                    stage: &self.stage,
                    lists: &self.lists,
                    tempo: &self.tempo,
                    rate: self.rate,
                    hz: self.hz,
                };
                frame(cook, &read, k, &mut speeds)
            })
        })
    }
}
