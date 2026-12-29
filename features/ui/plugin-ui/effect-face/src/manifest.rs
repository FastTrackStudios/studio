//! A package's manifest, `face.styx`, as it is written: what a person (or
//! the community browser) reads before anything is checked. [`crate::check`]
//! turns it into a [`crate::Face`] against an effect's schema, or refuses it.

use std::collections::BTreeMap;

use facet::Facet;

use crate::phone::Phone;

/// The package format this build reads. A manifest names the one it was
/// written for; a newer one is refused (this build can't know what it adds).
pub const FORMAT: u32 = 1;

/// The manifest's file name in a package's folder.
pub const FILE: &str = "face.styx";

/// What a package is.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum PackageKind {
    /// The effect's complete interface: every engine parameter has a
    /// control. One effect can have several (skins of its Pro).
    Pro,
    /// An algorithm's own face: some of the parameters, through value laws,
    /// with the algorithm it selects.
    Face,
}

/// A package's manifest.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Manifest {
    /// The package format it was written for ([`FORMAT`]).
    pub format: u32,
    /// Unique across every library: `<author>.<effect>.<name>`
    /// (`fts.comp.la2a-gray`). What a block saves to say which face it shows.
    pub id: String,
    /// The name a person sees.
    pub name: String,
    /// The package's own version, `major.minor.patch`.
    pub version: String,
    pub author: String,
    #[facet(default)]
    pub license: String,
    #[facet(default)]
    pub description: String,
    pub kind: PackageKind,
    /// The effect it is for, as the effect's schema names it (`comp`).
    pub effect: String,
    /// The algorithm it selects and shows (`la2a`), one of the effect
    /// schema's. A Pro has none: it shows whichever is selected.
    #[facet(default)]
    pub algorithm: Option<String>,
    /// The version of the effect's parameter schema its mapping was written
    /// against.
    pub schema: u32,
    /// Its Frame document, a file in the package (`face.frame`).
    pub document: String,
    /// The document's size as designed, `(width height)`.
    pub size: Vec<f64>,
    /// The same controls laid out for other places, each a document of its
    /// own. Where there is none for a place, [`Self::document`] is drawn.
    #[facet(default)]
    pub sizes: Vec<Drawing>,
    /// The controls under its picture on a phone, for a package that has a
    /// drawing for one ([`Place::Phone`]).
    #[facet(default)]
    pub phone: Option<Phone>,
    /// Its controls, by their Frame address (`opto/peak_reduction`).
    #[facet(default)]
    pub controls: BTreeMap<String, ControlSpec>,
    /// Its meters, by their Frame address, each one of the effect's
    /// analysis feeds (`gain_reduction`).
    #[facet(default)]
    pub meters: BTreeMap<String, String>,
    /// What it shows but nobody turns, by its Frame address: a picture's
    /// input in its own units (an echo picture's feedback 0…1 while the
    /// knob shows %, its machine's family). The panel fills each from its
    /// parameter, through its law; nothing writes back.
    #[facet(default)]
    pub views: BTreeMap<String, ViewSpec>,
    /// Its file pickers, by the Frame action their button invokes
    /// (`amp/choose_capture`): a file the block holds rather than a value
    /// (an amp's capture, a cabinet's impulse response). The chosen file's
    /// name is the text param `<key>/name`.
    #[facet(default)]
    pub files: BTreeMap<String, FileSpec>,
    /// Parameters no control shows that the face still doesn't count as
    /// "set in Pro" (a macro the profile writes, an id kept for old
    /// sessions). Only a face has them; a Pro shows every one.
    #[facet(default)]
    pub ignores: Vec<String>,
    /// Parameters nothing in the engine hears yet: a knob for one would do
    /// nothing, so a Pro leaves it out until the engine does.
    #[facet(default)]
    pub unheard: Vec<String>,
    /// Other effects the same drawing serves, each with the id a block of
    /// that effect saves and the schema version its mapping was written
    /// against: an amp face is the amp simulator's and the capture
    /// player's alike. Its controls must map onto each effect.
    #[facet(default)]
    pub also: Vec<Also>,
}

/// Where a face is drawn, other than in a window on a desk.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum Place {
    /// A screen played with fingers, as large as a tablet.
    Tablet,
    /// A strip of the mixer: a small picture of what the effect does.
    Strip,
    /// A phone: the picture at the top of its page, played with a finger. The
    /// controls under it are [`Manifest::phone`].
    Phone,
}

/// A package drawn for one place ([`Manifest::sizes`]).
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Drawing {
    pub place: Place,
    /// Its Frame document, a file in the package (`tablet.frame`).
    pub document: String,
    /// The document's size as designed, `(width height)`.
    pub size: Vec<f64>,
}

/// Another effect a package serves ([`Manifest::also`]).
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Also {
    pub effect: String,
    /// Unique across every library, as [`Manifest::id`].
    pub id: String,
    pub schema: u32,
}

