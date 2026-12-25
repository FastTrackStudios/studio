//! Lighting items, one frame at a time, as the old items cook worked each
//! out (kept as the oracle the live evaluator, `live_items`, is tested
//! against): what each clip contributes at a DMX frame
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
//! or split), a position (`FocusPoint` of the named focus point; else the
//! show's direction palette of the name, `FocusDirection`; else its pan
//! and tilt palette, as each fixture's pan and tilt in degrees from the
//! middle), or a beam (the beam preset's attribute values, from the show's
//! library).
//!
//! An item's own clips that play in its cue stack (`LightingItem::takes`:
//! sets of palettes and looks played as written) are one contribution, at
//! the place of the first of them: the stack's cues played as a cue list
//! is on the timeline, forward from the item's start to the frame.

use std::collections::{BTreeMap, HashMap, HashSet};

use dmx_encode::{OutputFrame, Universes, encode};
use fixture::{Attribute, ChanId};
use item::{Item, ItemId};
use light_colour::Ref;
use light_colour::color::Intent;
use light_show::recipe::RecipeApply;
use light_show::{Cue, CuePlayer, CueValue, Recipe, RecipeRef, Show, SpeedMasters};
use lighting_item::{Blend, ClipContent, Contribution, LightingItem, PresetKind};
use tempo_map::TempoMap;
use time::{SampleRate, Samples, Seconds};

use crate::list::shows;
use crate::matricks::{EffectPlay, fanned};
use crate::stage::Stage;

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

/// Whether the library's effect `name` fires once (a hit: a bump and
/// its decay) rather than looping: such an effect clip rings on the
/// trigger bus, over everything, added to what's under it.
#[must_use]
pub fn fires_once(name: &str, show: &Show<'_>) -> bool {
    show.library.get(name).is_some_and(|recipe| recipe.timing.once)
}

