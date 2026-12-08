//! A lighting item's MAtricks as the cue engine plays them: an effect's
//! tricks, trick preset and timing over its own, the clip's phase, and the
//! clip's fade/delay fan with tricks of its own. The contract
//! (`lighting_item`) carries its own copies of the cue engine's `Trick`
//! and `Play` (a contract can't name `light_patch` or `light_show`), the
//! same JSON; they're converted here. Both evaluators (`items`, the
//! oracle, and `live_items`) build an effect's recipe and a clip's fan
//! through this one module, so they agree.

use std::collections::BTreeMap;

use light_patch::tricks::{Fan, InvertScope, InvertStyle, Side, Trick};
use light_show::cue::CueFan;
use light_show::library::TrickPreset;
use light_show::{Cue, Play, RecipeRef, Show, Speed};
use lighting_item::{ClipContent, ClipFan, Direction, EffectRef, FromTo, Invert, TimingOverride};

/// Trick presets by name.
pub type TrickPresets = BTreeMap<String, TrickPreset>;

/// A clip's trick as the cue engine's.
#[must_use]
pub fn trick(trick: &lighting_item::Trick) -> Trick {
    match trick {
        lighting_item::Trick::Block(n) => Trick::Block(*n),
        lighting_item::Trick::Group(n) => Trick::Group(*n),
        lighting_item::Trick::Wings(n) => Trick::Wings(*n),
        lighting_item::Trick::Shuffle(seed) => Trick::Shuffle(*seed),
        lighting_item::Trick::Shift(n) => Trick::Shift(*n),
        lighting_item::Trick::Reverse => Trick::Reverse,
        lighting_item::Trick::Mirror => Trick::Mirror,
        lighting_item::Trick::Invert(style) => Trick::Invert(invert_style(*style)),
        lighting_item::Trick::InvertWith { style, side, scope } => Trick::InvertWith {
            style: invert_style(*style),
            side: match side {
                lighting_item::Side::Near => Side::Near,
                lighting_item::Side::Far => Side::Far,
            },
            scope: match scope {
                lighting_item::InvertScope::Relative => InvertScope::Relative,
                lighting_item::InvertScope::Absolute => InvertScope::Absolute,
                lighting_item::InvertScope::Both => InvertScope::Both,
            },
        },
        lighting_item::Trick::ShuffleLines(seed) => Trick::ShuffleLines(*seed),
        lighting_item::Trick::Width(n) => Trick::Width(*n),
        lighting_item::Trick::PerLine => Trick::PerLine,
        lighting_item::Trick::OnAxis(axis, inner) => Trick::OnAxis(*axis, Box::new(self::trick(inner))),
        lighting_item::Trick::Pick { index, of } => Trick::Pick { index: *index, of: *of },
    }
}

fn invert_style(style: Invert) -> InvertStyle {
    match style {
        Invert::Pan => InvertStyle::Pan,
        Invert::Tilt => InvertStyle::Tilt,
        Invert::PanTilt => InvertStyle::PanTilt,
        Invert::All => InvertStyle::All,
    }
}

/// A clip's chain of tricks as the cue engine's.
#[must_use]
pub fn tricks(chain: &[lighting_item::Trick]) -> Vec<Trick> {
    chain.iter().map(trick).collect()
}

/// A clip's direction as the cue engine's.
#[must_use]
pub fn play(direction: Direction) -> Play {
    match direction {
        Direction::Forward => Play::Forward,
        Direction::Reverse => Play::Reverse,
        Direction::Bounce => Play::Bounce,
        Direction::Build => Play::Build,
        Direction::Negative => Play::Negative,
    }
}

#[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
fn f32_of(x: f64) -> f32 {
    x as f32
}

/// One effect a clip plays (its own, or one riding on its palettes) and
/// what the clip says over it.
#[derive(Debug, Clone, Copy)]
pub struct EffectPlay<'a> {
    pub effect: &'a str,
    pub bars: Option<f64>,
    pub params: &'a BTreeMap<String, f64>,
    pub tricks: Option<&'a [lighting_item::Trick]>,
    pub trick_preset: Option<&'a str>,
    pub timing: &'a TimingOverride,
    /// The clip's phase, 0 to 1 of a cycle.
    pub phase: f64,
}

