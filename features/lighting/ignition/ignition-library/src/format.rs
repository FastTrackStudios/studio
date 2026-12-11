//! The library's file formats, one type per file kind. Every field is
//! documented in `docs/ignition/README.md`; unknown fields are refused so a
//! typo fails the check instead of being silently ignored.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `library.json`: the factory library's name and version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    /// CalVer with a counter (`2026.12.09.1`): bumped whenever any look,
    /// preset, role, venue example, plan, cue file or effect changes.
    pub version: String,
    pub about: String,
}

/// One role of the vocabulary (`roles.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub id: String,
    /// The profile role it is (`Key`, `Wash`…); `None`: proposed, not in
    /// the profile yet, so a venue reaches it through its fallback.
    pub profile_role: Option<String>,
    pub about: String,
    pub intent: String,
    /// Where it plays when a venue has none, first that exists wins.
    pub fallback: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roles {
    pub roles: Vec<Role>,
}

/// A look (`looks/<id>.json`): colour-agnostic, named by function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub name: String,
    /// `look`; `hold` (Walk-in, Blue Out, Black Out: the stage held in
    /// place of the look); or `overlay` (House / Talking: laid over
    /// whatever plays, at its own [`Look::level`]).
    pub kind: String,
    /// An overlay's level, 0 to 1: its step's levels times this, whatever
    /// the Energy fader and the focus are. None for a look or a hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
    pub intent: String,
    pub when: String,
    pub avoid: String,
    /// What each role does in it, in words: role id → behaviour.
    pub roles: BTreeMap<String, String>,
    /// Its named energy steps along the fader, calmest first.
    pub steps: Vec<Step>,
    /// `default` (the focus it opens at) and what each focus does: `dark`,
    /// `silhouette`, `ambient`, `lead`, `all`. An older file's `talking`
    /// still reads; Talking is a toggle of its own now (an overlay).
    pub focus: BTreeMap<String, String>,
    pub default_preset: String,
    /// Which preset slot each role takes its colour from.
    pub colour_slots: BTreeMap<String, String>,
    /// Effects running under the look by tags, on roles, from a step on.
    pub continuous: Vec<Continuous>,
    /// The live actions' palettes per energy band: action → bands.
    pub palettes: BTreeMap<String, Vec<Band>>,
    /// A hit's strength against energy: `[energy, strength]` points.
    pub hit_strength: Vec<[f32; 2]>,
    /// Tags this look adds to every live palette.
    pub include: Vec<String>,
    /// What carries one of these tags never plays in this look.
    pub exclude: Vec<String>,
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    /// Where it sits on the energy fader, 0 to 1.
    pub at: f32,
    pub picture: String,
    /// Role id → level, 0 to 1 (a role not named is off).
    pub levels: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Continuous {
    pub tags: Vec<String>,
    pub roles: Vec<String>,
    /// The step it starts at.
    pub from: String,
}

/// One band of a live palette: over `energy`, pick an effect of this
/// `weight` carrying any of `any`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub energy: [f32; 2],
    pub weight: String,
    pub any: Vec<String>,
}

/// A generic live action (`actions/<action>.json`): what Hit, Fill, Build,
/// Stop Groove, Stop or Ending plays in a look that defines nothing of its
/// own for it (`crate::actions::resolve`: the look's own, else the user
/// layer's, else the factory's). Effects by tags and by name, on whatever
/// groups the desk runs them on, never fixtures; timings in beats and bars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDefault {
    /// What the button says it is (`Generic Hit`).
    pub name: String,
    /// Which action: `hit`, `fill`, `build`, `stop-groove`, `stop`, `ending`
    /// (the file's stem).
    pub action: String,
    pub about: String,
    /// Bands over energy, as a look's palette: the desk's tagged effects
    /// of the band's weight carrying any of its tags.
    pub palettes: Vec<Band>,
    /// Library effects by name per energy band: what plays when the desk
    /// offers nothing the bands select (so the action always has something).
    pub effects: Vec<NamedBand>,
    /// Ending only: the `final` crash on letting go, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crash: Vec<String>,
    /// Its tempo-relative timings.
    #[serde(default)]
    pub timing: ActionTiming,
}