impl Manifest {
    /// The package as it is for each effect it serves: itself (its `also`
    /// kept, so its check sees them), then one per [`Manifest::also`] (that
    /// effect, id and schema; the rest the same).
    #[must_use]
    pub fn serving(&self) -> Vec<Manifest> {
        let bare = Manifest {
            also: Vec::new(),
            ..self.clone()
        };
        let others = self.also.iter().map(|also| Manifest {
            effect: also.effect.clone(),
            id: also.id.clone(),
            schema: also.schema,
            ..bare.clone()
        });
        std::iter::once(self.clone()).chain(others).collect()
    }
}

/// One control on the face.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct ControlSpec {
    /// Its name, as a readout and an agent see it.
    pub label: String,
    /// Its range in its own units, `(min max)`: a dial's 0…10, a switch's
    /// 0…1, a choice's 0…n-1.
    pub range: Vec<f64>,
    /// Where it sits when reset (double-click), in its own units.
    pub default: f64,
    /// The names of a switch's or a choice's positions, in order.
    #[facet(default)]
    pub labels: Vec<String>,
    /// Equal travel is equal multiplication (a time, a frequency): its
    /// range is above zero.
    #[facet(default)]
    pub log: bool,
    /// It has two sides: its arc is drawn from the middle, not from the
    /// low end. Unless said, a control is when its range is even about its
    /// default (a gain from -12 to 12 at 0).
    #[facet(default)]
    pub bipolar: Option<bool>,
    /// Its unit, for its readout (`dB`, `ms`, `%`); empty: a plain number.
    #[facet(default)]
    pub unit: String,
    /// The engine parameters it writes and how. The first is what it shows:
    /// its value is read back from that one.
    #[facet(default)]
    pub writes: Vec<Write>,
    /// A control with nothing to write, and why (the model has no such
    /// circuit). Drawn, never applied, and said so.
    #[facet(default)]
    pub unbound: Option<String>,
    /// A control of the face itself, not the engine (a meter's source
    /// switch, a sidechain view): the face host keeps its position.
    #[facet(default)]
    pub local: bool,
    /// The block's on/off (a power switch): 1 is on.
    #[facet(default)]
    pub bypass: bool,
}

/// One view: the parameter it shows, through `law`, in `range`. Its
/// parameter may be the host's tempo ([`crate::TEMPO`], `"@bpm"`).
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct ViewSpec {
    pub param: String,
    #[facet(default)]
    pub law: Law,
    pub range: Vec<f64>,
    /// While the effect plays a note value instead (a synced delay time),
    /// the view shows that note's length at the host's tempo, in the
    /// parameter's own units.
    #[facet(default)]
    pub synced: Option<SyncedSpec>,
    /// A synced view in quarter notes at the host's tempo instead, before
    /// its law, that a handle can drag: it sets the time or, while the
    /// effect plays a note value, the note nearest to where it is.
    #[facet(default)]
    pub beats: bool,
}

/// When a view's time is a note value: while parameter `when` is at `is`
/// (a switch on, 1, unless said), the length of note-value parameter `note`
/// (an index into [`crate::NOTES`]).
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct SyncedSpec {
    pub when: String,
    #[facet(default)]
    pub is: Option<f64>,
    pub note: String,
}

/// One file picker.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct FileSpec {
    pub label: String,
    /// The extensions it offers, lowercase, without the dot (`nam`, `wav`).
    pub accepts: Vec<String>,
    /// The file is the block's asset (a capture player's capture, a
    /// cabinet's impulse response), or its whole state where that is a path.
    #[facet(default)]
    pub asset: bool,
    /// The file is this field of the block's state, as JSON (the amp
    /// simulator's `amp` and `cab`).
    #[facet(default)]
    pub state: Option<String>,
}

/// One engine parameter a control writes.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Write {
    /// The parameter's id in the effect's schema (`la2a_peak_reduction`).
    pub param: String,
    /// How the control's value becomes the parameter's.
    #[facet(default)]
    pub law: Law,
}

/// How a control's value (its own units) becomes an engine parameter's
/// (the parameter's plain units). Every law runs both ways: a face shows
/// what the engine holds.
#[derive(Facet, Debug, Clone, PartialEq, Default)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum Law {
    /// The same number.
    #[default]
    Same,
    /// `engine = slope × control + at`.
    Linear { slope: f64, at: f64 },
    /// The control's `face.0…face.1` over the engine's `engine.0…engine.1`,
    /// spaced as a log (a time knob, a frequency).
    Log { face: Vec<f64>, engine: Vec<f64> },
    /// Straight lines through these `(control engine)` points, strictly
    /// rising or falling in both: a dial's printed scale.
    Curve { points: Vec<Vec<f64>> },
    /// A choice's position `i` (0, 1, 2…) is the engine's `values[i]`; an
    /// engine value shows as the nearest.
    Table { values: Vec<f64> },
    /// The engine's index `i` (an algorithm) shows as `values[i]` (its
    /// family's number); a value written back is the first index showing it.
    /// For a view: many algorithms share a family.
    Lookup { values: Vec<f64> },
}