/// A palettes clip as the cue part old Studio wrote for the same thing: one
/// step applying the level, the colour (or split) and the focus point on
/// `on`, then each effect on `on` with its MAtricks at the clip's `phase`
/// (`matricks::EffectPlay`), and a beam preset (of the stage's) as direct
/// values.
#[must_use]
pub fn palettes_cue(palettes: &lighting_item::Palettes, on: patch::Selection, phase: f64, show: &Show<'_>, stage: &Stage) -> Cue {
    let lighting_item::Palettes {
        colour,
        position,
        beam,
        level,
        direction,
        nudge,
        effects,
    } = palettes;
    let target = serde_json::to_value(&on).unwrap_or_default();
    let mut apply = Vec::new();
    if let Some(level) = level {
        apply.push(serde_json::json!({ "Dimmer": level }));
    }
    if let Some(colour) = colour {
        let split = show.palettes.splits.iter().any(|split| &split.name == colour);
        apply.push(if split {
            serde_json::json!({ "Split": colour })
        } else {
            serde_json::json!({ "Color": colour })
        });
    }
    let mut aimed = None;
    if let Some(position) = position {
        match stage.positions.get(position).filter(|_| show.palettes.focus(position).is_none()) {
            Some(palette::Position::Direction { x, y, z }) => {
                apply.push(serde_json::json!({ "FocusDirection": patch::Vec3 { x: *x, y: *y, z: *z } }))
            }
            Some(palette::Position::PanTilt { pan, tilt }) => aimed = Some((*pan, *tilt)),
            _ => apply.push(serde_json::json!({ "FocusPoint": position })),
        }
    }
    if let Some(direction) = direction {
        apply.push(serde_json::json!({ "FocusDirection": direction }));
    }
    if let Some(nudge) = nudge {
        apply.push(serde_json::json!({ "FocusDelta": nudge }));
    }
    let mut recipes: Vec<RecipeRef> = Vec::new();
    if !apply.is_empty() {
        let step = serde_json::json!({
            "steps": [{ "apply": apply, "ease": "Linear", "transition": 0.0, "width": 1.0 }],
            "target": target,
        });
        recipes.extend(serde_json::from_value::<RecipeRef>(step).ok());
    }
    for effect in effects {
        recipes.push(EffectPlay::riding(effect, phase).recipe(Some(on.clone()), show, &stage.trick_presets));
    }
    let values = beam
        .as_ref()
        .and_then(|name| stage.beams.get(name))
        .map(|beam| {
            light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles)
                .into_iter()
                .flat_map(|chan| {
                    beam.values.iter().map(move |(attr, value)| CueValue {
                        chan,
                        attr: attr.clone(),
                        value: *value,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut values: Vec<CueValue> = values;
    if let Some((pan, tilt)) = aimed {
        for chan in light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles) {
            values.push(CueValue {
                chan,
                attr: Attribute::Pan,
                value: pan,
            });
            values.push(CueValue {
                chan,
                attr: Attribute::Tilt,
                value: tilt,
            });
        }
    }
    Cue {
        recipes,
        values,
        ..Cue::default()
    }
}

/// Whether the library's effect `name` only moves relatively (its every
/// step a `Delta`, a relative fan or a focus delta) and moves pan or tilt:
/// a circle, a sway, a nod. Played over a look, it moves each head about
/// wherever the look aims it, not from the rest (#1149: a circle over the
/// movers' Audience aim put every head on the circle's own offset).
#[must_use]
pub fn moves_relatively(name: &str, show: &Show<'_>) -> bool {
    let Some(recipe) = show.library.get(name) else { return false };
    let applies: Vec<&RecipeApply> = recipe.steps.iter().flat_map(|step| step.apply.iter()).collect();
    let relative = |apply: &&RecipeApply| {
        matches!(
            apply,
            RecipeApply::Delta(_)
                | RecipeApply::FocusDelta(_)
                | RecipeApply::Fan { relative: true, .. }
                | RecipeApply::FanKeyframes { relative: true, .. }
        )
    };
    let moves = |apply: &&RecipeApply| match apply {
        RecipeApply::Delta(values) => values.iter().any(|(attr, _)| matches!(attr, Attribute::Pan | Attribute::Tilt)),
        RecipeApply::Fan { attr, .. } | RecipeApply::FanKeyframes { attr, .. } => matches!(attr, Attribute::Pan | Attribute::Tilt),
        RecipeApply::FocusDelta(_) => true,
        _ => false,
    };
    !applies.is_empty() && applies.iter().all(relative) && applies.iter().any(moves)
}

/// What a contribution sets: its values, its colour intents and its aims.
type Output = (HashMap<(ChanId, Attribute), f32>, HashMap<ChanId, Intent>, Aimed);

/// Where in the room heads are aimed, and the metres an effect moves an
/// aim set elsewhere (`CuePlayer::output_aimed_in`).
#[derive(Default)]
struct Aimed {
    points: HashMap<ChanId, patch::Vec3>,
    deltas: HashMap<ChanId, patch::Vec3>,
}

impl Aimed {
    fn of(player: &CuePlayer, show: &Show<'_>) -> Aimed {
        let out = player.output_aimed_in(show, &show.alloc.set(), &show.alloc.map());
        Aimed {
            points: out.aims.into_iter().collect(),
            deltas: out.deltas.into_iter().collect(),
        }
    }
}

/// An aim not moved.
pub(crate) const NO_NUDGE: patch::Vec3 = patch::Vec3 { x: 0.0, y: 0.0, z: 0.0 };

/// `sum` with `delta` metres at `level` added.
pub(crate) fn nudge(sum: &mut patch::Vec3, delta: patch::Vec3, level: f32) {
    let level = f64::from(level);
    sum.x += delta.x * level;
    sum.y += delta.y * level;
    sum.z += delta.z * level;
}

/// How far, in degrees of pan and tilt, `chan` turns to look `delta` metres
/// from `aim`. Added over what its head shows, so a fade to the aim, or
/// another movement about it, goes on.
pub(crate) fn turned(chan: ChanId, aim: patch::Vec3, delta: patch::Vec3, rig: &light_patch::selection::Rig) -> Option<(f32, f32)> {
    let (from, to) = (
        light_patch::focus::resolve_focus_delta(chan, aim, NO_NUDGE, rig)?,
        light_patch::focus::resolve_focus_delta(chan, aim, delta, rig)?,
    );
    let around = (to.0 - from.0 + 180.0).rem_euclid(360.0) - 180.0;
    Some((around, to.1 - from.1))
}

/// What one contribution sets, before its level and blend.
/// `below`: what the layers under it show, for an effect played over them
/// ([`modulates`]).
fn content(
    contribution: &Contribution,
    lists: &Lists,
    show: &Show<'_>,
    stage: &Stage,
    elapsed: f32,
    (clock, song_clock): (f32, f32),
    below: Option<&HashMap<(ChanId, Attribute), f32>>,
) -> Option<Output> {
    let beams = &stage.beams;
    let target = contribution.target.as_ref().map(palette::Target::selection);
    let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = match &contribution.content {
        ClipContent::Preset { kind: PresetKind::Set, .. } => palettes_cue(
            stage.set_of(&contribution.content)?,
            target.clone().unwrap_or_else(everyone),
            contribution.phase,
            show,
            stage,
        ),
        // A hit rings on the trigger bus, not as a clip's cue.
        ClipContent::Effect { effect, .. } if fires_once(effect, show) => return None,
        ClipContent::Cue { list, cue } => lists.get(list)?.iter().find(|(id, _)| id == cue)?.1.clone(),
        ClipContent::Look { look } => Cue {
            recipes: vec![RecipeRef::Look { look: look.clone() }],
            ..Cue::default()
        },
        ClipContent::Effect { .. } => Cue {
            recipes: EffectPlay::of(&contribution.content, contribution.phase)
                .map(|effect| effect.recipe(target.clone(), show, &stage.trick_presets))
                .into_iter()
                .collect(),
            ..Cue::default()
        },
        ClipContent::Preset { kind, name, .. } => {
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
                    recipes: vec![RecipeRef::Inline(Recipe::new(
                        on,
                        RecipeApply::FocusPoint(Ref::Named(name.clone())),
                    ))],
                    ..Cue::default()
                },
                PresetKind::Set => return None,
                PresetKind::Beam => {
                    let beam = beams.get(name)?;
                    let chans = light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles);
                    Cue {
                        values: chans
                            .into_iter()
                            .flat_map(|chan| {
                                beam.values.iter().map(move |(attr, value)| CueValue {
                                    chan,
                                    attr: attr.clone(),
                                    value: *value,
                                })
                            })
                            .collect(),
                        ..Cue::default()
                    }
                }
            }
        }
        // A press is the desk's to play (`desk-items` resolves it).
        ClipContent::Item { .. } | ClipContent::Press { .. } => return None,
    };
    let mut player = CuePlayer::new(vec![fanned(cue, contribution.fan.as_ref())]);
    // Taken at the clip's start: its one-shot effects count from there.
    player.set_clock(clock - elapsed);
    player.go(show);
    player.tick(elapsed);
    player.set_clock(clock);
    // What loops on the song's beat loops at its clip's speed.
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    player.set_song_clock(song_clock * contribution.speed as f32);
    let mut values = match below {
        Some(below) => player.output_with_defaults(show, below),
        None => player.output(show),
    };
    let mut intents = player.output_intents(show);
    let mut aimed = Aimed::of(&player, show);
    if let Some(selection) = &target {
        let on: HashSet<ChanId> = light_patch::selection::resolve_with(selection, show.groups, show.rig, show.roles)
            .into_iter()
            .collect();
        values.retain(|(chan, _), _| on.contains(chan));
        intents.retain(|chan, _| on.contains(chan));
        aimed.points.retain(|chan, _| on.contains(chan));
        aimed.deltas.retain(|chan, _| on.contains(chan));
    }
    Some((values, intents, aimed))
}

/// Everything `contributions` set, stacked in order, over `defaults`.
#[must_use]
pub fn values_of(
    contributions: &[Contribution],
    lists: &Lists,
    show: &Show<'_>,
    stage: &Stage,
    seconds_per_beat: f64,
    clock: f32,
    defaults: &HashMap<(ChanId, Attribute), f32>,
) -> (HashMap<(ChanId, Attribute), f32>, HashMap<ChanId, Intent>) {
    let mut out = Layers::default();
    // Within a priority, an effect after what it plays over.
    let mut ordered: Vec<&Contribution> = contributions.iter().collect();
    ordered.sort_by_key(|c| (c.priority, modulates(&c.content, show)));
    for contribution in ordered {
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let elapsed = (contribution.at * seconds_per_beat) as f32;
        if modulates(&contribution.content, show) {
            let mut below = defaults.clone();
            below.extend(out.out.iter().map(|(k, v)| (k.clone(), *v)));
            let Some(set) = content(contribution, lists, show, stage, elapsed, (clock, clock), Some(&below)) else {
                continue;
            };
            out.modulate(set, contribution, &below, stage);
            continue;
        }
        let Some(set) = content(contribution, lists, show, stage, elapsed, (clock, clock), None) else {
            continue;
        };
        out.add(set, contribution, relative(contribution, show), defaults, stage);
    }
    out.over(defaults, show)
}

/// A dimmer set at `value` (its level × its fades, `fade`) over the layers
/// below showing `below`: crossfaded from them as its fades move, as a
/// desk's fader takes a level over what's under it, not raised from black
/// (#1149: a pinned level press faded in from 1%). Faded all the way in,
/// `value`.
#[must_use]
pub(crate) fn faded_over(below: f32, value: f32, fade: f32) -> f32 {
    if fade >= 1.0 {
        return value;
    }
    let scaled = if fade > f32::EPSILON { value / fade } else { 0.0 };
    below + (scaled - below) * fade
}

/// What `recipe` needs of a fixture to show: (moves, beam, strobe). A
/// movement effect (its pan and tilt, its focus deltas or points) needs a
/// head; a beam effect (zoom, iris, focus, gobo) a beam; a strobe effect a
/// strobe channel.
#[must_use]
pub fn effect_needs(recipe: &light_show::Recipe) -> (bool, bool, bool) {
    let (mut moves, mut beam, mut strobe) = (false, false, false);
    let mut attr = |attr: &Attribute| {
        moves |= matches!(attr, Attribute::Pan | Attribute::Tilt);
        beam |= matches!(
            attr,
            Attribute::Zoom | Attribute::Iris | Attribute::Focus | Attribute::GoboWheel { .. }
        );
        strobe |= matches!(attr, Attribute::Strobe);
    };
    let mut aims = false;
    for apply in recipe.steps.iter().flat_map(|step| step.apply.iter()) {
        match apply {
            RecipeApply::Raw(values) | RecipeApply::Delta(values) => values.iter().for_each(|(a, _)| attr(a)),
            RecipeApply::Fan { attr: a, .. } | RecipeApply::FanKeyframes { attr: a, .. } => attr(a),
            RecipeApply::Random(random) => attr(&random.attr),
            RecipeApply::Canvas { channel, .. } => attr(&channel.attr),
            RecipeApply::FocusPoint(_)
            | RecipeApply::FocusDirection(_)
            | RecipeApply::FocusFan { .. }
            | RecipeApply::FocusKeyframes(_)
            | RecipeApply::FocusDelta(_)
            | RecipeApply::FocusSplay { .. }
            | RecipeApply::FocusPerFixture { .. }
            | RecipeApply::FocusAxes { .. }
            | RecipeApply::FocusRelative { .. } => aims = true,
            _ => {}
        }
    }
    (moves || aims, beam, strobe)
}

/// Whether `content` is an effect played over what the layers below show:
/// its steps (a chase's `Delta Dimmer -0.8`, a colour's swing) move the
/// level and colour under it rather than standing alone. Every effect but
/// one that rings once (a hit, on the trigger bus) and one that only moves
/// relatively (its pan and tilt offsets added at the end).
#[must_use]
pub fn modulates(content: &ClipContent, show: &Show<'_>) -> bool {
    matches!(content, ClipContent::Effect { effect, .. } if !fires_once(effect, show) && !moves_relatively(effect, show))
}

/// An effect's `value` (played over `under`, what the layers below show)
/// at `level` (its intensity and fades): `under` moved that far toward it.
#[must_use]
pub(crate) fn modulated(under: f32, value: f32, level: f32) -> f32 {
    (value - under).mul_add(level.clamp(0.0, 1.0), under)
}

/// Contributions' values stacked in order.
#[derive(Default)]
struct Layers {
    out: HashMap<(ChanId, Attribute), f32>,
    intents: HashMap<ChanId, Intent>,
    /// The priority each dimmer was set at: within one, the higher wins.
    dimmed: HashMap<ChanId, u8>,
    /// Relative movers' pan and tilt offsets, added over the rest at the end.
    moved: HashMap<(ChanId, Attribute), f32>,
    /// Where heads are aimed, and the metres effects move that.
    aims: Aimed,
}

/// Whether `contribution` plays an effect that only moves relatively
/// ([`moves_relatively`]).
fn relative(contribution: &Contribution, show: &Show<'_>) -> bool {
    matches!(&contribution.content, ClipContent::Effect { effect, .. } if moves_relatively(effect, show))
}

impl Layers {
    /// What `contribution` sets (`values`, `own` intents), at its level,
    /// blended over what's there.
    /// A relative mover's pan and tilt are offsets from `defaults`, kept to
    /// add over everything at the end.
    fn add(
        &mut self,
        (values, own, aimed): Output,
        contribution: &Contribution,
        relative: bool,
        defaults: &HashMap<(ChanId, Attribute), f32>,
        stage: &Stage,
    ) {
        let Layers {
            out,
            intents,
            dimmed,
            moved,
            aims,
        } = self;
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let level = contribution.level as f32;
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let fade = contribution.fade as f32;
        for (chan, delta) in &aimed.deltas {
            nudge(aims.deltas.entry(*chan).or_insert(NO_NUDGE), *delta, level);
        }
        for (key, value) in values {
            if relative && matches!(key.1, Attribute::Pan | Attribute::Tilt) {
                let rest = defaults.get(&key).copied().unwrap_or(0.0);
                *moved.entry(key).or_insert(0.0) += value - rest;
                continue;
            }
            if key.1 == Attribute::Pan {
                match aimed.points.get(&key.0).filter(|_| contribution.blend == Blend::Ltp) {
                    Some(point) => aims.points.insert(key.0, *point),
                    None => aims.points.remove(&key.0),
                };
            }
            // A colour set outright is that, not the look's named one beneath.
            if matches!(
                key.1,
                Attribute::ColorAdd {
                    channel: fixture::ColorChannel::Red | fixture::ColorChannel::Green | fixture::ColorChannel::Blue
                }
            ) && !own.contains_key(&key.0)
                && stage.mixes(key.0)
            {
                intents.remove(&key.0);
            }
            let value = if key.1 == Attribute::Dimmer { value * level } else { value };
            match contribution.blend {
                // The latest takes over what it sets; a dimmer is the
                // higher within one priority (`lighting_item::Blend::Ltp`).
                Blend::Ltp if key.1 == Attribute::Dimmer && dimmed.get(&key.0) == Some(&contribution.priority) => {
                    let slot = out.entry(key).or_insert(value);
                    *slot = slot.max(value);
                }
                Blend::Ltp if key.1 == Attribute::Dimmer => {
                    dimmed.insert(key.0, contribution.priority);
                    let below = out.get(&key).copied().unwrap_or_else(|| defaults.get(&key).copied().unwrap_or(0.0));
                    out.insert(key, faded_over(below, value, fade));
                }
                Blend::Ltp => {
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

    /// An effect's `values` (played over `below`) and `own` intents, at its
    /// level: each moved from what's below toward the effect's.
    fn modulate(
        &mut self,
        (values, own, aimed): Output,
        contribution: &Contribution,
        below: &HashMap<(ChanId, Attribute), f32>,
        stage: &Stage,
    ) {
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let level = contribution.level as f32;
        let mut recoloured = HashSet::new();
        for (chan, delta) in &aimed.deltas {
            nudge(self.aims.deltas.entry(*chan).or_insert(NO_NUDGE), *delta, level);
        }
        for (key, value) in values {
            let under = below.get(&key).copied().unwrap_or(0.0);
            let moved = modulated(under, value, level);
            // A colour it moves is the triple it made, not the look's
            // intent beneath.
            if matches!(key.1, Attribute::ColorAdd { .. }) && (moved - under).abs() > f32::EPSILON {
                recoloured.insert(key.0);
            }
            if key.1 == Attribute::Pan && (moved - under).abs() > f32::EPSILON {
                // Moved about it, it's aimed where it was.
                if let Some(point) = aimed.points.get(&key.0).filter(|_| level >= 1.0) {
                    self.aims.points.insert(key.0, *point);
                }
            }
            self.out.insert(key, moved);
        }
        if contribution.blend == Blend::Ltp {
            self.intents.extend(own);
        }
        for chan in recoloured.into_iter().filter(|chan| stage.mixes(*chan)) {
            self.intents.remove(&chan);
        }
    }

    /// Everything stacked, over `defaults`.
    fn over(
        self,
        defaults: &HashMap<(ChanId, Attribute), f32>,
        show: &Show<'_>,
    ) -> (HashMap<(ChanId, Attribute), f32>, HashMap<ChanId, Intent>) {
        let Layers {
            mut out,
            intents,
            mut moved,
            aims,
            ..
        } = self;
        for (chan, delta) in aims.deltas {
            let aim = aims.points.get(&chan).copied();
            if let Some((pan, tilt)) = aim.and_then(|aim| turned(chan, aim, delta, show.rig)) {
                *moved.entry((chan, Attribute::Pan)).or_insert(0.0) += pan;
                *moved.entry((chan, Attribute::Tilt)).or_insert(0.0) += tilt;
            }
        }
        for (key, offset) in moved {
            let base = out.get(&key).copied().unwrap_or_else(|| defaults.get(&key).copied().unwrap_or(0.0));
            out.insert(key, base + offset);
        }
        for (key, value) in defaults {
            out.entry(key.clone()).or_insert(*value);
        }
        (out, intents)
    }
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
    let ItemsCook {
        stage,
        lists,
        tempo,
        rate,
        hz,
    } = cook;
    let at = rate.seconds(Samples(i64::try_from(shows(k, rate, hz)).unwrap_or(i64::MAX)));
    let bpm = tempo.tempo_at(at);
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    speeds.insert("Song".to_string(), bpm as f32);
    let show = stage.show(speeds);
    let nested = |id: ItemId| items.iter().find(|(item, _)| item.id == id).map(|(_, read)| read.clone());
    let song = crate::list::song_tempo(tempo);
    let mut contributions: Vec<(usize, Contribution)> = items
        .iter()
        .enumerate()
        .flat_map(|(index, (item, read))| read.contributions(item, at, tempo, &nested).into_iter().map(move |c| (index, c)))
        .collect();
    // Several items at once (overlapping on the track): by priority, the
    // later item on top within one.
    contributions.sort_by_key(|(_, c)| c.priority);
    let show = Show {
        tempo: Some(&song),
        ..show
    };
    // On the show's own time.
    let start = show_start(items.iter().map(|(item, _)| *item));
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let clock = ((at.0 - start) as f32, song_clock(tempo, start, at));
    // Within a priority, an effect after what it plays over.
    contributions.sort_by_key(|(_, c)| (c.priority, modulates(&c.content, &show)));
    let mut out = Layers::default();
    let all: Vec<(&Item, &LightingItem)> = items.iter().map(|(item, read)| (*item, read)).collect();
    let fold = folded(&all, tempo);
    let mut stacked = false;
    let in_fold =
        |index: usize, c: &lighting_item::Contribution| matches!((c.path.as_slice(), &fold), ([id], Some(fold)) if fold.has(index, *id));
    // As far up as the most of its items: one fading out takes none of the
    // others down.
    let up = contributions.iter().filter(|(index, c)| in_fold(*index, c));
    let up = up.fold((0.0f64, 0.0f64), |(level, fade), (_, c)| (level.max(c.level), fade.max(c.fade)));
    for (index, contribution) in &mut contributions {
        let in_stack = in_fold(*index, contribution);
        if in_stack {
            (contribution.level, contribution.fade) = up;
        }
        let contribution = &*contribution;
        let layer = if in_stack {
            // The stack plays once, where its first clip is.
            if std::mem::replace(&mut stacked, true) {
                continue;
            }
            let Some(fold) = &fold else { continue };
            let Some(stack) = stack_cues(stage, &fold.item, &fold.read, tempo, &song) else {
                continue;
            };
            stack_output(cook, &fold.item, &stack, start, k, at)
        } else {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let elapsed = elapsed(tempo, at, contribution.at, contribution.played) as f32;
            if modulates(&contribution.content, &show) {
                let mut below = stage.defaults.clone();
                below.extend(out.out.iter().map(|(k, v)| (k.clone(), *v)));
                if let Some(set) = content(contribution, lists, &show, stage, elapsed, clock, Some(&below)) {
                    out.modulate(set, contribution, &below, stage);
                }
                continue;
            }
            content(contribution, lists, &show, stage, elapsed, clock, None)
        };
        if let Some(set) = layer {
            let relative = !in_stack && relative(contribution, &show);
            out.add(set, contribution, relative, &stage.defaults, stage);
        }
    }
    let (values, intents) = out.over(&stage.defaults, &show);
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

/// How far into its content, in seconds, what's `beats` in is at `at`, its
/// clip having played `played` beats of the song: at the pace those went by,
/// so a tempo change in the middle doesn't move it.
#[must_use]
pub fn elapsed(tempo: &TempoMap, at: Seconds, beats: f64, played: f64) -> f64 {
    /// Too short a while to tell a pace from.
    const JUST_BEGUN: f64 = 1e-6;
    let from = tempo.beats_at(at).0 - played;
    let beat_seconds = if played > JUST_BEGUN && from >= 0.0 {
        (at.0 - tempo.seconds_at(time::Beats(from)).0) / played
    } else {
        60.0 / tempo.tempo_at(at).max(1.0)
    };
    beats * beat_seconds
}

/// An item's cue stack (`LightingItem::takes`) as the cue list it plays:
/// a cue per take at its place, the takes' starts and crossfades on the
/// timeline, in seconds, and the clips that play in it, sorted.
#[derive(Debug, Clone)]
pub struct StackCues {
    pub cues: Vec<Cue>,
    pub starts: Vec<f64>,
    pub fades: Vec<f32>,
    pub clips: Vec<lighting_item::ClipId>,
}

impl StackCues {
    /// The first of the takes that run into `take`, each beginning while the
    /// one before still fades: `take` itself, mostly.
    #[must_use]
    pub fn fades_from(&self, take: usize) -> usize {
        let mut from = take;
        while let Some(before) = from.checked_sub(1)
            && runs_into(&self.starts, &self.fades, before).is_some()
        {
            from = before;
        }
        from
    }
}

/// The seconds take `take` has faded when the next is taken, if it isn't
/// done by then.
#[must_use]
pub(crate) fn runs_into(starts: &[f64], fades: &[f32], take: usize) -> Option<f32> {
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let since = (starts.get(take + 1)? - starts.get(take)?) as f32;
    (since < *fades.get(take)?).then_some(since)
}

/// Where a show's own time starts on the timeline, in seconds: its first
/// item's content start (of `items`, the show's lighting items; the
/// timeline's start when there are none). Its clips' effects, its cue
/// stack and its hits count from there, so a show plays the same
/// wherever it sits (#1160), and scenes cut from one item play on one
/// clock as that item did.
#[must_use]
pub fn show_start<'a>(items: impl IntoIterator<Item = &'a Item>) -> f64 {
    items.into_iter().map(lighting_item::content_start).reduce(f64::min).unwrap_or(0.0)
}

/// The speed masters at timeline second `at`: the song's tempo there.
#[must_use]
pub fn speeds_at(tempo: &TempoMap, at: Seconds) -> SpeedMasters {
    let mut speeds = crate::stage::default_speeds();
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    speeds.insert("Song".to_string(), tempo.tempo_at(at) as f32);
    speeds
}

/// The show's clock at `at` as the song counts it: its beats since `start`,
/// as seconds at the tempo now (`CuePlayer::set_song_clock`).
pub(crate) fn song_clock(tempo: &TempoMap, start: f64, at: Seconds) -> f32 {
    let beats = tempo.beats_at(at).0 - lighting_item::beats_from(tempo, start);
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let secs = (beats * 60.0 / tempo.tempo_at(at).max(1.0)) as f32;
    secs
}

/// Every item's stacking clips (palettes sets and looks played as
/// written) as one item: the show's one cue stack, whatever track or item
/// each is on, as a myDMX super scene's tracks play together. A scene
/// laid down later takes what it touches, and what it doesn't touch
/// carries on, across tracks as within one.
///
/// Its lanes are the tracks' lanes, by track and then by lane (scenes one
/// after another on a track hand over as clips on a lane do); its clips
/// are each item's, in song beats, cut to their item, their targets
/// their own or their lane's. Where scenes start together they're taken
/// in the order they were laid down (by clip id, then by item).
#[derive(Debug, Clone)]
pub struct Folded {
    /// At the timeline's start, as long as the last item runs.
    pub item: Item,
    pub read: LightingItem,
    /// Each of its clips' item (by index in what was folded) and own id, by
    /// its id less one.
    pub from: Vec<(usize, lighting_item::ClipId)>,
}

/// `items` folded into one stack; `None` when none has a stacking clip.
#[must_use]
pub fn folded(items: &[(&Item, &LightingItem)], tempo: &TempoMap) -> Option<Folded> {
    let mut lanes: Vec<((track::TrackId, usize, lighting_item::LaneId), lighting_item::Lane)> = Vec::new();
    let mut clips: Vec<((u32, usize), lighting_item::Clip)> = Vec::new();
    let mut end = 0.0_f64;
    for (index, (item, read)) in items.iter().enumerate() {
        if item.muted || item.rate <= 0.0 {
            continue;
        }
        let origin = lighting_item::beats_from(tempo, lighting_item::content_start(item));
        let (from, to) = (tempo.beats_at(Seconds(item.position)).0, tempo.beats_at(Seconds(item.end())).0);
        for (at, lane) in read.lanes.iter().enumerate().filter(|(_, lane)| !lane.muted) {
            for clip in read.clips_in_order(lane.id).filter(|clip| clip.stacks()) {
                let start = (origin + clip.start / item.rate).max(from);
                let trimmed = start - (origin + clip.start / item.rate);
                let stop = (origin + clip.end() / item.rate).min(to);
                if stop <= start {
                    continue;
                }
                let key = (item.track, at, lane.id);
                if !lanes.iter().any(|(k, _)| *k == key) {
                    let id = lighting_item::LaneId(u32::try_from(lanes.len() + 1).unwrap_or(u32::MAX));
                    lanes.push((key, lighting_item::Lane::new(id, lane.name.clone())));
                }
                let lane_id = lanes
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or(lighting_item::LaneId(0), |(_, l)| l.id);
                end = end.max(item.end());
                clips.push((
                    (clip.id.0, index),
                    lighting_item::Clip {
                        lane: lane_id,
                        start,
                        length: stop - start,
                        // Trimmed into its fade, what's left of it.
                        fade_in: (clip.fade_in / item.rate - trimmed).max(0.0),
                        fade_out: clip.fade_out / item.rate,
                        target: clip.target.clone().or_else(|| lane.target.clone()),
                        ..clip.clone()
                    },
                ));
            }
        }
    }
    if clips.is_empty() {
        return None;
    }
    lanes.sort_by_key(|(key, _)| *key);
    clips.sort_by_key(|(key, _)| *key);
    let mut read = LightingItem {
        lanes: lanes.into_iter().map(|(_, lane)| lane).collect(),
        clips: BTreeMap::new(),
    };
    let mut from = Vec::with_capacity(clips.len());
    for (n, ((own, index), mut clip)) in clips.into_iter().enumerate() {
        clip.id = lighting_item::ClipId(u32::try_from(n + 1).unwrap_or(u32::MAX));
        from.push((index, lighting_item::ClipId(own)));
        read.clips.insert(clip.id, clip);
    }
    let item = Item::new(ItemId(u64::MAX), track::TrackId(0), lighting_item::KIND, 0.0, end);
    Some(Folded { item, read, from })
}

impl Folded {
    /// The folded clip that is `item`'s clip `clip`, if it stacks.
    #[must_use]
    pub fn has(&self, item: usize, clip: lighting_item::ClipId) -> bool {
        self.from.contains(&(item, clip))
    }
}

/// `item`'s cue stack as a cue list, `None` when it has none.
#[must_use]
pub fn stack_cues(stage: &Stage, item: &Item, read: &LightingItem, tempo: &TempoMap, song: &song_map::TempoMap) -> Option<StackCues> {
    let takes = read.takes();
    if takes.is_empty() {
        return None;
    }
    let origin = lighting_item::beats_from(tempo, lighting_item::content_start(item));
    let beats = |at: f64| origin + at / item.rate.max(f64::MIN_POSITIVE);
    let mut out = StackCues {
        cues: Vec::with_capacity(takes.len()),
        starts: Vec::with_capacity(takes.len()),
        fades: Vec::with_capacity(takes.len()),
        clips: takes.iter().flat_map(|take| take.clips.iter().copied()).collect(),
    };
    out.clips.sort_unstable();
    out.clips.dedup();
    for take in &takes {
        let start = tempo.seconds_at(time::Beats(beats(take.start))).0;
        let end = tempo.seconds_at(time::Beats(beats(take.start + take.fade_in))).0;
        let speeds = speeds_at(tempo, Seconds(start));
        let show = Show {
            tempo: Some(song),
            ..stage.show(&speeds)
        };
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let fade = (end - start) as f32;
        out.cues.push(Cue {
            fade_secs: fade,
            resolved: Some(lighting_item::convert::bars_of(beats(take.start), tempo)),
            ..take_cue(read, take, &show, stage, &|beats_in| {
                let to = tempo.seconds_at(time::Beats(beats(take.start + beats_in))).0;
                (to - start) * tempo.tempo_at(Seconds(start)).max(1.0) / 60.0
            })
        });
        // A clip that came in before and still fades goes on to its end.
        let going = take
            .clips
            .iter()
            .filter_map(|id| read.clip(*id))
            .filter(|clip| clip.start < take.start);
        let going = going.map(|clip| clip.start + clip.fade_in).fold(take.start, f64::max);
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let going = (tempo.seconds_at(time::Beats(beats(going))).0 - start) as f32;
        out.starts.push(start);
        out.fades.push(fade.max(going));
    }
    Some(out)
}

/// The frames a stack is played forward over, from the item's start to
/// just past its last take at `last` seconds.
#[must_use]
pub fn stack_frames(item: &Item, last: f64, rate: SampleRate, hz: u32) -> std::ops::RangeInclusive<u64> {
    crate::list::frames_for(item.position, rate, hz).saturating_sub(1)..=crate::list::frames_for(last, rate, hz) + 1
}

/// The cue a take plays: its clips' looks and palettes lane by lane (top
/// to bottom, a lower lane over a higher, as the item stacks them), then
/// every clip's effects over them in the take's order (as an old cue was
/// written: its steps, then its effects), each on its clip's target (the
/// clip's, else its lane's; every fixture when neither names one).
/// `fade`: a fade in of the take's, in beats at the tempo it starts at (the
/// tempo may change in it).
#[must_use]
pub fn take_cue(read: &LightingItem, take: &lighting_item::Take, show: &Show<'_>, stage: &Stage, fade: &dyn Fn(f64) -> f64) -> Cue {
    let mut cue = Cue {
        block: !take.tracks,
        ..Cue::default()
    };
    let clips = || take.clips.iter().filter_map(|id| read.clip(*id));
    let lane = |clip: &lighting_item::Clip| read.lanes.iter().position(|lane| lane.id == clip.lane);
    let mut by_lane: Vec<&lighting_item::Clip> = clips().collect();
    by_lane.sort_by_key(|clip| lane(clip));
    let on = |clip: &lighting_item::Clip| {
        let lane = read
            .lanes
            .iter()
            .find(|lane| lane.id == clip.lane)
            .and_then(|lane| lane.target.as_ref());
        clip.target.as_ref().or(lane).map_or_else(
            || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect()),
            palette::Target::selection,
        )
    };
    for clip in by_lane {
        match &clip.content {
            ClipContent::Look { look } => cue.recipes.extend(own_fade(
                Cue {
                    recipes: vec![RecipeRef::Look { look: look.clone() }],
                    ..Cue::default()
                },
                clip,
                take,
                fade,
            )),
            ClipContent::Preset { kind: PresetKind::Set, .. } => {
                let Some(palettes) = stage.set_of(&clip.content) else { continue };
                let still = lighting_item::Palettes {
                    effects: Vec::new(),
                    ..palettes.clone()
                };
                let part = palettes_cue(&still, on(clip), clip.phase, show, stage);
                cue.recipes.extend(own_fade(part, clip, take, fade));
            }
            _ => {}
        }
    }
    for clip in clips() {
        if let Some(palettes) = stage.set_of(&clip.content).filter(|p| !p.effects.is_empty()) {
            let moving = lighting_item::Palettes {
                effects: palettes.effects.clone(),
                ..lighting_item::Palettes::default()
            };
            cue.recipes
                .extend(own_fade(palettes_cue(&moving, on(clip), clip.phase, show, stage), clip, take, fade));
        }
    }
    cue
}

/// `part`'s recipes (its values made recipes too, a fixture's each) at
/// `clip`'s own fade: its fade in where it starts at `take`, what's left of
/// it where it began before.
/// A take's cue fades over the longest fade of the clips starting there;
/// each clip's part arrives at its own, so a fade on one lane fades only
/// what that lane plays (#1149: DTLA's towers fading in faded the wall
/// bars and movers pressed at the same moment, a second of black).
fn own_fade(part: Cue, clip: &lighting_item::Clip, take: &lighting_item::Take, fade: &dyn Fn(f64) -> f64) -> Vec<RecipeRef> {
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let fade = match clip.start + clip.fade_in - take.start {
        left if left > 1e-9 => fade(left) as f32,
        _ => 0.0,
    };
    let timing = light_show::cue::CueTiming {
        dimmer_in: Some(fade),
        dimmer_out: Some(fade),
        color: Some(fade),
        position: Some(fade),
        beam: Some(fade),
        ..light_show::cue::CueTiming::default()
    };
    let mut by_chan: BTreeMap<ChanId, Vec<(Attribute, f32)>> = BTreeMap::new();
    for value in part.values {
        by_chan.entry(value.chan).or_default().push((value.attr, value.value));
    }
    let values = by_chan
        .into_iter()
        .map(|(chan, values)| RecipeRef::Inline(Recipe::new(patch::Selection::Chans(vec![chan]), RecipeApply::Raw(values))));
    part.recipes
        .into_iter()
        .chain(values)
        .map(|recipe| recipe.arriving(timing))
        .collect()
}

/// What `item`'s cue stack shows at frame `k` (timeline second `at`),
/// worked out from nothing: the stack played forward over the frame grid
/// from the item's start, each take landing at the first frame it shows,
/// as a cue list is played; a take still crossfading taken on from the
/// one before at its start. On the show's own time, from `start`
/// ([`show_start`]). `None` before its first take.
fn stack_output(cook: ItemsCook<'_>, item: &Item, stack: &StackCues, start: f64, k: u64, at: Seconds) -> Option<Output> {
    let ItemsCook {
        stage, tempo, rate, hz, ..
    } = cook;
    let song = crate::list::song_tempo(tempo);
    let mut player = CuePlayer::new(stack.cues.clone());
    let take = player.index_at(crate::list::bars_at(tempo, at))?;
    let since = at.0 - stack.starts[take];
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let fading = (since as f32) < stack.fades[take];
    let from = stack.fades_from(take);
    let mut current = None;
    for j in *stack_frames(item, 0.0, rate, hz).start()..=k {
        let here = crate::live::seconds_of(j, rate, hz);
        let position = crate::list::bars_at(tempo, here);
        let now = player.index_at(position);
        if fading && now.is_some_and(|now| now >= from) {
            break;
        }
        if now == current {
            continue;
        }
        current = now;
        let speeds = speeds_at(tempo, here);
        let show = Show {
            tempo: Some(&song),
            ..stage.show(&speeds)
        };
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        player.set_clock((here.0 - start) as f32);
        player.seek(position, &show);
    }
    let speeds = speeds_at(tempo, at);
    let show = Show {
        tempo: Some(&song),
        ..stage.show(&speeds)
    };
    if fading {
        // The take before it as it had arrived; one no frame landed on
        // (shorter than a frame) is played to its end here.
        match from.checked_sub(1) {
            Some(before) => {
                let then = speeds_at(tempo, Seconds(stack.starts[from]));
                let then = Show {
                    tempo: Some(&song),
                    ..stage.show(&then)
                };
                player.jump_to_end_of(before, &then);
            }
            None => player = CuePlayer::new(stack.cues.clone()),
        }
        player.pin();
        for next in from..=take {
            let start_speeds = speeds_at(tempo, Seconds(stack.starts[next]));
            let taken = Show {
                tempo: Some(&song),
                ..stage.show(&start_speeds)
            };
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            player.set_clock((stack.starts[next] - start) as f32);
            player.go(&taken);
            if next < take {
                player.set_elapsed(runs_into(&stack.starts, &stack.fades, next).unwrap_or(0.0));
                player.pin();
            }
        }
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        player.set_elapsed(since.max(0.0) as f32);
    }
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    player.set_clock((at.0 - start) as f32);
    player.set_song_clock(song_clock(tempo, start, at));
    Some((player.output(&show), player.output_intents(&show), Aimed::of(&player, &show)))
}
