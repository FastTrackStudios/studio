//! The audio editor: an item's track, or a whole kit's mics, a lane each
//! on one time axis.
//!
//! - **What it opens** ([`model::shown`]): the selected item's edit group,
//!   else the kit it's in, else its own track; or a folder's tracks.
//! - **What each lane draws** is what plays: the track's chosen lane, comp
//!   and takes, or what the edit was cut from ([`audio_editor::Side`]).
//! - **Every gesture** is decided by a pure function in [`model`] and asked
//!   of the window as an [`Edit`]. Where it looks is the editor's own: a
//!   wheel turn moves the camera on the canvas and renders nothing.
//! - **No key is the editor's**: the keymap binds them in the `audio`
//!   context to `audio_editor.*`, which the window hands to the
//!   editor's [`AudioRemote`].

mod bar;
mod controls;
mod drawn;
mod heads;
mod judge;
pub mod model;
mod overview;
mod properties;
mod recording;
mod remote;
mod samples;
mod shelf;
mod spectra;
mod strip;
mod view;

use std::rc::Rc;

use audio_editor::AudioEditorAction;
use editing::{EditQuery, EditRequest, EditingAction, Judged, Previewed};
use item::{ItemAction, ItemId};
use project::lanes::LaneAction;

pub use controls::{Gap, Number, Press, icon};
pub use remote::AudioRemote;
pub use strip::Strip;
pub use view::{AudioEditor, Stores, button_of, held_of, turned};

/// The keymap's context for its keys.
pub const CONTEXT: &str = "audio";

/// One thing asked of the engine, which listens to the audio.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "made once a gesture and handed on")]
pub enum Ask {
    Editing(EditingAction),
    Edit(EditRequest),
}

/// The engine's last answer to each read, with the number it was asked by;
/// nothing in it, refused.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reads {
    pub preview: Option<(u64, Option<Rc<Previewed>>)>,
    pub judged: Option<(u64, Option<Rc<Judged>>)>,
    pub levels: Option<(ItemId, Option<item_editing::Levels>)>,
}

/// What the editor asks of its window.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    View(AudioEditorAction),
    /// One undo step.
    Items(Vec<ItemAction>),
    /// A point on the selected item, in its own time.
    Envelope(automation::AutomationAction),
    /// This stretch of a take lane played by the track's comp; from a place
    /// to itself, a click: the take there.
    Swipe {
        track: track::TrackId,
        lane: comping::LaneId,
        from: f64,
        to: f64,
    },
    /// How loud an item is as recorded: answered in [`Reads::levels`].
    Levels(ItemId),
    /// A gain set on the item, a named edit of the arrangement's.
    SetGain {
        item: ItemId,
        db: f64,
    },
    /// Choose a track processing point and print the selection to fresh take lanes.
    RenderTakes(Vec<ItemId>),
    /// Open the selected clip’s own inserts.
    ItemEffects(ItemId),
    /// What the project keeps of the hits, one undo step.
    Editing(Vec<EditingAction>),
    /// A slice slid by hand: one undo step with what
    /// [`placed`](model::hits::placed) says of its hits.
    Slipped(Vec<ItemAction>),
    /// In order, off the window's thread.
    Engine(Vec<Ask>),
    /// Asked the same way, nothing changed: its answer comes back in
    /// [`Reads`] with its number.
    Read {
        number: u64,
        query: Box<EditQuery>,
    },
    Select(Vec<ItemId>),
    /// Which lane each track is heard on, for comparing: no undo step.
    Lanes(Vec<LaneAction>),
    /// Heard from `from`, playing; round to it again from `to` when `looped`.
    Audition {
        from: f64,
        to: f64,
        looped: bool,
    },
    /// Played on past the end of the loop again.
    Unloop,
    Seek(f64),
}
