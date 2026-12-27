//! An edit's settings, and a call's own ([`Patch`]) laid over them; the
//! detector's; and a region plan (each step a stretch with settings of its
//! own).
//!
//! From the old `editing/src/settings.rs` (restored with its tests from
//! `b79cf3475^`) and the `HITS_SETTINGS` defaults (`<config>/fts/hit-detect.json`,
//! parity `editing-tools`). The one change: `lead` is a class label, not a
//! drum's name. The old engine kept both sets per machine; here each edit
//! group keeps its own with the song.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use track::TrackId;

use crate::{ClassLabel, Span};

/// What to move the events to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Target {
    /// The grid, the written part as a guide: an event with a written note
    /// near goes to the line that note is written on — the part is
    /// quantized, so it says WHICH line (straight or a triplet), the grid
    /// says when; an event with none (a fill played otherwise) to the
    /// nearest line when it is plainly near one (`sure_ms`); else it is
    /// left, to be listened to.
    Guided,
    /// The nearest note of the written part.
    Reference,
    /// The nearest grid line.
    Grid,
    /// Where the planner sends it, as a careful editor would: the player's
    /// lean taken out, straight or triplet read per beat, each drum's
    /// strokes in order on their own lines, the written part's where there
    /// is one, a flam or a loose unison kept as played.
    Planned,
    /// The section's own groove: an event in a slot the section plays bar
    /// after bar goes to that slot's line — the line the bars around it
    /// say, not the nearest; an event in no slot (most of a sixteenth from
    /// one, or too few bars to tell) as Guided.
    Pattern,
    /// Plan the part, using nearby audio attacks or MIDI notes on this
    /// track as evidence for the grid line, without copying their timing.
    Follow(TrackId),
}

/// What a slip does with the fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Fills {
    /// Leave them as played.
    Skip,
    /// Edit them like the rest.
    Include,
    /// Edit only them.
    Only,
}

/// How the gaps moving the events leaves are closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Cut before each event and moved: a gap filled with the recording's
    /// own sound, crossfaded.
    #[default]
    Slice,
    /// Each event's attack as recorded and the ring after it drawn out to
    /// the next, on every track alike.
    Stretch,
}

/// Every setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Settings {
    /// The grid an event nothing else places goes to: a whole note's
    /// division — eighths (8) unless asked. Finer only where it is known
    /// what is there: a written note sends its event to its own line (a
    /// sixteenth, a triplet), a grid zone its stretch's events to its grid.
    pub grid: u32,
    /// One event per grid line, the loudest near it.
    pub grid_scan: bool,
    /// How near its line an event must be for the grid scan to keep it, ms
    /// (none: every event is some line's).
    pub grid_tolerance_ms: Option<f64>,
    pub target: Target,
    /// How far an event's written note may be, ms.
    pub window_ms: f64,
    /// Guided, no note near: how near a line an event must be to go to it, ms.
    pub sure_ms: f64,
    /// An event this near its target already stays, ms.
    pub tolerance_ms: f64,
    /// How much of each move is made, 0..1.
    pub strength: f64,
    /// The cut before each event, ms.
    pub lead_ms: f64,
    /// The crossfade across each seam, ms.
    pub xfade_ms: f64,
    /// A gap a slip leaves longer than this (ms) is filled by stretching
    /// the decay before it — the last resort; none, never.
    pub stretch_gaps_ms: Option<f64>,
    pub fills: Fills,
    /// The class whose timing wins where events are moved as one gesture:
    /// its event put on its line, the rest moved with it. None: the loudest.
    pub lead: Option<ClassLabel>,
    /// Where the second of each two lines falls between its neighbours,
    /// percent: 50 straight, 66.7 a triplet's swing.
    pub swing: f64,
    /// Play with this track: a line it plays near (a note, or an attack
    /// heard) is where it plays it. Lines it says nothing about stay the
    /// grid's.
    pub groove: Option<TrackId>,
    pub method: Method,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            grid: 8,
            grid_scan: false,
            grid_tolerance_ms: None,
            target: Target::Guided,
            window_ms: 30.0,
            sure_ms: 15.0,
            tolerance_ms: 3.0,
            strength: 1.0,
            lead_ms: 5.0,
            xfade_ms: 5.0,
            stretch_gaps_ms: None,
            fills: Fills::Skip,
            lead: None,
            swing: STRAIGHT,
            groove: None,
            method: Method::Slice,
        }
    }
}