impl<'a> EffectPlay<'a> {
    /// An effect riding on a clip's palettes, at the clip's `phase`.
    #[must_use]
    pub fn riding(effect: &'a EffectRef, phase: f64) -> EffectPlay<'a> {
        EffectPlay {
            effect: &effect.effect,
            bars: effect.bars,
            params: &effect.params,
            tricks: effect.tricks.as_deref(),
            trick_preset: effect.trick_preset.as_deref(),
            timing: &effect.timing,
            phase,
        }
    }

    /// A clip's own effect, at the clip's `phase`; `None` for other
    /// content.
    #[must_use]
    pub fn of(content: &'a ClipContent, phase: f64) -> Option<EffectPlay<'a>> {
        match content {
            ClipContent::Effect {
                effect,
                bars,
                params,
                tricks,
                trick_preset,
                timing,
            } => Some(EffectPlay {
                effect,
                bars: *bars,
                params,
                tricks: tricks.as_deref(),
                trick_preset: trick_preset.as_deref(),
                timing,
                phase,
            }),
            _ => None,
        }
    }

    /// Nothing over the effect's own: it plays as the library has it.
    fn is_plain(&self) -> bool {
        self.tricks.is_none() && self.trick_preset.is_none() && self.timing.is_default() && self.phase == 0.0
    }

    /// The effect as a cue's recipe on `target` (the effect's own when
    /// `None`). As the library has it, a reference by name; with anything
    /// over it, the library's recipe resolved now and changed, in this
    /// order: the trick preset (as `TrickPreset::apply`: its tricks, phase,
    /// speed and direction), the clip's tricks (replacing the chain, a
    /// shared one too), the clip's timing, then the clip's phase added to
    /// the offset. A preset or an effect the show doesn't have leaves the
    /// reference by name (reported as missing as any is).
    #[must_use]
    pub fn recipe(&self, target: Option<patch::Selection>, show: &Show<'_>, presets: &TrickPresets) -> RecipeRef {
        let named = RecipeRef::Named {
            effect: self.effect.to_string(),
            name: None,
            note: None,
            cue_timing: None,
            target,
            bars: self.bars.map(f32_of),
            tricks: None,
            params: self.params.iter().map(|(k, v)| (k.clone(), f32_of(*v))).collect(),
            filter: None,
            speed: None,
        };
        if self.is_plain() {
            return named;
        }
        let Some(mut recipe) = named.resolve(show).into_iter().next() else {
            return named;
        };
        if let Some(preset) = self.trick_preset.and_then(|name| presets.get(name)) {
            preset.apply(&mut recipe);
        }
        if let Some(chain) = self.tricks {
            recipe.tricks = tricks(chain);
            recipe.tricks_ref = None;
        }
        retime(&mut recipe.timing, self.timing);
        recipe.timing.phase_offset_deg += f32_of(self.phase * 360.0);
        RecipeRef::Inline(recipe)
    }
}

/// `timing` over a recipe's: phase along X sets the offset (its `from`)
/// and the spread (`to − from`); along Y and Z the spread, their `from`
/// adding to the offset; speed in BPM, the first unit's (or, at 0, the
/// last's) the rate and the units spread from it; the direction.
fn retime(recipe: &mut light_show::Timing, timing: &TimingOverride) {
    let TimingOverride {
        phase_x,
        phase_y,
        phase_z,
        speed,
        direction,
    } = timing;
    if let Some(FromTo { from, to }) = phase_x {
        recipe.phase_offset_deg = f32_of(*from);
        recipe.phase_spread_deg = f32_of(to - from);
    }
    if let Some(FromTo { from, to }) = phase_y {
        recipe.phase_offset_deg += f32_of(*from);
        recipe.phase_spread_y_deg = f32_of(to - from);
    }
    if let Some(FromTo { from, to }) = phase_z {
        recipe.phase_offset_deg += f32_of(*from);
        recipe.phase_spread_z_deg = f32_of(to - from);
    }
    if let Some(FromTo { from, to }) = speed {
        let base = if *from > 0.0 { *from } else { *to };
        recipe.speed = Speed::Bpm(f32_of(base));
        (recipe.speed_from, recipe.speed_to) = if base > 0.0 {
            (f32_of(from / base), f32_of(to / base))
        } else {
            (1.0, 1.0)
        };
    }
    if let Some(direction) = direction {
        recipe.direction = play(*direction);
    }
}

/// `cue` with a clip's fan, when it has one: the fan's delay and fade (in
/// beats) over units of its own tricks.
#[must_use]
pub fn fanned(cue: Cue, fan: Option<&ClipFan>) -> Cue {
    let Some(ClipFan {
        fade,
        delay,
        tricks: chain,
    }) = fan
    else {
        return cue;
    };
    let spread = |v: &FromTo| Fan::new(f32_of(v.from), f32_of(v.to));
    Cue {
        fan: Some(CueFan {
            delay: spread(delay),
            fade: spread(fade),
        }),
        fan_tricks: tricks(chain),
        ..cue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every trick a clip can carry is the cue engine's, the same JSON
    /// either side.
    #[test]
    fn every_clip_trick_is_the_cue_engines_with_the_same_json() {
        use lighting_item::{InvertScope as Scope, Side as Half, Trick as T};
        let all = [
            T::Block(2),
            T::Group(3),
            T::Wings(2),
            T::Shuffle(7),
            T::ShuffleLines(7),
            T::Shift(-1),
            T::Reverse,
            T::Mirror,
            T::Invert(Invert::Pan),
            T::InvertWith {
                style: Invert::All,
                side: Half::Near,
                scope: Scope::Absolute,
            },
            T::Width(4),
            T::PerLine,
            T::Pick { index: 1, of: Some(3) },
            T::OnAxis(patch::Axis::Y, Box::new(T::Width(2))),
        ];
        for clip in &all {
            let engine = trick(clip);
            let (a, b) = (serde_json::to_string(clip).unwrap(), serde_json::to_string(&engine).unwrap());
            assert_eq!(a, b, "{clip:?}");
            assert_eq!(serde_json::from_str::<Trick>(&a).unwrap(), engine);
        }
    }
}