/// Library effects by name over an energy band, calmest band first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedBand {
    pub energy: [f32; 2],
    pub weight: String,
    pub names: Vec<String>,
}

/// An action's timings, in musical time. Each is optional: an action
/// says the ones it has.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionTiming {
    /// How long a hit falls back to the look, beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay_beats: Option<f32>,
    /// How long a fill or a build runs, bars (a build then releases into
    /// the next look).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_bars: Option<f32>,
    /// How long a Stop Groove or an Ending rings down, beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_beats: Option<f32>,
    /// Where the stage settles after a Stop, 0 to 1 (0: black).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle: Option<f32>,
}

/// A colour preset (`presets/<id>.json`) with role slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    /// `generic` or `song`.
    pub kind: String,
    pub about: String,
    /// `back`, `accent`, `front`, `hit` → a colour palette name.
    pub slots: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<String>,
    /// More colours, for effects that cycle (`Rainbow`) or accents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<String>,
    /// Section overrides: name → slots replaced.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<String, BTreeMap<String, String>>,
}

/// A venue's role map (`venues/<id>.json`): an example of what a venue
/// binds each role to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Venue {
    pub name: String,
    pub about: String,
    pub strobe_ceiling_hz: u32,
    /// Role id → the venue's groups.
    pub roles: BTreeMap<String, Vec<String>>,
    /// Roles it has nothing for.
    pub missing: Vec<String>,
    pub sides: String,
    pub points: Vec<String>,
}

/// A per-song plan (`plans/<id>.json`): section or bars → look, energy,
/// focus, preset, chosen FX and timed actions. Documented, not yet wired.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub song: String,
    pub about: String,
    pub preset: String,
    pub sections: Vec<PlanSection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<[u32; 2]>,
    pub look: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<Energy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Action → the FX it fires in this section (by tags or name).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fx: BTreeMap<String, FxChoice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timed: Vec<Timed>,
}

/// A level, or a ramp across the section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Energy {
    Level(f32),
    Ramp {
        from: f32,
        to: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        steps_every_bars: Option<u32>,
    },
}

/// FX by tags or by library name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FxChoice {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A live action the plan presses at a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timed {
    /// `bar.beat` in the section (or absolute bars for a `bars` section);
    /// `-1.1` is a bar before the section's end; `end`.
    pub at: String,
    /// `hit`, `fill`, `build`, `stop`, `stop-groove`, `ending`.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_beats: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fx: Option<FxChoice>,
}

/// Who a cue or a timed action lights, by role and place, never fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Role ids, or `all`.
    pub roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
    /// Stage points (the venue's focus points), e.g. `Vocal`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<String>,
}

/// A song's intent cues (`cues/<id>.json`). Documented, not yet wired.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cues {
    pub song: String,
    pub about: String,
    pub cues: Vec<Cue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub id: String,
    pub when: When,
    /// `hit`, `stab`, `stop`, `blackout`, `cut-except`, `move`, `build`,
    /// `swell`, `pattern`.
    pub what: String,
    /// `ghost`, `soft`, `accent`, `hard`, `max`, a number 0–1, or
    /// `{"absolute": n}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<serde_json::Value>,
    /// `{"slot": "hit"}`, never RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_beats: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay_beats: Option<f32>,
    /// Per attribute: `{"dimmer": {"in_beats": 0, "out_beats": 0.5}}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fx: Option<FxChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A time on the song's tempo map, several, or a follow rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum When {
    At { at: AtTimes },
    Follow { follow: BTreeMap<String, serde_json::Value> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AtTimes {
    One(String),
    Many(Vec<String>),
}
