//! The show as a person edits it: cue lists of cues, each cue's direct
//! values and its parts (library effects, bundles, looks, recipes).

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use fixture::Attribute;
use patch::Selection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Appearance, Bars, CueTiming, CueValue, Mib, Position, TimingOverride, Trig};

/// A cue list's id: stable while the list is renamed or reordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct CueListId(pub u64);

/// A cue's id: stable while the cue is renumbered, renamed or moved. Its
/// *number* (`5.5`) is what a person calls it; this is what an action and a
/// lighting item's clip point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct CueId(pub u64);

/// A piece of the show file the contract carries without reading: an inline
/// recipe, a fan, a trigger, as the file holds them (their JSON). The
/// player reads them (`light_show`); an action replaces one whole.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Json(pub String);

/// A library effect on a cue: the old `RecipeRef::Named`
/// (`light-show/src/recipe.rs`), with the fields a person sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectPart {
    /// Its name in the effect catalogue (`light-effects`): "wave", "chase".
    pub effect: String,
    /// This part's label, for the list's sub-row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who it plays on; `None` is the effect's own role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Selection>,
    /// The loop length in bars, overriding the effect's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<f32>,
    /// The effect's page-fader parameters: `depth`, `bars`, `duty`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f32>,
}

impl EffectPart {
    /// A catalogue effect by name, as shipped.
    pub fn named(effect: impl Into<String>) -> EffectPart {
        EffectPart {
            effect: effect.into(),
            name: None,
            note: None,
            target: None,
            bars: None,
            params: BTreeMap::new(),
        }
    }
}

/// One part of a cue: what it plays beside its direct values. The cascade
/// is the old one: direct values beat parts, a later part beats an earlier
/// one on the same attribute (`r[recipes.cascade]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "part", rename_all = "snake_case")]
pub enum Part {
    /// A library effect, retargeted and retimed.
    Effect(EffectPart),
    /// Every effect in a library bundle, each retargeted the same way.
    Bundle {
        bundle: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Selection>,
    },
    /// A profile look by name: everything it carries.
    Look { look: String },
    /// Anything else (an inline recipe, an effect with tricks, a filter or
    /// its own speed), as the file holds it.
    Recipe { recipe: Json },
}

/// One cue: the old `Cue` (`light-show/src/cue.rs`) field for field, with
/// an id, and its recipes as [`Part`]s. Its JSON names are the file's.
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent authoring switches, as the file has them"
)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub id: CueId,
    pub name: String,
    /// What a cue sheet calls it ("cue 5.5"): stable under insertion,
    /// unique in its list. `None` is its place in the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<f32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Appearance>,
    /// How long the move into this cue takes, in seconds.
    #[serde(default)]
    pub fade_secs: f32,
    /// Direct values: layer 1 of the cascade.
    #[serde(default)]
    pub values: Vec<CueValue>,
    /// Effects, bundles, looks and recipes: layer 2.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Doesn't track: what it doesn't set goes out.
    #[serde(default)]
    pub block: bool,
    /// Where it sits in the song, if it belongs to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Position>,
    /// The bar `at` came to when last resolved against a song map: the
    /// file's cache, never authoritative over `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<Bars>,
    #[serde(default, skip_serializing_if = "CueTiming::is_default")]
    pub timing: CueTiming,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timing_overrides: Vec<TimingOverride>,
    #[serde(default, rename = "break", skip_serializing_if = "Vec::is_empty")]
    pub break_: Vec<Attribute>,
    /// The delay and fade spread across what it covers (the file's `fan`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan: Option<Json>,
    #[serde(default, skip_serializing_if = "Mib::is_default")]
    pub mib: Mib,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub assert: bool,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub cue_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub release: Vec<Attribute>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub morph: bool,
    #[serde(default, skip_serializing_if = "Trig::is_go")]
    pub trig: Trig,
    /// Opaque host commands, handed out when the cue is taken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

impl Cue {
    /// An empty cue: nothing set, zero fade, taken by GO.
    pub fn new(id: CueId, name: impl Into<String>) -> Cue {
        Cue {
            id,
            name: name.into(),
            number: None,
            note: String::new(),
            appearance: None,
            fade_secs: 0.0,
            values: Vec::new(),
            parts: Vec::new(),
            block: false,
            at: None,
            resolved: None,
            timing: CueTiming::default(),
            timing_overrides: Vec::new(),
            break_: Vec::new(),
            fan: None,
            mib: Mib::default(),
            assert: false,
            cue_only: false,
            release: Vec::new(),
            morph: false,
            trig: Trig::Go,
            commands: Vec::new(),
        }
    }
}

/// How a list restarts when re-enabled (the old `cue::Restart`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
// r[impl cues.wrap-and-restart]
pub enum ListRestart {
    /// From its first cue.
    #[default]
    First,
    /// From the cue it was on.
    Current,
    /// From the cue after it.
    Next,
}

impl ListRestart {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if requires fn(&T) -> bool")]
    #[must_use]
    pub const fn is_first(&self) -> bool {
        matches!(self, Self::First)
    }
}

/// A cue list: one song's cues, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CueList {
    pub id: CueListId,
    #[serde(default)]
    pub name: String,
    pub cues: Vec<Cue>,
    /// Triggers that fire on positions or sound, as the file holds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Json>,
    /// GO after the last cue goes to the first.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub wrap: bool,
    #[serde(default, skip_serializing_if = "ListRestart::is_first")]
    pub restart: ListRestart,
}