/// [`Settings::swing`] of a straight grid, percent.
pub const STRAIGHT: f64 = 50.0;

/// Some settings: each one given replaces the one there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Patch {
    pub grid: Option<u32>,
    pub grid_scan: Option<bool>,
    pub grid_tolerance_ms: Option<f64>,
    pub target: Option<Target>,
    pub window_ms: Option<f64>,
    pub sure_ms: Option<f64>,
    pub tolerance_ms: Option<f64>,
    pub strength: Option<f64>,
    pub lead_ms: Option<f64>,
    pub xfade_ms: Option<f64>,
    /// 0 (or less): never.
    pub stretch_gaps_ms: Option<f64>,
    pub fills: Option<Fills>,
    /// A class's label; empty: none, the loudest decides.
    pub lead: Option<String>,
    pub swing: Option<f64>,
    /// A track to play with; 0: none, the grid.
    pub groove: Option<TrackId>,
    pub method: Option<Method>,
}

impl Settings {
    /// These, with `patch`'s in place of theirs (`settings.rs:121` at
    /// `b79cf3475^`, unchanged).
    #[must_use]
    pub fn with(&self, patch: &Patch) -> Self {
        let pick = |given: Option<f64>, was: f64| given.unwrap_or(was);
        Self {
            grid: patch.grid.unwrap_or(self.grid).max(1),
            grid_scan: patch.grid_scan.unwrap_or(self.grid_scan),
            // Zero or less: no tolerance — every event is some line's.
            grid_tolerance_ms: match patch.grid_tolerance_ms {
                Some(ms) if ms > 0.0 => Some(ms),
                Some(_) => None,
                None => self.grid_tolerance_ms,
            },
            target: patch.target.unwrap_or(self.target),
            window_ms: pick(patch.window_ms, self.window_ms).max(0.0),
            sure_ms: pick(patch.sure_ms, self.sure_ms).max(0.0),
            tolerance_ms: pick(patch.tolerance_ms, self.tolerance_ms).max(0.0),
            strength: pick(patch.strength, self.strength).clamp(0.0, 1.0),
            lead_ms: pick(patch.lead_ms, self.lead_ms).max(0.0),
            xfade_ms: pick(patch.xfade_ms, self.xfade_ms).max(0.0),
            stretch_gaps_ms: match patch.stretch_gaps_ms {
                Some(ms) if ms > 0.0 => Some(ms),
                Some(_) => None,
                None => self.stretch_gaps_ms,
            },
            fills: patch.fills.unwrap_or(self.fills),
            lead: match patch.lead.as_deref().map(str::trim) {
                Some("") => None,
                Some(class) => Some(ClassLabel::new(class)),
                None => self.lead.clone(),
            },
            swing: pick(patch.swing, self.swing).clamp(STRAIGHT, 75.0),
            groove: match patch.groove {
                Some(TrackId(0)) => None,
                Some(track) => Some(track),
                None => self.groove,
            },
            method: patch.method.unwrap_or(self.method),
        }
    }

    /// As a patch that gives every setting (what is saved).
    #[must_use]
    pub fn as_patch(&self) -> Patch {
        Patch {
            grid: Some(self.grid),
            grid_scan: Some(self.grid_scan),
            grid_tolerance_ms: Some(self.grid_tolerance_ms.unwrap_or(0.0)),
            target: Some(self.target),
            window_ms: Some(self.window_ms),
            sure_ms: Some(self.sure_ms),
            tolerance_ms: Some(self.tolerance_ms),
            strength: Some(self.strength),
            lead_ms: Some(self.lead_ms),
            xfade_ms: Some(self.xfade_ms),
            stretch_gaps_ms: Some(self.stretch_gaps_ms.unwrap_or(0.0)),
            fills: Some(self.fills),
            lead: Some(self.lead.as_ref().map_or_else(String::new, |c| c.0.clone())),
            swing: Some(self.swing),
            groove: Some(self.groove.unwrap_or(TrackId(0))),
            method: Some(self.method),
        }
    }
}

/// Which of a class's sources its events come from (old `trust`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Trust {
    /// The key track where it works, else the signal tracks.
    #[default]
    Auto,
    /// The key track alone (old `Trigger`).
    #[serde(alias = "Trigger")]
    Key,
    /// The signal tracks alone (old `Mic`).
    #[serde(alias = "Mic")]
    Signal,
}

