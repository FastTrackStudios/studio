//! `editor` — the portable engine and surfaces of the expression editor.
//!
//! One editor, two products:
//!
//! - **an MPE editor**, where per-note pitch bend, channel pressure,
//!   and CC74 are edited as properties *of a note* instead of in raw
//!   controller lanes;
//! - **a Melodyne competitor**, where an analyzed audio clip's notes
//!   carry a tracked f0 contour that edits by exactly the same
//!   gestures.
//!
//! They unify because a note in either domain is the same thing: an
//! integer pitch row plus a continuous curve measured in semitones
//! relative to it. See [`doc`] for why that framing is the whole trick,
//! and [`blob`] for the center/drift/vibrato decomposition that makes
//! Melodyne's two headline sliders work on hand-drawn MIDI too.
//!
//! The always-on core holds no UI, no DSP, and no DAW, so it compiles
//! for wasm, Blitz-native, and embedded builds alike and the interaction
//! model can be tested headlessly. Everything heavier is a cargo
//! feature.
//!
//! ## Map
//!
//! Core (always compiled; every module is also re-exported at the crate
//! root, so `editor::doc::Note` and `editor::model::doc::Note` are the
//! same path):
//!
//! - [`model`] — the document and what edits it: `doc`, `edit`, `rows`,
//!   `tracks`, `clipboard`, `cc`, `timing`.
//! - [`pitch`] — the pitch-curve vocabulary: `blob`, `draft`, `shape`,
//!   `modulation`, `tuning`, `reference`.
//! - [`drums`] — drum lanes: `drum`, `kit`, `fills`, `flam`.
//! - [`harmony`] — chords and the ChordGun degree model: `chord`, plus
//!   the chord-firing panel in `harmony::chords` (feature `chords`).
//! - [`interact`] — the interaction model: `camera`, `memagic`,
//!   `cursor`, `mouse`, `handles`, `tools`, `multitool`, `razor`,
//!   `menu`, `mode`, `actions`.
//!
//! Feature-gated surfaces: `ops` (document operations), `audio`
//! (analysis and alignment), `corpus`, `daw`, `demo`, `guitarpro`,
//! `host`, `paint`, `ui` (the Dioxus surface), `standalone`, `reaper`.
//!
//! ## On rewrite
//!
//! Moved from old Studio (`6985ad98f`, `views/midi/expression-editor`):
//! the always-on core above, as it was, as the MIDI editor's view model.
//! The grid, razor and view gestures it stands on are the kit's
//! (`timeline-editing`, old `kit/timeline`); the music theory is the
//! `chord-chart` library's (old `keyflow-proto`); the drum families are old
//! `daw-edit`'s (`drum_families`, moved in). Not moved: the
//! `FTS_EDITOR_*` action groups (`interact::actions`, old architect's
//! action macro), the chord panel (`harmony::chords`, old architect-ui and
//! the old engine), and every feature-gated surface (`ops`, `audio`,
//! `paint`, `ui`, `host`, `daw`, `standalone`, `corpus`, `demo`,
//! `guitarpro`); see the port's report.
//!
//! **The MIDI content is unavailable**: no contract holds a MIDI item's
//! notes, controllers and curves yet, so [`content`] says
//! [`content::MidiContent::Unavailable`] for every item and the editor
//! edits only the document it's handed. [`content`] lists exactly what
//! that contract needs to offer.

pub mod content;
pub mod drum_families;
pub mod drums;
pub mod harmony;
pub mod interact;
pub mod model;
pub mod pitch;

pub use drums::{drum, fills, flam, kit};
pub use harmony::chord;
pub use interact::{
    camera, cursor, handles, memagic, menu, mode, mouse, multitool, razor, tools,
};
pub use model::{cc, clipboard, doc, edit, rows, timing, tracks};
pub use pitch::{blob, draft, modulation, reference, shape, tuning};

pub use camera::{Bounds, Camera, Content, VerticalCamera};
pub use cc::{CcDisplay, CcLane, CcSet};
pub use cursor::Aim;
pub use doc::{
    Curve, CurveShape, Dimension, ExpressionDoc, Marker, Note, NoteId, Point, Target, TimeBase,
};
pub use draft::PitchDraft;
pub use edit::{Edit, History};
pub use handles::Scope;
pub use mode::{Mode, ModeFamily};
pub use mouse::{Action, MouseMap};
pub use multitool::{Bend, Steepness, Zone};
pub use reference::{MidiReference, RefNote, SnapSource};
pub use rows::{Articulation, DrumMap, NoteShape, RowSpace, StringTuning};
pub use shape::Shape;
// What the kit (`timeline-editing`) and `chord-chart` name (`Viewport`,
// `Cursor`, `Handle`, `Grid`, `Mods`, `RazorArea`, `RazorSet`, `Chord`…)
// is named there, not re-exported here: the layout rule.
pub use timing::{Separator, StretchLaw};
pub use tools::{Hit, Selection, Tool};
pub use tracks::{RefColor, Track, Workspace};
pub use tuning::{Temperament, Tuning};

mod editor;
pub use editor::{CUSHION, Editor, PAD, StripLane, UndoAsk, content_of};