impl CueList {
    /// An empty list.
    pub fn new(id: CueListId, name: impl Into<String>) -> CueList {
        CueList {
            id,
            name: name.into(),
            cues: Vec::new(),
            triggers: Vec::new(),
            wrap: false,
            restart: ListRestart::First,
        }
    }

    /// The cue `id`, with its index.
    #[must_use]
    pub fn cue(&self, id: CueId) -> Option<(usize, &Cue)> {
        self.cues.iter().enumerate().find(|(_, cue)| cue.id == id)
    }

    /// The number a cue sheet calls the cue at `index`: its own, or its
    /// place in the list (the old `CueList::number_of`).
    #[must_use]
    pub fn number_of(&self, index: usize) -> f32 {
        self.cues
            .get(index)
            .and_then(|c| c.number)
            .unwrap_or_else(|| crate::float_of(index) + 1.0)
    }

    /// The number a cue put at `index` gets: halfway between its
    /// neighbours, one past the last, one before the first (half the
    /// first, when that's 1 or less: a number is positive), or 1 (the old
    /// `CueList::number_for_insert`, which gave 0 before a cue 1).
    #[must_use]
    pub fn number_for_insert(&self, index: usize) -> f32 {
        let before = index.checked_sub(1).map(|i| self.number_of(i));
        let after = (index < self.cues.len()).then(|| self.number_of(index));
        match (before, after) {
            (Some(b), Some(a)) if a > b => f32::midpoint(b, a),
            (Some(b), _) => b + 1.0,
            // Numbers are positive: before a first cue numbered 1 or less is halfway to 0.
            (None, Some(a)) if a > 1.0 => a - 1.0,
            (None, Some(a)) => a / 2.0,
            (None, None) => 1.0,
        }
    }
}

/// A show: the profile and venue it plays against, and its cue lists (one
/// per song, as `.ig-show` lists its songs).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShowDocument {
    #[serde(default)]
    pub name: String,
    /// The `.ig-profile` it uses: roles, looks, effects, palettes, macros.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// The venue it's patched for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub venue: String,
    #[serde(default)]
    pub lists: Vec<CueList>,
    /// What `profile` names, carried in the show so it plays wherever it's
    /// opened: the effects, bundles, looks and named tricks cues name, and
    /// the named colours. A show saved before this carries none (empty),
    /// and plays as it did: cues' own values and inline recipes only.
    #[serde(default, skip_serializing_if = "Library::is_empty")]
    pub library: Library,
    /// The show's palettes and schemes, typed (`palette.*`, #868): laid
    /// over the library by name where it's played.
    #[serde(default, skip_serializing_if = "is_default")]
    pub palettes: palette::Palettes,
    /// The show's desk: its columns of entries (`desk.*`, #1149).
    #[serde(default, skip_serializing_if = "no_desk")]
    pub desk: playback::Desk,
}

fn no_desk(desk: &playback::Desk) -> bool {
    desk.columns.is_empty()
}

fn is_default(palettes: &palette::Palettes) -> bool {
    *palettes == palette::Palettes::default()
}

/// A profile's playable part (an `.ig-profile`'s `effects`, `bundles`,
/// `looks`, `tricks` and `colors`), each entry as the file holds it (its
/// JSON, read by `light_show`), and the venue's palettes file (named
/// colours, splits, focus presets) the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Library {
    /// The profile's name (`Ignition`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effects: BTreeMap<String, Json>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bundles: BTreeMap<String, Json>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub looks: BTreeMap<String, Json>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tricks: BTreeMap<String, Json>,
    /// Beam and gobo presets (a set's library `beams`: attribute values set
    /// together), by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub beams: BTreeMap<String, Json>,
    /// Scenes: a colour, a position, a beam look, a level and the effects
    /// riding on them, together, by name (`lighting_item::Palettes`). A
    /// lighting item's set clip that holds no palettes of its own plays the
    /// scene it names, as a myDMX super scene's block plays a bank's scene:
    /// changed here, it changes everywhere it plays, and a song moved to
    /// another library plays that library's scene of the same name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scenes: BTreeMap<String, Json>,
    /// The profile's named colours, each a colour preset.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colours: Vec<Json>,
    /// The venue's palettes (`palettes.json`), if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palettes: Option<Json>,
}

impl Library {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Library::default()
    }
}

impl ShowDocument {
    #[must_use]
    pub fn list(&self, id: CueListId) -> Option<&CueList> {
        self.lists.iter().find(|list| list.id == id)
    }

    /// The cue `cue` of list `list`.
    #[must_use]
    pub fn cue(&self, list: CueListId, cue: CueId) -> Option<&Cue> {
        self.list(list)?.cue(cue).map(|(_, cue)| cue)
    }
}

/// How bad a lint finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Worth a look.
    Note,
    /// Probably not what the author meant.
    Warning,
    /// The show won't do what it says.
    Error,
}

/// One thing the show lint (`light-show-authoring/src/lint.rs`) or a show
/// check found, as a value a screen draws and a test compares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub severity: Severity,
    /// The rule's id: `intensity-jump`, `unresolved-role`.
    pub rule: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<CueListId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<CueId>,
}