/// The detector's settings (old `HITS_SETTINGS`; its defaults: crest 5 dB,
/// retrigger 40 ms, 24 dB under the key's loudest).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DetectSettings {
    pub trust: Trust,
    /// A fixed gate threshold for every track, dBFS; none: each fitted to its key.
    pub threshold_db: Option<f64>,
    /// The gate's crest, dB: with a fixed threshold, and for a track with no key.
    pub crest_db: f64,
    /// After an event, how long until the next, ms.
    pub retrig_ms: f64,
    /// How far under its loudest a key's spike still counts, dB (old `trigger_under_db`).
    #[serde(alias = "trigger_under_db")]
    pub key_under_db: f64,
    /// How much quieter an event may be and still be found, dB: over 0
    /// finds more (ghost notes), under 0 fewer (bleed).
    pub sensitivity_db: f64,
}

impl Default for DetectSettings {
    fn default() -> Self {
        Self {
            trust: Trust::Auto,
            threshold_db: None,
            crest_db: 5.0,
            retrig_ms: 40.0,
            key_under_db: 24.0,
            sensitivity_db: 0.0,
        }
    }
}

/// Some detector settings: each given replaces the one there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DetectPatch {
    pub trust: Option<Trust>,
    /// 0 or above goes back to fitting each track to its key.
    pub threshold_db: Option<f64>,
    pub crest_db: Option<f64>,
    pub retrig_ms: Option<f64>,
    #[serde(alias = "trigger_under_db")]
    pub key_under_db: Option<f64>,
    pub sensitivity_db: Option<f64>,
}

impl DetectPatch {
    /// This, with what `patch` gives in place of its own.
    #[must_use]
    pub fn over(&self, patch: &DetectPatch) -> DetectPatch {
        DetectPatch {
            trust: patch.trust.or(self.trust),
            threshold_db: patch.threshold_db.or(self.threshold_db),
            crest_db: patch.crest_db.or(self.crest_db),
            retrig_ms: patch.retrig_ms.or(self.retrig_ms),
            key_under_db: patch.key_under_db.or(self.key_under_db),
            sensitivity_db: patch.sensitivity_db.or(self.sensitivity_db),
        }
    }
}

impl DetectSettings {
    /// These, with `patch`'s in place of theirs.
    #[must_use]
    pub fn with(&self, patch: &DetectPatch) -> Self {
        Self {
            trust: patch.trust.unwrap_or(self.trust),
            threshold_db: match patch.threshold_db {
                Some(db) if db < 0.0 => Some(db),
                Some(_) => None,
                None => self.threshold_db,
            },
            crest_db: patch.crest_db.unwrap_or(self.crest_db),
            retrig_ms: patch.retrig_ms.unwrap_or(self.retrig_ms).max(0.0),
            key_under_db: patch.key_under_db.unwrap_or(self.key_under_db),
            sensitivity_db: patch.sensitivity_db.unwrap_or(self.sensitivity_db).clamp(-24.0, 24.0),
        }
    }
}

/// Where an edit acts, besides its group: stretches, sections by name, and
/// (for a removal) some of its tracks. All empty: the whole song.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Where {
    pub spans: Vec<Span>,
    /// Sections by name, from the song's sections: every one of that name.
    pub sections: Vec<String>,
}

impl Where {
    #[must_use]
    pub fn everywhere() -> Where {
        Where::default()
    }

    #[must_use]
    pub fn is_everywhere(&self) -> bool {
        self.spans.is_empty() && self.sections.is_empty()
    }

    /// One stretch.
    #[must_use]
    pub fn span(from: f64, to: f64) -> Where {
        Where {
            spans: alloc::vec![Span { from, to }],
            sections: Vec::new(),
        }
    }
}

/// One step of a region plan: a stretch with settings of its own (the
/// verses on eighths, a fill on triplets, a run locked).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    #[serde(default, rename = "where")]
    pub place: Where,
    #[serde(default, flatten)]
    pub settings: Patch,
    /// Lock this class's events in order to the grid (a double kick's
    /// run): each the line after the last, the group moved with them.
    #[serde(default)]
    pub lock: Option<ClassLabel>,
}
